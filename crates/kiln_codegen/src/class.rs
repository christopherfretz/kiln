//! Classes (spec/codegen.md §7): constructor/destructor variants and
//! their definitions (clang `ItaniumCXXABI::emitCXXStructor`,
//! `EmitConstructorBody`, `EmitDestructorBody`), constructor and
//! destructor calls, member function calls and `this`.
//!
//! Polymorphic classes and virtual bases are WP-080: every path that would
//! need a vtable pointer or a VTT reports an error instead.

use kiln_abi::mangle::{self, Structor};
use kiln_ast::decl::{
    CtorInitKind, DeclKind, Defaulted, DefinitionBits, FnStorage, TagKind, TemplLinkKind,
};
use kiln_ast::expr::{ConstructionKind, ExprFlags, ExprKind, StorageDuration};
use kiln_ast::sanitize::SanitizerSet as San;
use kiln_ast::stmt::StmtKind;
use kiln_ast::types::TypeView;
use kiln_ast::{DeclId, ExprId, QualType, StmtId, TypeId};
use kiln_llvm::{BinOp, Flags, FuncId, IntPredicate, Linkage, TypeId as LTy, UnnamedAddr, Value};
use kiln_source::Loc;
use kiln_source::fx::FxHashSet;

use crate::cleanup::Cleanup;
use crate::fir::{Op, V};
use crate::func::{Addr, CallArg, min_align};
use crate::module::{Cg, Def, R, Sig, err};
use crate::ubsan::{Tck, TypeCheck, UbDesc};

/// A special member function (clang `CXXSpecialMemberKind`, the subset
/// codegen distinguishes).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Special {
    CopyCtor,
    MoveCtor,
    CopyAssign,
    MoveAssign,
}

