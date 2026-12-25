//! Substitution into types (spec/sema-templates.md §5.3): a type without
//! instantiation-dependent or unexpanded-pack flags is its own result;
//! otherwise it is rebuilt through the type context's constructors (or
//! the declarator checks, so `T*` with `T = int&` is diagnosed as when
//! written).

use kiln_ast::decl::DeclKind;
use kiln_ast::types::{
    ArgView, ExcSpec, ExprOperand, FuncProto, TemplateArg, TemplateName, TypeFlags, TypeOfOperand,
    TypeView,
};
use kiln_ast::{ArgListId, DeclId, ExprId, NnsId, QualType};
use kiln_diag::DiagId;
use kiln_source::Loc;

use super::{OwnFnPart, SubstFail, SubstResult, Substituter};
use crate::Sema;
use crate::declspec::{Chunk, Declarator, DeclaratorContext};
use crate::lookup::LookupKind;
use crate::templ::actions::TemplateIdRef;
use crate::templ::args::{ArgLookup, LevelMode};
use crate::templ::written::{NestedParam, WrittenKey};

#[derive(Clone, Copy)]
enum TypeUse {
    Type,
    Qualifier { rebuilt_prefix: Option<NnsId> },
}

impl Substituter<'_, '_, '_> {
    fn placeholder_args(
        &mut self,
        concept: Option<DeclId>,
        args: ArgListId,
        loc: Loc,
    ) -> SubstResult<ArgListId> {
        let mut list = args;
        if let Some(c) = concept {
            let written = self.sema.ast.types.args(args).to_vec();
            // Convert the injected name before type substitution would
            // replace it with the type of the instantiated record.
            if let Some(converted) = self.sema.injected_type_constraint_args(c, &written) {
                list = self.sema.ast.types.arg_list(&converted);
            }
        }
        self.args(list, loc)
    }

    /// `decltype(e)` with `e` substituted (clang `TransformDecltypeType`).
    pub(crate) fn decltype_ty(&mut self, expr: ExprId, loc: Loc) -> SubstResult<QualType> {
        let mark = self.sema.enter_decltype();
        let e = self.expr(expr);
        let invalid = self.sema.exit_decltype(e.ok(), mark);
        let e = e?;
        if invalid {
            return Err(SubstFail);
        }
        // [temp.deduct.general]/8, [dcl.fct.def.delete]/2: a deleted
        // function the substituted operand names (`decltype(void(T::f))`)
        // is a use, so a substitution failure here, not an error after
        // the match is made (the pending use waits for no call).
        if self.sema.inst.stack.is_sfinae() && self.sema.special.has_pending() {
            let trapped = self.sema.sfinae_errors();
            self.sema.flush_pending_deleted_in(&[e]);
            if self.sema.sfinae_errors() > trapped {
                return Err(SubstFail);
            }
        }
        self.sema.act_on_decltype(e, loc, loc).ok_or(SubstFail)
    }

    /// GNU `typeof(e)` with `e` substituted (spec/sema.md §5.8).
    fn typeof_expr_ty(&mut self, e: ExprId, unqual: bool, loc: Loc) -> SubstResult<QualType> {
        self.sema.enter_unevaluated();
        let e = self.expr(e);
        self.sema.exit_unevaluated();
        self.sema.act_on_typeof_expr(e?, loc, unqual).ok_or(SubstFail)
    }

    /// While rebuilding in the current instantiation
    /// ([`Substituter::ci_rebuild`]): the types other than `decltype`
    /// that carry an expression, rebuilt with their operands
    /// ([temp.dep.type]/1, /6, [temp.over.link]/5; WP-1169) -- GNU
    /// `typeof(type)` and `typeof(e)` (`__typeof__(typename C<X>::T)`,
    /// `__typeof__(C<X>::N + 1)`) and a pack-index-specifier whose index
    /// names a member of the current instantiation (`Ts...[C<Ts...>::N]`,
    /// [dcl.type.pack.index]; the pattern is a pack's name, kept). Each
    /// form also as its canonical, profile-only node, whose first
    /// expression stands for it as when substituting. `None` when `q` is
    /// none of those.
    pub(crate) fn ci_expr_operand_ty(
        &mut self,
        q: QualType,
        loc: Loc,
    ) -> Option<SubstResult<QualType>> {
        let profile = |s: &mut Self, p| s.sema.ast.types.profile_expr(p).ok_or(SubstFail);
        Some(match self.sema.ast.types.view(q.ty()) {
            TypeView::TypeOf { operand: TypeOfOperand::Type(t), unqual, .. } => {
                self.ty(t, loc).map(|t| self.sema.ast.types.typeof_type(t, unqual))
            }
            TypeView::TypeOf { operand: TypeOfOperand::Expr(e), unqual, .. } => {
                self.typeof_expr_ty(e, unqual, loc)
            }
            TypeView::TypeOf { operand: TypeOfOperand::Profile(p), unqual, .. } => {
                profile(self, p).and_then(|e| self.typeof_expr_ty(e, unqual, loc))
            }
            TypeView::PackIndexing { pattern, index, selected: None } => {
                let index = match index {
                    ExprOperand::Expr(e) => Ok(e),
                    ExprOperand::Profile(p) => profile(self, p),
                };
                index.and_then(|e| self.constant_operand(e).map(|i| (e, i))).map(|(e, i)| {
                    if i == e {
                        return q;
                    }
                    let at = self.sema.begin_loc(i);
                    self.sema.act_pack_indexing_type(pattern, at, i)
                })
            }
            TypeView::DependentBitInt { signed, width } => {
                let w = match width {
                    ExprOperand::Expr(e) => Ok(e),
                    ExprOperand::Profile(p) => profile(self, p),
                };
                w.and_then(|e| self.constant_operand(e).map(|n| (e, n))).map(|(e, n)| {
                    if n == e { q } else { self.sema.build_bit_int_type(!signed, n, loc) }
                })
            }
            _ => return None,
        })
    }

    /// A function type's exception specification substituted: `at` is
    /// the function type's begin, where a dynamic one's types are
    /// checked.
    fn subst_exc_spec(&mut self, p: &FuncProto, at: Loc, loc: Loc) -> SubstResult<ExcSpec> {
        self.sweep_exc_spec(self.sema.ast.types.exc_spec(p), at, loc)
    }

    /// Substitute an exception specification independently of its prototype.
    pub(crate) fn sweep_exc_spec(
        &mut self,
        exc: ExcSpec,
        at: Loc,
        loc: Loc,
    ) -> SubstResult<ExcSpec> {
        Ok(match exc {
            ExcSpec::NoexceptExpr { expr, value }
                if matches!(value, kiln_ast::types::NoexceptValue::Dependent(_))
                    || self.needs_rebuild(expr) =>
            {
                let e = self.constant_operand(expr)?;
                self.sema.act_on_noexcept_spec(e, loc, loc)
            }
            // [temp.inst]/14 (C++14 [except.spec]): the type-id-list of a
            // dynamic exception specification is substituted.
            ExcSpec::Dynamic(l) => {
                let tys = self.sema.ast.types.type_list_types(l).to_vec();
                let tys = self.expand_types(&tys, loc)?;
                // Each substituted type is checked as a written one
                // ([except.spec]/2), at the function type's begin; a failure
                // fails the substitution (clang `TransformExceptionSpec` from
                // `TransformFunctionProtoType`: in deduction a substitution
                // failure, else the declaration is invalid).
                let mut tys = tys;
                for t in &mut tys {
                    *t = self.sema.check_specified_exception_type(*t, at).ok_or(SubstFail)?;
                }
                // `throw(Ts...)` with an empty pack is `throw()`, non-throwing
                // ([except.spec]/12 as of C++14).
                if tys.is_empty() {
                    ExcSpec::DynamicNone
                } else {
                    ExcSpec::Dynamic(self.sema.ast.types.type_list(&tys))
                }
            }
            // The canonical form of a value-dependent `noexcept(expr)`
            // ([except.spec]/13, [temp.inst]/14): its operand is the
            // profile's first expression.
            ExcSpec::DependentNoexcept(pr) => {
                let e = self.sema.ast.types.profile_expr(pr).ok_or(SubstFail)?;
                let e = self.constant_operand(e)?;
                self.sema.act_on_noexcept_spec(e, loc, loc)
            }
            other => other,
        })
    }

    /// Substitutes into type `q` (its qualifiers kept, collapsing as the
    /// constructors do).
    pub fn ty(&mut self, q: QualType, loc: Loc) -> SubstResult<QualType> {
        self.ty_with_use(q, loc, TypeUse::Type)
    }

    /// Substitutes a type appearing as a nested-name-specifier component
    /// (`In::k`, `typename In::type`, `T::template X<args>::`). Its
    /// written-reference row lives on the qualifier entry
    /// (`note_written_spec_qualifiers`), not a standalone type node (WP-4825).
    pub(super) fn nns_ty(&mut self, q: QualType, loc: Loc) -> SubstResult<QualType> {
        self.ty_with_use(q, loc, TypeUse::Qualifier { rebuilt_prefix: None })
    }

    /// Substitutes a `T::template X<args>::` qualifier component. When its
    /// embedded qualifier is the same as the component's outer prefix, both
    /// represent one written occurrence and use the same rebuilt qualifier.
    pub(super) fn nns_template_ty(
        &mut self,
        q: QualType,
        loc: Loc,
        rebuilt_prefix: Option<NnsId>,
    ) -> SubstResult<QualType> {
        self.ty_with_use(q, loc, TypeUse::Qualifier { rebuilt_prefix })
    }

    fn ty_with_use(&mut self, q: QualType, loc: Loc, use_: TypeUse) -> SubstResult<QualType> {
        if let Some(qual) = self.ci_rebuild {
            // Rebuilt in the current instantiation, not substituted.
            let r = self.sema.rebuild_ci_type(q, qual, loc, 0);
            return if self.sema.is_error_type(r) { Err(SubstFail) } else { Ok(r) };
        }
        let flags = self.sema.ast.types.qflags(q);
        // A variably modified type is always rebuilt: its bound names
        // the instantiation's entities (clang `SubstType`).
        if !Sema::dependent_flags(flags) && !flags.contains(TypeFlags::VARIABLY_MODIFIED) {
            return Ok(q);
        }
        self.check_stack(|_| loc)?;
        let carry_mark = self.sema.attempt_carry_mark();
        let inner = self.ty_node(q.without_quals(), loc, use_);
        self.sema.finish_carry_node(carry_mark, false);
        let inner = inner?;
        if self.sema.is_error_type(inner) {
            return Err(SubstFail);
        }
        Ok(self.sema.ast.types.qualify(inner, q.quals()))
    }

    /// [depr.volatile.type]/2: a volatile-qualified return type that
    /// substitution formed from the dependent `pattern` return type
    /// (clang's `BuildFunctionType` when the type is rebuilt; a
    /// non-dependent one was warned at its definition).
    pub(crate) fn check_volatile_return(&mut self, pattern: QualType, ret: QualType, loc: Loc) {
        if self.sema.std >= kiln_lex::Std::Cxx20
            && self.sema.ast.types.is_dependent(pattern)
            && self.sema.ast.types.effective_quals(ret).contains(kiln_ast::types::Quals::VOLATILE)
        {
            let d = self
                .sema
                .diag(DiagId::sema_deprecated_volatile_return, loc)
                .arg(self.sema.ty_arg(ret));
            self.sema.emit(d);
        }
    }

    /// clang `RebuildQualifiedType`'s `err_address_space_mismatch_templ_inst`
    /// (WP-1914): the pattern `q`, `base` in space `word`, substituted as
    /// `b`, already in another space. The pattern is shown with its space
    /// alone (clang keeps cv outside the attributed node), at the base as
    /// written ([`crate::Sema::note_space_type_loc`]).
    fn addr_space_mismatch(
        &mut self,
        q: QualType,
        base: QualType,
        word: u32,
        b: QualType,
        loc: Loc,
    ) {
        let at = self.written(WrittenKey::Type(q.without_quals()), loc);
        let shown = self.sema.ast.types.ext_qual(base.without_quals(), word);
        let d = self
            .sema
            .diag(DiagId::sema_address_space_mismatch_templ_inst, at)
            .arg(self.sema.ty_arg(shown))
            .arg(self.sema.ty_arg(b));
        self.sema.emit(d);
    }

    /// [depr.volatile.type]/2: each volatile-qualified parameter type
    /// `params` of the function type substitution rebuilds from the
    /// dependent `pattern`, at `loc` (clang's `BuildFunctionType` checks
    /// every parameter; a non-dependent type is not rebuilt).
    pub(crate) fn check_volatile_params(
        &mut self,
        pattern: QualType,
        params: &[QualType],
        loc: Loc,
    ) {
        if self.sema.std < kiln_lex::Std::Cxx20
            || !Sema::dependent_flags(self.sema.ast.types.qflags(pattern))
        {
            return;
        }
        for &t in params {
            if self.sema.ast.types.effective_quals(t).contains(kiln_ast::types::Quals::VOLATILE) {
                let d = self
                    .sema
                    .diag(DiagId::sema_deprecated_volatile_param, loc)
                    .arg(self.sema.ty_arg(t));
                self.sema.emit(d);
            }
        }
    }

    /// One declarator operator applied to `base` with the declarator's
    /// checks.
    /// [temp.deduct.general]/11.10: a substituted function type whose
    /// return type is an array or function type fails (clang
    /// `BuildFunctionType`).
    pub(crate) fn check_return_type(&mut self, ret: QualType, loc: Loc) -> SubstResult<()> {
        if self.sema.is_fp16_arg_disallowed(ret) {
            return self.fp16_arg_error(true, loc);
        }
        let t = &self.sema.ast.types;
        if !t.is_array(ret) && !t.is_function(ret) {
            return Ok(());
        }
        let which = if t.is_array(ret) { "0" } else { "1" };
        let d = self
            .sema
            .diag(DiagId::sema_func_returning_array_function, loc)
            .arg(which)
            .arg(self.sema.ty_arg(ret));
        self.sema.emit(d);
        Err(SubstFail)
    }

    /// clang's `BuildFunctionType`: a substituted `__fp16` parameter
    /// fails where the target passes no half values (with the `*`
    /// fix-it; the return type is checked by
    /// [`Self::check_return_type`]).
    pub(crate) fn check_param_types(&mut self, params: &[QualType], loc: Loc) -> SubstResult<()> {
        if params.iter().any(|&p| self.sema.is_fp16_arg_disallowed(p)) {
            return self.fp16_arg_error(false, loc);
        }
        Ok(())
    }

    /// `TT<args>` for template template parameter `TT`, substituted with a
    /// template `name`: the arguments `TT`'s own default template
    /// arguments supply ([temp.param]/14, [temp.arg.template]/3: the
    /// template-id is checked against `TT`'s parameters, so a default
    /// argument of `TT`'s parameter is used even when the argument
    /// template has none). Each default is substituted with the
    /// enclosing levels and the arguments before it.
    fn ttp_default_args(
        &mut self,
        ttp: DeclId,
        name: kiln_ast::ids::TemplateNameId,
        v: &mut Vec<TemplateArg>,
        loc: Loc,
    ) -> SubstResult<()> {
        // Still a template template parameter (an outer one): its own
        // parameters are checked when it is substituted.
        if self
            .sema
            .ast
            .types
            .template_decl(name)
            .is_none_or(|d| self.sema.kind_of(d) == DeclKind::TemplateTemplateParm)
        {
            return Ok(());
        }
        let Some(list) = self.sema.ast.template_parm(ttp).and_then(|x| x.params) else {
            return Ok(());
        };
        let pl = *self.sema.ast.templates.param_list(list);
        let params: Vec<DeclId> = self.sema.ast.lists.iter::<DeclId>(pl.params).collect();
        if v.len() >= params.len()
            || params.iter().any(|&p| self.sema.ast.template_parm(p).is_some_and(|x| x.pack))
            || v.iter().any(|&a| self.sema.is_pack_expansion_arg(a))
        {
            return Ok(());
        }
        let depth = usize::from(pl.depth);
        for &p in &params[v.len()..] {
            let Some(def) = self.sema.template_default(p) else { break };
            let mut levels = self.args.clone();
            levels.levels.truncate(depth);
            while levels.depth() < depth {
                levels.push(ArgListId::EMPTY, ttp, LevelMode::Retain);
            }
            let prior = self.sema.ast.types.arg_list(v);
            levels.push(prior, ttp, LevelMode::Substitute);
            let a = Substituter::new(self.sema, &levels).template_arg(def, loc)?;
            v.push(a);
        }
        Ok(())
    }

    fn fp16_arg_error(&mut self, ret: bool, loc: Loc) -> SubstResult<()> {
        let d = self
            .sema
            .diag(DiagId::sema_parameters_retval_fp16, loc)
            .arg(if ret { "1" } else { "0" })
            .fixit(kiln_diag::FixIt::insert(loc, "*"));
        self.sema.emit(d);
        Err(SubstFail)
    }

    fn chunk(&mut self, base: QualType, chunk: Chunk, loc: Loc) -> SubstResult<QualType> {
        self.chunk_of(base, Declarator::new(DeclaratorContext::TypeName, loc), chunk, loc)
    }

    /// [`Self::chunk`] as the only operator of the empty declarator `d`.
    fn chunk_of(
        &mut self,
        base: QualType,
        mut d: Declarator,
        chunk: Chunk,
        loc: Loc,
    ) -> SubstResult<QualType> {
        d.site = crate::declspec::DeclSite::Subst;
        d.name = self.declarator_name;
        d.chunks.push(chunk);
        let t = self.sema.type_for_declarator_at(base, loc, &d);
        if self.sema.is_error_type(t) { Err(SubstFail) } else { Ok(t) }
    }

    /// The array of `size` elements of type `elem`, substituted from
    /// `pattern`. The element is not checked again if it was where the array
    /// is written ([`crate::Sema::array_element_was_checked`]).
    fn array_chunk(
        &mut self,
        pattern: QualType,
        elem: QualType,
        size: ExprId,
        at: Loc,
        loc: Loc,
    ) -> SubstResult<QualType> {
        let mut d = Declarator::new(DeclaratorContext::TypeName, loc);
        d.array_elem_checked = self.sema.array_element_was_checked(pattern);
        self.chunk_of(elem, d, Chunk::Array { size: Some(size), loc: at }, loc)
    }

    /// The type a type declaration found by lookup names.
    pub(crate) fn decl_type(&mut self, d: DeclId) -> QualType {
        match self.sema.kind_of(d) {
            DeclKind::Typedef
            | DeclKind::TypeAlias
            | DeclKind::TemplateTypeParm
            | DeclKind::UnresolvedUsingTypename => {
                self.sema.ast.decls.get(d).ty().unwrap_or(QualType::ERROR)
            }
            // A `using typename B<T>::type;` member instantiated as a
            // using-declaration (WP-169): the type its shadow names.
            DeclKind::Using => {
                let target = self
                    .sema
                    .ast
                    .using_shadows(d)
                    .map(|s| self.sema.ast.strip_shadow(s))
                    .find(|&t| crate::lookup::is_type_kind(self.sema.kind_of(t)))
                    .or_else(|| {
                        let node = *self.sema.ast.decls.get(d);
                        let (ctx, name) = (node.ctx(), node.name());
                        ctx.and_then(|c| {
                            self.sema.ast.lookup_local(c, name).iter().find_map(|s| {
                                let t = self.sema.ast.strip_shadow(s);
                                (s != t && crate::lookup::is_type_kind(self.sema.kind_of(t)))
                                    .then_some(t)
                            })
                        })
                    });
                target.map_or(QualType::ERROR, |t| self.decl_type(t))
            }
            _ => self.sema.tag_type(d),
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per type kind, as clang's TreeTransform")]
    fn ty_node(&mut self, q: QualType, loc: Loc, use_: TypeUse) -> SubstResult<QualType> {
        let view = self.sema.ast.types.view(q.ty());
        match view {
            TypeView::TemplateTypeParm(d) => {
                let Some(info) = self.sema.ast.template_parm(d).copied() else {
                    return Err(SubstFail);
                };
                self.type_parm(q, Some(d), info.depth, info.index, loc)
            }
            TypeView::CanonTemplateTypeParm { depth, index, .. } => {
                self.type_parm(q, None, depth as u16, index as u16, loc)
            }
            TypeView::SubstTemplateTypeParm { replacement, associated, index, pack_index } => {
                let r = self.ty(replacement, loc)?;
                Ok(self.sema.ast.types.subst_template_type_parm(r, associated, index, pack_index))
            }
            // A substituted pack of a partially substituted expansion
            // (§7.2): its element for the current index; it stays while
            // another partial expansion is rebuilt.
            TypeView::SubstTemplateTypeParmPack { associated, index, pack } => {
                if self.pack.keep && self.pack_index.is_none() {
                    let n = self.sema.ast.types.args(pack).len();
                    self.sweep_kept(n, |_| crate::templ::pack::PackName::outer(), loc)?;
                    return Ok(q);
                }
                let args = self.sema.ast.types.args(pack);
                let n = u32::try_from(args.len()).unwrap_or(u32::MAX);
                // Unnamed: an outer pack in the length-mismatch diagnostic.
                let i = self.pack_reached(n, |_| crate::templ::pack::PackName::outer(), loc)?;
                let ArgView::Type(t) = self.sema.ast.types.args(pack)[i as usize].view() else {
                    return Err(SubstFail);
                };
                Ok(self.sema.ast.types.subst_template_type_parm(t, associated, index, Some(i)))
            }
            TypeView::Pointer(p) => {
                let p = self.ty(p, loc)?;
                // The written innermost `*` ([`Self::chunk_loc`]) is the
                // first pointer rebuilt.
                let at = self.chunk_loc.take().unwrap_or(loc);
                self.chunk(
                    p,
                    Chunk::Pointer { quals: kiln_ast::types::Quals::NONE, loc: at, space: None },
                    loc,
                )
            }
            TypeView::LValueRef(p) => {
                let at = self.ref_loc.take().unwrap_or(loc);
                let p = self.ty(p, loc)?;
                self.chunk(p, Chunk::LRef { loc: at }, loc)
            }
            TypeView::RValueRef(p) => {
                let at = self.ref_loc.take().unwrap_or(loc);
                let p = self.ty(p, loc)?;
                self.chunk(p, Chunk::RRef { loc: at }, loc)
            }
            TypeView::MemberPointer { pointee, class } => {
                let p = self.ty(pointee, loc)?;
                let c = self.ty(QualType::unqual(class), loc)?;
                let t = &self.sema.ast.types;
                if t.as_record(c).is_none() && !self.sema.is_dependent_type(c) {
                    let d = self
                        .sema
                        .diag(DiagId::sema_mempointer_in_nonclass_type, loc)
                        .arg(self.sema.ty_arg(c));
                    self.sema.emit(d);
                    return Err(SubstFail);
                }
                // [dcl.mptr]/3: no member pointer to a reference or to
                // cv `void` (clang `BuildMemberPointerType`; WP-1471).
                let at = self.chunk_loc.take().unwrap_or(loc);
                let t = &self.sema.ast.types;
                if t.is_reference(p) || t.is_void(p) {
                    let mut d = Declarator::new(DeclaratorContext::TypeName, loc);
                    d.name = self.declarator_name;
                    let name = self.sema.declarator_name(&d);
                    let msg = if self.sema.ast.types.is_reference(p) {
                        self.sema
                            .diag(DiagId::sema_mptr_to_reference, at)
                            .arg(name)
                            .arg(self.sema.ty_arg(p))
                    } else {
                        self.sema.diag(DiagId::sema_mptr_to_void, at).arg(name)
                    };
                    self.sema.emit(msg);
                    return Err(SubstFail);
                }
                Ok(self.sema.ast.types.member_pointer(p, c.ty()))
            }
            TypeView::ConstantArray(a) => {
                if let Some(s) = self.sema.ast.types.inst_bound(&a) {
                    self.written_hole_expr(s);
                }
                let e = self.ty(a.elem, loc)?;
                // The written innermost `[` ([`Self::chunk_loc`]).
                let at = self.chunk_loc.take().unwrap_or(loc);
                // An instantiation-dependent bound kept on the type
                // (WP-2720): substituted and checked again, so an
                // ill-formed bound is a deduction failure
                // ([temp.deduct.general]/7) or an error in an
                // instantiation; its value is the original's.
                if let Some(s) = self.sema.ast.types.inst_bound(&a) {
                    let s = self.constant_operand(s)?;
                    return self.array_chunk(a.elem, e, s, at, loc);
                }
                // [temp.deduct]/11.1: the element checks of a bound
                // written without an expression.
                let t = &self.sema.ast.types;
                if t.is_void(e) || t.is_function(e) || t.is_reference(e) {
                    return self.chunk(e, Chunk::Array { size: None, loc: at }, loc);
                }
                // [temp.deduct.general]/11.1: an array of abstract class
                // type (clang `BuildArrayType`).
                if self.sema.require_non_abstract_element(loc, e) {
                    return Err(SubstFail);
                }
                // clang rebuilds the array (`BuildArrayType`): a zero
                // bound is an error in a SFINAE context (see decl.rs).
                if a.size == 0 && self.sema.inst.stack.is_sfinae() {
                    self.sema.error(DiagId::sema_zero_array_size_sfinae, loc);
                    return Err(SubstFail);
                }
                // [dcl.array]/1 (clang `BuildArrayType`): an element whose
                // size is not a multiple of its alignment (an aligned
                // enumeration as the argument; WP-1604). The argument's
                // canonical type: an aligned typedef as the argument is
                // not checked, as in clang and GCC.
                // An element checked where the array is written is not checked
                // again (`X<T> a[3]` with `template <class T> using X = E;`).
                let canon = self.sema.ast.types.canonical(e);
                if !self.sema.array_element_was_checked(a.elem)
                    && self.sema.check_array_element_alignment(canon, at)
                {
                    return Err(SubstFail);
                }
                // clang `BuildArrayType`: the substituted element may
                // make the array exceed the maximum object size.
                if self.sema.array_too_large(a.size, e) {
                    let msg = self
                        .sema
                        .diag(DiagId::sema_array_too_large, at)
                        .arg(self.sema.element_count_text(a.size));
                    self.sema.emit(msg);
                    return Err(SubstFail);
                }
                // A written bound that is not instantiation-dependent is
                // kept as it is: the instantiation's type holds the
                // pattern's expression (spec/types.md §7.2 "Written
                // bounds", WP-3015).
                Ok(self.sema.ast.types.constant_array(e, a.size, a.size_expr))
            }
            TypeView::IncompleteArray(elem) => {
                let e = self.ty(elem, loc)?;
                let at = self.chunk_loc.take().unwrap_or(loc);
                self.chunk(e, Chunk::Array { size: None, loc: at }, loc)
            }
            TypeView::VariableArray { elem, size } => {
                self.written_hole_expr(size);
                let e = self.ty(elem, loc)?;
                let at = self.chunk_loc.take().unwrap_or(loc);
                let s = self.expr(size)?;
                self.array_chunk(elem, e, s, at, loc)
            }
            TypeView::DependentSizedArray { elem, size } => {
                // A canonical array's bound is profiled: its first
                // expression stands for it (an implicit guide's, WP-134).
                let s = match size {
                    ExprOperand::Expr(s) => s,
                    ExprOperand::Profile(p) => {
                        self.sema.ast.types.profile_expr(p).ok_or(SubstFail)?
                    }
                };
                self.written_hole_expr(s);
                let e = self.ty(elem, loc)?;
                let at = self.chunk_loc.take().unwrap_or(loc);
                let s = self.constant_operand(s)?;
                self.array_chunk(elem, e, s, at, loc)
            }
            TypeView::Function(p) => {
                match self.sema.ast.types.exc_spec(&p) {
                    ExcSpec::NoexceptExpr { expr, .. } => self.written_hole_expr(expr),
                    ExcSpec::DependentNoexcept(pr) => {
                        if let Some(expr) = self.sema.ast.types.profile_expr(pr) {
                            self.written_hole_expr(expr);
                        }
                    }
                    _ => {}
                }
                // A function declaration's own type: each part at its
                // written occurrence (§5.8).
                let own_decl = if self.own_fn_type { self.own_fn_decl.take() } else { None };
                // The part that fails is noted for the deduction's key
                // (WP-5001), on failure only.
                let own_part = own_decl.is_some();
                let ret = match own_decl {
                    Some(d) => {
                        let scope = self.signature_scope(d, None, loc);
                        self.with_written_scope(scope, |s| s.ty(p.ret(), loc))
                    }
                    None => self.ty(p.ret(), loc),
                };
                // clang reports at the function type's begin (its return
                // type, the declaration's decl-specifiers), not the name.
                let at = self.type_begin.unwrap_or(loc);
                let ret = ret
                    .and_then(|ret| self.check_return_type(ret, at).map(|()| ret))
                    .map_err(|e| self.own_failed(own_part, OwnFnPart::Return, e))?;
                self.check_volatile_return(p.ret(), ret, at);
                let params = self.sema.ast.types.params(&p).to_vec();
                // A parameter of a function type is a 'type name' of its
                // own (clang names it so).
                let outer = self.type_begin.take();
                let name = self.declarator_name.take();
                let chunk = self.chunk_loc.take();
                // The parameters written in this function type, when it is
                // inside another declarator (or a typedef's or type-id's):
                // checked as declared parameters (clang `SubstParmVarDecl`
                // for each `ParmVarDecl` of the `FunctionProtoTypeLoc`). Not
                // an alias template's aliased type, which clang substitutes
                // without its `TypeLoc`, nor a function declaration's own
                // type, whose parameters are instantiated (WP-1823).
                let own = std::mem::take(&mut self.own_fn_type);
                let nested: Option<Vec<Option<NestedParam>>> =
                    (self.written_locs && !own && !self.sema.templ.nested_params.is_empty())
                        .then(|| {
                            let anchor = outer.unwrap_or(loc);
                            params
                                .iter()
                                .enumerate()
                                .map(|(i, &t)| self.sema.nested_param(t, i, anchor))
                                .collect()
                        })
                        .filter(|v: &Vec<Option<NestedParam>>| v.iter().any(Option::is_some));
                // With Swift parameter ABIs (or written parameters to
                // check), each parameter is expanded on its own: a pack's
                // elements carry its ABI (clang `TransformFunctionTypeParams`'
                // `ExtParameterInfoBuilder`).
                let mut info = p.info();
                let (out, abis, origin) =
                    if info.param_abis() == 0 && nested.is_none() && own_decl.is_none() {
                        (self.expand_types(&params, loc), Vec::new(), Vec::new())
                    } else {
                        let mut out = Vec::with_capacity(params.len());
                        let mut abis = Vec::with_capacity(params.len());
                        let mut origin = Vec::with_capacity(params.len());
                        let mut res = Ok(());
                        for (i, &t) in params.iter().enumerate() {
                            let r = match own_decl {
                                Some(d) => {
                                    let scope = self.signature_scope(d, Some(i), loc);
                                    self.with_written_scope(scope, |s| s.expand_types(&[t], loc))
                                }
                                None => self.expand_types(&[t], loc),
                            };
                            match r {
                                Ok(v) => {
                                    if info.param_abis() != 0 {
                                        let abi = self.sema.ast.types.param_abi(info, i);
                                        abis.extend(std::iter::repeat_n(abi, v.len()));
                                    }
                                    origin.extend(std::iter::repeat_n(i, v.len()));
                                    out.extend(v);
                                }
                                Err(e) => {
                                    res = Err(e);
                                    break;
                                }
                            }
                        }
                        (res.map(|()| out), abis, origin)
                    };
                (self.type_begin, self.declarator_name, self.chunk_loc) = (outer, name, chunk);
                let out = out.map_err(|e| self.own_failed(own_part, OwnFnPart::Params, e))?;
                if let Some(nested) = &nested {
                    for (k, &t) in out.iter().enumerate() {
                        let i = origin[k];
                        let Some(np) = nested[i] else { continue };
                        let abi = if info.param_abis() == 0 {
                            kiln_ast::types::ParamAbi::Ordinary
                        } else {
                            self.sema.ast.types.param_abi(info, i)
                        };
                        if !self.sema.check_nested_param(t, np, abi)
                            && self.sema.inst.stack.is_sfinae()
                        {
                            return Err(self.own_failed(own_part, OwnFnPart::Params, SubstFail));
                        }
                    }
                }
                if !abis.is_empty() {
                    // clang `BuildFunctionType`: the convention and order
                    // of the expanded parameters' ABIs are checked again
                    // (`checkExtParameterInfos`, every one at the
                    // substitution's location), their types are not: a
                    // declaration's parameters are, when they are
                    // instantiated (`SubstParmVarDecl`; WP-1810). A
                    // declaration's type reports at its begin.
                    let locs = vec![outer.unwrap_or(loc); abis.len()];
                    if !self.skip_param_abis
                        && !self.sema.check_ext_param_infos(info.cc(), &abis, &locs)
                    {
                        return Err(self.own_failed(own_part, OwnFnPart::Params, SubstFail));
                    }
                    info = info.with_param_abis(self.sema.ast.types.intern_param_abis(&abis));
                }
                // [temp.deduct.general]/11.10: a `void` parameter (clang
                // `BuildFunctionType`).
                if out.iter().any(|&t| self.sema.ast.types.is_void(t)) {
                    self.sema.error(DiagId::sema_param_with_void_type, loc);
                    return Err(self.own_failed(own_part, OwnFnPart::Params, SubstFail));
                }
                self.check_param_types(&out, self.type_begin.unwrap_or(loc))
                    .map_err(|e| self.own_failed(own_part, OwnFnPart::Params, e))?;
                // [dcl.fct]/5: a parameter that became an array or a
                // function type is adjusted to a pointer, as a written
                // one is (clang `BuildFunctionType`:
                // `getAdjustedParameterType`).
                let out: Vec<QualType> =
                    out.into_iter().map(|t| self.sema.adjust_param_type(t)).collect();
                self.check_volatile_params(q, &out, at);
                let exc = self.subst_exc_spec(&p, at, loc);
                let exc = exc.map_err(|e| self.own_failed(own_part, OwnFnPart::ExcSpec, e))?;
                Ok(self.sema.fn_type(ret, &out, info, exc))
            }
            TypeView::Typedef { decl, underlying } => {
                // A member typedef of the pattern: the instantiated
                // member's typedef (sugar kept); a local one: the
                // instantiated local.
                let ctx_is_record = self
                    .sema
                    .ast
                    .decls
                    .get(decl)
                    .ctx()
                    .is_some_and(|c| self.sema.kind_of(c) == DeclKind::CXXRecord);
                if ctx_is_record
                    && !self.locals.contains_key(&decl)
                    && self.class_not_instantiated(decl, loc)?
                {
                    // A member typedef of a class pattern that is not
                    // being instantiated (the constructor signature of an
                    // implicit deduction guide): the substituted
                    // underlying type, sugar kept (clang's guide
                    // transform clones the typedef).
                    let u = self.ty(underlying, loc)?;
                    return Ok(self.sema.ast.types.typedef_type(decl, u).into());
                }
                if !ctx_is_record && !self.enclosing_locals_seeded && !self.enclosing_fns.is_empty()
                {
                    self.maybe_seed_enclosing_locals(decl);
                }
                if ctx_is_record
                    || self.locals.contains_key(&decl)
                    || self.failed_locals.contains(&decl)
                {
                    let d = self.find_instantiated_decl(decl, loc)?;
                    if d != decl {
                        // Naming it in the instantiation is a use.
                        self.sema.mark_type_referenced(d);
                        return Ok(self.decl_type(d));
                    }
                }
                let u = self.ty(underlying, loc)?;
                Ok(self.sema.ast.types.typedef_type(decl, u).into())
            }
            TypeView::Using { underlying, .. } => self.ty(underlying, loc),
            TypeView::Elaborated { keyword, nns, named } => {
                let nns = match nns {
                    Some(n) => Some(self.with_type_nns_entry(q, loc, |s| s.nns(n, loc))?),
                    None => None,
                };
                let named_use = match use_ {
                    TypeUse::Type => TypeUse::Type,
                    TypeUse::Qualifier { .. } => TypeUse::Qualifier { rebuilt_prefix: None },
                };
                let named = self.ty_with_use(named, loc, named_use)?;
                Ok(self.sema.ast.types.elaborated(keyword, nns, named))
            }
            TypeView::TemplateSpecialization { name, args, underlying, alias } => {
                let _ = (underlying, alias);
                let ttp = match self.sema.ast.types.template_name_view(name) {
                    TemplateName::TemplateTemplateParm { decl, .. } => Some(decl),
                    _ => None,
                };
                let qual = match ttp {
                    Some(_) if self.sema.clang_compat >= 22 => self.ttp_arg_qualifier(name, loc),
                    _ => None,
                };
                let written_expansion = ttp.is_some()
                    && self
                        .sema
                        .ast
                        .types
                        .args(args)
                        .iter()
                        .any(|&a| self.sema.is_pack_expansion_arg(a));
                let pattern_args = args;
                let name = self.template_name(name, loc)?;
                let args = self.args(args, loc)?;
                let mut v = self.sema.ast.types.args(args).to_vec();
                if let Some(ttp) = ttp {
                    self.ttp_default_args(ttp, name, &mut v, loc)?;
                }
                let l = self.written(WrittenKey::Type(q), loc);
                let saved = std::mem::replace(&mut self.sema.subst_template_id, true);
                let saved_exp = std::mem::replace(
                    &mut self.sema.templ.ttp_written_expansion,
                    written_expansion,
                );
                // The written arguments' locations, for CWG1430's error at
                // the pack expansion (recorded by `act_template_id`).
                let saved_locs = written_expansion.then(|| {
                    let locs: Vec<Loc> = self
                        .sema
                        .ast
                        .types
                        .args(pattern_args)
                        .iter()
                        .map(|&a| match a.view() {
                            ArgView::Type(t) if self.sema.is_pack_expansion_arg(a) => {
                                self.written(WrittenKey::Type(t.without_quals()), l)
                            }
                            _ => l,
                        })
                        .collect();
                    let depth = self.sema.inst.stack.len();
                    let t = &mut self.sema.templ;
                    (
                        std::mem::replace(&mut t.arg_locs, locs),
                        std::mem::replace(&mut t.arg_locs_depth, depth),
                        t.r_angle.take(),
                    )
                });
                let r = self.sema.act_template_id(name, &v, l, l);
                if let Some((locs, depth, r_angle)) = saved_locs {
                    let t = &mut self.sema.templ;
                    (t.arg_locs, t.arg_locs_depth, t.r_angle) = (locs, depth, r_angle);
                }
                self.sema.templ.ttp_written_expansion = saved_exp;
                self.sema.subst_template_id = saved;
                match r {
                    Ok(TemplateIdRef::Type(t)) => Ok(match qual {
                        Some(nns) => self.sema.ast.types.elaborated(
                            kiln_ast::types::TagKeyword::None,
                            Some(nns),
                            t,
                        ),
                        None => t,
                    }),
                    Ok(_) | Err(()) => Err(SubstFail),
                }
            }
            TypeView::InjectedClassName { pattern, injected } => {
                if let Some(&(_, i)) = self.pairs.iter().rev().find(|p| p.0 == pattern) {
                    return Ok(self.sema.tag_type(i));
                }
                self.ty(injected, loc)
            }
            TypeView::UnresolvedUsing(d) => {
                // A pack-expanded `using typename` whose pack instantiates to
                // empty produces no member in the specialization; diagnose
                // `member using declaration '<name>' instantiates to an empty
                // pack` (clang `err_using_decl_empty_pack`, WP-4920).
                if self.sema.kind_of(d) == DeclKind::UnresolvedUsingTypename
                    && self.using_decl_is_empty_pack(d, loc)
                    && let Some(parent) = self.sema.ast.decls.get(d).ctx()
                {
                    let inst_parent = self.find_instantiated_decl(parent, loc)?;
                    let def = self.sema.ast.definition(inst_parent).unwrap_or(inst_parent);
                    if inst_parent != parent
                        && self.instantiated_from_parent(inst_parent, parent)
                        && self.find_member_of(inst_parent, d).is_none()
                        && self.find_member_of(def, d).is_none()
                    {
                        let at = self.written(WrittenKey::Type(q.without_quals()), loc);
                        let name = self.sema.decl_name_str(self.sema.ast.decls.get(d).name());
                        let msg = self
                            .sema
                            .diag(DiagId::sema_using_decl_empty_pack, at)
                            .arg(1u8)
                            .arg(name);
                        self.sema.emit(msg);
                        return Err(SubstFail);
                    }
                }
                let at = self.written(WrittenKey::Type(q), loc);
                // The instantiated using-declaration's named type.
                let carry_mark = self.sema.attempt_carry_mark();
                let i = self.find_instantiated_decl(d, at)?;
                if self.sema.kind_of(i) == DeclKind::UnresolvedUsingTypename {
                    // Still dependent: either `d`'s enclosing template level is
                    // retained (e.g., substituting a member template's default
                    // template argument for an in-class use in the enclosing
                    // template; `[temp.arg.general]`, `[namespace.udecl]`) or
                    // partial instantiation redeclared `d` as a still-dependent
                    // `UnresolvedUsingTypename`.
                    let r = if i == d {
                        q
                    } else {
                        QualType::unqual(self.sema.ast.types.unresolved_using_type(i))
                    };
                    self.rebuilt_still_dependent(q, loc, r, carry_mark);
                    return Ok(r);
                }
                let ty = self.decl_type(i);
                // What the name names in this specialization: the
                // declaration the using-declaration's shadow stands for
                // (spec/ast.md §18.9.4). As a qualifier component (`In::k`),
                // its row belongs to the qualifier entry written by
                // `note_written_spec_qualifiers`, not a standalone type node
                // (WP-4825).
                if matches!(use_, TypeUse::Type) && self.sema.ast.written_refs.has_pattern_nodes() {
                    let s = self.sema.ast.using_shadows(i).next();
                    let e = s.map(|s| self.sema.ast.strip_shadow(s));
                    self.note_spec_type(q, at, e, s, None, None);
                }
                Ok(ty)
            }
            TypeView::Record(d) | TypeView::Enum(d) => {
                // A member class of a pattern whose substituted class is
                // still dependent: `typename X<A...>::name`.
                if let Some((nns, name)) = self.dependent_member_nns(d, loc)? {
                    let kw = kiln_ast::types::TagKeyword::Typename;
                    return Ok(self.sema.ast.types.dependent_name(kw, nns, name));
                }
                let i = self.find_instantiated_decl(d, loc)?;
                Ok(self.sema.tag_type(i))
            }
            TypeView::DependentName { keyword, nns, name } => {
                let carry_mark = self.sema.attempt_carry_mark();
                let saved_nns = self.take_failed_nns();
                let n = match self.with_type_nns_entry(q, loc, |s| s.nns(nns, loc)) {
                    Ok(n) => {
                        self.failed_nns = saved_nns;
                        n
                    }
                    Err(e) => {
                        if self.failed_nns.is_some()
                            && self.pack.found.is_none()
                            && self.sema.ast.written_refs.has_pattern_nodes()
                        {
                            let at = self.pattern_loc(q, self.written(WrittenKey::Type(q), loc));
                            if self.guessed(at) {
                                self.failed_nns = saved_nns;
                                self.poison_req_key();
                                self.sema.poison_failed_lookup_prefix();
                            } else {
                                self.flush_failed_nns(
                                    kiln_ast::written_refs::PatternNode::Type(
                                        q.without_quals(),
                                        at,
                                    ),
                                    saved_nns,
                                );
                            }
                        } else {
                            self.failed_nns = saved_nns;
                        }
                        return Err(e);
                    }
                };
                if self.nns_still_dependent(n) {
                    // Substituted with dependent arguments (an alias
                    // template named in a template): still dependent.
                    let r = self.sema.ast.types.dependent_name(keyword, n, name);
                    self.rebuilt_still_dependent(q, loc, r, carry_mark);
                    return Ok(r);
                }
                let nns_loc = self.written(WrittenKey::Nns(nns), loc);
                let type_loc = self.written(WrittenKey::Type(q), loc);
                let qual_nns_loc = self
                    .sema
                    .last_written_before(WrittenKey::Nns(nns), type_loc)
                    .unwrap_or(nns_loc);
                let nns_head = self.nns_component_head(nns, qual_nns_loc);
                let nns_place = self.sema.pattern_qualifier_performer(
                    kiln_ast::written_refs::PatternNode::Type(q.without_quals(), type_loc),
                    nns_head,
                    type_loc,
                );
                let Ok(ctx) = self.nns_context_with_place(n, nns_loc, nns_place) else {
                    if self.sema.inst.stack.is_sfinae() && self.pack.found.is_none() {
                        self.note_spec_type(q, type_loc, None, None, Some(n), None);
                    }
                    return Err(SubstFail);
                };
                // Diagnosed at the name as written (§5.8).
                let loc = type_loc;
                if matches!(
                    keyword,
                    kiln_ast::types::TagKeyword::Struct
                        | kiln_ast::types::TagKeyword::Class
                        | kiln_ast::types::TagKeyword::Union
                        | kiln_ast::types::TagKeyword::Enum
                ) {
                    return self.dependent_tag_name(q, keyword, (n, name), ctx, loc);
                }
                let found = self.sema.lookup_qualified(ctx, name, LookupKind::Ordinary);
                // [class.member.lookup]/6, [temp.local]/4: the
                // injected-class-names of two specializations found in
                // different bases name different types.
                if self.sema.diagnose_member_ambiguity(
                    &found,
                    kiln_ast::names::DeclName::ident(name),
                    loc,
                ) {
                    if self.sema.inst.stack.is_sfinae() && self.pack.found.is_none() {
                        self.note_spec_type(q, loc, None, None, Some(n), None);
                    }
                    return Err(SubstFail);
                }
                let Some(&d) = found.decls.first() else {
                    self.note_spec_type(q, loc, None, None, Some(n), None);
                    let d = match self.enable_if_failure(nns, n, name, ctx) {
                        Some(d) => d,
                        None => self
                            .sema
                            .diag(DiagId::sema_typename_nested_not_found, loc)
                            .arg(crate::decl::sym_str(self.sema, name))
                            .arg(self.ctx_arg(ctx)),
                    };
                    self.sema.emit(d);
                    return Err(SubstFail);
                };
                if self.sema.kind_of(d) == DeclKind::ClassTemplate && self.sema.is_ctad_template(d)
                {
                    // `typename T::X x = e;` with `X` a member class
                    // template: a placeholder for a deduced class type
                    // ([dcl.type.class.deduct]/1, [temp.res.general]/5),
                    // only as a variable's whole declared type.
                    if self.ctad_typename != Some(q.without_quals()) {
                        if self.sema.inst.stack.is_sfinae() && self.pack.found.is_none() {
                            let f = found.found.first().copied().or(Some(d));
                            self.note_spec_type(q, loc, None, f, Some(n), found.naming);
                        }
                        let at = self.sema.ast.decls.get(d).loc();
                        let note = self.sema.diag(DiagId::note_template_decl_here, at);
                        let d = self
                            .sema
                            .diag(DiagId::sema_typename_deduced_tst, loc)
                            .arg("0")
                            .arg(self.ctx_arg(ctx))
                            .with_note(note);
                        self.sema.emit(d);
                        return Err(SubstFail);
                    }
                    self.sema.mark_type_referenced(d);
                    let trapped = self.sema.sfinae_errors();
                    self.sema.check_found_access(&found, loc);
                    let access_failed = self.sema.sfinae_errors() > trapped;
                    self.note_spec_type(
                        q,
                        loc,
                        Some(d),
                        found.found.first().copied(),
                        Some(n),
                        found.naming,
                    );
                    if access_failed {
                        self.note_spec_type_failure(q, loc);
                    }
                    return Ok(self.sema.ctad_placeholder(d, Some(n), (loc, loc)));
                }
                if !matches!(
                    self.sema.kind_of(d),
                    DeclKind::Typedef | DeclKind::TypeAlias | DeclKind::CXXRecord | DeclKind::Enum
                ) {
                    if self.sema.inst.stack.is_sfinae() && self.pack.found.is_none() {
                        let f = found.found.first().copied().or(Some(d));
                        self.note_spec_type(q, loc, None, f, Some(n), found.naming);
                    }
                    let at = self.sema.ast.decls.get(d).loc();
                    let n = crate::decl::sym_str(self.sema, name);
                    let note = self.sema.diag(DiagId::note_typename_member_refers_here, at).arg(n);
                    let d = self
                        .sema
                        .diag(DiagId::sema_typename_nested_not_type, loc)
                        .arg(crate::decl::sym_str(self.sema, name))
                        .arg(self.ctx_arg(ctx))
                        .with_note(note);
                    self.sema.emit(d);
                    return Err(SubstFail);
                }
                self.sema.mark_type_referenced(d);
                // [class.access]/4, [temp.deduct.general]/8: checked now,
                // a substitution failure in a SFINAE context.
                let trapped = self.sema.sfinae_errors();
                self.sema.check_found_access(&found, loc);
                if keyword == kiln_ast::types::TagKeyword::Typename
                    && self.sema.kind_of(d) == DeclKind::CXXRecord
                {
                    let saved_nns_entry = self.nns_qual_entry;
                    if let Some(w) = self.sema.ast.written_refs.pattern_entry(
                        kiln_ast::written_refs::PatternNode::Type(q.without_quals(), type_loc),
                    ) {
                        self.nns_qual_entry =
                            match self.sema.ast.written_refs.get(w).qualifier.link() {
                                kiln_ast::written_refs::QualLink::Entry(e) => Some(e),
                                _ => Some(w),
                            };
                    }
                    self.ctor_name_despite_keyword(n, name, false, loc);
                    self.nns_qual_entry = saved_nns_entry;
                }
                let failed = self.sema.sfinae_errors() > trapped;
                // Clang 22 diagnoses deprecated/unavailable member types reached
                // through `typename T::X` or implicit-typename `T::X`
                // (`CheckTypenameType` -> `DiagnoseUseOfDecl`), not elaborated
                // `struct/class/union/enum T::X`; Clang 19 does not (WP-4835).
                if !failed
                    && self.sema.clang_compat >= 22
                    && matches!(
                        keyword,
                        kiln_ast::types::TagKeyword::Typename | kiln_ast::types::TagKeyword::None
                    )
                {
                    self.sema.diagnose_type_name_use(d, loc, false);
                }
                // What the name resolved to in this specialization
                // (spec/ast.md §18.9).
                self.note_spec_type(
                    q,
                    loc,
                    Some(d),
                    found.found.first().copied(),
                    Some(n),
                    found.naming,
                );
                if failed {
                    self.note_spec_type_failure(q, loc);
                }
                let t = self.decl_type(d);
                // The keyword is kept as written (clang: `typename S::type`).
                Ok(self.sema.ast.types.elaborated(keyword, Some(n), t))
            }
            // spec/sema-templates.md §9.2.
            TypeView::UnaryTransform { kind, base, .. } => {
                let b = self.ty(base, loc)?;
                self.sema.build_unary_transform(kind, b, loc).ok_or(SubstFail)
            }
            TypeView::Decltype { expr, .. } => self.decltype_ty(expr, loc),
            // A canonical `decltype(e)` (in a conversion-function-id's
            // name, [temp.dep.expr]/3): its first expression stands for
            // it, as a canonical array bound's does (WP-1126).
            TypeView::DependentDecltype(p) => {
                let e = self.sema.ast.types.profile_expr(p).ok_or(SubstFail)?;
                self.decltype_ty(e, loc)
            }
            // `typename [: r :]` with a dependent operand
            // (spec/reflection.md §5): the substituted operand's type.
            // (A designated type is substituted through its operand too:
            // clang `TransformSpliceType` transforms the operand.)
            TypeView::Splice { operand, .. } => {
                let e = match operand {
                    ExprOperand::Expr(e) => e,
                    ExprOperand::Profile(p) => {
                        self.sema.ast.types.profile_expr(p).ok_or(SubstFail)?
                    }
                };
                let e = self.constant_operand(e)?;
                self.sema.act_on_splice_type(e, loc, loc).ok_or(SubstFail)
            }
            // GNU `typeof` (spec/sema.md §5.8).
            TypeView::TypeOf { operand: TypeOfOperand::Type(t), unqual, .. } => {
                let t = self.ty(t, loc)?;
                Ok(self.sema.ast.types.typeof_type(t, unqual))
            }
            TypeView::TypeOf { operand: TypeOfOperand::Expr(e), unqual, .. } => {
                self.typeof_expr_ty(e, unqual, loc)
            }
            TypeView::TypeOf { operand: TypeOfOperand::Profile(p), unqual, .. } => {
                let e = self.sema.ast.types.profile_expr(p).ok_or(SubstFail)?;
                self.typeof_expr_ty(e, unqual, loc)
            }
            TypeView::Auto { keyword, deduced, concept, args, pack } => match deduced {
                // Deduced from a type-dependent initializer
                // (`Sema::dependent_auto`): deduced again from the
                // substituted one.
                // Its type-constraint's arguments are substituted as an
                // undeduced one's below: a member's `C<N> auto` return
                // type keeps no reference to the class's `N`, which a
                // later substitution of the member template's own
                // arguments would read at the same depth (WP-1235).
                Some(d) if d == QualType::DEPENDENT => {
                    let args = match args {
                        Some(a) if !pack => Some(self.placeholder_args(concept, a, loc)?),
                        a => a,
                    };
                    Ok(self.sema.ast.types.auto_type(keyword, None, concept, args, pack))
                }
                Some(d) => {
                    let d = self.ty(d, loc)?;
                    Ok(self.sema.ast.types.auto_type(keyword, Some(d), concept, args, pack))
                }
                // An undeduced placeholder whose type-constraint names
                // outer parameters (`template<int N, C<N> auto V>`): the
                // constraint's arguments are substituted, so the type is
                // no longer dependent (clang `TransformAutoType`).
                None if !pack && self.sema.ast.types.is_dependent(q) => match args {
                    Some(a) => {
                        let a = self.placeholder_args(concept, a, loc)?;
                        Ok(self.sema.ast.types.auto_type(keyword, None, concept, Some(a), pack))
                    }
                    None => Ok(q),
                },
                None => Ok(q),
            },
            // A class template placeholder deduced from type-dependent
            // arguments: deduced again from the substituted ones
            // ([over.match.class.deduct], WP-071b).
            // A template template parameter's placeholder names its
            // argument's template ([dcl.type.class.deduct]).
            TypeView::DeducedTemplateSpecialization { name, deduced } => match deduced {
                Some(d) if d == QualType::DEPENDENT => {
                    let name = self.template_name(name, loc)?;
                    Ok(self.sema.ast.types.deduced_template_specialization(name, None))
                }
                Some(d) => {
                    let d = self.ty(d, loc)?;
                    Ok(self.sema.ast.types.deduced_template_specialization(name, Some(d)))
                }
                None if self.sema.ast.types.is_dependent(q) => {
                    let name = self.template_name(name, loc)?;
                    Ok(self.sema.ast.types.deduced_template_specialization(name, None))
                }
                None => Ok(q),
            },
            TypeView::Paren(inner) => {
                let i = self.ty(inner, loc)?;
                Ok(self.sema.ast.types.paren_type(i))
            }
            // clang `TransformDecayedType`: the declared array type is
            // substituted (its bound checked), then adjusted again
            // (WP-2720).
            TypeView::Decayed { original, .. } => {
                let o = self.ty(original, loc)?;
                Ok(self.sema.adjust_param_type(o))
            }
            TypeView::Attributed { kind, modified, equivalent } => {
                let at = self.sema.nullability_loc(q, loc);
                let m = self.ty(modified, loc)?;
                let e = self.ty(equivalent, loc)?;
                // A nullability qualifier on a type that became a
                // non-pointer (clang `TransformAttributedType`).
                if crate::nullability::is_nullability(kind) && !self.sema.can_have_nullability(m) {
                    let d = self
                        .sema
                        .diag(DiagId::sema_nullability_nonpointer, at)
                        .arg(crate::nullability::spelling(kind))
                        .arg(self.sema.ty_arg(m));
                    self.sema.emit(d);
                    return Err(SubstFail);
                }
                if kind == kiln_ast::types::TypeAttrKind::CallingConv {
                    // An explicitly written default convention (WP-1858).
                    let spelling = self.sema.ast.types.cc_attr_spelling(q.ty());
                    return Ok(self.sema.ast.types.attributed_cc(spelling, e));
                }
                if kind == kiln_ast::types::TypeAttrKind::Aligned {
                    let align = self.sema.ast.types.attributed_alignment(q.ty()).unwrap_or(0);
                    return Ok(if align != 0 {
                        self.sema.ast.types.attributed_aligned(e, align)
                    } else {
                        e
                    });
                }
                Ok(self.sema.ast.types.attributed(kind, m, e))
            }
            TypeView::Complex(e) => {
                let e = self.ty(e, loc)?;
                Ok(self.sema.ast.types.complex(e))
            }
            TypeView::Atomic(v) => {
                let at = self.written(WrittenKey::Type(q), loc);
                let v = self.ty(v, loc)?;
                self.sema.act_on_atomic_type(v, at).ok_or(SubstFail)
            }
            // [temp.inst] for clang's vector types (spec/types.md §1).
            TypeView::Vector { elem, count, kind, size_expr } => {
                let e = self.ty(elem, loc)?;
                Ok(self.sema.ast.types.vector_written(e, count, kind, size_expr))
            }
            // A canonical one names its size by profile: its first
            // expression stands for it (as for `decltype`, above).
            TypeView::DependentVector { elem, size, kind } => {
                let s = match size {
                    ExprOperand::Expr(s) => s,
                    ExprOperand::Profile(p) => {
                        self.sema.ast.types.profile_expr(p).ok_or(SubstFail)?
                    }
                };
                self.written_hole_expr(s);
                let e = self.ty(elem, loc)?;
                // Diagnosed at the attribute, as clang does.
                let at = match self.sema.inst.type_attr_locs.get(&s) {
                    Some(&l) => l,
                    None => self.sema.begin_loc(s),
                };
                let s = self.constant_operand(s)?;
                let v = self.sema.build_vector_type(e, s, kind, at);
                if !self.sema.is_error_type(v) {
                    Ok(v)
                } else if self.sema.inst.stack.is_sfinae() {
                    Err(SubstFail)
                } else {
                    // clang leaves the type unchanged after the error.
                    Ok(e)
                }
            }
            // clang `TransformDependentAddressSpaceType` (WP-1811): the
            // space is checked at the attribute; after an error the
            // pointee stands (clang drops the declaration's type).
            TypeView::DependentAddrSpace { pointee, space } => {
                let s = match space {
                    ExprOperand::Expr(s) => s,
                    ExprOperand::Profile(p) => {
                        self.sema.ast.types.profile_expr(p).ok_or(SubstFail)?
                    }
                };
                self.written_hole_expr(s);
                let p = self.ty(pointee, loc)?;
                let at = match self.sema.inst.type_attr_locs.get(&s) {
                    Some(&l) => l,
                    None => self.sema.begin_loc(s),
                };
                let s = self.constant_operand(s)?;
                match self.sema.subst_addr_space(p, s, at) {
                    Some(t) => Ok(t),
                    None if self.sema.inst.stack.is_sfinae() => Err(SubstFail),
                    None => Ok(p),
                }
            }
            TypeView::DependentTemplateSpecialization { keyword, nns, name, args } => {
                // Not for a template-id among the arguments (WP-1192).
                let no_kw = std::mem::take(&mut self.dtor_template_name);
                let (as_nns, rebuilt_prefix) = match use_ {
                    TypeUse::Type => (false, None),
                    TypeUse::Qualifier { rebuilt_prefix } => (true, rebuilt_prefix),
                };
                let carry_mark = self.sema.attempt_carry_mark();
                let saved_nns = if as_nns { None } else { self.take_failed_nns() };
                let n = match rebuilt_prefix
                    .map_or_else(|| self.with_type_nns_entry(q, loc, |s| s.nns(nns, loc)), Ok)
                {
                    Ok(n) => {
                        if !as_nns {
                            self.failed_nns = saved_nns;
                        }
                        n
                    }
                    Err(e) => {
                        if !as_nns {
                            if self.failed_nns.is_some()
                                && self.pack.found.is_none()
                                && self.sema.ast.written_refs.has_pattern_nodes()
                            {
                                let at =
                                    self.pattern_loc(q, self.written(WrittenKey::Type(q), loc));
                                if self.guessed(at) {
                                    self.failed_nns = saved_nns;
                                    self.poison_req_key();
                                    self.sema.poison_failed_lookup_prefix();
                                } else {
                                    self.flush_failed_nns(
                                        kiln_ast::written_refs::PatternNode::Type(
                                            q.without_quals(),
                                            at,
                                        ),
                                        saved_nns,
                                    );
                                }
                            } else {
                                self.failed_nns = saved_nns;
                            }
                        }
                        return Err(e);
                    }
                };
                let args = match self.args(args, loc) {
                    Ok(args) => args,
                    Err(err) => {
                        if self.sema.inst.stack.is_sfinae()
                            && self.pack.found.is_none()
                            && self.sema.ast.written_refs.has_pattern_nodes()
                        {
                            let at = self.written(WrittenKey::Type(q.without_quals()), loc);
                            if !as_nns || self.has_spec_type_node(q, at) {
                                let pat_at = self.pattern_loc(q, at);
                                if self.guessed(pat_at) {
                                    self.poison_req_key();
                                    self.sema.poison_failed_lookup_prefix();
                                } else {
                                    self.sema.note_written_spec_nns_failed(
                                        kiln_ast::written_refs::PatternNode::Type(
                                            q.without_quals(),
                                            pat_at,
                                        ),
                                        None,
                                        Some(n),
                                        false,
                                        None,
                                    );
                                }
                            } else {
                                self.note_failed_nns_prefix(at, Some(n));
                            }
                        }
                        return Err(err);
                    }
                };
                if self.nns_still_dependent(n) {
                    let r = self
                        .sema
                        .ast
                        .types
                        .dependent_template_specialization(keyword, n, name, args);
                    self.rebuilt_still_dependent(q, loc, r, carry_mark);
                    return Ok(r);
                }
                // `T::template X<args>` ([temp.names]/5): the member
                // template of the substituted class, diagnosed at `X`.
                // A non-class qualifier is diagnosed at the `T` (§5.8).
                let nns_loc = self.written(WrittenKey::Nns(nns), loc);
                let type_loc = self.written(WrittenKey::Type(q), loc);
                let qual_nns_loc = self
                    .sema
                    .last_written_before(WrittenKey::Nns(nns), type_loc)
                    .unwrap_or(nns_loc);
                let nns_head = self.nns_component_head(nns, qual_nns_loc);
                let nns_place = self.sema.pattern_qualifier_performer(
                    kiln_ast::written_refs::PatternNode::Type(q.without_quals(), type_loc),
                    nns_head,
                    type_loc,
                );
                let Ok(ctx) = self.nns_context_with_place(n, nns_loc, nns_place) else {
                    if self.sema.inst.stack.is_sfinae() && self.pack.found.is_none() {
                        if !as_nns || self.has_spec_type_node(q, type_loc) {
                            self.note_spec_type(q, type_loc, None, None, Some(n), None);
                        } else {
                            self.note_failed_nns(type_loc, Some(n));
                        }
                    }
                    return Err(SubstFail);
                };
                let loc = type_loc;
                self.dtor_template_name = no_kw;
                let trapped = self.sema.sfinae_errors();
                let saved_nns_entry = self.nns_qual_entry;
                if let Some(w) = self.sema.ast.written_refs.pattern_entry(
                    kiln_ast::written_refs::PatternNode::Type(q.without_quals(), type_loc),
                ) {
                    self.nns_qual_entry = match self.sema.ast.written_refs.get(w).qualifier.link() {
                        kiln_ast::written_refs::QualLink::Entry(e) => Some(e),
                        _ => Some(w),
                    };
                }
                let d_res = self.member_template_named_found(n, name, loc);
                self.nns_qual_entry = saved_nns_entry;
                let d = match d_res {
                    Ok(d) => d,
                    Err(found_decl) => {
                        if self.sema.inst.stack.is_sfinae() && self.pack.found.is_none() {
                            if !as_nns || self.has_spec_type_node(q, loc) {
                                self.note_spec_type(q, loc, None, found_decl, Some(n), None);
                            } else {
                                let pat_loc = self.pattern_loc(q, loc);
                                self.note_failed_nns_found(pat_loc, Some(n), found_decl);
                            }
                        }
                        return Err(SubstFail);
                    }
                };
                if !as_nns {
                    let saved_nns_entry = self.nns_qual_entry;
                    if let Some(w) = self.sema.ast.written_refs.pattern_entry(
                        kiln_ast::written_refs::PatternNode::Type(q.without_quals(), type_loc),
                    ) {
                        self.nns_qual_entry =
                            match self.sema.ast.written_refs.get(w).qualifier.link() {
                                kiln_ast::written_refs::QualLink::Entry(e) => Some(e),
                                _ => Some(w),
                            };
                    }
                    self.ctor_name_despite_keyword(n, name, true, loc);
                    self.nns_qual_entry = saved_nns_entry;
                }
                let failed = self.sema.sfinae_errors() > trapped;
                let shadow = self.sema.written_template_shadow(name, Some(ctx), d);
                // `T::template X<U>` names the member template `d` in this
                // specialization (spec/ast.md §18.9, WP-3731). As a
                // qualifier component its row is the qualifier entry's
                // (§18.9.4), so no type node is a miss there.
                if !as_nns || self.has_spec_type_node(q, loc) {
                    self.note_spec_type(q, loc, Some(d), shadow, Some(n), Some(ctx));
                    if failed {
                        self.note_spec_type_failure(q, loc);
                    }
                } else if failed {
                    let pat_loc = self.pattern_loc(q, loc);
                    if !self.guessed(pat_loc) {
                        self.sema.note_written_attempt_failure_at_loc(pat_loc);
                    }
                }
                let underlying = self.sema.template_name_for(d);
                let tn = self.sema.ast.types.template_name(TemplateName::Qualified {
                    nns: n,
                    template_kw: true,
                    underlying,
                });
                let v = self.sema.ast.types.args(args).to_vec();
                let Ok(TemplateIdRef::Type(t)) = self.sema.act_template_id(tn, &v, loc, loc) else {
                    if as_nns && !self.has_spec_type_node(q, loc) {
                        self.note_failed_nns(loc, Some(n));
                    }
                    return Err(SubstFail);
                };
                let named = match self.sema.ast.types.view(t.ty()) {
                    TypeView::Elaborated { nns: None, named, .. } => named,
                    _ => t,
                };
                Ok(self.sema.ast.types.elaborated(keyword, Some(n), named))
            }
            TypeView::PackIndexing { pattern, index, selected: None } => {
                let index = match index {
                    ExprOperand::Expr(e) => e,
                    ExprOperand::Profile(p) => {
                        self.sema.ast.types.profile_expr(p).ok_or(SubstFail)?
                    }
                };
                self.pack_indexing_type(pattern, index, loc)
            }
            TypeView::PackIndexing { selected: Some(s), .. } => self.ty(s, loc),
            // A pack expansion met outside a list being expanded (the
            // lists expand theirs in place, `expand_types`): its pattern
            // substituted with the substituted packs kept, the expansion
            // rebuilt for the list it ends up in to expand (clang's
            // `TransformPackExpansionType`, §7.2).
            TypeView::PackExpansion { pattern, num_expansions } => {
                let p = self.kept_pack_pattern(|s| s.ty(pattern, loc))?;
                Ok(self.sema.ast.types.pack_expansion(p, num_expansions))
            }
            // `const A` with `using A = T[3]`: [dcl.array]/6 pushes the
            // cv-qualifiers into the substituted element type (clang
            // `TransformQualifiedType` re-applying the qualifiers).
            TypeView::QualifiedArray { quals, base } => {
                let b = self.ty(base.into(), loc)?;
                Ok(self.sema.ast.types.qualify(b, quals))
            }
            // clang `TransformDependentBitIntType`: the width is
            // substituted and the type rebuilt (`BuildBitIntType`; its
            // errors at the type's start, clang: the `_BitInt` keyword).
            TypeView::DependentBitInt { signed, width } => {
                let w = match width {
                    ExprOperand::Expr(e) => e,
                    ExprOperand::Profile(p) => {
                        self.sema.ast.types.profile_expr(p).ok_or(SubstFail)?
                    }
                };
                let w = self.constant_operand(w)?;
                let at = self.type_begin.unwrap_or(loc);
                let t = self.sema.build_bit_int_type(!signed, w, at);
                if self.sema.is_error_type(t) {
                    return Err(SubstFail);
                }
                Ok(t)
            }
            // clang `TransformBuiltinType`, `TransformBitIntType`: nothing
            // to substitute (of these, only the builtin dependent type is
            // dependent, and it is kept, as clang keeps `DependentTy`).
            TypeView::Builtin(_) | TypeView::BitInt { .. } => Ok(q),
            // clang `TransformQualifiedType`: the base is substituted and
            // the extended qualifiers kept. A base substituted into a
            // different space is clang `RebuildQualifiedType`'s
            // "conflicting address space qualifiers" at the base as
            // written, a deduction failure in SFINAE (WP-1914).
            TypeView::ExtQual { base, word } => {
                let b = self.ty(base, loc)?;
                let space = kiln_ast::types::AddrSpace(word);
                let old = self.sema.ast.types.addr_space(b);
                if old != kiln_ast::types::AddrSpace::DEFAULT
                    && old != space
                    && !self.sema.is_error_type(b)
                {
                    self.addr_space_mismatch(q, base, word, b, loc);
                    return Err(SubstFail);
                }
                Ok(self.sema.ast.types.with_addr_space(b, space))
            }
            TypeView::Invalid => {
                unreachable!(
                    "an invalid type node carries no dependence flags (`ty` returns first)"
                )
            }
        }
    }

    /// Template type parameter `(depth, index)` (§5.3): its argument as
    /// `SubstTemplateTypeParmType` sugar, or itself when retained.
    fn type_parm(
        &mut self,
        q: QualType,
        decl: Option<DeclId>,
        depth: u16,
        index: u16,
        loc: Loc,
    ) -> SubstResult<QualType> {
        match self.lookup(depth, index) {
            ArgLookup::Arg(a) => {
                if self.pack.keep
                    && self.pack_index.is_none()
                    && let ArgView::Pack(l) = a.view()
                {
                    // Rebuilding a partially substituted expansion (§7.2).
                    let n = self.sema.ast.types.args(l).len();
                    self.sweep_kept(n, |s| s.parm_pack_name(decl), loc)?;
                    let assoc = self.assoc(depth).ok_or(SubstFail)?;
                    let p = self.sema.ast.types.subst_template_type_parm_pack(
                        assoc,
                        u32::from(index),
                        l,
                    );
                    return Ok(QualType::new(p.ty(), q.quals_bits() | p.quals_bits()));
                }
                let a = self.element(a, decl, loc)?;
                let ArgView::Type(t) = a.view() else { return Err(SubstFail) };
                let Some(assoc) = self.assoc(depth).filter(|_| !self.final_subst) else {
                    return Ok(t);
                };
                // A pack element that is itself an expansion (`Ts` = <`Us...`>,
                // an alias template guide's) stays visibly one (WP-134).
                if self.pack_index.is_some()
                    && matches!(self.sema.ast.types.view(t.ty()), TypeView::PackExpansion { .. })
                {
                    return Ok(t);
                }
                Ok(self.sema.ast.types.subst_template_type_parm(
                    t,
                    assoc,
                    u32::from(index),
                    self.pack_index,
                ))
            }
            ArgLookup::Retain(d) if d == depth => Ok(q),
            // A parameter of a member template redeclared one level
            // shallower ([temp.mem]; §4.6): its new declaration.
            ArgLookup::Retain(d) => {
                if let Some(p) = decl
                    && let Ok(np) = self.find_instantiated_decl(p, loc)
                    && np != p
                    && let Some(t) = self.sema.ast.decls.get(np).ty()
                {
                    return Ok(QualType::new(t.ty(), q.quals_bits() | t.quals_bits()));
                }
                let pack =
                    matches!(
                        self.sema.ast.types.view(q.ty()),
                        TypeView::CanonTemplateTypeParm { pack: true, .. }
                    ) || decl.and_then(|p| self.sema.ast.template_parm(p)).is_some_and(|i| i.pack);
                let t = self.sema.ast.types.canon_template_type_parm(
                    u32::from(d),
                    u32::from(index),
                    pack,
                );
                Ok(QualType::new(t, q.quals_bits()))
            }
            ArgLookup::Missing => Err(SubstFail),
        }
    }

    /// The member template `name` of the context `n` names after
    /// substitution (`T::template X`, [temp.names]/5); diagnosed when
    /// there is none or it is not a template.
    pub(crate) fn member_template_named(
        &mut self,
        n: NnsId,
        name: kiln_source::symbol::Symbol,
        loc: Loc,
    ) -> SubstResult<DeclId> {
        self.member_template_named_dn_found(n, kiln_ast::names::DeclName::ident(name), loc)
            .map_err(|_| SubstFail)
    }

    pub(crate) fn member_template_named_found(
        &mut self,
        n: NnsId,
        name: kiln_source::symbol::Symbol,
        loc: Loc,
    ) -> Result<DeclId, Option<DeclId>> {
        self.member_template_named_dn_found(n, kiln_ast::names::DeclName::ident(name), loc)
    }

    /// [`Self::member_template_named`] for any name: `T::template
    /// operator-<double>` names an operator function template. On failure,
    /// returns `Err(Some(found))` when lookup reached a non-template
    /// declaration.
    pub(crate) fn member_template_named_dn_found(
        &mut self,
        n: NnsId,
        name: kiln_ast::names::DeclName,
        loc: Loc,
    ) -> Result<DeclId, Option<DeclId>> {
        let no_kw = std::mem::take(&mut self.dtor_template_name);
        let Ok(ctx) = self.nns_context(n, loc) else { return Err(None) };
        let found = self.sema.lookup_qualified_dn(ctx, name, LookupKind::Ordinary);
        // A probe re-running the lookup above: it must not count as a
        // second bound lookup of the substitution attempt.
        self.sema.suspend_attempt_lookup_count(true);
        let same_injected = name
            .as_ident()
            .is_some_and(|id| self.sema.ambiguous_injected_class_in(id, Some(ctx)).is_some());
        self.sema.suspend_attempt_lookup_count(false);
        if !same_injected && self.sema.diagnose_member_ambiguity(&found, name, loc) {
            return Err(None);
        }
        let Some(&d) = found.decls.first() else {
            let d = self
                .sema
                .diag(DiagId::sema_no_member, loc)
                .arg(self.sema.decl_name_str(name))
                .arg(self.ctx_arg(ctx));
            self.sema.emit(d);
            return Err(None);
        };
        // An overload set that has a function template besides
        // non-template overloads names a template ([temp.names]/3): the
        // template-id is resolved over the whole set (reflect-cpp's
        // `Literal::contains(const std::string&)` beside
        // `template <StringLiteral> contains()`).
        // An injected-class-name followed by `<` names its class template
        // ([temp.local]/1): `d.template D<T>::template B<T>::f()` with `B`
        // found as the injected-class-name of the base `B<int>`, and
        // `A<T>::template A<T>::type` (CWG1835, WP-1466).
        let t = found.decls.iter().find_map(|&x| self.sema.template_of(x)).or_else(|| {
            found.decls.iter().find_map(|&x| {
                (self.sema.kind_of(x) == DeclKind::CXXRecord)
                    .then(|| self.sema.injected_template_of(x))
                    .flatten()
            })
        });
        if let Some(t) = t {
            // [class.access]/4: a member class or alias template is
            // checked now (a SFINAE failure in a deduction); a function
            // template by overload resolution.
            if matches!(self.sema.kind_of(t), DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate)
            {
                self.sema.check_found_access(&found, loc);
            }
            return Ok(t);
        }
        let at = self.sema.ast.decls.get(d).loc();
        let note = self.sema.diag(DiagId::note_declared_non_template, at);
        let id = if no_kw {
            DiagId::sema_does_not_refer_to_template
        } else {
            DiagId::sema_template_kw_refers_to_non_template
        };
        let diag = self.sema.diag(id, loc).arg(self.sema.decl_name_str(name)).with_note(note);
        self.sema.emit(diag);
        Err(found.found.first().copied().or(Some(d)))
    }

    /// [class.qual]/2: in `typename C::C` and `typename C::template
    /// C<args>` (not followed by `::`) the name `C`, looked up in the
    /// class `C` that `n` names, is its injected-class-name and so names
    /// the constructor, not the type or the template. clang's
    /// `ext_out_of_line_qualified_id_type_names_constructor`: a warning
    /// that takes the type or the template, and a substitution failure in
    /// a SFINAE context (`typename L::template mapping<E>` in a
    /// requires-expression is not satisfied for `L = mapping<E>`).
    fn ctor_name_despite_keyword(
        &mut self,
        n: NnsId,
        name: kiln_source::symbol::Symbol,
        template: bool,
        loc: Loc,
    ) {
        let Ok(ctx) = self.nns_context(n, loc) else { return };
        if self.sema.kind_of(ctx) != DeclKind::CXXRecord {
            return;
        }
        let spelled = crate::decl::sym_str(self.sema, name);
        if self.sema.decl_name(ctx) != spelled {
            return;
        }
        let which = u8::from(!template);
        let d = self
            .sema
            .diag(DiagId::sema_qualified_ctor_name_despite_keyword, loc)
            .arg(spelled)
            .arg(which)
            .arg(u8::from(template));
        self.sema.emit(d);
    }

    /// A context for diagnostics: `'X<int>'` or `namespace 'n'`.
    /// clang `isEnableIf` + `CheckTypenameType`: `typename
    /// enable_if<C, T>::type` names no type. `written` is the qualifier
    /// as written, `n` as substituted. With a condition that is not a
    /// literal (after substitution) the conjunct that failed is named at
    /// its location; otherwise the `enable_if` is, at its first argument
    /// as written (spec/sema-templates.md §5.7.1).
    fn enable_if_failure(
        &mut self,
        written: NnsId,
        n: NnsId,
        name: kiln_source::symbol::Symbol,
        ctx: DeclId,
    ) -> Option<kiln_diag::Diag> {
        if crate::decl::sym_str(self.sema, name) != "type" {
            return None;
        }
        let first_arg = |s: &Self, nns| {
            let kiln_ast::types::Nns::Type { ty, .. } = s.sema.ast.types.nns_view(nns) else {
                return None;
            };
            let TypeView::TemplateSpecialization { name, args, .. } =
                s.sema.ast.types.view(ty.ty())
            else {
                return None;
            };
            Some((name, s.sema.ast.types.args(args).first().copied()?))
        };
        let (tname, arg) = first_arg(self, n)?;
        let tmpl = self.sema.ast.types.template_decl(tname)?;
        if self.sema.kind_of(tmpl) != DeclKind::ClassTemplate
            || self.sema.decl_name(tmpl) != "enable_if"
        {
            return None;
        }
        let cond = match arg.view() {
            ArgView::Expr { expr, .. } => {
                let k = self.sema.ast.exprs.get(self.sema.ignore_paren_casts(expr)).kind();
                (k != kiln_ast::expr::ExprKind::CXXBoolLiteralExpr).then_some(expr)
            }
            _ => None,
        };
        if let Some(c) = cond {
            let failed = self.sema.failed_condition(c);
            let at = self.sema.begin_loc(failed);
            let text = self.sema.requirement_text(failed);
            return Some(
                self.sema
                    .diag(DiagId::sema_typename_nested_not_found_requirement, at)
                    .arg(text)
                    .range(self.sema.expr_range(failed)),
            );
        }
        let at = match first_arg(self, written).map(|(_, a)| a.view()) {
            Some(ArgView::Expr { expr, .. }) => self.sema.begin_loc(expr),
            _ => self.sema.ast.decls.get(ctx).loc(),
        };
        Some(
            self.sema
                .diag(DiagId::sema_typename_nested_not_found_enable_if, at)
                .arg(self.ctx_arg(ctx)),
        )
    }

    /// `class-key T::name` with `T` substituted to `ctx`
    /// ([dcl.type.elab]/1-3, clang `RebuildDependentNameType` with a tag
    /// keyword): a tag of `ctx` whose kind agrees with the class-key.
    fn dependent_tag_name(
        &mut self,
        q: QualType,
        keyword: kiln_ast::types::TagKeyword,
        (nns, name): (NnsId, kiln_source::symbol::Symbol),
        ctx: DeclId,
        loc: Loc,
    ) -> SubstResult<QualType> {
        use kiln_ast::types::TagKeyword as K;
        let found = self.sema.lookup_qualified(ctx, name, LookupKind::Tag);
        let Some(&d) = found.decls.first() else {
            self.note_spec_type(q, loc, None, None, Some(nns), None);
            let kind = match keyword {
                K::Union => 2u8,
                K::Class => 3,
                K::Enum => 4,
                _ => 0,
            };
            let d = self
                .sema
                .diag(DiagId::sema_not_tag_in_scope, loc)
                .arg(kind)
                .arg(crate::decl::sym_str(self.sema, name))
                .arg(self.ctx_arg(ctx));
            self.sema.emit(d);
            return Err(SubstFail);
        };
        if !self.sema.tag_matches(d, keyword) {
            let f = found.found.first().copied().or(Some(d));
            self.note_spec_type(q, loc, None, f, Some(nns), found.naming);
            // At the class-key, as clang (the name is `loc`).
            let kw = self.sema.tag_keyword_loc(loc);
            self.sema.diag_wrong_tag(crate::decl::sym_str(self.sema, name), kw, d);
            return Err(SubstFail);
        }
        self.sema.mark_type_referenced(d);
        let trapped = self.sema.sfinae_errors();
        self.sema.check_found_access(&found, loc);
        let access_failed = self.sema.sfinae_errors() > trapped;
        // What the elaborated name resolved to in this specialization
        // (spec/ast.md §18.9.4).
        let first = found.found.first().copied();
        self.note_spec_type(q, loc, Some(d), first, Some(nns), found.naming);
        if access_failed {
            self.note_spec_type_failure(q, loc);
        }
        let t = self.decl_type(d);
        Ok(self.sema.ast.types.elaborated(keyword, Some(nns), t))
    }

    pub(crate) fn ctx_arg(&self, ctx: DeclId) -> String {
        match self.sema.kind_of(ctx) {
            // Fully qualified, unsugared (clang: `'S::In'`, `'S::M<int>'`).
            DeclKind::CXXRecord | DeclKind::Enum => {
                format!("'{}'", self.sema.ty_canonical_str(self.sema.tag_type(ctx)))
            }
            _ => format!("'{}'", self.sema.decl_name(ctx)),
        }
    }
}