impl Cg<'_> {
    // ---- signatures ----------------------------------------------------

    /// The class of the implicit object parameter of function `d`, if it
    /// has one (constructors, destructors, conversion functions and
    /// implicit-object member functions).
    pub(crate) fn this_class_of(&self, d: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        let n = ast.decls.get(d);
        match n.kind() {
            DeclKind::CXXConstructor | DeclKind::CXXDestructor => n.ctx(),
            DeclKind::CXXMethod | DeclKind::CXXConversion => {
                let f = ast.decls.function(d)?;
                if f.spec.storage() == FnStorage::Static || f.spec.has_explicit_object() {
                    None
                } else {
                    n.ctx()
                }
            }
            _ => None,
        }
    }

    /// The declaration signature of function `first` (clang
    /// `arrangeGlobalDeclaration`; constructors return `void` on both
    /// targets).
    pub(crate) fn decl_sig(&mut self, first: DeclId) -> R<Sig> {
        let ast = self.ast;
        let Some(fty) = ast.decls.get(first).ty() else {
            return err(Some(ast.decls.get(first).loc()), "function without a type");
        };
        // C17 6.2.7p4: a later prototype is the composite type of a
        // function first declared without one (sema gives each later
        // redeclaration the composite).
        let fty = if ast.types.proto(fty).is_some_and(|p| p.info().no_proto()) {
            ast.decls.get(ast.latest(first)).ty().unwrap_or(fty)
        } else {
            fty
        };
        self.decl_sig_of(first, fty)
    }

    /// [`Cg::decl_sig`] for the function `get_fn` creates on behalf of
    /// declaration `d` (clang `GetOrCreateLLVMFunction` arranges the
    /// `GlobalDecl` it is given): in C, a prototyped redeclaration's own
    /// (composite) type, so the parameter attributes follow whichever
    /// declaration first needs the function, a reference or the
    /// definition. A transparent union parameter merged with a member's
    /// type is that member (`noundef`) from there on (WP-1311).
    pub(crate) fn decl_sig_at(&mut self, first: DeclId, d: DeclId) -> R<Sig> {
        let ast = self.ast;
        let proto = |t: QualType| ast.types.proto(t).is_some_and(|p| !p.info().no_proto());
        if ast.lang_c
            && d != first
            && let (Some(ft), Some(dt)) = (ast.decls.get(first).ty(), ast.decls.get(d).ty())
            && proto(ft)
            && proto(dt)
            && !ast.types.same_type(ft, dt)
        {
            return self.decl_sig_of(first, dt);
        }
        self.decl_sig(first)
    }

    /// [`Cg::decl_sig`] of function `first` with the function type `fty`.
    fn decl_sig_of(&mut self, first: DeclId, fty: QualType) -> R<Sig> {
        let ast = self.ast;
        let this = self.this_class_of(first);
        let extern_c = mangle::is_extern_c(ast, first);
        // C: a function defined without a prototype takes exactly its
        // (promoted) parameters; only a declaration is `(...)`.
        let variadic = ast.types.proto(fty).is_some_and(|p| {
            p.variadic()
                && !(p.info().no_proto()
                    && ast
                        .redecls_of(first)
                        .any(|r| ast.decls.function(r).is_some_and(|f| f.body.is_some())))
        });
        let sig = self.sig_this_va(fty, extern_c, this, variadic);
        let ps = ast.pass_object_size_params(first);
        Ok(self.with_object_sizes(sig, fty, &ps, extern_c))
    }

    /// The definition of class `rd`.
    pub(crate) fn class_def(&self, rd: DeclId) -> Option<DeclId> {
        self.ast.definition(rd)
    }

    pub(crate) fn class_bits(&self, rd: DeclId) -> DefinitionBits {
        self.class_def(rd)
            .and_then(|d| self.ast.decls.record(d))
            .map_or(DefinitionBits::empty(), |r| r.defn)
    }

    pub(crate) fn is_union(&self, rd: DeclId) -> bool {
        self.class_def(rd)
            .and_then(|d| self.ast.decls.record(d))
            .is_some_and(|r| r.tag == TagKind::Union)
    }

    /// The class has a non-trivial destructor.
    pub(crate) fn has_nontrivial_dtor(&self, rd: DeclId) -> bool {
        self.class_def(rd).is_some() && !self.class_bits(rd).contains(DefinitionBits::TRIVIAL_DTOR)
    }

    /// The class of type `q` if its objects need destruction
    /// (`QualType::isDestructedType` == `DK_cxx_destructor`), looking
    /// through arrays.
    pub(crate) fn destructed_class(&self, q: QualType) -> Option<DeclId> {
        let ast = self.ast;
        let mut q = q;
        while let Some(e) = self.array_elem(q) {
            q = e;
        }
        let rd = ast.types.as_record(q)?;
        self.has_nontrivial_dtor(rd).then_some(rd)
    }

    /// The class whose destructor variable `d` of type `q` needs at the
    /// end of its lifetime (clang `VarDecl::needsDestruction`):
    /// [`Cg::destructed_class`], unless `d` has constant destruction
    /// ([expr.const]/7, [`crate::fold::Folds::const_destroyed`]).
    pub(crate) fn var_destructed_class(&self, d: DeclId, q: QualType) -> Option<DeclId> {
        if self.folds.const_destroyed.contains(&self.ast.first(d)) || self.is_no_destroy(d) {
            return None;
        }
        self.destructed_class(q)
    }

    /// clang `VarDecl::isNoDestroy`: variable `d` has static or thread
    /// storage duration and its destructor is never registered
    /// (`[[clang::no_destroy]]`, or `-fc++-static-destructors=` excludes
    /// it and it is not `[[clang::always_destroy]]`; WP-805).
    pub(crate) fn is_no_destroy(&self, d: DeclId) -> bool {
        use kiln_ast::attr::AttrKind;
        let ast = self.ast;
        let Some(v) = ast.decls.var(d) else { return false };
        if crate::fold::is_local(ast, d)
            && !crate::fold::is_static_local(ast, d)
            && v.spec.storage() != kiln_ast::decl::VarStorage::Extern
        {
            return false;
        }
        if self.has_fn_attr(d, AttrKind::NO_DESTROY) {
            return true;
        }
        if self.has_fn_attr(d, AttrKind::ALWAYS_DESTROY) {
            return false;
        }
        match self.opts.static_destructors {
            crate::StaticDestructors::All => false,
            crate::StaticDestructors::None => true,
            crate::StaticDestructors::ThreadLocal => v.spec.tls() == kiln_ast::decl::TlsKind::None,
        }
    }

    /// Which copy/move special member `f` is (clang
    /// `isCopyOrMoveConstructor` / `isCopyAssignmentOperator` /
    /// `isMoveAssignmentOperator`).
    pub(crate) fn special_of(&self, f: DeclId) -> Option<Special> {
        let ast = self.ast;
        let n = ast.decls.get(f);
        let kind = n.kind();
        if !matches!(kind, DeclKind::CXXConstructor | DeclKind::CXXMethod) {
            return None;
        }
        let class = ast.first(n.ctx()?);
        let fd = ast.decls.function(f)?;
        if matches!(fd.templ.get(), Some((TemplLinkKind::Pattern, _))) {
            return None;
        }
        let params: Vec<DeclId> = ast.lists.iter(fd.params).collect();
        let pty = |p: DeclId| ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
        // A default not instantiated yet ([temp.inst]/12) still counts.
        let has_default = |p: DeclId| {
            ast.decls.param(p).is_some_and(|x| {
                x.default_arg.is_some()
                    || x.flags & kiln_ast::decl::ParamData::DEFAULT_ARG_PENDING != 0
            })
        };
        let is_class = |t: QualType| ast.types.as_record(t).is_some_and(|r| ast.first(r) == class);
        if kind == DeclKind::CXXConstructor {
            let &p0 = params.first()?;
            if !params[1..].iter().all(|&p| has_default(p)) {
                return None;
            }
            return match ast.types.canonical_view(pty(p0)) {
                TypeView::LValueRef(t) if is_class(t) => Some(Special::CopyCtor),
                TypeView::RValueRef(t) if is_class(t) => Some(Special::MoveCtor),
                _ => None,
            };
        }
        if params.len() != 1 || fd.spec.storage() == FnStorage::Static {
            return None;
        }
        if !mangle::decl_name(ast, f).starts_with("operator=")
            || mangle::decl_name(ast, f) != "operator="
        {
            return None;
        }
        match ast.types.canonical_view(pty(params[0])) {
            TypeView::LValueRef(t) if is_class(t) => Some(Special::CopyAssign),
            TypeView::RValueRef(t) if is_class(t) => Some(Special::MoveAssign),
            _ if is_class(pty(params[0])) => Some(Special::CopyAssign),
            _ => None,
        }
    }

    /// clang `isMemcpyEquivalentSpecialMember`.
    pub(crate) fn memcpy_equivalent(&self, f: DeclId) -> bool {
        if self.special_of(f).is_none() {
            return false;
        }
        let Some(fd) = self.ast.decls.function(f) else { return false };
        if fd.spec.is_trivial() {
            return true;
        }
        let class = self.ast.decls.get(f).ctx();
        class.is_some_and(|c| self.is_union(c)) && self.is_defaulted(f)
    }

    fn is_defaulted(&self, f: DeclId) -> bool {
        self.ast.redecls_of(f).any(|r| {
            self.ast.decls.function(r).is_some_and(|x| x.spec.defaulted() != Defaulted::No)
        })
    }

    /// The element type of array type `q`.
    pub(crate) fn array_elem(&self, q: QualType) -> Option<QualType> {
        match self.ast.types.canonical_view(q) {
            TypeView::ConstantArray(a) => Some(a.elem),
            TypeView::IncompleteArray(e) | TypeView::VariableArray { elem: e, .. } => Some(e),
            _ => None,
        }
    }

    // ---- structor variants ---------------------------------------------

    /// The definition of structor `first` to emit, if any.
    fn structor_def(&self, first: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        if self.is_explicit_inst_declaration(first) {
            return None;
        }
        ast.redecls_of(first).find(|&r| {
            ast.decls.function(r).is_some_and(|f| {
                f.body.is_some()
                    && !matches!(f.templ.get(), Some((TemplLinkKind::Pattern, _)))
                    && !f.spec.is_immediate()
            })
        })
    }

    /// The class of structor `d` has virtual bases (its complete and base
    /// variants differ, clang `getCodegenToUse` → `Emit`).
    pub(crate) fn structor_has_vbases(&self, d: DeclId) -> bool {
        self.ast
            .decls
            .get(d)
            .ctx()
            .is_some_and(|c| self.class_bits(c).contains(DefinitionBits::HAS_VIRTUAL_BASES))
    }

    /// The signature of variant `v` of `first` (`decl_sig`, plus the VTT
    /// parameter of a base-object structor of a class with virtual
    /// bases).
    pub(crate) fn structor_sig(&mut self, first: DeclId, v: Option<Structor>) -> R<Sig> {
        let mut sig = self.decl_sig(first)?;
        if self.inheriting_drops_params(first, v) {
            sig = self.without_params(sig);
        }
        let k = self.ast.decls.get(first).kind();
        if v == Some(Structor::Base)
            && matches!(k, DeclKind::CXXConstructor | DeclKind::CXXDestructor)
            && self.structor_has_vbases(first)
        {
            return Ok(self.with_vtt(sig));
        }
        Ok(sig)
    }

    /// Whether variant `v` of constructor `first` is the base-object
    /// variant of an inheriting constructor whose constructor-using-shadow
    /// constructs a virtual base: it takes no parameters but the VTT,
    /// since only the complete-object variant constructs that base (clang
    /// `inheritingCtorHasParams`, [class.inhctor.init]/2).
    pub(crate) fn inheriting_drops_params(&self, first: DeclId, v: Option<Structor>) -> bool {
        v == Some(Structor::Base)
            && self
                .ast
                .decls
                .inheriting_ctor_shadow(first)
                .is_some_and(|s| self.ast.shadow_constructed(s).1)
    }

    /// clang `EmitInheritedCXXConstructorCall`: the base subobject at
    /// `dest` constructed by the base-object variant of `e`'s constructor
    /// with the enclosing inheriting constructor's parameters forwarded
    /// (none when the constructor is inherited through a virtual base,
    /// which only the complete-object variant constructs).
    pub(crate) fn emit_inherited_ctor_init(&mut self, e: ExprId, dest: Addr) -> R<()> {
        let ast = self.ast;
        let ctor = ast.exprs.constructor(e);
        let (kind, from_vbase) = ast.exprs.inherited_ctor_info(e);
        let rd = ast.decls.get(ctor).ctx().expect("Sema: a ctor is a member");
        let first = ast.first(ctor);
        let mut vals = Vec::new();
        let mut ptys = Vec::new();
        if let Some((v, t)) = self.f.inh_args.clone() {
            // Inlined at the call site: the call's own arguments.
            if !from_vbase {
                vals = v;
                ptys = t;
            }
        } else if !from_vbase {
            let outer = self.f.decl.and_then(|d| ast.decls.function(d)).map(|f| f.params);
            let params: Vec<DeclId> =
                outer.map(|l| ast.lists.iter(l).collect()).unwrap_or_default();
            for p in params {
                let q = ast.decls.get(p).ty().expect("Sema: a parameter has a type");
                let Some(&a) = self.f.locals.get(&p) else {
                    return err(self.loc_of(e), "inherited constructor parameter not bound");
                };
                // EmitDelegateCallArg.
                vals.push(self.delegate_call_arg(a, q));
                ptys.push(q);
            }
        }
        if !from_vbase && self.inlines_inheriting_ctor(ctor) {
            let vtt = if self.structor_has_vbases(first) {
                Some(self.vtt_arg(rd, kind == ConstructionKind::VirtualBase, false)?)
            } else {
                None
            };
            return self.emit_inlined_inheriting_ctor(ctor, dest, Structor::Base, vals, ptys, vtt);
        }
        let fty = ast.decls.get(first).ty().expect("Sema: a ctor has a type");
        let mut sig = self.call_sig_this(fty, false, &ptys, Some(rd));
        if from_vbase {
            sig = self.without_params(sig);
        }
        if self.structor_has_vbases(first) {
            sig = self.with_vtt(sig);
            let vtt = self.vtt_arg(rd, kind == ConstructionKind::VirtualBase, false)?;
            self.f.call_vtt = Some(vtt);
        }
        let (callee, fid) = self.structor_ref(ctor, Structor::Base)?;
        self.call_vals(&sig, callee, fid, Some(dest.v), &vals, &[], None, &[])?;
        Ok(())
    }

    /// Whether a call of constructor `ctor` is inlined at the call site:
    /// an inheriting constructor of a C-variadic base constructor, whose
    /// variadic arguments cannot be forwarded (clang
    /// `canEmitDelegateCallArgs` false →
    /// `EmitInlinedInheritingCXXConstructorCall`).
    pub(crate) fn inlines_inheriting_ctor(&self, ctor: DeclId) -> bool {
        let ast = self.ast;
        ast.decls.inheriting_ctor_shadow(ctor).is_some()
            && ast
                .decls
                .get(ctor)
                .ty()
                .and_then(|t| ast.types.proto(ast.types.canonical(t)))
                .is_some_and(kiln_ast::types::FuncProto::variadic)
    }

    /// clang `EmitInlinedInheritingCXXConstructorCall`: variant `v` of
    /// inheriting constructor `ctor` emitted in place on the object at
    /// `dest`, its `CXXInheritedCtorInitExpr`s forwarding the call's
    /// evaluated arguments `vals` (of types `tys`). `vtt` is the VTT
    /// argument of a base-object variant of a class with virtual bases,
    /// computed by the caller (`addImplicitConstructorArgs`); it becomes
    /// the inlined body's VTT parameter.
    pub(crate) fn emit_inlined_inheriting_ctor(
        &mut self,
        ctor: DeclId,
        dest: Addr,
        v: Structor,
        vals: Vec<CallArg>,
        tys: Vec<QualType>,
        vtt: Option<V>,
    ) -> R<()> {
        let ast = self.ast;
        let first = ast.first(ctor);
        let rd = ast.decls.get(ctor).ctx().expect("Sema: a ctor is a member");
        let def = self.structor_def(first);
        let Some((def, body)) =
            def.and_then(|d| ast.decls.function(d).and_then(|f| f.body).map(|b| (d, b)))
        else {
            return err(Some(ast.decls.get(ctor).loc()), "inheriting constructor is not defined");
        };
        debug_assert_eq!(
            vtt.is_some(),
            v == Structor::Base && self.structor_has_vbases(first),
            "VTT argument of an inlined inheriting constructor"
        );
        let saved = (
            self.f.decl,
            self.f.this,
            self.f.this_class,
            self.f.closure.take(),
            self.f.structor,
            self.f.vtt.take(),
            self.f.inh_args.take(),
        );
        // The simplified prolog: `this` and the VTT are spilled and
        // reloaded as by a function prolog (`EmitParmDecl` +
        // `EmitInstanceFunctionProlog`).
        let a = self.f.fir.alloca(LTy::PTR, 8);
        let vtt_addr = vtt.map(|_| self.f.fir.alloca(LTy::PTR, 8));
        self.store(dest.v, a, 8, false);
        if let (Some(t), Some(va)) = (vtt, vtt_addr) {
            self.store(t, va, 8, false);
        }
        let this = self.load(LTy::PTR, a, 8, false);
        self.f.vtt = vtt_addr.map(|va| self.load(LTy::PTR, va, 8, false));
        self.f.decl = Some(def);
        self.f.this = Some(this);
        self.f.this_class = Some(rd);
        self.f.structor = Some(v);
        self.f.inh_args = Some((vals, tys));
        let r = self.emit_ctor_body(def, body);
        (
            self.f.decl,
            self.f.this,
            self.f.this_class,
            self.f.closure,
            self.f.structor,
            self.f.vtt,
            self.f.inh_args,
        ) = saved;
        r
    }

    /// Declares structor variant `v` of `first` (clang
    /// `getAddrOfCXXStructor` creating the declaration).
    pub(crate) fn declare_structor(&mut self, first: DeclId, v: Structor) -> R<(Value, FuncId)> {
        if let Some(&r) = self.sfns.get(&(first, v)) {
            return Ok(r);
        }
        let name = mangle::mangle_structor(self.ast, &mut self.anon, first, v);
        self.note_rep(&name, first);
        // Every variant of a structor with an asm label takes the label
        // (clang `getMangledName` of each `GlobalDecl`): they are one
        // function, the first variant defined ([`Cg::emit_structor_def`]).
        let shared = if self.labelled_structor(first) { self.m.get_function(&name) } else { None };
        let f = match shared {
            Some(f) if self.m.resolve(Value::func(f)) == Value::func(f) => f,
            _ => {
                let sig = self.structor_sig(first, Some(v))?;
                let f = self.declare_fn(&name, first, &sig)?;
                self.m.func_mut(f).unnamed_addr = UnnamedAddr::Global;
                self.ann_note_fn(&name, first);
                f
            }
        };
        let r = (Value::func(f), f);
        self.sfns.insert((first, v), r);
        Ok(r)
    }

    /// Whether constructor or destructor `first` has an asm label.
    pub(crate) fn labelled_structor(&self, first: DeclId) -> bool {
        mangle::asm_label(self.ast, first).is_some()
    }

    /// The labelled structor function `f` for a definition of variant `v`
    /// of `first` (clang `GetOrCreateLLVMFunction` for a definition under
    /// the label every variant takes; spec/abi.md §1): `f` itself when
    /// its type is the variant's — an earlier variant's body stays and
    /// this one's is appended after it as unreachable blocks — else `f`
    /// retyped at the end of the module, dropping an earlier variant's
    /// body (the complete-object variant, without the VTT parameter of
    /// the base-object one of a class with virtual bases, replaces it).
    fn labelled_structor_def(
        &mut self,
        d: DeclId,
        first: DeclId,
        v: Structor,
        f: FuncId,
    ) -> R<FuncId> {
        // A variant whose symbol another entity holds (an `extern "C"`
        // function named by the mangled name, WP-1663).
        if self.m.resolve(Value::func(f)) != Value::func(f) {
            let sig = self.structor_sig(first, Some(v))?;
            let g = self.take_symbol_for_definition(d, f, &sig)?;
            if g != f {
                // clang `SetLLVMFunctionAttributesForDefinition`.
                self.m.func_mut(g).unnamed_addr = UnnamedAddr::Global;
                self.sfns.insert((first, v), (Value::func(g), g));
            }
            return Ok(g);
        }
        if !self.labelled_structor(first) {
            return Ok(f);
        }
        self.check_duplicate_def(d, f);
        let sig = self.structor_sig(first, Some(v))?;
        if self.m.func(f).ty() != sig.fn_ty {
            if let Err(e) = self.m.redefine_function_to_end(f, sig.fn_ty) {
                return err(Some(self.ast.decls.get(d).loc()), format!("cannot define {e:?}"));
            }
            self.set_decl_attrs(f, first, &sig);
            self.m.func_mut(f).unnamed_addr = UnnamedAddr::Global;
        }
        Ok(f)
    }

    /// Queues the definition of variant `v` of `first` for emission if
    /// it is discardable and known (clang `GetOrCreateLLVMFunction`
    /// moving a deferred declaration to `DeferredDeclsToEmit`).
    fn queue_structor(&mut self, first: DeclId, v: Structor) {
        if self.squeued.contains(&(first, v)) {
            return;
        }
        let def = match self.sdeferred.remove(&(first, v)) {
            Some(d) => Some(d),
            None => self.inline_def(first),
        };
        if let Some(d) = def {
            self.squeued.insert((first, v));
            self.to_emit.push(Def::Structor(d, v));
        }
    }

    /// The base-object variant of `first`, declared if needed (and its
    /// definition queued when `queue`).
    fn base_fn(&mut self, first: DeclId, queue: bool) -> R<FuncId> {
        let (_, f) = self.declare_structor(first, Structor::Base)?;
        if queue {
            self.queue_structor(first, Structor::Base);
        }
        Ok(f)
    }

    /// Whether the complete-object variant of `first` is discardable,
    /// which makes clang replace it by the base variant (RAUW) rather
    /// than alias it. A `weak` one is not: its linkage is `weak` whatever
    /// the inline and instantiation rules say, so clang
    /// (`getCodegenToUse` → `COMDAT`) aliases it in the `C5`/`D5` comdat.
    fn complete_is_rauw(&self, def: DeclId) -> bool {
        self.discardable_fn(def) && !self.weak_structor(def)
    }

    /// Whether structor definition `def` is `weak`: a `weak` attribute
    /// on one of its declarations, and not internal (as
    /// [`Cg::set_def_linkage`] decides).
    fn weak_structor(&self, def: DeclId) -> bool {
        !self.fn_internal(def) && self.ast.is_weak_decl(def)
    }

    /// The callee for variant `v` of structor `d` (clang
    /// `getAddrOfCXXStructor`): the symbol and, when it is known to be the
    /// function itself, its id (call-site `nounwind` bookkeeping).
    pub(crate) fn structor_ref(&mut self, d: DeclId, v: Structor) -> R<(V, Option<FuncId>)> {
        let ast = self.ast;
        let first = ast.first(d);
        if v == Structor::Deleting {
            let (val, f) = self.declare_structor(first, v)?;
            self.queue_structor(first, v);
            return Ok((V::C(val), Some(f)));
        }
        if let Some(&(val, f)) = self.sfns.get(&(first, v)) {
            if v == Structor::Base {
                // Declared by a RAUW'd complete-object reference: a use
                // of the base variant itself queues its definition.
                self.queue_structor(first, v);
            }
            let fid = (val == Value::func(f)
                && (v == Structor::Base || self.structor_has_vbases(first)))
            .then_some(f);
            return Ok((V::C(val), fid));
        }
        if v == Structor::Base {
            let f = self.base_fn(first, true)?;
            return Ok((V::C(Value::func(f)), Some(f)));
        }
        let Some(def) = self.structor_def(first) else {
            let (val, f) = self.declare_structor(first, v)?;
            // A declaration forwarding to another entity's symbol names
            // that function to `TryMarkNoThrow` (WP-1663).
            let fid = (self.m.resolve(val) != val).then_some(f);
            return Ok((V::C(val), fid));
        };
        let first_ref = self.c1_decl.insert(first);
        if self.structor_has_vbases(first) {
            // A separate complete-object function.
            let (val, f) = self.declare_structor(first, v)?;
            self.queue_structor(first, v);
            return Ok((V::C(val), Some(f)));
        }
        if self.complete_is_rauw(def) {
            // The complete-object declaration is later replaced by the
            // base variant, which takes its place in the module (clang
            // `applyReplacements` moves the base function to where the
            // complete-object declaration was created: here, at the end).
            let existed = self.sfns.contains_key(&(first, Structor::Base));
            let f = self.base_fn(first, false)?;
            if existed && first_ref {
                self.m.move_function_to_end(f);
            }
            self.queue_structor(first, v);
            return Ok((V::C(Value::func(f)), None));
        }
        if !self.discardable_fn(def) && self.owned_by_imported_unit(def) {
            // spec/modules.md §7: the imported unit's object defines the
            // variant (alias or function), so here it is a declaration,
            // as clang references `D1` of an imported class (WP-1198).
            let (val, _) = self.declare_structor(first, v)?;
            return Ok((V::C(val), None));
        }
        // An alias defined later in the translation unit (only once it is
        // used, for a discardable `weak` one).
        if self.discardable_fn(def) {
            self.queue_structor(first, v);
        }
        let p = if let Some(&p) = self.ph_of.get(&(first, v)) {
            p
        } else {
            let p = u32::try_from(self.phs.len()).expect("< 2^32 placeholders");
            self.phs.push(None);
            self.ph_of.insert((first, v), p);
            p
        };
        self.f.uses_ph = true;
        Ok((V::P(p), None))
    }

    /// clang `EmitCXXConstructors` / `EmitCXXDestructors` for the
    /// top-level declaration `d`.
    pub(crate) fn emit_global_structor(&mut self, d: DeclId) -> R<()> {
        let ast = self.ast;
        let Some(fd) = ast.decls.function(d) else { return Ok(()) };
        if fd.body.is_none() || matches!(fd.templ.get(), Some((TemplLinkKind::Pattern, _))) {
            return Ok(());
        }
        if fd.spec.is_immediate() {
            return Ok(());
        }
        let first = ast.first(d);
        if self.is_explicit_inst_declaration(first) || self.held.contains(&first) {
            return Ok(());
        }
        let is_ctor = ast.decls.get(d).kind() == DeclKind::CXXConstructor;
        let abstract_ = ast
            .decls
            .get(d)
            .ctx()
            .is_some_and(|c| self.class_bits(c).contains(DefinitionBits::ABSTRACT));
        let virtual_dtor = !is_ctor && fd.spec.is_virtual();
        let used = self.has_fn_attr(d, kiln_ast::attr::AttrKind::USED);
        let key_fn = self.em().is_emitted_inline_key_function(d);
        let discardable = self.discardable_fn(d);
        // clang `EmitCXXDestructors`: when a key-function destructor is
        // `linkonce_odr` without virtual bases (`complete_is_rauw`), the
        // deleting variant (`D0`) is emitted before the base variant (`D2`).
        let variants =
            if discardable && key_fn && !self.structor_has_vbases(d) && self.complete_is_rauw(d) {
                [Structor::Deleting, Structor::Base, Structor::Complete]
            } else {
                [Structor::Base, Structor::Complete, Structor::Deleting]
            };
        for v in variants {
            if is_ctor && v == Structor::Complete && abstract_ {
                continue;
            }
            if v == Structor::Deleting && !virtual_dtor {
                continue;
            }
            // clang `DeclMustBeEmitted`: a `used` structor or key-function
            // destructor (WP-3951) is emitted, an implicit instantiation's
            // from `DeferredDeclsToEmit` (`MayBeEmittedEagerly`).
            if discardable && used && self.is_implicit_instantiation(d) {
                if self.squeued.insert((first, v)) {
                    self.to_emit.push(Def::Structor(d, v));
                }
                continue;
            }
            if !discardable || used || key_fn {
                // spec/modules.md §7: the module's object defines it.
                if !self.owned_by_imported_unit(d) {
                    self.emit_structor_def(d, v)?;
                }
                continue;
            }
            let visible = match v {
                Structor::Base | Structor::Deleting => self.sfns.contains_key(&(first, v)),
                Structor::Complete => self.c1_decl.contains(&first),
            };
            if visible {
                if self.squeued.insert((first, v)) {
                    self.to_emit.push(Def::Structor(d, v));
                }
            } else {
                self.sdeferred.insert((first, v), d);
            }
        }
        Ok(())
    }

    /// clang `emitCXXStructor` for variant `v` of definition `d`
    /// (idempotent).
    pub(crate) fn emit_structor_def(&mut self, d: DeclId, v: Structor) -> R<()> {
        let ast = self.ast;
        let first = ast.first(d);
        match v {
            Structor::Base => {
                self.squeued.insert((first, v));
                // The declaration if it is referenced already (clang
                // `TryEmitBaseDestructorAsAlias` runs before
                // `codegenCXXStructor` creates it).
                let declared = self.sfns.get(&(first, v)).map(|e| e.1);
                if declared.is_some_and(|f| !self.m.func(f).is_declaration())
                    || self.sdone.contains(&first)
                {
                    return Ok(());
                }
                self.sdone.insert(first);
                if self.try_base_dtor_alias(d, first, declared)? {
                    return Ok(());
                }
                let (_, f) = self.declare_structor(first, v)?;
                let f = self.labelled_structor_def(d, first, v, f)?;
                let saved = std::mem::replace(&mut self.f, crate::func::Fx::empty());
                let r = self.gen_code(d, f, Some(Structor::Base));
                self.f = saved;
                r
            }
            Structor::Complete => {
                if !self.c1_done.insert(first) {
                    return Ok(());
                }
                self.squeued.insert((first, v));
                if self.structor_has_vbases(d) {
                    let (_, f) = self.declare_structor(first, v)?;
                    if !self.m.func(f).is_declaration() && !self.labelled_structor(first) {
                        return Ok(());
                    }
                    let f = self.labelled_structor_def(d, first, v, f)?;
                    let saved = std::mem::replace(&mut self.f, crate::func::Fx::empty());
                    let r = self.gen_code(d, f, Some(Structor::Complete));
                    self.f = saved;
                    r?;
                    return self.emit_thunks(d, Some(v));
                }
                if self.complete_is_rauw(d) || self.labelled_structor(first) {
                    // A labelled one is the base variant's function (clang
                    // `emitConstructorDestructorAlias` skips an alias whose
                    // name is defined).
                    let f = self.base_fn(first, true)?;
                    self.sfns.insert((first, v), (Value::func(f), f));
                    if let Some(&p) = self.ph_of.get(&(first, v)) {
                        self.phs[p as usize] = Some(Value::func(f));
                    }
                    return self.emit_thunks(d, Some(v));
                }
                let f = self.base_fn(first, true)?;
                // The base variant may itself be an alias
                // ([`Cg::try_base_dtor_alias`]).
                let target =
                    self.sfns.get(&(first, Structor::Base)).map_or(Value::func(f), |e| e.0);
                let name = mangle::mangle_structor(ast, &mut self.anon, first, v);
                self.note_rep(&name, first);
                let fty = self.m.func(f).ty();
                // clang `emitConstructorDestructorAlias`: a symbol another
                // entity defines already (an `extern "C"` function named by
                // the mangled name) is left as it is, a declaration of it
                // is replaced by the alias (WP-1663).
                let held = self.m.live_symbol(&name);
                if let Some(h) = held
                    && !self.m.is_declaration_value(h)
                {
                    self.sfns.insert((first, v), (h, f));
                    if let Some(&p) = self.ph_of.get(&(first, v)) {
                        self.phs[p as usize] = Some(h);
                    }
                    return self.emit_thunks(d, Some(v));
                }
                let r = match held.map(Value::get) {
                    Some(kiln_llvm::ValueRef::Func(g)) => {
                        self.m.replace_function_with_alias(g, fty, target)
                    }
                    Some(kiln_llvm::ValueRef::Global(g)) => {
                        self.m.replace_global_with_alias(g, fty, target)
                    }
                    _ => self.m.add_alias(&name, fty, target),
                };
                let a = match r {
                    Ok(a) => a,
                    Err(e) => {
                        return err(
                            Some(ast.decls.get(d).loc()),
                            format!("cannot define alias {name}: {e:?}"),
                        );
                    }
                };
                // The alias takes the base variant's linkage (`weak` for
                // a `weak` one, whose base variant may not be defined
                // yet; `weak_odr` for an explicit instantiation
                // definition; clang `emitConstructorDestructorAlias`).
                let linkage = if self.weak_structor(d) {
                    Linkage::Weak
                } else {
                    match self.m.func(f).linkage {
                        Linkage::WeakOdr => Linkage::WeakOdr,
                        _ => Linkage::External,
                    }
                };
                let visibility = self.m.func(f).visibility;
                {
                    let al = self.m.alias_mut(a);
                    al.linkage = linkage;
                    al.dso_local = true;
                    al.unnamed_addr = UnnamedAddr::Global;
                    al.visibility = visibility;
                }
                let val = Value::alias(a);
                // `emitConstructorDestructorAlias` → `SetCommonAttributes`.
                self.note_used_attrs(d, val);
                self.sfns.insert((first, v), (val, f));
                if let Some(&p) = self.ph_of.get(&(first, v)) {
                    self.phs[p as usize] = Some(val);
                }
                self.emit_thunks(d, Some(v))
            }
            Structor::Deleting => {
                self.squeued.insert((first, v));
                let (_, f) = self.declare_structor(first, v)?;
                if !self.m.func(f).is_declaration() && !self.labelled_structor(first)
                    || !self.d0_done.insert(first)
                {
                    return Ok(());
                }
                let f = self.labelled_structor_def(d, first, v, f)?;
                let saved = std::mem::replace(&mut self.f, crate::func::Fx::empty());
                let r = self.gen_code(d, f, Some(Structor::Deleting));
                self.f = saved;
                r?;
                self.emit_thunks(d, Some(v))
            }
        }
    }

    /// The linkage clang gives a definition of function `d`
    /// (`getFunctionLinkage` → `getLLVMLinkageForDeclarator`), which
    /// [`Cg::set_def_linkage`] sets: a match over
    /// [`kiln_abi::emission::Emit::definition`], with `weak` for a GNU
    /// `weak` one (ahead of the inline and `available_externally` rules)
    /// and `available_externally` for a definition kept under an explicit
    /// instantiation declaration or `gnu_inline` (spec/abi.md "Emission
    /// query").
    pub(crate) fn fn_def_linkage(&self, d: DeclId) -> Linkage {
        use kiln_abi::emission::{Always, Emission, OnUse};
        match self.em().definition(d) {
            Emission::OnUse(OnUse::Internal) => Linkage::Internal,
            Emission::Always(Always::Weak) => Linkage::Weak,
            Emission::OnUse(_) if self.ast.is_weak_decl(d) => Linkage::Weak,
            _ if self.is_available_externally_fn(self.ast.first(d)) => Linkage::AvailableExternally,
            Emission::Always(Always::WeakOdr) => Linkage::WeakOdr,
            Emission::OnUse(_) => Linkage::LinkOnceOdr,
            _ => Linkage::External,
        }
    }

    /// clang `TryEmitBaseDestructorAsAlias` (`-mconstructor-aliases`, at
    /// -O1 and above; spec/codegen.md "Structor aliases"): the base-object
    /// destructor `f` of definition `d` is not emitted when its body is
    /// empty, its class has no virtual bases and no field needing
    /// destruction, and exactly one non-virtual base, at offset zero, has
    /// a non-trivial destructor. A discardable (`linkonce_odr`,
    /// `available_externally`, internal) one is replaced by that base's
    /// base-object destructor (unless that is an `available_externally`
    /// `always_inline` one);
    /// an external one becomes an alias of it when the base's is already
    /// defined and not weak. A `weak_odr` one (clang `COMDAT` structor
    /// codegen) is always emitted. `declared` is the base-object
    /// declaration if one exists. Returns whether the base-object variant
    /// is settled (no definition to emit).
    fn try_base_dtor_alias(
        &mut self,
        d: DeclId,
        first: DeclId,
        declared: Option<FuncId>,
    ) -> R<bool> {
        let ast = self.ast;
        if !self.opts.optimize()
            || ast.decls.get(d).kind() != DeclKind::CXXDestructor
            || self.labelled_structor(first)
        {
            return Ok(false);
        }
        // A weak (`weak_odr`, `weak`) one is in the `D5` comdat.
        let linkage = self.fn_def_linkage(d);
        if matches!(linkage, Linkage::WeakOdr | Linkage::Weak) {
            return Ok(false);
        }
        // A defaulted destructor's synthesized body is on its first
        // declaration.
        let body = ast.redecls_of(d).find_map(|r| ast.decls.function(r).and_then(|x| x.body));
        let trivial_body = body.is_some_and(|b| {
            ast.stmts.get(b).kind() == StmtKind::CompoundStmt
                && ast.lists.get(ast.stmts.compound_body(b)).is_empty()
        });
        if !trivial_body || self.structor_has_vbases(d) {
            return Ok(false);
        }
        let Some(rd) = ast.decls.get(d).ctx() else { return Ok(false) };
        let Some(def) = self.class_def(rd) else { return Ok(false) };
        let field_needs_dtor = ast.decls.members(def).any(|m| {
            ast.decls.get(m).kind() == DeclKind::Field
                && ast.decls.get(m).ty().is_some_and(|q| self.destructed_class(q).is_some())
        });
        if field_needs_dtor {
            return Ok(false);
        }
        let mut unique = None;
        for b in ast.decls.bases(def, &ast.lists) {
            if b.is_virtual {
                continue;
            }
            let Some(br) = ast.types.as_record(b.ty) else { continue };
            if !self.has_nontrivial_dtor(br) {
                continue;
            }
            if unique.is_some() {
                return Ok(false);
            }
            unique = Some(br);
        }
        let Some(base) = unique else { return Ok(false) };
        if self.base_offset(rd, base) != Some(0) {
            return Ok(false);
        }
        let Some(bdtor) = self.class_def(base).and_then(|b| ast.destructor(b)) else {
            return Ok(false);
        };
        let bfirst = ast.first(bdtor);
        let target_linkage = self.fn_def_linkage(bfirst);
        if matches!(
            linkage,
            Linkage::Internal | Linkage::LinkOnceOdr | Linkage::AvailableExternally
        ) {
            // clang keeps an `available_externally` `always_inline` target
            // unreferenced (libc++); the alias is then refused below.
            if target_linkage == Linkage::AvailableExternally && self.has_always_inline_attr(bfirst)
            {
                return Ok(false);
            }
            // `addReplacement`.
            let bf = self.base_fn(bfirst, true)?;
            let target = self.sfns.get(&(bfirst, Structor::Base)).map_or(Value::func(bf), |e| e.0);
            if let Some(f) = declared
                && let Err(e) = self.m.replace_function(f, target)
            {
                return err(Some(ast.decls.get(d).loc()), format!("cannot replace {e:?}"));
            }
            self.sfns.insert((first, Structor::Base), (target, bf));
            return Ok(true);
        }
        let bf = self.base_fn(bfirst, true)?;
        let target = self.sfns.get(&(bfirst, Structor::Base)).map_or(Value::func(bf), |e| e.0);
        // No alias of a declaration (`isDeclarationForLinker`) or of a
        // weak definition (different comdats in different TUs).
        let declaration = match self.m.resolve(target).get() {
            kiln_llvm::ValueRef::Func(g) => self.m.func(g).is_declaration(),
            _ => false,
        };
        if declaration
            || matches!(
                target_linkage,
                Linkage::LinkOnceOdr
                    | Linkage::WeakOdr
                    | Linkage::Weak
                    | Linkage::AvailableExternally
            )
        {
            return Ok(false);
        }
        let r = if let Some(f) = declared {
            let fty = self.m.func(f).ty();
            self.m.replace_function_with_alias(f, fty, target)
        } else {
            let name = mangle::mangle_structor(ast, &mut self.anon, first, Structor::Base);
            let fty = self.structor_sig(first, Some(Structor::Base))?.fn_ty;
            self.m.add_alias(&name, fty, target)
        };
        let a = match r {
            Ok(a) => a,
            Err(e) => return err(Some(ast.decls.get(d).loc()), format!("cannot alias {e:?}")),
        };
        // clang `SetCommonAttributes` → `setGVProperties(Alias, D)`.
        let visibility = self.decl_visibility(d, true);
        {
            // Destructors are always `unnamed_addr`; `SetCommonAttributes`.
            let al = self.m.alias_mut(a);
            al.linkage = Linkage::External;
            al.dso_local = true;
            al.unnamed_addr = UnnamedAddr::Global;
            al.visibility = visibility;
        }
        self.note_used_attrs(d, Value::alias(a));
        self.sfns.insert((first, Structor::Base), (Value::alias(a), declared.unwrap_or(bf)));
        Ok(true)
    }

    // ---- constructor and destructor bodies -----------------------------

    /// `this` as an address of its class (clang `LoadCXXThisAddress`).
    pub(crate) fn this_addr(&mut self) -> Addr {
        let rd = self.f.this_class.expect("set for a method body");
        let ty = self.record_ty(rd);
        let (_, align) = self.this_layout(rd);
        Addr { v: self.this_value(), ty, align }
    }

    /// `CXXThisValue`.
    pub(crate) fn this_value(&self) -> V {
        self.f.this.expect("bound for a method body")
    }

    /// `p` advanced by `offset` bytes (clang `CreateConstInBoundsByteGEP`).
    pub(crate) fn byte_offset(&mut self, p: V, offset: u64) -> V {
        if offset == 0 {
            return p;
        }
        let o = self.i64c(i128::from(offset));
        self.gep(LTy::I8, p, vec![o], true)
    }

    /// The byte offset of direct non-virtual base `base` in `rd`.
    pub(crate) fn base_offset(&mut self, rd: DeclId, base: DeclId) -> Option<u64> {
        let ast = self.ast;
        let def = self.class_def(rd)?;
        let b = ast.first(base);
        let l = self.tys.layouter().record(def);
        l.bases.iter().find(|&&(x, _)| ast.first(x) == b).map(|&(_, o)| o)
    }

    /// clang `getOverlapForBaseInit`.
    pub(crate) fn base_may_overlap(&mut self, rd: DeclId, base: DeclId, off: u64) -> bool {
        let Some(def) = self.class_def(rd) else { return true };
        let nv = self.tys.layouter().record(def).nv_size;
        let bsize = self.class_def(base).map_or(0, |b| self.tys.layouter().record(b).size);
        off + bsize > nv
    }

    /// clang `EmitBaseInitializer`: a base initializer that uses `this`
    /// in an evaluated operand (`B(this)`, `B(f())` for a member `f`)
    /// sees the vtable pointers of `rd`'s structor first, so that a
    /// conversion of `this` to a virtual base reads the offset from the
    /// (construction) vtable this subobject is being built with
    /// ([class.cdtor]/3), not from whatever the storage held. The vptrs
    /// are stored again after the base initializers.
    fn init_vptrs_for_base_init(&mut self, rd: DeclId, init: ExprId) -> R<()> {
        if self.is_dynamic(rd) && self.expr_uses_this(init) {
            self.init_vtable_ptrs(rd)?;
        }
        Ok(())
    }

    /// clang `BaseInitializerUsesThis` (`DynamicThisUseChecker`, an
    /// `EvaluatedExprVisitor`): a `this` in `e` outside the unevaluated
    /// operands of `sizeof`, `alignof`, `noexcept` and a
    /// requires-expression.
    fn expr_uses_this(&self, e: ExprId) -> bool {
        let ast = self.ast;
        let mut work = vec![e];
        while let Some(x) = work.pop() {
            match ast.exprs.get(x).kind() {
                ExprKind::CXXThisExpr => return true,
                ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::RequiresExpr => {}
                _ => ast.exprs.children_into(x, &ast.lists, &mut work),
            }
        }
        false
    }

    /// clang `EmitConstructorBody` (the base and complete variants share
    /// it: no virtual bases).
    pub(crate) fn emit_ctor_body(&mut self, d: DeclId, body: StmtId) -> R<()> {
        let ast = self.ast;
        // A function-try-block's handlers also cover the mem-initializers
        // ([except.pre]/4): the catch scope is entered before the prologue.
        let fn_try = ast.stmts.get(body).kind() == StmtKind::CXXTryStmt;
        if fn_try {
            self.enter_try(body)?;
        }
        self.prof_inc(crate::coverage::pgo::Key::Stmt(body));
        let sc = self.begin_scope(false);
        let inits: Vec<kiln_ast::decl::CtorInit> = ast.ctor_inits(d).copied().collect();
        let memcpyize = self.is_defaulted(d)
            && matches!(self.special_of(d), Some(Special::CopyCtor | Special::MoveCtor));
        let rd = self.f.this_class.expect("Sema: a ctor is a member");
        let mut run: Vec<(DeclId, u64, u64)> = Vec::new();
        // InitializeVTablePointers runs after the base initializers and
        // before the member initializers (not in delegating constructors).
        let delegating = inits.iter().any(|ci| ci.kind == CtorInitKind::Delegating);
        let mut vptrs_done = delegating;
        // The mem-initializers are emitted under the FP state they were
        // parsed in, not the body's (clang keeps it on each expression;
        // a default member initializer has its own, WP-1904).
        let used = inits.iter().any(kiln_ast::decl::CtorInit::is_written);
        let init_fp = self.enter_fp_override(ast.init_fp(d), used);
        for ci in &inits {
            if !vptrs_done && matches!(ci.kind, CtorInitKind::Field | CtorInitKind::IndirectField) {
                self.flush_memcpy_run(d, &mut run)?;
                self.init_vtable_ptrs(rd)?;
                self.record_ty(rd);
                vptrs_done = true;
            }
            match ci.kind {
                CtorInitKind::Base => {
                    self.flush_memcpy_run(d, &mut run)?;
                    self.init_vptrs_for_base_init(rd, ci.init)?;
                    let t = QualType::unqual(TypeId::new(ci.target));
                    let Some(base) = ast.types.as_record(t) else {
                        return err(Some(ci.loc), "base initializer of a non-class type");
                    };
                    let Some(off) = self.base_offset(rd, base) else {
                        return err(Some(ci.loc), "base class not in the layout");
                    };
                    let this = self.this_addr();
                    let v = self.byte_offset(this.v, off);
                    let ty = self.record_ty(base);
                    let dest = Addr { v, ty, align: min_align(this.align, off) };
                    let overlap = self.base_may_overlap(rd, base, off);
                    if self.opts.exceptions
                        && ast.exprs.get(ci.init).kind() == ExprKind::ExprWithCleanups
                        && self.has_nontrivial_dtor(base)
                    {
                        let c = Cleanup::BaseOfThis { base, offset: off, virt: false };
                        self.f.cl.pending_guard = Some((v, c));
                    }
                    let r = self.emit_agg_into(ci.init, dest, overlap);
                    self.f.cl.pending_guard = None;
                    r?;
                    self.push_base_eh_dtor(base, off, false);
                }
                CtorInitKind::VirtualBase => {
                    // clang `EmitBaseInitializer`: only the complete
                    // variant of a non-abstract class constructs them.
                    if self.f.structor == Some(Structor::Base)
                        || self.class_bits(rd).contains(DefinitionBits::ABSTRACT)
                    {
                        continue;
                    }
                    self.flush_memcpy_run(d, &mut run)?;
                    self.init_vptrs_for_base_init(rd, ci.init)?;
                    let t = QualType::unqual(TypeId::new(ci.target));
                    let Some(base) = ast.types.as_record(t) else {
                        return err(Some(ci.loc), "base initializer of a non-class type");
                    };
                    let Some(off) = self.vbase_offset(rd, base) else {
                        return err(Some(ci.loc), "virtual base not in the layout");
                    };
                    let this = self.this_addr();
                    let v = self.byte_offset(this.v, off);
                    let ty = self.record_ty(base);
                    let dest = Addr { v, ty, align: min_align(this.align, off) };
                    // As for a non-virtual base (WP-1458): once the
                    // virtual base is constructed, a throwing destructor
                    // of a temporary of its initializer destroys it
                    // ([except.ctor]/3; complete-object constructor only).
                    if self.opts.exceptions
                        && ast.exprs.get(ci.init).kind() == ExprKind::ExprWithCleanups
                        && self.has_nontrivial_dtor(base)
                    {
                        let c = Cleanup::BaseOfThis { base, offset: off, virt: true };
                        self.f.cl.pending_guard = Some((v, c));
                    }
                    let r = self.emit_agg_into(ci.init, dest, true);
                    self.f.cl.pending_guard = None;
                    r?;
                    self.push_base_eh_dtor(base, off, true);
                }
                CtorInitKind::Delegating => {
                    self.flush_memcpy_run(d, &mut run)?;
                    let this = self.this_addr();
                    // clang `EmitDelegatingCXXConstructorCall`: once the
                    // target constructor returns the object is complete
                    // ([except.ctor]/4), so a throw destroys it, also
                    // one from a temporary of the initializer (WP-1458).
                    let dtor = (self.opts.exceptions && self.has_nontrivial_dtor(rd)).then(|| {
                        let base = self.f.structor == Some(Structor::Base);
                        Cleanup::DelegatingDtor { addr: this.v, record: rd, base }
                    });
                    if ast.exprs.get(ci.init).kind() == ExprKind::ExprWithCleanups {
                        self.f.cl.pending_guard = dtor.clone().map(|c| (this.v, c));
                    }
                    let r = self.ub_checked(|s| s.emit_agg_into(ci.init, this, false));
                    self.f.cl.pending_guard = None;
                    r?;
                    if let Some(c) = dtor {
                        self.push_cleanup_kind(c, false, true);
                    }
                }
                CtorInitKind::Field | CtorInitKind::IndirectField => {
                    let field = DeclId::new(ci.target);
                    if memcpyize
                        && ci.kind == CtorInitKind::Field
                        && let Some(span) = self.memcpyable_field(rd, field, ci.init)
                    {
                        run.push((field, span.0, span.1));
                        continue;
                    }
                    self.flush_memcpy_run(d, &mut run)?;
                    self.emit_field_init(ci.kind, field, ci.init, ci.loc)?;
                }
            }
        }
        self.flush_memcpy_run(d, &mut run)?;
        if !vptrs_done {
            self.init_vtable_ptrs(rd)?;
            // clang `EmitCtorPrologue`'s `FieldConstructionScope` takes
            // `LoadCXXThisAddress()` even with no member initializers, so
            // the class's IR type is created here (its name's uniquing
            // suffix, e.g. an explicitly instantiated `X<long>` before
            // `X<int>`; [temp.explicit]/10).
            self.record_ty(rd);
        }
        self.leave_fp(init_fp);
        self.emit_stmt(if fn_try { ast.stmts.try_block(body) } else { body })?;
        self.end_scope(sc);
        if fn_try {
            self.exit_try(body, true)?;
        }
        Ok(())
    }

    /// clang `EmitBaseInitializer`'s `CallBaseDtor` EH cleanup: a base
    /// subobject at `off` (a virtual base when `virt`) is destroyed if a
    /// later initializer or the body throws ([except.ctor]/3).
    fn push_base_eh_dtor(&mut self, base: DeclId, off: u64, virt: bool) {
        if self.opts.exceptions && self.has_nontrivial_dtor(base) {
            self.push_cleanup_kind(Cleanup::BaseOfThis { base, offset: off, virt }, false, true);
        }
    }

    /// clang `pushEHDestroy`: an EH-only cleanup destroying the
    /// just-initialized member at `a` of type `q` ([except.ctor]/3).
    fn push_eh_destroy(&mut self, a: Addr, q: QualType) {
        if !self.opts.exceptions {
            return;
        }
        let Some(rd) = self.destructed_class(q) else { return };
        let c = if self.array_elem(q).is_some() {
            Cleanup::ArrayDtor { addr: a, record: rd }
        } else {
            Cleanup::Dtor { addr: a.v, record: rd, base: false }
        };
        self.push_cleanup_kind(c, false, true);
    }

    /// The byte range `[first, last)` of field `field` of `rd` if clang's
    /// `ConstructorMemcpyizer` may copy it with a memcpy. A field that is
    /// empty for layout has an empty range: clang `addMemcpyableField`
    /// joins it to the run but copies none of its bytes (an empty
    /// `[[no_unique_address]]` member shares its offset with a non-empty
    /// one).
    fn memcpyable_field(&mut self, rd: DeclId, field: DeclId, init: ExprId) -> Option<(u64, u64)> {
        let ast = self.ast;
        let q = ast.decls.get(field).ty()?;
        if ast.types.effective_quals(q).is_volatile() {
            return None;
        }
        let init_ok = {
            let mut e = init;
            while matches!(ast.exprs.get(e).kind(), ExprKind::ExprWithCleanups) {
                e = self.sub(e);
            }
            let n = ast.exprs.get(e);
            if matches!(n.kind(), ExprKind::CXXConstructExpr) {
                let c = ast.exprs.constructor(e);
                ast.decls.function(c).is_some_and(|f| f.spec.is_trivial())
                    && matches!(self.special_of(c), Some(Special::CopyCtor | Special::MoveCtor))
            } else {
                false
            }
        };
        if !init_ok && self.referee(q).is_none() && !self.trivially_copyable(q) {
            return None;
        }
        let def = self.class_def(rd)?;
        let idx = self.field_number(def, field)?;
        let bit = self.tys.layouter().record(def).fields[idx];
        if self.tys.record(def).bitfields.contains_key(&field) {
            return None;
        }
        let start = bit / 8;
        if self.tys.is_empty_record_for_layout(q) {
            return Some((start, start));
        }
        let (s, _) = self.size_align(q);
        let size = match ast.types.as_record(q).and_then(|r| self.class_def(r)) {
            Some(r) if self.array_elem(q).is_none() => self.tys.layouter().record(r).data_size,
            _ => s,
        };
        Some((start, start + size))
    }

    /// The declaration-order index of field `field` in `def`.
    pub(crate) fn field_number(&self, def: DeclId, field: DeclId) -> Option<usize> {
        let ast = self.ast;
        ast.decls
            .members(def)
            .filter(|&m| ast.decls.get(m).kind() == DeclKind::Field)
            .position(|m| m == field)
    }

    /// `QualType::isTriviallyCopyableType` for a field.
    fn trivially_copyable(&self, q: QualType) -> bool {
        let ast = self.ast;
        let mut q = q;
        while let Some(e) = self.array_elem(q) {
            q = e;
        }
        match ast.types.as_record(q) {
            Some(r) => self.class_bits(r).contains(DefinitionBits::TRIVIALLY_COPYABLE),
            None => true,
        }
    }

    /// clang `ConstructorMemcpyizer::emitMemcpy`: a run of two or more
    /// memcpyable fields is one memcpy; a single one is initialized
    /// normally. The memcpy spans from the lowest-offset non-empty field
    /// to the end of the highest-offset one (`addNextField`), and a run of
    /// only empty fields copies nothing.
    fn flush_memcpy_run(&mut self, ctor: DeclId, run: &mut Vec<(DeclId, u64, u64)>) -> R<()> {
        let ast = self.ast;
        if run.is_empty() {
            return Ok(());
        }
        let items = std::mem::take(run);
        if items.len() == 1 {
            let (field, _, _) = items[0];
            let ci = ast
                .ctor_inits(ctor)
                .find(|c| c.kind == CtorInitKind::Field && DeclId::new(c.target) == field)
                .copied()
                .expect("Sema: field has an init");
            return self.emit_field_init(ci.kind, field, ci.init, ci.loc);
        }
        // clang `addInitialField` / `addNextField`.
        let mut first: Option<(DeclId, u64)> = None;
        let mut last: Option<(u64, u64)> = None;
        for &(f, s, e) in items.iter().filter(|&&(_, s, e)| e > s) {
            if let (Some((_, fs)), Some((ls, _))) = (first, last) {
                if s < fs {
                    first = Some((f, s));
                } else if s >= ls {
                    last = Some((s, e));
                }
            } else {
                first = Some((f, s));
                last = Some((s, e));
            }
        }
        // clang `ConstructorMemcpyizer::pushEHDestructors`, before the
        // memcpy.
        if self.opts.exceptions {
            for &(f, _, _) in &items {
                let q = ast.decls.get(f).ty().expect("Sema: a field has a type");
                if self.destructed_class(q).is_some() {
                    let this = self.this_addr();
                    let a = self.field_lvalue_init(this, f, q)?.addr;
                    self.push_eh_destroy(a, q);
                }
            }
        }
        let (Some((first, start)), Some((_, end))) = (first, last) else {
            return Ok(());
        };
        let fq = ast.decls.get(first).ty().expect("Sema: a field has a type");
        // clang `emitMemcpy`: the destination and the source are the first
        // field's lvalues (struct GEPs), destination first.
        let this = self.this_addr();
        let dst = self.field_lvalue_init(this, first, fq)?.addr;
        let fd = ast.decls.function(ctor).expect("Sema: a ctor is a function");
        let p0: DeclId = ast.lists.iter(fd.params).next().expect("Sema: copy ctor has a param");
        let slot = *self.f.locals.get(&p0).expect("prologue binds every param");
        let src_obj = self.load(LTy::PTR, slot.v, slot.align, false);
        let pq = ast.decls.get(p0).ty().expect("Sema: a parameter has a type");
        let src_q = self.referee(pq).unwrap_or(pq);
        let (_, src_align0) = self.pointee_layout(src_q);
        let rd = ast.decls.get(first).ctx().expect("Sema: a field is a member");
        let rty = self.record_ty(rd);
        let src_base = Addr { v: src_obj, ty: rty, align: src_align0 };
        let src = self.field_lvalue_init(src_base, first, fq)?.addr;
        let dst = Addr { v: dst.v, ty: LTy::I8, align: dst.align };
        self.memcpy(dst, src.v, src.align, end - start, false);
        Ok(())
    }

    /// clang `EmitMemberInitializer` / `EmitInitializerForField`.
    /// clang `EmitMemberInitializer` (at the mem-initializer's location).
    fn emit_field_init(
        &mut self,
        kind: CtorInitKind,
        field: DeclId,
        init: ExprId,
        loc: Loc,
    ) -> R<()> {
        // clang `CXXCtorInitializer::getSourceLocation`: an initializer
        // from a default member initializer is located at the member, not
        // at the constructor (debug lines and gcov counts, WP-941).
        let ast = self.ast;
        let loc = if ast.exprs.get(init).kind() == ExprKind::CXXDefaultInitExpr {
            ast.decls.get(ast.exprs.default_init_field(init)).loc()
        } else {
            loc
        };
        let dl = self.dbg_apply(loc);
        let r = self.emit_field_init_x(kind, field, init);
        self.dbg_restore(dl);
        r
    }

    fn emit_field_init_x(&mut self, kind: CtorInitKind, field: DeclId, init: ExprId) -> R<()> {
        let ast = self.ast;
        let this = self.this_addr();
        let lv = if kind == CtorInitKind::IndirectField {
            let chain: Vec<DeclId> = ast.lists.iter(ast.indirect_field_chain(field)).collect();
            let mut base = this;
            let mut btb = crate::tbaa::Tb::Type;
            let mut lv = None;
            for f in chain {
                let q = ast.decls.get(f).ty().expect("Sema: a field has a type");
                let l = self.field_lvalue_init_tb(base, btb, f, q)?;
                base = l.addr;
                btb = l.tb;
                lv = Some(l);
            }
            lv.expect("Sema: chain names a field")
        } else {
            let q = ast.decls.get(field).ty().expect("Sema: a field has a type");
            self.field_lvalue_init(this, field, q)?
        };
        let fq = lv.q;
        if self.referee(fq).is_some() {
            let p = self.emit_ref_binding(init)?;
            let st = self.store(p, lv.addr.v, lv.addr.align, false);
            self.tbaa_mark(st, fq, lv.tb);
            return Ok(());
        }
        let addr = lv.addr;
        if self.is_aggregate(fq) {
            let overlap = false;
            self.guard_init(init, addr, fq);
            let r = self.ub_checked(|s| s.emit_agg_into(init, addr, overlap));
            self.f.cl.pending_guard = None;
            r?;
        } else {
            self.init_to_lvalue(init, lv, false)?;
        }
        self.push_eh_destroy(addr, fq);
        Ok(())
    }

    /// clang `EmitDestructorBody` for the base variant (the complete
    /// variant is an alias or replaced by it: no virtual bases).
    pub(crate) fn emit_dtor_body(&mut self, d: DeclId, body: StmtId) -> R<()> {
        let ast = self.ast;
        // A function-try-block is entered before anything else; its
        // handlers also cover the destruction of the members and bases
        // ([except.pre]/4).
        let fn_try = ast.stmts.get(body).kind() == StmtKind::CXXTryStmt;
        let rd = self.f.this_class.expect("set for a dtor body");
        let complete_vbases =
            self.f.structor == Some(Structor::Complete) && self.structor_has_vbases(d);
        if complete_vbases && self.class_bits_of(rd).contains(DefinitionBits::ABSTRACT) {
            self.emit_trap_unreachable();
            return Ok(());
        }
        self.prof_inc(crate::coverage::pgo::Key::Stmt(body));
        if fn_try {
            self.enter_try(body)?;
        }
        let sc = self.begin_scope(false);
        // The complete variant of a class with virtual bases and a
        // function-try-block acts like the base variant after entering
        // the virtual-base cleanups (clang does not delegate: that would
        // introduce two handler blocks).
        if complete_vbases {
            self.push_vbase_dtor_cleanups(rd);
        }
        if !self.is_union(rd) {
            let def = self.class_def(rd).expect("Sema: class is complete");
            let bases: Vec<(QualType, bool)> =
                ast.decls.bases(def, &ast.lists).map(|b| (b.ty, b.is_virtual)).collect();
            for (bq, virt) in bases {
                if virt {
                    continue;
                }
                let Some(b) = ast.types.as_record(bq) else { continue };
                if !self.has_nontrivial_dtor(b) {
                    continue;
                }
                let Some(off) = self.base_offset(rd, b) else { continue };
                self.push_cleanup(Cleanup::BaseOfThis { base: b, offset: off, virt: false });
            }
            let fields: Vec<DeclId> = ast
                .decls
                .members(def)
                .filter(|&m| ast.decls.get(m).kind() == DeclKind::Field)
                .collect();
            for f in fields {
                let Some(q) = ast.decls.get(f).ty() else { continue };
                // Members of anonymous unions are never destroyed.
                if ast.types.as_record(q).is_some_and(|r| {
                    self.is_union(r)
                        && matches!(
                            ast.names.view(ast.decls.get(f).name()),
                            kiln_ast::names::DeclNameView::Empty
                        )
                }) {
                    continue;
                }
                if self.destructed_class(q).is_some() {
                    self.push_cleanup(Cleanup::Field { field: f, record: rd });
                }
            }
        }
        if !self.can_skip_vptr_init(d, rd) {
            self.init_vtable_ptrs(rd)?;
        }
        self.emit_stmt(if fn_try { ast.stmts.try_block(body) } else { body })?;
        self.end_scope(sc);
        if fn_try {
            self.exit_try(body, true)?;
        }
        Ok(())
    }

    /// clang `EmitDestructorBody` for the complete-object variant of a
    /// class with virtual bases: the base-object destructor (with the
    /// class's own VTT), then the virtual bases in reverse order
    /// (`EnterDtorCleanups(Dtor_Complete)`).
    pub(crate) fn emit_complete_dtor_body(&mut self) -> R<()> {
        let rd = self.f.this_class.expect("set for a dtor body");
        // An abstract class's complete-object destructor can never be
        // called.
        if self.class_bits_of(rd).contains(DefinitionBits::ABSTRACT) {
            self.emit_trap_unreachable();
            return Ok(());
        }
        let sc = self.begin_scope(false);
        self.push_vbase_dtor_cleanups(rd);
        let this = self.this_value();
        self.call_dtor_of(rd, this, true, false);
        self.end_scope(sc);
        Ok(())
    }

    /// `EnterDtorCleanups(Dtor_Complete)`: the virtual bases of `rd`.
    fn push_vbase_dtor_cleanups(&mut self, rd: DeclId) {
        let def = self.class_def(rd).expect("Sema: class is complete");
        let mut vbases = Vec::new();
        self.collect_vbases(def, &mut vbases, 0);
        for b in vbases {
            if !self.has_nontrivial_dtor(b) {
                continue;
            }
            let Some(off) = self.vbase_offset(rd, b) else { continue };
            self.push_cleanup(Cleanup::BaseOfThis { base: b, offset: off, virt: true });
        }
    }

    /// clang `CXXRecordDecl::vbases()` order: per direct base, its
    /// virtual bases, then itself if virtual; each class once.
    /// Each class is expanded once (`seen` holds the expanded classes
    /// and the collected ones, first declarations): a second expansion
    /// adds nothing, and re-expanding per path is exponential in a
    /// lattice of virtual diamonds.
    fn collect_vbases(&self, r: DeclId, out: &mut Vec<DeclId>, depth: usize) {
        let mut expanded = FxHashSet::default();
        let mut have = FxHashSet::default();
        self.collect_vbases_in(r, out, depth, &mut expanded, &mut have);
    }

    fn collect_vbases_in(
        &self,
        r: DeclId,
        out: &mut Vec<DeclId>,
        depth: usize,
        expanded: &mut FxHashSet<DeclId>,
        have: &mut FxHashSet<DeclId>,
    ) {
        let ast = self.ast;
        if depth > 4096 {
            return;
        }
        let bases: Vec<(QualType, bool)> =
            ast.decls.bases(r, &ast.lists).map(|b| (b.ty, b.is_virtual)).collect();
        for (bq, virt) in bases {
            let Some(b) = ast.types.as_record(bq) else { continue };
            let Some(bd) = self.class_def(b) else { continue };
            if self.class_bits(bd).contains(DefinitionBits::HAS_VIRTUAL_BASES)
                && expanded.insert(ast.first(bd))
            {
                self.collect_vbases_in(bd, out, depth + 1, expanded, have);
            }
            if virt && have.insert(ast.first(bd)) {
                out.push(bd);
            }
        }
    }

    /// clang `EmitDestructorBody` for the deleting variant: the
    /// complete-object destructor, then the class's deallocation function
    /// (`CallDtorDelete`).
    pub(crate) fn emit_deleting_dtor_body(&mut self, d: DeclId) -> R<()> {
        let ast = self.ast;
        let rd = self.f.this_class.expect("set for a dtor body");
        let loc = Some(ast.decls.get(d).loc());
        let this = self.this_addr();
        // EmitDestructorBody: an abstract class's D0 can never be called.
        if self.class_bits_of(rd).contains(DefinitionBits::ABSTRACT) {
            self.emit_trap_unreachable();
            return Ok(());
        }
        let Some(&od) = ast.decls.cold.dtor_delete.get(ast.first(d)) else {
            return err(loc, "virtual destructor without a deallocation function");
        };
        let ty = self.class_type(rd);
        if ast.is_destroying_operator_delete(od) {
            // EnterDtorCleanups with a destroying operator delete: it
            // destroys the object itself, so it alone is called, with
            // `this` converted to its first parameter and the size of
            // this class ([expr.delete]/7.1, [class.dtor]/16).
            let ptr = match ast.decls.cold.dtor_delete_this.get(ast.first(d)) {
                Some(&arg) => self.emit_scalar(arg)?,
                None => this.v,
            };
            return self.emit_delete_call(od, ptr, ty, loc);
        }
        // EnterDtorCleanups: the deallocation is a normal-and-EH cleanup
        // around the complete-object destructor call.
        self.push_cleanup(Cleanup::DtorDelete { op_delete: od, ptr: this.v, ty });
        let fty = ast.decls.get(ast.first(d)).ty().expect("Sema: a dtor has a type");
        let (callee, fid) = self.structor_ref(d, Structor::Complete)?;
        let sig = self.call_sig_this(fty, false, &[], Some(rd));
        let r = self.call_vals(&sig, callee, fid, Some(this.v), &[], &[], None, &[]);
        self.pop_cleanup_block(false);
        r.map(|_| ())
    }

    /// `DestroyField`: destroys field `field` of `*this` (class `record`);
    /// `eh` as for [`Self::array_destroy_at`].
    pub(crate) fn destroy_field_of_this(&mut self, field: DeclId, record: DeclId, eh: bool) {
        let ast = self.ast;
        let _ = record;
        let this = self.this_addr();
        let q = ast.decls.get(field).ty().expect("Sema: a field has a type");
        let lv = match self.field_lvalue(this, field, q) {
            Ok(lv) => lv,
            Err(e) => {
                self.f.error.get_or_insert(e);
                return;
            }
        };
        self.destroy_object(lv.addr, q, eh);
    }

    /// clang `emitDestroy` with `destroyCXXObject`.
    pub(crate) fn destroy_object(&mut self, a: Addr, q: QualType, eh: bool) {
        let Some(rd) = self.destructed_class(q) else { return };
        if self.array_elem(q).is_some() {
            self.array_destroy_at(a, rd, eh);
        } else {
            self.call_dtor(rd, a.v, false);
        }
    }

    /// `emitArrayLength` + `emitArrayDestroy` for the constant-length
    /// array at `a` (IR type `a.ty`) of objects of class `rd`; `eh`
    /// destroys the rest if a destructor throws (clang
    /// `useEHCleanupForArray`, on the normal path only).
    pub(crate) fn array_destroy_at(&mut self, a: Addr, rd: DeclId, eh: bool) {
        let mut idx = vec![self.icn(LTy::I32, 0)];
        let mut t = a.ty;
        let mut n = 1u64;
        while let Some((e, len)) = self.m.types.array_info(t) {
            idx.push(self.icn(LTy::I32, 0));
            n *= len;
            t = e;
        }
        if n == 0 {
            return;
        }
        let begin = self.gep(a.ty, a.v, idx, true);
        self.array_destroy(begin, n, t, rd, eh);
    }

    /// Calls the destructor of `record` on the object at `addr` (`base`:
    /// the base-object variant). Errors go to `f.error` (cleanups cannot
    /// fail).
    pub(crate) fn call_dtor(&mut self, record: DeclId, addr: V, base: bool) {
        self.call_dtor_of(record, addr, base, false);
    }

    /// `call_dtor` where `virt` says the base-object variant destroys a
    /// virtual base of `*this` (its VTT argument, clang
    /// `GetVTTParameter(ForVirtualBase)`).
    pub(crate) fn call_dtor_of(&mut self, record: DeclId, addr: V, base: bool, virt: bool) {
        if let Err(e) = self.try_call_dtor(record, addr, base, (virt, false)) {
            self.f.error.get_or_insert(e);
        }
    }

    /// clang `CallDelegatingCtorDtor`: destroys `*this` after a delegating
    /// constructor's target returned; a base-object variant forwards the
    /// current function's VTT (`GetVTTParameter(Delegating)`).
    pub(crate) fn call_dtor_delegating(&mut self, record: DeclId, addr: V, base: bool) {
        if let Err(e) = self.try_call_dtor(record, addr, base, (false, true)) {
            self.f.error.get_or_insert(e);
        }
    }

    /// `vtt`: (virtual base, delegating) for `vtt_arg`.
    fn try_call_dtor(&mut self, record: DeclId, addr: V, base: bool, vtt: (bool, bool)) -> R<()> {
        let ast = self.ast;
        let Some(def) = self.class_def(record) else { return Ok(()) };
        if !self.has_nontrivial_dtor(def) {
            return Ok(());
        }
        let Some(dtor) = ast.destructor(def) else {
            return err(Some(ast.decls.get(def).loc()), "destructor not declared");
        };
        let v = if base { Structor::Base } else { Structor::Complete };
        let (callee, fid) = self.structor_ref(dtor, v)?;
        let first = ast.first(dtor);
        let fty = ast.decls.get(first).ty().expect("Sema: a dtor has a type");
        let mut sig = self.call_sig_this(fty, false, &[], Some(def));
        if base && self.structor_has_vbases(first) {
            sig = self.with_vtt(sig);
            let vtt = self.vtt_arg(def, vtt.0, vtt.1)?;
            self.f.call_vtt = Some(vtt);
        }
        self.call_vals(&sig, callee, fid, Some(addr), &[], &[], None, &[])?;
        Ok(())
    }

    // ---- aggregate destinations ----------------------------------------

    /// `emit_agg` into a slot that is externally destructed
    /// (`AggValueSlot::IsDestructed`) with the given overlap.
    pub(crate) fn emit_agg_into(&mut self, e: ExprId, dest: Addr, overlap: bool) -> R<()> {
        let saved = (self.f.dest_destructed, self.f.overlap);
        self.f.dest_destructed = true;
        self.f.overlap = overlap;
        let r = self.emit_agg(e, dest, false);
        self.f.dest_destructed = saved.0;
        self.f.overlap = saved.1;
        r
    }

    /// The return-slot initialization of `return e;`.
    pub(crate) fn emit_agg_slot(
        &mut self,
        e: ExprId,
        dest: Addr,
        overlap: bool,
        _zeroed: bool,
    ) -> R<()> {
        self.emit_agg_into(e, dest, overlap)
    }

    /// Binds a reference to `e` (clang `EmitReferenceBindingToExpr`): the
    /// address of the glvalue, or of a materialized temporary.
    pub(crate) fn emit_ref_binding(&mut self, e: ExprId) -> R<V> {
        let v = self.emit_ref_binding_in(e)?;
        self.ub_ref_binding(e, v)?;
        Ok(v)
    }

    fn emit_ref_binding_in(&mut self, e: ExprId) -> R<V> {
        let ast = self.ast;
        if ast.exprs.get(e).kind() == ExprKind::ExprWithCleanups {
            // clang `EmitExprWithCleanupsLValue`: the bound address
            // survives a cleanup block shared with a branch out of the
            // full-expression (a `co_await` suspension's destroy path),
            // `ForceCleanup({&V})` (WP-726).
            if self.take_open_full_expr(e) {
                return self.emit_ref_binding_in(self.sub(e));
            }
            let mut sc = self.begin_scope(false);
            if self.f.hold_le_of == Some(e) {
                self.f.hold_le_of = None;
                sc.hold_le = true;
            }
            let mut r = self.emit_ref_binding_in(self.sub(e));
            match &mut r {
                Ok(v) => self.end_scope_reload(sc, &mut [v]),
                Err(_) => self.end_scope(sc),
            }
            return r;
        }
        if self.is_glvalue(e) {
            return Ok(self.emit_lvalue(e)?.addr.v);
        }
        // Sema materializes every prvalue a reference binds to
        // ([dcl.init.ref]/5.4: a `MaterializeTemporaryExpr`,
        // `Sema::materialize_temporary`), so the initializer is a glvalue.
        unreachable!("a reference binds to a prvalue: sema materializes it (WP-1739)")
    }

    /// clang `pushTemporaryCleanup` after materializing the temporary
    /// `m` at `a`.
    pub(crate) fn push_temporary_cleanup(&mut self, m: ExprId, a: Addr) {
        let ast = self.ast;
        let q = ast.exprs.get(m).ty();
        let Some(rd) = self.destructed_class(q) else { return };
        let c = if self.array_elem(q).is_some() {
            Cleanup::ArrayDtor { addr: a, record: rd }
        } else {
            Cleanup::Dtor { addr: a.v, record: rd, base: false }
        };
        match ast.exprs.temporary_storage(m) {
            StorageDuration::FullExpression => self.push_full_expr_cleanup(c, true, true),
            StorageDuration::Automatic => self.push_lifetime_extended_destroy(c),
            StorageDuration::Static | StorageDuration::Thread => {}
        }
    }

    /// clang `pushLifetimeExtendedDestroy`: the cleanup covers the rest
    /// of the full-expression as a deferred-deactivation cleanup
    /// (`pushDestroyAndDeferDeactivation`; its EH half destroys the
    /// temporary if a later part of the full-expression throws), and is
    /// pushed again after it (`pushCleanupAfterFullExprWithActiveFlag`).
    /// Inside a conditional branch the address is saved and both get
    /// their own `cleanup.cond` flag (`ConditionalCleanup`), the first
    /// one erased if its cleanup is never emitted.
    fn push_lifetime_extended_destroy(&mut self, c: Cleanup) {
        if self.f.fir.cur().is_none() {
            self.f.cl.lifetime_extended.push((c, None));
            return;
        }
        let in_cond = !self.f.conds.is_empty();
        let c = if in_cond { self.save_cleanup_in_cond(c) } else { c };
        let deact_flag = in_cond.then(|| self.create_cleanup_active_flag());
        let z = V::C(self.m.const_bool(false));
        let dominator =
            self.f.fir.push(Op::Bin { op: BinOp::Or, flags: Flags::NONE, l: z, r: z }, LTy::I1);
        self.push_cleanup(c.clone());
        let depth = self.f.cl.depth();
        self.f.cl.deferred.push((depth, dominator, true));
        if let Some(flag) = deact_flag {
            self.init_full_expr_cleanup_with_flag(flag);
            self.f.cl.stack[depth - 1].aux.push(flag.v);
        }
        let le_flag = in_cond.then(|| self.create_cleanup_active_flag());
        self.f.cl.lifetime_extended.push((c, le_flag));
    }

    /// Whether `e` is the `ExprWithCleanups` whose full-expression a
    /// structured binding declaration holds open (CWG2867,
    /// `Fx::open_full_expr`): it is then emitted without its own scope.
    pub(crate) fn take_open_full_expr(&mut self, e: ExprId) -> bool {
        let open = self.f.open_full_expr == Some(e);
        if open {
            self.f.open_full_expr = None;
        }
        open
    }

    /// CWG2867: the lifetime-extended cleanups recorded since `old_le` by
    /// a structured binding's holding variable, whose full-expression just
    /// ended, stay pending until the declaration's full-expression ends; a
    /// destructor among them is pushed again as a deferred-deactivation
    /// cleanup, so that a later `get` that throws still destroys the
    /// temporary.
    pub(crate) fn redefer_extended(&mut self, old_le: usize) {
        let pending: Vec<_> = self.f.cl.lifetime_extended.drain(old_le..).collect();
        for (c, flag) in pending {
            if flag.is_none() && matches!(c, Cleanup::Dtor { .. } | Cleanup::ArrayDtor { .. }) {
                self.push_lifetime_extended_destroy(c);
            } else {
                self.f.cl.lifetime_extended.push((c, flag));
            }
        }
    }

    /// Pushes cleanup `c` of local variable `d`. While a tuple-like
    /// structured binding declaration's full-expression is open (CWG2867,
    /// `Fx::held_vars`), the cleanups of its variable and holding
    /// variables are pushed after it ends, as a lifetime-extended
    /// temporary's are: a destructor guarded by a deferred-deactivation
    /// cleanup until then.
    pub(crate) fn push_var_cleanup(&mut self, d: DeclId, c: Cleanup) {
        if !self.f.held_vars.contains(&d) {
            self.push_cleanup(c);
        } else if matches!(c, Cleanup::LifetimeEnd { .. }) {
            self.f.cl.lifetime_extended.push((c, None));
        } else {
            self.push_lifetime_extended_destroy(c);
        }
    }

    // ---- constructor calls ---------------------------------------------

    /// clang `EmitCXXConstructExpr` into `dest`.
    pub(crate) fn emit_construct(&mut self, e: ExprId, dest: Addr, zeroed: bool) -> R<()> {
        let ast = self.ast;
        let ctor = ast.exprs.constructor(e);
        let info = ast.exprs.construct_info(e);
        let q = ast.exprs.get(e).ty();
        let overlap = std::mem::take(&mut self.f.overlap);
        let checked = std::mem::take(&mut self.f.ub_checked);
        let rd = ast.decls.get(ctor).ctx().expect("Sema: a ctor is a member");
        if info.zeroing && !zeroed {
            match info.kind {
                ConstructionKind::Complete | ConstructionKind::Delegating => {
                    if !self.class_bits(rd).contains(DefinitionBits::EMPTY) {
                        let size = self.size_align(q).0;
                        self.emit_null_init(dest, q, size)?;
                    }
                }
                _ => {
                    if !self.class_bits(rd).contains(DefinitionBits::EMPTY) {
                        let def = self.class_def(rd).expect("Sema: class is complete");
                        let nv = self.tys.layouter().record(def).nv_size;
                        // clang `EmitNullBaseClassInitialization`: the
                        // store range is addressed as a byte offset (0;
                        // Itanium has no vbptr gaps) from the subobject.
                        self.emit_null_base_init(dest, def, nv)?;
                    }
                }
            }
        }
        // clang `EmitCXXConstructExpr`: an elidable copy constructs its
        // source temporary in the destination instead (`Ast::
        // elidable_copy_source`); the destination owns its destruction and
        // keeps its overlap (a `[[no_unique_address]]` member: clang elides
        // there too).
        if self.opts.elide_constructors
            && let Some(src) = ast.elidable_copy_source(e)
        {
            return self.emit_agg_into(src, dest, overlap);
        }
        let fd = *ast.decls.function(ctor).expect("Sema: a ctor is a function");
        let args: Vec<ExprId> = ast.lists.iter(ast.exprs.construct_args(e)).collect();
        self.psabi_call_check(e, ctor, &args, true);
        if fd.spec.is_trivial() && args.is_empty() {
            return Ok(());
        }
        if self.array_elem(q).is_some() {
            return self.construct_array(e, dest, checked);
        }
        self.construct_one(e, dest, overlap, checked)
    }

    /// clang `EmitCXXAggrConstructorCall` for a constant-length array: a
    /// loop over the flattened elements, each constructed in its own
    /// cleanup scope. Without exceptions no partial-destroy cleanup.
    fn construct_array(&mut self, e: ExprId, dest: Addr, checked: bool) -> R<()> {
        let ast = self.ast;
        let mut q = ast.exprs.get(e).ty();
        let mut n = 1u64;
        loop {
            match ast.types.canonical_view(q) {
                TypeView::ConstantArray(a) => {
                    n = n.saturating_mul(a.size);
                    q = a.elem;
                }
                // A variable length array's elements are constructed by
                // `emit_vla_var` (`construct_array_n` over the run-time
                // count), a `new[]`'s by `new_delete.rs`; Sema rejects
                // every other initialization of one ("variable-sized
                // object may not be initialized": copy captures, bindings)
                // and builds no constructor call for an incomplete array
                // (a flexible array member is left uninitialized).
                TypeView::IncompleteArray(_) | TypeView::VariableArray { .. } => {
                    unreachable!("constructing an array of unknown or run-time bound (WP-1739)")
                }
                _ => break,
            }
        }
        if n == 0 {
            return Ok(());
        }
        let elem = self.mty(q);
        let begin = if self.m.types.array_info(dest.ty).is_some() {
            let mut idx = vec![self.icn(LTy::I32, 0)];
            let mut t = dest.ty;
            while let Some((el, _)) = self.m.types.array_info(t) {
                idx.push(self.icn(LTy::I32, 0));
                t = el;
            }
            self.gep(dest.ty, dest.v, idx, true)
        } else {
            dest.v
        };
        let elem_size = self.alloc_size(elem);
        let elem_align = min_align(dest.align, elem_size);
        let nn = self.i64c(i128::from(n));
        self.construct_array_n(e, begin, elem, elem_align, nn, false, checked)
    }

    /// The element loop of clang `EmitCXXAggrConstructorCall`: `num`
    /// objects of type `elem` from `begin`, each constructed by `e` in
    /// its own cleanup scope; a non-constant count is checked for zero
    /// first (`isempty`). With `zero_each` every element is
    /// zero-initialized before its constructor runs (an array new's
    /// value-initialization, clang's `zeroInitialize`). `checked`: the
    /// sanitizer already checked the elements (`NewPointerIsChecked`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn construct_array_n(
        &mut self,
        e: ExprId,
        begin: V,
        elem: LTy,
        elem_align: u64,
        num: V,
        zero_each: bool,
        checked: bool,
    ) -> R<()> {
        let ast = self.ast;
        let mut out = None;
        if self.cint(num).is_none() {
            let z = self.i64c(0);
            let empty = self.icmp(IntPredicate::Eq, num, z);
            let lp = self.f.fir.create_block();
            let o = self.f.fir.create_block();
            self.cond_br(empty, o, lp);
            self.emit_block(lp, false);
            out = Some(o);
        }
        let end = self.gep(elem, begin, vec![num], true);
        let entry = self.f.fir.cur().expect(crate::fir::OPEN_BLOCK);
        let body = self.f.fir.create_block();
        self.emit_block(body, false);
        let phi = self.f.fir.push(Op::Phi { ty: LTy::PTR, inc: vec![(begin, entry)] }, LTy::PTR);
        let sc = self.begin_scope(false);
        // The elements constructed so far are destroyed if a constructor
        // throws ([except.ctor]/3, `pushRegularPartialArrayCleanup`).
        let ctor_class =
            ast.decls.get(ast.exprs.constructor(e)).ctx().expect("Sema: a ctor is a member");
        if self.opts.exceptions && self.has_nontrivial_dtor(ctor_class) {
            let c = Cleanup::PartialArray { begin, end: phi, elem, record: ctor_class };
            self.push_full_expr_cleanup(c, false, true);
        }
        let at = Addr { v: phi, ty: elem, align: elem_align };
        if zero_each && !self.class_bits(ctor_class).contains(DefinitionBits::EMPTY) {
            // clang `EmitNullInitialization` of the element.
            let size = self.alloc_size(elem);
            let mut eq = ast.exprs.get(e).ty();
            while let Some(x) = self.array_elem(eq) {
                eq = x;
            }
            self.emit_null_init(at, eq, size)?;
        }
        let r = self.construct_one(e, at, false, checked);
        // The element is complete: if a temporary of its initialization
        // (a default argument) throws on destruction, it is destroyed too.
        let obj = (self.opts.exceptions && self.has_nontrivial_dtor(ctor_class))
            .then_some(Cleanup::Dtor { addr: phi, record: ctor_class, base: false });
        self.end_scope_guarded(sc, obj);
        r?;
        let one = self.i64c(1);
        let next = self.gep(elem, phi, vec![one], true);
        let cur = self.f.fir.cur().expect(crate::fir::OPEN_BLOCK);
        self.f.fir.add_incoming(crate::fir::Fir::last_inst(phi), next, cur);
        let done = self.icmp(IntPredicate::Eq, next, end);
        let out = out.unwrap_or_else(|| self.f.fir.create_block());
        self.cond_br(done, out, body);
        self.emit_block(out, false);
        Ok(())
    }

    /// One complete-or-base object construction (clang
    /// `EmitCXXConstructorCall`). Unless `checked`, the sanitizer checks
    /// `dest` once the arguments are evaluated.
    fn construct_one(&mut self, e: ExprId, dest: Addr, overlap: bool, checked: bool) -> R<()> {
        let ast = self.ast;
        let ctor = ast.exprs.constructor(e);
        let info = ast.exprs.construct_info(e);
        let rd = ast.decls.get(ctor).ctx().expect("Sema: a ctor is a member");
        let args: Vec<ExprId> = ast.lists.iter(ast.exprs.construct_args(e)).collect();
        if self.memcpy_equivalent(ctor) {
            let src = self.emit_lvalue(args[0])?;
            // clang `EmitAggregateCopy` ignores empty classes: an empty
            // base shares its address with another subobject ([intro.object]
            // /8), which a one-byte copy would clobber.
            if !self.class_bits(rd).contains(DefinitionBits::EMPTY) {
                let size = self.copy_size(rd, overlap);
                let c = self.memcpy(dest, src.addr.v, src.addr.align, size, false);
                let cq = self.class_type(rd);
                self.tbaa_struct_copy(c, cq);
            }
            return Ok(());
        }
        let v = match info.kind {
            ConstructionKind::Complete => Structor::Complete,
            ConstructionKind::NonVirtualBase | ConstructionKind::VirtualBase => Structor::Base,
            ConstructionKind::Delegating => self.f.structor.unwrap_or(Structor::Complete),
        };
        let first = ast.first(ctor);
        let fty = ast.decls.get(first).ty().expect("Sema: a ctor has a type");
        let arg_tys: Vec<QualType> = args.iter().map(|&a| ast.exprs.get(a).ty()).collect();
        // A base-object inheriting constructor that drops its parameters
        // is still called with the arguments (clang
        // `arrangeCXXConstructorCall` with `PassProtoArgs` false keeps the
        // argument list; only the callee's prototype omits them).
        let base_sig = self.call_sig_this(fty, false, &arg_tys, Some(rd));
        let needs_vtt = v == Structor::Base && self.structor_has_vbases(first);
        let mut sig = if needs_vtt { self.with_vtt(base_sig.clone()) } else { base_sig.clone() };
        let saved = self.f.dest_destructed;
        self.f.dest_destructed = false;
        let vals = self.emit_call_args_for(&sig, &args, Some(ctor));
        self.f.dest_destructed = saved;
        let mut vals = vals?;
        if !checked && self.ub_type_check_on() {
            let loc = self.ub_expr_loc(e);
            let cq = self.class_type(rd);
            let tc = TypeCheck::new(Tck::ConstructorCall, loc, cq).desc(UbDesc::Record);
            self.ub_type_check(dest.v, tc)?;
        }
        if self.inlines_inheriting_ctor(ctor) {
            let vtt = if needs_vtt {
                let virt = info.kind == ConstructionKind::VirtualBase;
                let delegating = info.kind == ConstructionKind::Delegating;
                Some(self.vtt_arg(rd, virt, delegating)?)
            } else {
                None
            };
            return self.emit_inlined_inheriting_ctor(ctor, dest, v, vals, arg_tys, vtt);
        }
        if needs_vtt {
            let virt = info.kind == ConstructionKind::VirtualBase;
            let delegating = info.kind == ConstructionKind::Delegating;
            let vtt = self.vtt_arg(rd, virt, delegating)?;
            self.f.call_vtt = Some(vtt);
        }
        // WP-808: the hidden `pass_object_size` arguments (clang
        // `EmitCXXConstructorCall` through `EmitCallArgs`).
        let mut args = args;
        if let Some((s, sv, sa)) = self.object_size_args(ctor, fty, &base_sig, &vals, &args, false)
        {
            sig = if needs_vtt { self.with_vtt(s) } else { s };
            (vals, args) = (sv, sa);
        }
        let (callee, fid) = self.structor_ref(ctor, v)?;
        self.call_vals(&sig, callee, fid, Some(dest.v), &vals, &args, None, &[])?;
        Ok(())
    }

    /// The bytes an aggregate copy of class `rd` writes (clang
    /// `EmitAggregateCopy`: the data size when the destination may
    /// overlap).
    /// clang `EmitAggregateCopy` of an object of class `rd`: copying an
    /// empty class is a no-op in C++ ("Ignore empty classes in C++").
    pub(crate) fn agg_copy_record(
        &mut self,
        rd: DeclId,
        dest: Addr,
        src: Addr,
        size: u64,
        volatile: bool,
    ) {
        if self.class_def(rd).is_some_and(|def| self.tys.layouter().is_empty(def)) {
            return;
        }
        let c = self.memcpy(dest, src.v, src.align, size, volatile);
        let q = self.class_type(rd);
        self.tbaa_struct_copy(c, q);
    }

    /// `EmitAggregateCopy` of an object of type `q` (see
    /// [`Self::agg_copy_record`]); the copy carries `!tbaa.struct`.
    pub(crate) fn agg_copy(&mut self, q: QualType, dest: Addr, src: Addr, size: u64, vol: bool) {
        if let TypeView::Record(rd) = self.ast.types.canonical_view(q) {
            self.agg_copy_record(rd, dest, src, size, vol);
        } else {
            let c = self.memcpy(dest, src.v, src.align, size, vol);
            self.tbaa_struct_copy(c, q);
        }
    }

    pub(crate) fn copy_size(&mut self, rd: DeclId, overlap: bool) -> u64 {
        let Some(def) = self.class_def(rd) else { return 0 };
        let l = self.tys.layouter().record(def);
        if overlap { l.data_size } else { l.size }
    }

    // ---- member calls --------------------------------------------------

    /// clang `EmitCXXMemberCallExpr` (non-virtual).
    pub(crate) fn emit_member_call(&mut self, e: ExprId, dest: Option<Addr>) -> R<Option<V>> {
        let ast = self.ast;
        // A member access or `.*` / `->*` under parentheses, `__extension__`
        // or a chosen `__builtin_choose_expr` / `_Generic` operand.
        let callee_e = ast.exprs.member_call_callee(e);
        if ast.exprs.get(callee_e).kind() == ExprKind::BinaryOperator
            && ast.exprs.binary_op(callee_e).is_ptr_mem()
        {
            return self.mp_call(e, callee_e, dest);
        }
        assert_eq!(
            ast.exprs.get(callee_e).kind(),
            ExprKind::MemberExpr,
            "Sema: a member call's callee is a member access or `.*`/`->*` (WP-1739)"
        );
        let md = ast.exprs.decl(callee_e);
        let base = ast.exprs.operand(callee_e);
        let arrow = ast.exprs.get(callee_e).has(ExprFlags::ARROW);
        let args: Vec<ExprId> = ast.lists.iter(ast.exprs.call_args(e)).collect();
        let qualified = ast.exprs.decl_ref_extra(callee_e).is_some_and(|x| x.qualifier.is_some());
        let outer = self.f.call_expr_loc.replace(ast.exprs.get(callee_e).loc());
        let r = self.emit_method_call(e, md, base, arrow, &args, dest, qualified);
        self.f.call_expr_loc = outer;
        r
    }

    /// A call of member function `md` on object `base` (`arrow`: a
    /// pointer to it) with arguments `args`: a `CXXMemberCallExpr`, or a
    /// `CXXOperatorCallExpr` whose callee is a member (clang
    /// `EmitCXXOperatorMemberCallExpr`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_method_call(
        &mut self,
        e: ExprId,
        md: DeclId,
        base: ExprId,
        arrow: bool,
        args: &[ExprId],
        dest: Option<Addr>,
        qualified: bool,
    ) -> R<Option<V>> {
        let ast = self.ast;
        let arg_tys: Vec<QualType> = args.iter().map(|&a| ast.exprs.get(a).ty()).collect();
        let fty = ast.decls.get(md).ty().expect("Sema: a method has a type");
        self.psabi_call_check(e, md, args, self.this_class_of(md).is_some());
        if self.this_class_of(md).is_none() {
            // A static member function called through an object.
            self.emit_ignored(base)?;
            let f = self.get_fn(md)?;
            let mut sig = self.call_sig(fty, false, &arg_tys);
            let (extra, nr) = self.call_extra(md, fty, &mut sig);
            let vals = self.emit_call_args_for(&sig, args, Some(md))?;
            let mut dest = dest;
            let client = match self.client_checked(md) {
                Some(d) => {
                    dest = self.client_result_slot(d, sig.ret, dest);
                    Some(self.emit_client_pre(d, None, &vals)?)
                }
                None => None,
            };
            self.arm_musttail(e);
            let callee = V::C(Value::func(f));
            let from = self.f.calls.len();
            let r = self.call_vals(&sig, callee, Some(f), None, &vals, args, dest, &extra)?;
            if nr {
                self.finish_noreturn_call(from, Some(f), Some(e))?;
            }
            if let Some(b) = client {
                self.emit_client_post(b, r, dest)?;
            }
            return Ok(r);
        }
        // clang `EmitCXXMemberOrOperatorMemberCallExpr`: devirtualization.
        let is_virtual = ast.decls.function(md).is_some_and(|f| f.spec.is_virtual());
        let mut callee_md = md;
        let mut base = base;
        let mut use_virtual = is_virtual && !qualified;
        if use_virtual && let Some((dm, b)) = self.devirtualize(md, base) {
            callee_md = dm;
            base = b;
            use_virtual = false;
        }
        let rd = ast.decls.get(md).ctx().expect("Sema: a method is a member");
        let trivial = ast.decls.function(md).is_some_and(|f| f.spec.is_trivial())
            || (self.is_union(rd) && self.is_defaulted(md));
        let kind = ast.decls.get(md).kind();
        let trivial_assign = trivial
            && matches!(self.special_of(md), Some(Special::CopyAssign | Special::MoveAssign));
        // clang: an assignment operator call (`a = b`, `a += b`, ...)
        // evaluates its right operand before the object
        // ([expr.ass]/1, [over.match.oper]/2; `EvaluationOrder::
        // ForceRightToLeft`): the trivial assignment's source lvalue, or
        // the call arguments.
        let rtl = ast.exprs.get(e).kind() == ExprKind::CXXOperatorCallExpr
            && is_assignment_operator(ast.exprs.operator_call_op(e));
        let mut rtl_src = None;
        let mut rtl_vals = None;
        if rtl && trivial_assign {
            rtl_src = Some(self.emit_lvalue(args[0])?);
        }
        let crd = ast.decls.get(callee_md).ctx().expect("Sema: a method is a member");
        let cfty = ast.decls.get(callee_md).ty().expect("Sema: a method has a type");
        if rtl && !trivial {
            let sig = self.call_sig_this(cfty, false, &arg_tys, Some(crd));
            rtl_vals = Some(self.emit_call_args_for(&sig, args, Some(md))?);
        }
        let this = if arrow {
            // clang `EmitCXXMemberOrOperatorMemberCallExpr`:
            // `EmitPointerWithAlignment` of the object pointer.
            let pq = ast.types.pointee(ast.exprs.get(base).ty()).expect("Sema: pointer type");
            let (p, align) = self.ptr_align(base)?;
            let ty = self.mty(pq);
            Addr { v: p, ty, align }
        } else {
            self.emit_lvalue(base)?.addr
        };
        if trivial {
            if kind == DeclKind::CXXDestructor {
                return Ok(None);
            }
            if trivial_assign {
                let src = match rtl_src {
                    Some(src) => src,
                    None => self.emit_lvalue(args[0])?,
                };
                // clang `EmitAggregateCopy`: empty classes are ignored.
                if !self.class_bits(rd).contains(DefinitionBits::EMPTY) {
                    let size = self.copy_size(rd, true);
                    let c = self.memcpy(this, src.addr.v, src.addr.align, size, false);
                    let cq = self.class_type(rd);
                    self.tbaa_struct_copy(c, cq);
                }
                return Ok(Some(this.v));
            }
        }
        if self.ub_type_check_on() {
            // clang `EmitCXXMemberOrOperatorMemberCallExpr`'s
            // `TCK_MemberCall` check of the object.
            let loc = self.ub_expr_loc(e);
            let skip = self.ub_member_skips(base);
            let cq = self.class_type(crd);
            let tc = TypeCheck::new(Tck::MemberCall, loc, cq).skip(skip).desc(UbDesc::Record);
            self.ub_type_check(this.v, tc)?;
        }
        if kind == DeclKind::CXXDestructor {
            let sig = self.call_sig_this(cfty, false, &[], Some(crd));
            if use_virtual {
                let fp = self.virtual_fn_ptr(md, Some(Structor::Complete), this.v, this.align)?;
                return self.call_vals(&sig, fp, None, Some(this.v), &[], &[], None, &[]);
            }
            let (callee, fid) = self.structor_ref(callee_md, Structor::Complete)?;
            return self.call_vals(&sig, callee, fid, Some(this.v), &[], &[], None, &[]);
        }
        let mut sig = self.call_sig_this(cfty, false, &arg_tys, Some(crd));
        if use_virtual {
            // The arguments come first; `prepareConcreteCallee` then
            // loads the slot.
            let vals = match rtl_vals {
                Some(v) => v,
                None => self.emit_call_args_for(&sig, args, Some(md))?,
            };
            let (mut extra, nr) = self.call_extra(md, cfty, &mut sig);
            // The allocation attributes of the method named by the call
            // (clang `ConstructAttributeList` with the virtual callee's
            // `CGCalleeInfo`), then its `alloc_align` assumption.
            let mut ret_extra = Vec::new();
            self.alloc_call_attrs(md, &vals, &mut extra, &mut ret_extra);
            let fp = crate::expr::Callee::Virtual { md, this: this.v, align: this.align };
            let this = Some(this.v);
            let sized = self.object_size_args(md, cfty, &sig, &vals, args, false);
            let (sig, cv, ca) = match &sized {
                Some((s, v, a)) => (s, &v[..], &a[..]),
                None => (&sig, &vals[..], args),
            };
            self.arm_musttail(e);
            let from = self.f.calls.len();
            let r = self.call_vals_to(sig, fp, None, this, cv, ca, dest, &extra, &ret_extra)?;
            if let Some(p) = r {
                self.alloc_align_assume(md, &vals, p);
            }
            // Through the vtable only the call site's own `noreturn`
            // ends the block (clang `CallBase::doesNotReturn`, no called
            // function).
            if nr && extra.contains(&kiln_llvm::Attr::Flag(kiln_llvm::AttrKind::NoReturn)) {
                self.finish_noreturn_call(from, None, Some(e))?;
            }
            return Ok(r);
        }
        let f = self.get_fn(callee_md)?;
        let (mut extra, nr) = self.call_extra(callee_md, cfty, &mut sig);
        let vals = match rtl_vals {
            Some(v) => v,
            None => self.emit_call_args_for(&sig, args, Some(md))?,
        };
        // WP-1485: -fcontracts-client-check= (spec/contracts.md §6.3).
        let mut dest = dest;
        let client = match self.client_checked(md) {
            Some(d) => {
                dest = self.client_result_slot(d, sig.ret, dest);
                Some(self.emit_client_pre(d, Some((this.v, crd)), &vals)?)
            }
            None => None,
        };
        let mut ret_extra = Vec::new();
        self.alloc_call_attrs(callee_md, &vals, &mut extra, &mut ret_extra);
        let callee = V::C(Value::func(f));
        let this = Some(this.v);
        let sized = self.object_size_args(md, cfty, &sig, &vals, args, false);
        let (sig, cv, ca) = match &sized {
            Some((s, v, a)) => (s, &v[..], &a[..]),
            None => (&sig, &vals[..], args),
        };
        self.arm_musttail(e);
        let from = self.f.calls.len();
        let r = self.call_vals_ret(sig, callee, Some(f), this, cv, ca, dest, &extra, &ret_extra)?;
        if let Some(p) = r {
            self.alloc_align_assume(callee_md, &vals, p);
        }
        if nr {
            self.finish_noreturn_call(from, Some(f), Some(e))?;
        }
        if let Some(b) = client {
            self.emit_client_post(b, r, dest)?;
        }
        Ok(r)
    }

    /// The call-site attributes of a call of `d` (`noreturn` per
    /// `noreturn_call`) and whether `unreachable` follows it.
    pub(crate) fn noreturn_extra(
        &self,
        d: Option<DeclId>,
        fty: QualType,
    ) -> (Vec<kiln_llvm::Attr>, bool) {
        let (site, unreachable) = self.noreturn_call(d, fty);
        (
            if site {
                vec![kiln_llvm::Attr::Flag(kiln_llvm::AttrKind::NoReturn)]
            } else {
                Vec::new()
            },
            unreachable,
        )
    }

    /// [`Cg::noreturn_extra`] plus the `const` / `pure` attributes of
    /// method `d` (clang `ConstructAttributeList` on a member call's
    /// target decl, the method named even when the call is virtual),
    /// which also make the call `nounwind`.
    fn call_extra(&self, d: DeclId, fty: QualType, sig: &mut Sig) -> (Vec<kiln_llvm::Attr>, bool) {
        let (mut extra, nr) = self.noreturn_extra(Some(d), fty);
        sig.nothrow |= crate::builtins::const_pure_attrs(self.ast, d, sig, &mut extra);
        (extra, nr)
    }

    // ---- expressions ---------------------------------------------------

    /// The initializer of the field of a `CXXDefaultInitExpr`, or the
    /// copy sema rebuilt for this use, whose temporaries are the use's
    /// (spec/sema.md §7.6a; [`kiln_ast::Ast::default_init_expr`]).
    pub(crate) fn default_member_init(&self, e: ExprId) -> Option<ExprId> {
        self.ast.default_init_expr(e)
    }

    /// A static member function.
    pub(crate) fn is_static_method(&self, d: DeclId) -> bool {
        self.ast.decls.get(d).kind() == DeclKind::CXXMethod
            && self.ast.decls.function(d).is_some_and(|f| f.spec.storage() == FnStorage::Static)
    }

    /// `d` is an explicit object member function ([dcl.fct]/6): called
    /// like a non-member function, the object being its first argument.
    pub(crate) fn is_explicit_object_method(&self, d: DeclId) -> bool {
        matches!(self.ast.decls.get(d).kind(), DeclKind::CXXMethod | DeclKind::CXXConversion)
            && self.ast.decls.function(d).is_some_and(|f| f.spec.has_explicit_object())
    }

    /// `e` is `this` (through parentheses).
    pub(crate) fn is_this_expr(&self, e: ExprId) -> bool {
        let ast = self.ast;
        let mut e = e;
        while ast.exprs.get(e).kind() == ExprKind::ParenExpr {
            e = ast.exprs.operand(e);
        }
        ast.exprs.get(e).kind() == ExprKind::CXXThisExpr
    }

    /// The byte offset of the base a derived-to-base cast `e` converts
    /// to, from class `derived` (clang `computeNonVirtualBaseClassOffset`).
    /// Paths with a virtual step are an error here (member pointers).
    pub(crate) fn base_path_offset(&mut self, e: ExprId, derived: DeclId) -> R<u64> {
        match self.base_path(e, derived)? {
            (None, off) => Ok(off),
            (Some(_), _) => err(self.loc_of(e), "conversion through a virtual base"),
        }
    }

    /// The path of derived-to-base cast `e` from `derived` as clang's
    /// `GetAddressOfBaseClass` splits it: the last virtual base on the
    /// path, if any, and the non-virtual offset from it (or from
    /// `derived`).
    pub(crate) fn base_path(&mut self, e: ExprId, derived: DeclId) -> R<(Option<DeclId>, u64)> {
        let ast = self.ast;
        let Some(path) = ast.exprs.cast_path(e) else { return Ok((None, 0)) };
        let specs: Vec<(QualType, bool)> = ast
            .lists
            .get(path)
            .iter()
            .map(|&i| {
                let b = ast.decls.base_spec(i);
                (b.ty, b.is_virtual)
            })
            .collect();
        // clang's `BuildBasePathArray` drops the steps before the last
        // virtual one: a virtual base is a base of every class below it.
        let start = specs.iter().rposition(|&(_, v)| v).unwrap_or(0);
        let mut cur = derived;
        let mut off = 0;
        let mut vbase = None;
        for (bq, virt) in specs.into_iter().skip(start) {
            let Some(b) = ast.types.as_record(bq) else {
                return err(self.loc_of(e), "base of a non-class type");
            };
            if virt {
                vbase = Some(b);
                cur = b;
                continue;
            }
            let Some(o) = self.base_offset(cur, b) else {
                return err(self.loc_of(e), "base class not in the layout");
            };
            off += o;
            cur = b;
        }
        if let Some(vb) = vbase
            && self.class_def(derived).is_some_and(|d| self.class_is_final(d))
        {
            let Some(o) = self.vbase_offset(derived, vb) else {
                return err(self.loc_of(e), "virtual base not in the layout");
            };
            return Ok((None, off + o));
        }
        Ok((vbase, off))
    }

    /// The byte offset of virtual base `vb` in the complete `rd`.
    pub(crate) fn vbase_offset(&mut self, rd: DeclId, vb: DeclId) -> Option<u64> {
        let ast = self.ast;
        let def = self.class_def(rd)?;
        let b = ast.first(vb);
        let l = self.tys.layouter().record(def);
        l.vbases.iter().find(|&&(x, _)| ast.first(x) == b).map(|&(_, o)| o)
    }

    /// clang `getVBaseAlignment`.
    pub(crate) fn vbase_align(&mut self, actual: u64, derived: DeclId, vb: DeclId) -> u64 {
        let Some(vdef) = self.class_def(vb) else { return 1 };
        let expected = u64::from(self.tys.layouter().record(vdef).nv_align);
        // `getDynamicOffsetAlignment`: compared with the derived class's
        // non-virtual alignment, not its complete-object one.
        let dalign = self
            .class_def(derived)
            .map_or(u64::MAX, |d| u64::from(self.tys.layouter().record(d).nv_align));
        if actual >= dalign { expected } else { actual.min(expected) }
    }

    /// clang `ItaniumCXXABI::GetVirtualBaseClassOffset`: the offset of
    /// virtual base `vb` of the `derived` object at `this`, loaded from
    /// its vtable.
    pub(crate) fn vbase_offset_value(&mut self, this: Addr, derived: DeclId, vb: DeclId) -> R<V> {
        let l = self.vt_layout(derived)?;
        let b = self.ast.first(vb);
        let Some(&(_, oo)) = l.vbase_offset_offsets.iter().find(|&&(x, _)| self.ast.first(x) == b)
        else {
            return err(Some(self.ast.decls.get(vb).loc()), "no vbase offset for the virtual base");
        };
        let vt = self.load(LTy::PTR, this.v, this.align, false);
        self.tbaa_vptr(vt);
        let o = self.i64c(i128::from(oo));
        let p = self.gep(LTy::I8, vt, vec![o], false);
        Ok(self.load(LTy::I64, p, 8, false))
    }

    /// clang `GetAddressOfBaseClass` with the path split by `base_path`:
    /// the address of the base and its alignment. `upcast` is `Some` for
    /// a conversion `UBSan` checks, with the location of its expression.
    #[allow(clippy::option_option, reason = "a checked upcast may have no location")]
    pub(crate) fn base_address(
        &mut self,
        this: Addr,
        derived: DeclId,
        vbase: Option<DeclId>,
        nv: u64,
        null_check: bool,
        upcast: Option<Option<Loc>>,
    ) -> R<(V, u64)> {
        // clang's `TCK_Upcast` / `TCK_UpcastToVirtualBase` check of the
        // derived object (`getRecordType(Derived)`, aligned
        // `getClassPointerAlignment(Derived)`): null-checked only by a
        // null-checking cast with no offset, after the null branch
        // otherwise.
        let check = match upcast {
            Some(loc) if self.ub_type_check_on() => {
                let dq = self.class_type(derived);
                let align = self.this_layout(derived).1;
                let tck = if vbase.is_some() { Tck::UpcastToVirtualBase } else { Tck::Upcast };
                Some(TypeCheck::new(tck, loc, dq).align(align).desc(UbDesc::Record).skip(San::NULL))
            }
            _ => None,
        };
        let Some(vb) = vbase else {
            if nv == 0 {
                if let Some(tc) = check {
                    let skip = if null_check { San::NONE } else { San::NULL };
                    self.ub_type_check(this.v, tc.skip(skip))?;
                }
                return Ok((this.v, this.align));
            }
            let v = self.base_ptr(this.v, nv, null_check, check)?;
            return Ok((v, min_align(this.align, nv)));
        };
        let blocks = null_check.then(|| {
            let not_null = self.f.fir.create_block();
            let end = self.f.fir.create_block();
            (not_null, end)
        });
        let null = V::C(self.m.const_null(LTy::PTR));
        let mut orig = None;
        if let Some((not_null, end)) = blocks {
            let is_null = self.icmp(IntPredicate::Eq, this.v, null);
            orig = self.f.fir.cur();
            self.cond_br(is_null, end, not_null);
            self.emit_block(not_null, false);
        }
        if let Some(tc) = check {
            self.ub_type_check(this.v, tc)?;
        }
        let voff = self.vbase_offset_value(this, derived, vb)?;
        let off = if nv == 0 {
            voff
        } else {
            let c = self.i64c(i128::from(nv));
            self.bin(BinOp::Add, Flags::NONE, voff, c)
        };
        let adj = self.gep(LTy::I8, this.v, vec![off], true);
        let align = min_align(self.vbase_align(this.align, derived, vb), nv);
        let Some((_, end)) = blocks else { return Ok((adj, align)) };
        let from = self.f.fir.cur().expect(crate::fir::OPEN_BLOCK);
        self.emit_block(end, false);
        let orig = orig.expect(crate::fir::OPEN_BLOCK);
        let phi = self
            .f
            .fir
            .push(Op::Phi { ty: LTy::PTR, inc: vec![(adj, from), (null, orig)] }, LTy::PTR);
        Ok((phi, align))
    }

    /// clang `GetAddressOfBaseClass` on a pointer: `p + off`, null-checked
    /// when `null_check` and the offset is not zero.
    pub(crate) fn base_ptr(
        &mut self,
        p: V,
        off: u64,
        null_check: bool,
        check: Option<TypeCheck>,
    ) -> R<V> {
        if off == 0 {
            return Ok(p);
        }
        if !null_check {
            if let Some(tc) = check {
                self.ub_type_check(p, tc)?;
            }
            return Ok(self.byte_offset(p, off));
        }
        let not_null = self.f.fir.create_block();
        let end = self.f.fir.create_block();
        let null = V::C(self.m.const_null(LTy::PTR));
        let is_null = self.icmp(IntPredicate::Eq, p, null);
        let orig = self.f.fir.cur().expect(crate::fir::OPEN_BLOCK);
        self.cond_br(is_null, end, not_null);
        self.emit_block(not_null, false);
        if let Some(tc) = check {
            self.ub_type_check(p, tc)?;
        }
        let adj = self.byte_offset(p, off);
        let from = self.f.fir.cur().expect(crate::fir::OPEN_BLOCK);
        self.emit_block(end, false);
        Ok(self
            .f
            .fir
            .push(Op::Phi { ty: LTy::PTR, inc: vec![(adj, from), (null, orig)] }, LTy::PTR))
    }

    /// clang `GetAddressOfDerivedClass` on a pointer: `p - off`
    /// (`getelementptr inbounds i8, p, -off`), null-checked when
    /// `null_check` and the offset is not zero, through clang's
    /// `cast.notnull` / `cast.null` / `cast.end` blocks.
    pub(crate) fn derived_ptr(&mut self, p: V, off: u64, null_check: bool) -> V {
        if off == 0 {
            return p;
        }
        let neg = |cg: &mut Self| {
            let o = cg.i64c(-i128::from(off));
            cg.gep(LTy::I8, p, vec![o], true)
        };
        if !null_check {
            return neg(self);
        }
        let cast_null = self.f.fir.create_block();
        let not_null = self.f.fir.create_block();
        let end = self.f.fir.create_block();
        let null = V::C(self.m.const_null(LTy::PTR));
        let is_null = self.icmp(IntPredicate::Eq, p, null);
        self.cond_br(is_null, cast_null, not_null);
        self.emit_block(not_null, false);
        let adj = neg(self);
        let from = self.f.fir.cur().expect(crate::fir::OPEN_BLOCK);
        self.emit_branch(end);
        self.emit_block(cast_null, false);
        self.emit_block(end, false);
        self.f
            .fir
            .push(Op::Phi { ty: LTy::PTR, inc: vec![(adj, from), (null, cast_null)] }, LTy::PTR)
    }

    /// The non-virtual offset of the base a base-to-derived cast `e` to
    /// class `derived` converts from (clang `GetNonVirtualBaseClassOffset`;
    /// sema rejects a path through a virtual base, [expr.static.cast]/2).
    pub(crate) fn derived_cast_offset(&mut self, e: ExprId, derived: DeclId) -> R<u64> {
        match self.base_path(e, derived)? {
            (None, off) => Ok(off),
            (Some(_), _) => err(self.loc_of(e), "base-to-derived cast from a virtual base"),
        }
    }

    /// [`is_pod`].
    pub(crate) fn is_pod(&self, q: QualType) -> bool {
        is_pod(self.ast, q)
    }
}

/// `QualType::isPODType` (C++11: trivial and standard-layout classes,
/// arrays of them, and every non-class type but `_Atomic`; clang's
/// `isCXX98PODType` (C) and `isCXX11PODType` both reject an atomic type,
/// so a local array of `_Atomic` elements is not a constant aggregate).
pub(crate) fn is_pod(ast: &kiln_ast::Ast, q: QualType) -> bool {
    let mut q = q;
    loop {
        q = match ast.types.canonical_view(q) {
            TypeView::ConstantArray(a) => a.elem,
            TypeView::IncompleteArray(e) | TypeView::VariableArray { elem: e, .. } => e,
            _ => break,
        };
    }
    if matches!(ast.types.canonical_view(q), TypeView::Atomic(_)) {
        return false;
    }
    match ast.types.as_record(q) {
        Some(r) => {
            let b = ast
                .definition(r)
                .and_then(|d| ast.decls.record(d))
                .map_or(DefinitionBits::empty(), |r| r.defn);
            b.contains(DefinitionBits::TRIVIALLY_COPYABLE)
                && b.contains(DefinitionBits::TRIVIAL_DEFAULT_CTOR)
                && b.contains(DefinitionBits::STANDARD_LAYOUT)
        }
        None => true,
    }
}

/// clang `QualType::isTriviallyCopyableType` ([basic.types.general]/9):
/// scalar types, trivially copyable classes and arrays of either.
pub(crate) fn is_trivially_copyable(ast: &kiln_ast::Ast, q: QualType) -> bool {
    let mut q = q;
    loop {
        q = match ast.types.canonical_view(q) {
            TypeView::ConstantArray(a) => a.elem,
            TypeView::IncompleteArray(e) | TypeView::VariableArray { elem: e, .. } => e,
            _ => break,
        };
    }
    match ast.types.as_record(q) {
        Some(r) => ast
            .definition(r)
            .and_then(|d| ast.decls.record(d))
            .is_some_and(|r| r.defn.contains(DefinitionBits::TRIVIALLY_COPYABLE)),
        None => !ast.types.is_reference(q),
    }
}

/// clang `CXXOperatorCallExpr::isAssignmentOp`.
pub(crate) fn is_assignment_operator(op: kiln_ast::names::OverloadedOperator) -> bool {
    use kiln_ast::names::OverloadedOperator as O;
    matches!(
        op,
        O::Equal
            | O::StarEqual
            | O::SlashEqual
            | O::PercentEqual
            | O::PlusEqual
            | O::MinusEqual
            | O::LessLessEqual
            | O::GreaterGreaterEqual
            | O::AmpEqual
            | O::CaretEqual
            | O::PipeEqual
    )
}
