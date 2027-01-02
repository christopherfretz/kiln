//! Freezing results into the `ConstStore`, thawing stored constants into
//! static memory, and resolving globals (namespace-scope variables and
//! string literals) on first use.

use kiln_ast::consts::{
    ByteImage, ByteRange, ConstValue, IntBits, NullKind, PtrBase, Reloc, Scalar, UnionMember,
    UnionPath,
};
use kiln_ast::decl::{DeclKind, VarEvalState};
use kiln_ast::expr::{ExprDeps, ExprKind};
use kiln_ast::strings::StringEncoding;
use kiln_ast::{Ast, ConstValueId, DeclId, ExprId, QualType, StringLitId};
use kiln_source::Loc;
use kiln_source::fx::FxHashSet;

use crate::compile::{GKind, GState, RetKind, is_local_var};
use crate::failure::{EvalFailure, FailKind, Note};
use crate::kbc::{addr_int_disp, is_addr_int};
use crate::mem::{Origin, Ptr, UNBACKED, flags, fn_ptr, synth_idx};
use crate::ty::{OTy, TyKind};
use crate::vm::{Counters, value_len};
use crate::{Oven, SemaBridge};

/// Cap on nested global initializations evaluated on demand (a deeper
/// chain reads the variable as unknown).
pub(crate) const MAX_NESTING: u32 = 512;

/// Reusable buffers of the freezer (no allocation per evaluation once
/// warm).
#[derive(Debug, Default)]
pub(crate) struct Scratch {
    bytes: Vec<u8>,
    cover: Vec<u8>,
    relocs: Vec<Reloc>,
    padding: Vec<ByteRange>,
    unions: Vec<UnionMember>,
}

impl Scratch {
    /// Heap bytes held (see `Oven::footprint`).
    pub(crate) fn footprint(&self) -> usize {
        self.bytes.capacity()
            + self.cover.capacity()
            + self.relocs.capacity() * size_of::<Reloc>()
            + self.padding.capacity() * size_of::<ByteRange>()
            + self.unions.capacity() * size_of::<UnionMember>()
    }
}

/// How a variable reads in constant expressions.
pub(crate) struct VarInfo {
    /// Usable in constant expressions ([expr.const]/4): constexpr, or a
    /// const-qualified integral or enumeration type.
    pub usable: bool,
    pub init: Option<ExprId>,
    pub state: VarEvalState,
    pub ty: QualType,
    pub is_const: bool,
    /// Not usable, but readable by a lax fold ([`crate::Oven::fold_rvalue`],
    /// clang `EvaluateAsRValue`): `const` non-volatile with an initializer
    /// (clang `findCompleteObject` only notes such a read).
    pub lax: bool,
    /// The initialization was settled as dynamic at the declaration
    /// ([`kiln_ast::decl::VarSpec::is_init_final`]): no read evaluates the
    /// initializer again.
    pub init_final: bool,
}

/// Whether variable `d` is declared `constexpr` (on any declaration).
fn is_constexpr_var(ast: &Ast, d: DeclId) -> bool {
    ast.redecls_of(d).any(|r| ast.decls.var(r).is_some_and(|v| v.spec.is_constexpr()))
}

pub(crate) fn var_info(ast: &Ast, d: DeclId) -> VarInfo {
    let mut info = VarInfo {
        usable: false,
        init: None,
        state: VarEvalState::NotEvaluated,
        ty: ast.decls.get(d).ty().unwrap_or(QualType::INT),
        is_const: false,
        lax: false,
        init_final: false,
    };
    // A template parameter object ([temp.param]/8): a `const` object
    // whose value is the template argument's.
    if ast.decls.get(d).kind() == DeclKind::TemplateParamObject {
        if let Some(cv) = ast.templates.param_object_value(d) {
            info.state = VarEvalState::Value(cv);
            info.usable = true;
            info.is_const = true;
        }
        return info;
    }
    // A parameter outside its call: never usable, whatever its type (its
    // value is the caller's; a default argument is not an initializer).
    if ast.decls.get(d).kind() == DeclKind::ParmVar {
        return info;
    }
    let mut constexpr = false;
    for r in ast.redecls_of(d) {
        if let Some(v) = ast.decls.var(r) {
            constexpr |= v.spec.is_constexpr();
            if info.init.is_none() && v.init.is_some() {
                info.init = v.init;
                // Also what the evaluation behind the variable's
                // static-initialization fact found (spec/ast.md §25.2): it
                // is not run a second time.
                info.state = ast.var_eval_state(r).unwrap_or(VarEvalState::NotEvaluated);
                info.init_final = v.spec.is_init_final();
                info.ty = ast.decls.get(r).ty().unwrap_or(info.ty);
            }
        }
    }
    let c = ast.types.canonical(info.ty);
    info.is_const = c.has_const_bit();
    let integral = ast.types.is_integral(c) || ast.types.as_enum(c).is_some();
    // Potentially-constant ([expr.const]/3): constexpr, a reference, or
    // const-qualified integral or enumeration type.
    info.usable = constexpr || ast.types.is_reference(c) || (info.is_const && integral);
    let q = ast.types.effective_quals(info.ty);
    // A namespace-scope array compound literal of `const` type is read
    // through its initializer (clang `handleLValueToRValueConversion`
    // evaluates the literal's initializer; a non-`const` one is not
    // constant; WP-466).
    // In C a literal of scalar, vector or class type is read the same
    // way whatever its qualifiers (C23 6.5.2.5p5: its initializer is
    // constant, and only a static initializer names it; `struct X x =
    // (struct X){1, 2};`, `v4si a[] = {(v4si){1, 2, 3, 4}};`), as clang
    // folds it; a non-`const` array literal's element stays unread there
    // too (`((int[]){1, 2})[1]`).
    if ast.decls.compound_literal_of(d).is_some() {
        let c_scalar = ast.lang_c && !ast.types.is_array(c);
        info.usable = (q.is_const() || c_scalar) && !q.is_volatile();
    }
    // [expr.const]/10.9: a volatile object is never read, even through a
    // glvalue whose type drops the qualifier (`const_cast`), so a volatile
    // variable's object is external (WP-948; clang `findCompleteObject`).
    if q.is_volatile() {
        info.usable = false;
    }
    info.lax = !info.usable
        && q.is_const()
        && !q.is_volatile()
        && (info.init.is_some() || matches!(info.state, VarEvalState::Value(_)));
    info
}

/// Whether a variable with no initializer yet (or mid-initialization) could
/// later become usable in a constant expression (or gain a constant array
/// bound for pointer arithmetic): `constexpr`, a reference, a non-`volatile`
/// `const`-qualified object (including `const`-element arrays and `const`
/// structs/unions), or an array of unknown bound (`extern int arr[];`, whose
/// bound becomes known at definition). Plain non-`const` known-bound globals
/// (`int g;`, `extern int g;`) never become constant and must not disable
/// memoisation across speculative trials (WP-4374).
#[inline]
fn may_become_constant(ast: &Ast, info: &VarInfo) -> bool {
    let q = ast.types.effective_quals(info.ty);
    info.usable
        || (!q.is_volatile() && (info.is_const || q.is_const()))
        || matches!(
            ast.types.canonical_view(info.ty),
            kiln_ast::types::TypeView::IncompleteArray(_)
        )
}

/// CWG 3135 ([dcl.struct.bind]/7, C++26): the holding variable `r` of a
/// tuple-like structured binding whose initializer (`get<i>`) is a
/// prvalue is an object of type `T_i`, whose object kiln keeps as the
/// lifetime-extended temporary `t` ([`Ast::holding_object`]): `t` is read
/// as `r` would be (usable only when `r` is `constexpr` or of `const`
/// integral or enumeration type, [expr.const.init]/5), its address is
/// that of `r` whether or not `r` is constant-initialized, and it is
/// constexpr-referenceable as `r` ([expr.const.init]/2). Returns `r`.
///
/// [`Ast::holding_object`]: kiln_ast::Ast::holding_object
pub(crate) fn holding_object(ast: &Ast, t: DeclId) -> Option<DeclId> {
    ast.holding_object(t)
}

/// The temporary that is holding variable `r`'s object under CWG 3135
/// ([`holding_object`]): the one its initializer materializes, if any,
/// together with its `MaterializeTemporaryExpr`.
pub(crate) fn holding_object_temp_mte(ast: &Ast, r: DeclId) -> Option<(DeclId, ExprId)> {
    let mut e = ast.decls.var(r)?.init?;
    loop {
        match ast.exprs.get(e).kind() {
            ExprKind::ExprWithCleanups | ExprKind::ConstantExpr => e = ast.exprs.operand(e),
            ExprKind::MaterializeTemporaryExpr => break,
            _ => return None,
        }
    }
    let t = ast.exprs.lifetime_extended_temporary(e)?;
    (holding_object(ast, t).map(|x| ast.first(x)) == Some(ast.first(r))).then_some((t, e))
}

/// The temporary that is holding variable `r`'s object under CWG 3135
/// ([`holding_object`]): the one its initializer materializes, if any.
pub(crate) fn holding_object_temp(ast: &Ast, r: DeclId) -> Option<DeclId> {
    holding_object_temp_mte(ast, r).map(|(t, _)| t)
}

/// Why a value cannot be frozen.
pub(crate) enum Freeze {
    Fault(FailKind),
    Notes(Vec<Note>),
}

/// The automatic variable (a non-`static`, non-`thread_local` local or a
/// parameter) whose object constant `v` points to or refers to, directly
/// or through a subobject or a constant object, if any: such a value is
/// a constant only within its variable's function (P2686R5
/// [expr.const.init]/2, "constexpr-referenceable"), so it is not
/// constexpr-representable elsewhere and has no constant form in IR.
/// A temporary whose lifetime an automatic variable extends is such an
/// object too; its `LifetimeExtendedTemporary` is returned (it lives in
/// the extending variable's function).
pub fn automatic_referent(ast: &Ast, v: ConstValueId) -> Option<DeclId> {
    // Each value is walked once: a value reached again gave `None` the
    // first time (else the walk had stopped), and a temporary's value
    // can point back into itself (`struct X { const X* p = this; }`
    // bound by a constexpr reference), so without the set two such
    // pointers make the walk exponential in `depth` (WP-1456).
    fn walk(
        ast: &Ast,
        v: ConstValueId,
        depth: u32,
        seen: &mut FxHashSet<ConstValueId>,
    ) -> Option<DeclId> {
        if depth > 64 || !seen.insert(v) {
            return None;
        }
        match ast.consts.scalar(v) {
            Some(Scalar::Pointer { base: PtrBase::Decl(d), .. }) => {
                let tls =
                    ast.decls.var(d).is_some_and(|x| x.spec.tls() != kiln_ast::decl::TlsKind::None);
                (is_local_var(ast, d) && !tls).then_some(d)
            }
            Some(Scalar::Pointer { base: PtrBase::Const(c), .. }) => walk(ast, c, depth + 1, seen),
            Some(Scalar::Pointer { base: PtrBase::Temporary(t), .. }) => {
                let l = ast.decls.lifetime_extended(t)?;
                if is_local_var(ast, l.extending) {
                    return Some(t);
                }
                walk(ast, ast.temporary_value(t)?, depth + 1, seen)
            }
            Some(_) => None,
            None => ast.consts.relocs(v).iter().find_map(|r| walk(ast, r.value, depth + 1, seen)),
        }
    }
    walk(ast, v, 0, &mut FxHashSet::default())
}

/// Result of [`Oven::check_global_init`].
enum CheckGlobal {
    /// Finished (with `true` if new reliance flag bits were added to the global).
    Done(bool),
    /// Bailed out due to nesting or an in-progress `RESOLVING` placeholder; retry later.
    Deferred,
}

impl Oven {
    /// A top-level evaluation with registers from `fb`: `object` is the
    /// variable initialized.
    pub(crate) fn eval_inner(
        &mut self,
        b: &mut dyn SemaBridge,
        e: ExprId,
        object: Option<DeclId>,
        fb: u32,
    ) -> Result<ConstValueId, EvalFailure> {
        self.run.object = object;
        let pre = object.and_then(|d| self.place_init_object(b, d));
        let r = self.eval_at(b, e, object, fb);
        if let Some(g) = pre {
            self.globals[g as usize].state = GState::Unresolved;
        }
        r
    }

    /// The object of non-local variable `d` while its initializer runs:
    /// its global, if unresolved, is resolved to its placeholder, and
    /// `Some` of the global the caller resets afterwards. The static
    /// space it takes counts in `static_bytes` (WP-663: the fast path of
    /// [`Oven::is_constant_initialized`] places it as well).
    pub(crate) fn place_init_object(&mut self, b: &mut dyn SemaBridge, d: DeclId) -> Option<u32> {
        let ast = b.ast();
        if is_local_var(ast, d) || ast.decls.var(d).is_none() {
            return None;
        }
        let g = self.global_index(ast, d);
        if self.globals[g as usize].state != GState::Unresolved {
            return None;
        }
        let q = ast.decls.get(d).ty().unwrap_or(QualType::INT);
        let ty = self.types.intern(b, q);
        let p = self.placeholder(g, ty, ast_first(b, d));
        self.globals[g as usize].state = GState::Resolved(p);
        Some(g)
    }

    /// Makes global `g`, the variable whose initializer the running thunk
    /// evaluates, designate that thunk's result object at `p` until
    /// [`Oven::unbind_object`] (`Op::BindObject`, WP-1100): during its own
    /// initialization a variable's name designates the object under
    /// construction ([basic.life]/1, [class.cdtor]; clang's
    /// `EvaluatingDecl`), so its initialized members can be read.
    pub(crate) fn bind_object(&mut self, g: u32, p: u64) {
        self.unbind_object();
        // Any provisional global already resolved in this evaluation (e.g.
        // inside a nested `unbound` initializer against `g`'s placeholder)
        // must re-resolve so it observes `g`'s bound object under construction.
        for &pg in &self.provisional {
            if pg != g && matches!(self.globals[pg as usize].state, GState::Resolved(_)) {
                self.globals[pg as usize].state = GState::Unresolved;
            }
        }
        for t in self.run.provisional_lets.drain() {
            self.lets.remove(&t);
        }
        for c in self.run.provisional_thawed.drain() {
            self.thawed.remove(&c);
        }
        let prev = std::mem::replace(&mut self.globals[g as usize].state, GState::Bound(p));
        self.bound_obj = Some((g, prev));
    }

    /// Ends the binding [`Oven::bind_object`] made, restoring the global's
    /// previous state: `(global, object)` of it, if any.
    pub(crate) fn unbind_object(&mut self) -> Option<(u32, u64)> {
        let (g, prev) = self.bound_obj.take()?;
        let st = &mut self.globals[g as usize].state;
        let GState::Bound(p) = *st else { return None };
        *st = prev;
        self.clear_bound_tainted();
        Some((g, p))
    }

    /// O(1) membership test for [`Oven::provisional`].
    #[inline]
    pub(crate) fn is_provisional(&self, g: u32) -> bool {
        !self.run.provisional_set.is_empty() && self.run.provisional_set.contains(&g)
    }

    /// Marks global `g` provisional in O(1), keeping [`Oven::provisional`]
    /// deduplicated in insertion order.
    #[inline]
    pub(crate) fn mark_provisional(&mut self, g: u32) {
        if self.run.provisional_set.insert(g) {
            self.provisional.push(g);
        }
    }

    /// Resets every provisional global back to `GState::Unresolved` and clears
    /// both [`Oven::provisional`] and its O(1) membership set.
    pub(crate) fn clear_provisional_globals(&mut self) {
        for g in self.provisional.drain(..) {
            self.globals[g as usize].state = GState::Unresolved;
        }
        self.run.provisional_set.clear();
        self.run.lax_refs.clear();
        self.run.has_provisional_const = false;
    }

    /// Invalidates static entries whose thawed bytes hold a pointer into a
    /// `GState::Bound` stack object.
    pub(crate) fn clear_bound_tainted(&mut self) {
        for g in self.run.bound_tainted.drain() {
            if matches!(self.globals[g as usize].state, GState::Resolved(_)) {
                self.globals[g as usize].state = GState::Unresolved;
            }
        }
        for t in self.run.bound_tainted_lets.drain() {
            self.lets.remove(&t);
        }
        for c in self.run.bound_tainted_thawed.drain() {
            self.thawed.remove(&c);
        }
    }

    /// Drops transient `lets` and `thawed` cache entries that observed an
    /// ephemeral pointer, and resets thaw-wave tracking at evaluation rest.
    pub(crate) fn clear_provisional_caches(&mut self) {
        self.clear_bound_tainted();
        for t in self.run.provisional_lets.drain() {
            self.lets.remove(&t);
        }
        for c in self.run.provisional_thawed.drain() {
            self.thawed.remove(&c);
        }
        self.run.thaw_depth = 0;
        self.run.thaw_ephemeral = false;
        self.run.thaw_bound = false;
        self.run.thaw_globals.clear();
        self.run.thaw_lets.clear();
        self.run.thaw_consts.clear();
    }

    /// Whether global `g` at address `p` is currently ephemeral (a `Bound`
    /// stack object, a `RESOLVING` placeholder, or a provisional global) and
    /// whether it carries a `Bound` stack pointer.
    #[inline]
    pub(crate) fn is_ephemeral_global(&self, g: u32, p: u64) -> (bool, bool) {
        match self.globals[g as usize].state {
            GState::Bound(_) => (true, true),
            GState::Unresolved => (true, false),
            GState::Resolved(_) => {
                let bound =
                    !self.run.bound_tainted.is_empty() && self.run.bound_tainted.contains(&g);
                let eph = bound
                    || self.is_provisional(g)
                    || (!self.run.nesting_provisional.is_empty()
                        && self.run.nesting_provisional.contains_key(&g))
                    || self
                        .mem
                        .alloc_any(Ptr::decode(p))
                        .is_some_and(|a| a.flags & flags::RESOLVING != 0);
                (eph, bound)
            }
        }
    }

    #[inline]
    fn note_thaw_ephemeral(&mut self, bound: bool) {
        if self.run.thaw_depth > 0 {
            self.run.thaw_ephemeral = true;
            if bound {
                self.run.thaw_bound = true;
            }
        }
    }

    #[inline]
    fn begin_thaw_wave(&mut self) {
        self.run.thaw_depth += 1;
    }

    fn end_thaw_wave(&mut self) {
        debug_assert!(self.run.thaw_depth > 0);
        self.run.thaw_depth -= 1;
        if self.run.thaw_depth != 0 {
            return;
        }
        let eph = std::mem::take(&mut self.run.thaw_ephemeral);
        let bound = std::mem::take(&mut self.run.thaw_bound);
        if eph {
            if bound {
                self.run.impure += 1;
            }
            let mut globals = std::mem::take(&mut self.run.thaw_globals);
            for g in globals.drain(..) {
                self.mark_provisional(g);
                if bound {
                    self.run.bound_tainted.insert(g);
                }
            }
            self.run.thaw_globals = globals;
            for t in self.run.thaw_lets.drain(..) {
                self.run.provisional_lets.insert(t);
                if bound {
                    self.run.bound_tainted_lets.insert(t);
                }
            }
            for c in self.run.thaw_consts.drain(..) {
                self.run.provisional_thawed.insert(c);
                if bound {
                    self.run.bound_tainted_thawed.insert(c);
                }
            }
        } else {
            for g in self.run.thaw_globals.drain(..) {
                if (self.run.provisional_set.is_empty() || !self.run.provisional_set.contains(&g))
                    && !self.run.nesting_provisional.contains_key(&g)
                {
                    self.globals[g as usize].slot = 0;
                }
            }
            self.run.thaw_lets.clear();
            self.run.thaw_consts.clear();
        }
    }

    /// Runs `f`, a separate evaluation started while another one's
    /// variable may be bound to its object under construction: that
    /// binding is lifted for `f` (another initializer naming the variable
    /// reads its placeholder, as clang reads the variable outside its
    /// lifetime) and made again after it.
    pub(crate) fn unbound<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let outer = self.unbind_object();
        let r = f(self);
        if let Some((g, p)) = outer {
            self.bind_object(g, p);
        }
        r
    }

    /// The static storage of global `g` while its initializer runs (reused
    /// by later evaluations of the same variable).
    fn placeholder(&mut self, g: u32, ty: OTy, d: DeclId) -> u64 {
        let info = *self.types.info(ty);
        let fl = flags::CONST
            | flags::RESOLVING
            | if info.has_union { flags::HAS_UNION } else { 0 }
            | if info.has_const { flags::CONST_SUB } else { 0 };
        let slot = self.globals[g as usize].slot;
        if slot != 0 {
            let p = Ptr::decode(slot);
            let a = self.mem.alloc_of_mut(p);
            if u64::from(a.size) == info.size && a.ty == ty {
                a.flags = fl;
                a.origin = Origin::Global(d);
                a.frame = 0;
                let (base, size) = (u64::from(a.base), info.size);
                self.mem.stat.set_init(base, size, false);
                self.mem.stat.set_ptr(base, size, false);
                return slot;
            }
        }
        let p = self.mem.alloc_static(ty, info.size, fl, Origin::Global(d));
        self.globals[g as usize].slot = p;
        p
    }

    /// Compiles and runs `e` with its frame at `fb` and freezes the result.
    pub(crate) fn eval_at(
        &mut self,
        b: &mut dyn SemaBridge,
        e: ExprId,
        object: Option<DeclId>,
        fb: u32,
    ) -> Result<ConstValueId, EvalFailure> {
        let void_ok = std::mem::take(&mut self.void_next);
        let addr = std::mem::take(&mut self.addr_next);
        let unchecked = std::mem::take(&mut self.unchecked_next);
        let deps = b.ast().exprs.get(e).deps();
        if deps.intersects(ExprDeps::TYPE.with(ExprDeps::VALUE)) && !deps.contains(ExprDeps::ERROR)
        {
            // A value-dependent expression ([temp.dep.constexpr]) has no
            // value until its template is instantiated: sema folds some in
            // a template definition, and the evaluation fails without a
            // note (clang never evaluates one: its evaluator asserts that a
            // valid expression is not value-dependent). The Oven compiles
            // no template pattern from here on (spec/oven.md "Evaluation
            // entry points"); an erroneous expression still fails as one.
            return Err(EvalFailure::silent(FailKind::NotConstant));
        }
        let f = self.compile_thunk(b, e, object, addr);
        self.let_pending.clear();
        let run = self.exec(b, f, fb);
        // The variable's name designated its result object while the
        // initializer ran (`Op::BindObject`); from here on, its
        // placeholder again.
        self.unbind_object();
        run?;
        let v = self.regs[fb as usize];
        // clang's `CheckConstantExpression` location: the variable for an
        // initializer (`EvaluateAsInitializer`), else the expression.
        let loc = match object {
            Some(d) => b.ast().decls.get(d).loc(),
            None => expr_loc(b.ast(), e),
        };
        let r = match self.funcs[f as usize].ret {
            // A `void` immediate invocation ([expr.const]/16): `true`
            // stands for its value, as for [`Self::eval_call`]; consumers
            // of a `void` `ConstantExpr` never read it (spec/oven.md
            // "Nested immediate invocations").
            RetKind::Void if void_ok => {
                let ty = self.types.intern(b, QualType::BOOL);
                self.freeze_scalar(b, ty, 1, loc)
            }
            RetKind::Void => {
                Err(Freeze::Notes(vec![Note::new(loc, "expression of type 'void' has no value")]))
            }
            RetKind::Scalar(ty) => self.freeze_scalar(b, ty, v, loc),
            // A wide `_BitInt` result is a scalar in the store (`IntBits`),
            // so that a fold reads it as an integer (WP-465).
            RetKind::Sret(ty) if self.types.wide(ty).is_some() => {
                self.freeze_object(b, v as u64, loc)
            }
            RetKind::Sret(ty) => self.freeze_aggregate(b, ty, v as u64, loc),
        };
        // [expr.const]/5.20: every allocation is deallocated within the
        // evaluation (checked after the result, as clang). Codegen's folds
        // outside a constant context only note it
        // ([`crate::Oven::set_fold_leaks`]).
        let leaks_ok = self.fold_leaks && self.run.is_fold() && !self.run.const_context;
        let r = r.and_then(|cv| match self.leak_notes(b) {
            Some(n) if !leaks_ok => Err(Freeze::Notes(n)),
            Some(_) => {
                self.run.rejected |= crate::FoldFlags::FOLD_EXTENSION;
                Ok(cv)
            }
            None => Ok(cv),
        });
        let cv = r.map_err(|f| match f {
            Freeze::Fault(k) => EvalFailure::silent(k),
            Freeze::Notes(n) if self.run.silent || unchecked => {
                drop(n);
                EvalFailure::silent(FailKind::NotConstant)
            }
            Freeze::Notes(notes) => EvalFailure { kind: FailKind::NotConstant, notes },
        })?;
        // [dcl.constexpr]/6: a `constexpr` variable has constant
        // destruction ([expr.const]/7), checked on the object just built.
        if let (Some(d), RetKind::Sret(ty)) = (object, self.funcs[f as usize].ret)
            && !self.run.silent
            && b.ast().decls.var(d).is_some_and(|x| x.spec.is_constexpr())
            && let Some(df) = self.compile_destroy(b, d, ty)
        {
            self.regs[fb as usize] = v;
            self.exec(b, df, fb)
                .map_err(|e| EvalFailure { kind: FailKind::Destruction, notes: e.notes })?;
        }
        self.freeze_lets(b, loc)?;
        Ok(cv)
    }

    /// Runs the message job of [`Oven::evaluate_chars`] with its frame at
    /// `fb`: the characters are left in `msg_chars`; the value is the
    /// size.
    pub(crate) fn eval_chars(
        &mut self,
        b: &mut dyn SemaBridge,
        size: ExprId,
        data: ExprId,
        fb: u32,
    ) -> Result<ConstValueId, EvalFailure> {
        self.run.object = None;
        self.msg_chars.clear();
        let f = self.compile_chars(b, size, data);
        self.let_pending.clear();
        self.exec(b, f, fb)?;
        let v = self.regs[fb as usize];
        let loc = expr_loc(b.ast(), size);
        let RetKind::Scalar(ty) = self.funcs[f as usize].ret else {
            return Err(EvalFailure::silent(FailKind::NotConstant));
        };
        self.freeze_scalar(b, ty, v, loc).map_err(|f| match f {
            Freeze::Fault(k) => EvalFailure::silent(k),
            Freeze::Notes(notes) => EvalFailure { kind: FailKind::NotConstant, notes },
        })
    }

    /// Runs the job of [`Oven::fold_object_size`] with its frame at `fb`:
    /// the size, a `size_t`.
    pub(crate) fn eval_object_size(
        &mut self,
        b: &mut dyn SemaBridge,
        p: ExprId,
        ty: u32,
        fb: u32,
    ) -> Result<ConstValueId, EvalFailure> {
        self.run.object = None;
        let f = self.compile_object_size(b, p, ty);
        self.let_pending.clear();
        self.exec(b, f, fb)?;
        let v = self.regs[fb as usize];
        let RetKind::Scalar(rt) = self.funcs[f as usize].ret else {
            return Err(EvalFailure::silent(FailKind::NotConstant));
        };
        let loc = expr_loc(b.ast(), p);
        self.freeze_scalar(b, rt, v, loc).map_err(|_| EvalFailure::silent(FailKind::NotConstant))
    }

    /// Runs the job of [`Oven::evaluate_with_params`] with its frame at
    /// `fb`: the condition's value.
    pub(crate) fn eval_subst(
        &mut self,
        b: &mut dyn SemaBridge,
        cond: Option<ExprId>,
        at: ExprId,
        fb: u32,
    ) -> Result<ConstValueId, EvalFailure> {
        self.run.object = None;
        let binds = std::mem::take(&mut self.subst_binds);
        let f = self.compile_subst(b, cond, &binds);
        self.subst_binds = binds;
        self.let_pending.clear();
        self.exec(b, f, fb)?;
        let v = self.regs[fb as usize];
        let RetKind::Scalar(ty) = self.funcs[f as usize].ret else {
            return Err(EvalFailure::silent(FailKind::NotConstant));
        };
        let loc = expr_loc(b.ast(), at);
        let r = self.freeze_scalar(b, ty, v, loc).map_err(|f| match f {
            Freeze::Fault(k) => EvalFailure::silent(k),
            Freeze::Notes(notes) => EvalFailure { kind: FailKind::NotConstant, notes },
        });
        match self.leak_notes(b) {
            None => r,
            Some(_) => Err(EvalFailure::silent(FailKind::NotConstant)),
        }
    }

    /// Evaluates a stub compiled by [`Oven::compile_with_int`] with its
    /// integer parameter set to `val`.
    pub(crate) fn eval_with_int(
        &mut self,
        b: &mut dyn SemaBridge,
        func: u32,
        cond: ExprId,
        val: u128,
        fb: u32,
    ) -> Result<ConstValueId, EvalFailure> {
        self.run.object = None;
        let need = fb as usize + self.funcs[func as usize].nregs as usize + 1;
        self.grow_regs(need);
        self.regs[fb as usize] = val;
        self.let_pending.clear();
        self.exec(b, func, fb)?;
        let v = self.regs[fb as usize];
        let RetKind::Scalar(ty) = self.funcs[func as usize].ret else {
            return Err(EvalFailure::silent(FailKind::NotConstant));
        };
        let loc = expr_loc(b.ast(), cond);
        let r = self.freeze_scalar(b, ty, v, loc).map_err(|f| match f {
            Freeze::Fault(k) => EvalFailure::silent(k),
            Freeze::Notes(notes) => EvalFailure { kind: FailKind::NotConstant, notes },
        });
        match self.leak_notes(b) {
            None => r,
            Some(notes) => Err(EvalFailure { kind: FailKind::NotConstant, notes }),
        }
    }

    /// Runs a call of function `f` without arguments at `at`
    /// ([`crate::Oven::evaluate_call`]): its result, frozen.
    pub(crate) fn eval_call(
        &mut self,
        b: &mut dyn SemaBridge,
        f: DeclId,
        at: Loc,
        fb: u32,
    ) -> Result<ConstValueId, EvalFailure> {
        self.run.object = None;
        let Some(stub) = self.compile_call(b, f, at, false) else {
            return Err(EvalFailure::silent(FailKind::NotConstant));
        };
        self.let_pending.clear();
        self.exec(b, stub, fb)?;
        // A `void` call has no value: `true` stands for it.
        let (ty, v) = match self.funcs[stub as usize].ret {
            RetKind::Scalar(ty) => (ty, self.regs[fb as usize]),
            _ => (self.types.intern(b, QualType::BOOL), 1),
        };
        let r = self.freeze_scalar(b, ty, v, at).map_err(|f| match f {
            Freeze::Fault(k) => EvalFailure::silent(k),
            Freeze::Notes(notes) => EvalFailure { kind: FailKind::NotConstant, notes },
        });
        match self.leak_notes(b) {
            None => r,
            Some(_) => Err(EvalFailure::silent(FailKind::NotConstant)),
        }
    }

    /// Runs the destruction of variable `d` (`Oven::has_constant_destruction`):
    /// whether it succeeds without leaking.
    pub(crate) fn destroy_var(
        &mut self,
        b: &mut dyn SemaBridge,
        d: DeclId,
        value: Option<ConstValueId>,
    ) -> bool {
        let ast = b.ast();
        let Some(q) = ast.decls.get(d).ty() else { return false };
        let is_const = ast.types.effective_quals(q).is_const();
        let ty = self.types.intern(b, q);
        let Some(df) = self.compile_destroy(b, d, ty) else { return true };
        let size = self.types.size(ty);
        let p = if is_const {
            // Its lifetime is treated as begun in the evaluation, except
            // for `mutable` members (clang `lifetimeStartedInEvaluation`).
            // A writable static object (`Origin::Global` is read-only).
            let fl = self.static_flags(ty);
            let p = self.mem.alloc_static(ty, size, fl, Origin::Var(d));
            if let Some(cv) = value {
                self.thaw_into(b, cv, p, 1);
            }
            p
        } else {
            self.external(b, ty, d)
        };
        self.regs[0] = u128::from(p);
        let prev = self.run.destroying_var;
        self.run.destroying_var = true;
        let ok = self.exec(b, df, 0).is_ok() && self.leak_notes(b).is_none();
        self.run.destroying_var = prev;
        self.mem.free_static(p, &self.types);
        ok
    }

    /// Whether static temporary `t` is extended by the variable being
    /// initialized.
    fn extends_object(&self, ast: &Ast, t: DeclId) -> bool {
        let Some(l) = ast.decls.lifetime_extended(t) else { return false };
        self.run.object.is_some_and(|o| ast.first(o) == ast.first(l.extending))
    }

    /// clang `CheckLValueConstantExpression`: a lifetime-extended
    /// temporary whose type is destructed ([basic.life]/1, a non-trivial
    /// destructor of the type, an element or a member) cannot be part of
    /// a constant result: the destruction would have to run at program
    /// exit ([class.temporary]/6, [expr.const]/14). clang's
    /// `note_constexpr_unsupported_temporary_nontrivial_dtor`, at the
    /// `MaterializeTemporaryExpr`.
    fn check_let_destruction(&self, b: &mut dyn SemaBridge, t: DeclId) -> Result<(), Freeze> {
        let ast = b.ast();
        let mte = let_mte(ast, t);
        let ty = mte.map(|e| ast.exprs.get(e).ty()).or_else(|| ast.decls.get(t).ty());
        let Some(ty) = ty.filter(|&q| ast.needs_destruction(q)) else { return Ok(()) };
        if self.run.silent {
            return Err(Freeze::Fault(FailKind::NotConstant));
        }
        let loc = mte.map_or_else(|| ast.decls.get(t).loc(), |e| ast.exprs.get(e).loc());
        Err(Freeze::Notes(vec![Note::new(
            loc,
            format!(
                "non-trivial destruction of lifetime-extended temporary with type '{}' used in \
                 the result of a constant expression is not yet supported", // kiln-gap: GAP-170
                Self::type_name(ast, ty)
            ),
        )]))
    }

    /// Freezes the static temporaries the result points to (and those
    /// their values point to) into their `LetData.value`s.
    fn freeze_lets(&mut self, b: &mut dyn SemaBridge, loc: Loc) -> Result<(), EvalFailure> {
        let mut i = 0;
        let mut out = Vec::new();
        while i < self.let_pending.len() {
            let (t, p) = self.let_pending[i];
            i += 1;
            let r = self.freeze_object(b, p, loc).map_err(|f| match f {
                Freeze::Fault(k) => EvalFailure::silent(k),
                Freeze::Notes(notes) => EvalFailure { kind: FailKind::NotConstant, notes },
            })?;
            out.push((t, r));
        }
        self.let_pending.clear();
        // The variable is not constant-initialized: the temporary gets its
        // value outside a constant context.
        if self.is_noted(self.current_rejected()) {
            return Ok(());
        }
        for (t, v) in out {
            // A lax evaluation's value is not a constant one: a holding
            // variable's object (CWG 3135) is read through it only once
            // its variable is constant-initialized (`refold_var_init` of
            // a `const int` binding whose `get` reads a non-constexpr
            // object, WP-1796).
            if self.run.lax && holding_object(b.ast(), t).is_some() {
                continue;
            }
            b.set_temporary_value(t, v);
            if self.lets.get(&t).is_some_and(|&p| {
                self.mem.alloc_any(Ptr::decode(p)).is_some_and(|a| a.flags & flags::EXTERNAL != 0)
            }) {
                self.lets.remove(&t);
            }
        }
        Ok(())
    }

    /// The value of the complete object at `p`.
    pub(crate) fn freeze_object(
        &mut self,
        b: &mut dyn SemaBridge,
        p: u64,
        loc: Loc,
    ) -> Result<ConstValueId, Freeze> {
        let Some(a) = self.alloc_any(Ptr::decode(p)).copied() else {
            return Err(Freeze::Fault(FailKind::NotConstant));
        };
        if self.types.wide(a.ty).is_some() {
            return self.freeze_wide(b, p, a.ty, loc);
        }
        if self.types.is_aggregate(a.ty) {
            return self.freeze_aggregate(b, a.ty, p, loc);
        }
        let Ok(v) = self.load(p, a.ty, crate::kbc::ak::READ) else {
            return Err(self.uninit(b, None, a.ty, loc));
        };
        self.freeze_scalar(b, a.ty, v, loc)
    }

    /// The value of the wide `_BitInt` object of type `ty` (wider than
    /// 128 bits) at `p`: a scalar in the store (`IntBits`).
    pub(crate) fn freeze_wide(
        &mut self,
        b: &mut dyn SemaBridge,
        p: u64,
        ty: OTy,
        loc: Loc,
    ) -> Result<ConstValueId, Freeze> {
        let Some((width, signed)) = self.types.wide(ty) else {
            return Err(Freeze::Fault(FailKind::NotConstant));
        };
        let Ok(mut w) = self.wide_load(p, ty, crate::kbc::ak::READ) else {
            return Err(self.uninit(b, None, ty, loc));
        };
        crate::bigint::canon(&mut w, width, false);
        w.truncate(IntBits::words_for(width));
        let Some(bits) = IntBits::from_words(width, &w) else {
            return Err(Freeze::Fault(FailKind::NotConstant));
        };
        let s = Scalar::Int { ty: self.types.info(ty).q, signed, bits };
        b.consts().push_scalar(s).map_err(|_| Freeze::Fault(FailKind::MemoryLimit))
    }

    /// clang's `note_constexpr_memory_leak` for the allocations of the
    /// running context still live: the first made, and how many others.
    pub(crate) fn leak_notes(&self, b: &dyn SemaBridge) -> Option<Vec<Note>> {
        if self.mem.heap_count == 0 {
            return None;
        }
        let mut first: Option<(u32, ExprId)> = None;
        let mut n = 0u64;
        for (_, a) in self.mem.heap_live_of(self.mem.ctx) {
            if let Origin::Heap(e, k) = a.origin {
                n += 1;
                if first.is_none_or(|(f, _)| k < f) {
                    first = Some((k, e));
                }
            }
        }
        let (_, e) = first?;
        if self.run.silent {
            return Some(Vec::new());
        }
        let others = match n - 1 {
            0 => String::new(),
            1 => " (along with 1 other memory leak)".into(),
            k => format!(" (along with {k} other memory leaks)"),
        };
        let loc = b.ast().exprs.get(e).loc();
        Some(vec![Note::new(loc, format!("allocation performed here was not deallocated{others}"))])
    }

    pub(crate) fn freeze_scalar(
        &mut self,
        b: &mut dyn SemaBridge,
        ty: OTy,
        v: u128,
        loc: Loc,
    ) -> Result<ConstValueId, Freeze> {
        if let TyKind::MemPtr { .. } = self.types.kind(ty) {
            if let Some(m) = self.mp.get(v).filter(|e| e.func).map(|e| e.member) {
                self.check_not_immediate(b, m, false, loc)?;
            }
            return self.mp_freeze(b, ty, v).map_err(|_| Freeze::Fault(FailKind::MemoryLimit));
        }
        let s = self.scalar_of(b, ty, v, loc)?;
        b.consts().push_scalar(s).map_err(|_| Freeze::Fault(FailKind::MemoryLimit))
    }

    /// The store form of a scalar of type `ty` with register value `v`.
    fn scalar_of(
        &mut self,
        b: &mut dyn SemaBridge,
        ty: OTy,
        v: u128,
        loc: Loc,
    ) -> Result<Scalar<'static>, Freeze> {
        let info = *self.types.info(ty);
        Ok(match info.kind {
            TyKind::Bool => Scalar::Bool { ty: info.q, value: v != 0 },
            // An address an integer holds (`cce::ADDR_INT`).
            TyKind::Int { width, signed } if width <= 64 && is_addr_int(v) => {
                self.addr_int_of(b, info.q, ty, (width, signed), v as u64, addr_int_disp(v), loc)?
            }
            TyKind::Int { width, signed } => {
                let w = u32::from(width);
                let m = if w >= 128 { v } else { v & ((1u128 << w) - 1) };
                Scalar::Int { ty: info.q, signed, bits: IntBits::from_u128(w, m) }
            }
            TyKind::Float(kind) => {
                let bits = value_len(info.size, info.kind) * 8;
                let m = if bits >= 128 { v } else { v & ((1u128 << bits) - 1) };
                let m = kiln_ast::consts::canonicalize_float_bits(kind, m);
                Scalar::Float { ty: info.q, kind, bits: m }
            }
            TyKind::NullPtr => Scalar::Null { ty: info.q, kind: NullKind::Pointer },
            TyKind::Reflection => match kiln_ast::ids::ReflectionId::decode_value(v) {
                Some((id, alignment)) => Scalar::Reflection { ty: info.q, id, alignment },
                None => {
                    return Err(Freeze::Notes(vec![Note::new(
                        loc,
                        "kiln: value is not a reflection the compiler produced",
                    )]));
                }
            },
            TyKind::Ptr(pointee) => {
                let desig = self.void_designated(pointee, (v >> 64) as u32);
                // The union members its designator names (`vm/udesig.rs`)
                // are kept as the constant's union path (WP-2200).
                let ud = crate::vm::udesig::desig_of(v);
                self.ptr_of(b, info.q, pointee, v as u64, (desig, ud), loc)?
            }
            _ => {
                return Err(Freeze::Notes(vec![Note::new(
                    loc,
                    "kiln: value of this type cannot be represented as a constant",
                )]));
            }
        })
    }

    /// [expr.const]/22 before P4101R1: a constant expression's value does
    /// not point to (or refer to, or name as a member) an immediate
    /// function (clang `note_consteval_address_accessible`). Under the
    /// consteval-only value model ([`SemaBridge::consteval_only_values`])
    /// it may: such a value is consteval-only and the object holding it an
    /// immediate object ([expr.const.const]/1-4), checked by sema.
    fn check_not_immediate(
        &mut self,
        b: &mut dyn SemaBridge,
        d: DeclId,
        reference: bool,
        loc: Loc,
    ) -> Result<(), Freeze> {
        // An immediate-escalating specialization (`constexpr` function template
        // specialization, member of a class template, or defaulted function)
        // whose address is taken in a template definition may not have been
        // instantiated yet: instantiate it before querying `escalated()` so
        // both pre-P4101R1 permitted-result checks and P4101R1 consteval-only
        // value tracking see whether it escalated ([expr.const]/13-14, P2564).
        if !self.run.silent {
            let may_escalate = b.ast().decls.function(d).is_some_and(|f| {
                f.spec.constexpr_kind() != kiln_ast::decl::ConstexprKind::Consteval
                    && !f.spec.escalated()
                    && (f.spec.constexpr_kind() == kiln_ast::decl::ConstexprKind::Constexpr
                        || f.spec.defaulted() != kiln_ast::decl::Defaulted::No)
            });
            if may_escalate && b.ast().definition(d).is_none() {
                // Only its definition is wanted, not a compiled body.
                if let Some(body) = b.ensure_body(d, self) {
                    b.body_done(d, body);
                }
            }
        }
        if b.consteval_only_values() {
            return Ok(());
        }
        let ast = b.ast();
        let immediate = ast.decls.function(d).is_some_and(|f| f.spec.is_immediate())
            || ast.definition(d).is_some_and(|def| {
                def != d && ast.decls.function(def).is_some_and(|f| f.spec.is_immediate())
            });
        if !immediate {
            return Ok(());
        }
        if self.run.silent {
            return Err(Freeze::Fault(FailKind::NotConstant));
        }
        let what = if reference { "reference" } else { "pointer" };
        Err(Freeze::Notes(vec![
            Note::new(
                loc,
                format!("{what} to a consteval declaration is not a constant expression"),
            ),
            Note::new(ast.decls.get(d).loc(), "declared here"),
        ]))
    }

    /// [dcl.ref]/5, [expr.const]/22: a reference constant expression
    /// refers to an object, never one past the end of one (clang
    /// `CheckLValueConstantExpression`, `note_constexpr_past_end`; both
    /// clang 19 and 22, WP-1021). A pointer may (an extension).
    fn check_ref_past_end(
        &self,
        b: &dyn SemaBridge,
        q: QualType,
        pointee: OTy,
        p: Ptr,
        a: &crate::mem::Alloc,
        loc: Loc,
    ) -> Result<(), Freeze> {
        let offset = u64::from(p.off);
        let size = u64::from(a.size);
        // An object of unknown or zero size (`extern int a[];`) has no
        // end the offset could reach.
        if !b.ast().types.is_reference(q) || !(p.past || (size != 0 && offset >= size)) {
            return Ok(());
        }
        if self.run.silent {
            return Err(Freeze::Fault(FailKind::NotConstant));
        }
        let ast = b.ast();
        // A subobject designator (`&s.a + 1`, `a[2]`) against the
        // complete object (`&x + 1`).
        let what = if pointee != a.ty || offset < size { "subobject of " } else { "" };
        let (name, at, here) = match a.origin {
            Origin::Global(d) | Origin::External(d) | Origin::Var(d) => {
                let mut name = String::new();
                kiln_ast::dump::AstNames::new(ast).write_diag_name(d, &mut name);
                (format!("'{name}'"), ast.decls.get(d).loc(), "declared here")
            }
            Origin::Let(t) => (
                "temporary".to_owned(),
                let_mte(ast, t).map_or(Loc::INVALID, |e| ast.exprs.get(e).loc()),
                "temporary created here",
            ),
            _ => return Err(Freeze::Fault(FailKind::NotConstant)),
        };
        let mut notes = vec![Note::new(
            loc,
            format!(
                "dereferenced pointer past the end of {what}{name} is not a constant expression"
            ),
        )];
        if at != Loc::INVALID {
            notes.push(Note::new(at, here));
        }
        Err(Freeze::Notes(notes))
    }

    /// Whether automatic variable `d` is constexpr-referenceable from the
    /// initializing declaration of the variable being initialized
    /// (P2686R5 [expr.const.init]/2, C++26): that variable is automatic
    /// too ([expr.const.init]/4: one with static or thread storage
    /// duration must be representable at namespace scope) and the
    /// smallest enclosing scope of both that is not a block scope is the
    /// same function parameter scope (a lambda's body is its own).
    /// Deliberately narrowed to a variable declared `constexpr` (WP-467):
    /// the rule would also make `auto& e = local;` constant-initialized,
    /// which no compiler does yet, so that case waits for an oracle
    /// (spec/sema.md §4.9).
    fn referenceable_from_object(&self, b: &dyn SemaBridge, d: DeclId) -> bool {
        let Some(v) = self.run.object else { return false };
        let ast = b.ast();
        let ctx = ast.decls.get(d).ctx();
        (b.cxx26() || b.expansion_referenceable(v))
            && is_local_var(ast, v)
            && ast.decls.var(v).is_some_and(|x| x.spec.is_constexpr())
            && ctx.is_some_and(|c| ast.decls.get(c).kind().is_function())
            && ast.decls.get(v).ctx() == ctx
    }

    /// The designated type a frozen `void *` keeps ([`Scalar::Pointer`]
    /// `designated`): the type its `kbc::VOID_TAG` tag bits `tag`
    /// recorded, for a pointer to `void`.
    fn void_designated(&self, pointee: OTy, tag: u32) -> Option<QualType> {
        let t = OTy(tag.checked_sub(1)?);
        let named = self.types.kind(pointee) == TyKind::Void && !self.types.is_synthetic_array(t);
        named.then(|| self.types.info(t).q)
    }

    /// The frozen value of a pointer that points at nothing
    /// (`mem::NOWHERE`): the result of a cast only a fold performs
    /// (`Op::Cce`), as clang's lvalue with an invalid designator, which its
    /// `ConstantEmitter` emits as the base's address plus the offset (C23
    /// 6.6p9: an address constant may be formed with casts). An integer
    /// cast to a pointer (frame slot 0) is [`PtrBase::Absolute`]; a pointer
    /// into a static object keeps that object (the allocation now in its
    /// slot: static slots are not reused within an evaluation) and its
    /// offset, with the cast's type. Anything else has no constant
    /// address. spec/oven.md "Pointers that point at nothing".
    #[cold]
    fn nowhere_of(
        &mut self,
        b: &mut dyn SemaBridge,
        q: QualType,
        pointee: OTy,
        p: Ptr,
        loc: Loc,
    ) -> Result<Scalar<'static>, Freeze> {
        if let Some(k) = synth_idx(p.encode()) {
            let (base, d) = self.synth.borrow()[k as usize];
            return self.synth_of(b, q, pointee, base, d, loc);
        }
        if p.slot == 0 {
            let offset = u64::from(p.off);
            let past = false;
            return Ok(Scalar::Pointer {
                ty: q,
                base: PtrBase::Absolute,
                offset,
                designated: None,
                past,
                unions: UnionPath::NONE,
            });
        }
        let Some(a) = self.mem.static_in_slot(p.slot).filter(|a| a.live) else {
            return Err(Freeze::Fault(FailKind::NotConstant));
        };
        let raw = Ptr { generation: a.generation, ..p }.encode();
        self.ptr_of(b, q, pointee, raw, (None, 0), loc)
    }

    /// [`Self::nowhere_of`] of an [`Oven::synth`] entry: `base`'s
    /// address (an integer's for 0) displaced by `d` bytes.
    #[cold]
    fn synth_of(
        &mut self,
        b: &mut dyn SemaBridge,
        q: QualType,
        pointee: OTy,
        base: u64,
        d: i64,
        loc: Loc,
    ) -> Result<Scalar<'static>, Freeze> {
        let sc = if base == 0 {
            Scalar::Null { ty: q, kind: NullKind::Pointer }
        } else {
            self.ptr_of(b, q, pointee, base, (None, 0), loc)?
        };
        Ok(match sc {
            Scalar::Pointer { ty, base, offset, .. } => Scalar::Pointer {
                ty,
                base,
                offset: offset.wrapping_add(d.cast_unsigned()),
                designated: None,
                past: false,
                unions: UnionPath::NONE,
            },
            Scalar::Null { ty, .. } => Scalar::Pointer {
                ty,
                base: PtrBase::Absolute,
                offset: d.cast_unsigned(),
                designated: None,
                past: false,
                unions: UnionPath::NONE,
            },
            _ => return Err(Freeze::Fault(FailKind::NotConstant)),
        })
    }

    /// The store form of pointer `raw` of type `q`: `designated` is a
    /// `void *`'s designated type, `desig` the register's union member
    /// designator (`vm/udesig.rs`; 0: none).
    fn ptr_of(
        &mut self,
        b: &mut dyn SemaBridge,
        q: QualType,
        pointee: OTy,
        raw: u64,
        (designated, desig): (Option<QualType>, u32),
        loc: Loc,
    ) -> Result<Scalar<'static>, Freeze> {
        if raw == 0 {
            return Ok(Scalar::Null { ty: q, kind: NullKind::Pointer });
        }
        let p = Ptr::decode(raw);
        if Ptr::is_nowhere(raw) && !p.is_fn() {
            return self.nowhere_of(b, q, pointee, p, loc);
        }
        if p.is_fn() {
            return match self.funcs.get(p.off as usize).and_then(|f| f.decl) {
                Some(d) => {
                    let r = b.ast().types.is_reference(q);
                    self.check_not_immediate(b, d, r, loc)?;
                    Ok(Scalar::Pointer {
                        ty: q,
                        base: PtrBase::Function(d),
                        offset: 0,
                        designated: None,
                        past: false,
                        unions: UnionPath::NONE,
                    })
                }
                None => Err(Freeze::Fault(FailKind::NotConstant)),
            };
        }
        let offset = u64::from(p.off);
        let Some(a) = self.alloc_any(p).copied() else {
            if p.is_heap() && !self.run.silent {
                // A deleted allocation whose slot was reused.
                let what = if offset != 0 || p.past { "subobject of " } else { "" };
                return Err(Freeze::Notes(vec![Note::new(
                    loc,
                    format!("pointer to {what}heap-allocated object is not a constant expression"),
                )]));
            }
            return Err(Freeze::Notes(vec![Note::new(
                loc,
                "pointer to an object outside its lifetime is not a constant expression",
            )]));
        };
        // One past the end of a subobject whose end is not its complete
        // object's (`&s.a + 1`, `&a[0].base + 1`): the frozen value keeps
        // the bit, which the offset alone cannot tell from a pointer to
        // the next subobject (canonical form: [`Scalar::Pointer`] `past`;
        // WP-948).
        let past = p.past && offset < u64::from(a.size);
        // A variable with automatic storage duration reached through the
        // globals path (outside its frame, or read by a lax fold) has no
        // constant address ([expr.const]/14).
        let automatic = matches!(a.origin, Origin::Global(d) | Origin::External(d) | Origin::Unknown(d)
            if is_local_var(b.ast(), d));
        // P2686R5 [expr.const.init]/2: an automatic object is
        // constexpr-referenceable from the initializing declaration of an
        // automatic variable of the same function (its frozen address is
        // that of the object in the variable's own invocation).
        let referenceable = automatic
            && matches!(a.origin, Origin::Global(d) | Origin::External(d)
                if self.referenceable_from_object(b, d));
        // A temporary whose lifetime an automatic variable extends
        // ([class.temporary]/6) is an automatic object too: by
        // [expr.const.init]/2 (`v` is that variable) it is
        // constexpr-referenceable exactly where that variable's own object
        // would be, so not from a `static` variable's initializer nor
        // from another function (`constexpr const int &r = 1; static
        // constexpr const int *p = &r;`, WP-1796). The variable being
        // initialized may hold its own: a `constexpr` local's
        // (`referenceable_from_object`), or a holding variable's object
        // under CWG 3135 ([`holding_object`]) in any mode.
        let let_local = match a.origin {
            Origin::Let(t) => b
                .ast()
                .decls
                .lifetime_extended(t)
                .map(|l| l.extending)
                .filter(|&x| is_local_var(b.ast(), x)),
            _ => None,
        };
        let let_referenceable = match (a.origin, let_local) {
            (Origin::Let(t), Some(x)) => {
                let ast = b.ast();
                self.referenceable_from_object(b, x)
                    || holding_object(ast, t).is_some()
                        && self.run.object.is_some_and(|o| ast.first(o) == ast.first(x))
            }
            _ => true,
        };
        // The object of unknown value of a namespace-scope reference
        // (P2280; clang `CheckLValueConstantExpression`
        // `allowConstexprUnknown`).
        if let Origin::Unknown(d) = a.origin
            && !automatic
        {
            if self.run.silent {
                return Err(Freeze::Fault(FailKind::NotConstant));
            }
            let ast = b.ast();
            if !matches!(ast.decls.get(d).kind(), DeclKind::Var | DeclKind::ParmVar) {
                // The object `this` designates (`Oven::unknown_this`).
                let (_, msg) = crate::notes::this_note(ast, None);
                return Err(Freeze::Notes(vec![Note::new(loc, msg)]));
            }
            let mut name = String::new();
            kiln_ast::dump::AstNames::new(ast).write_name(d, &mut name);
            return Err(Freeze::Notes(vec![
                Note::new(loc, format!("initializer of '{name}' is not a constant expression")),
                Note::new(ast.decls.get(d).loc(), "declared here"),
            ]));
        }
        // An object with thread storage duration has no constant address
        // either ([expr.const]/14 permits static storage duration only;
        // clang `CheckLValueConstantExpression` rejects it without a note).
        if let Origin::Global(d) | Origin::External(d) = a.origin
            && b.ast().decls.var(d).is_some_and(|v| v.spec.tls() != kiln_ast::decl::TlsKind::None)
        {
            return Err(Freeze::Fault(FailKind::NotConstant));
        }
        if p.is_static() && (!automatic || referenceable) && let_referenceable {
            self.check_ref_past_end(b, q, pointee, p, &a, loc)?;
            let base = match a.origin {
                Origin::Global(d) | Origin::External(d) => PtrBase::Decl(d),
                Origin::Str(lit, Some(origin)) => PtrBase::StringLit { lit, origin },
                Origin::Const(c) => PtrBase::Const(c),
                Origin::Let(t) => PtrBase::Temporary(t),
                // `&typeid(T)` ([expr.const]/14: the type_info object has
                // static storage duration), e.g. libc++'s
                // `static constexpr __policy` in <functional> (WP-176).
                Origin::TypeInfo(t) => PtrBase::TypeInfo(t),
                // `constexpr void *q = &&l;`: a label address (WP-444).
                Origin::Label(e) => {
                    PtrBase::Label { label: b.ast().exprs.addr_label(e), origin: e }
                }
                _ => return Err(Freeze::Fault(FailKind::NotConstant)),
            };
            let (unions, past) =
                self.frozen_union_path(b, base, offset, q, designated, past, desig);
            return Ok(Scalar::Pointer { ty: q, base, offset, designated, past, unions });
        }
        // A temporary extended by the variable being initialized
        // ([class.temporary]/6): its value is frozen with the result.
        if let Origin::Let(t) = a.origin
            && a.live
            && let_referenceable
            && self.extends_object(b.ast(), t)
        {
            // clang `CheckLValueConstantExpression`: a lifetime-extended
            // temporary of destructed type cannot be part of a constant
            // result, so its variable is dynamically initialized and the
            // destructor registered at exit ([basic.start.term]; WP-231).
            self.check_let_destruction(b, t)?;
            self.check_ref_past_end(b, q, pointee, p, &a, loc)?;
            if !self.let_pending.iter().any(|&(x, _)| x == t) {
                self.let_pending.push((t, Ptr::with_off(raw, 0, false)));
            }
            let base = PtrBase::Temporary(t);
            let (unions, past) =
                self.frozen_union_path(b, base, offset, q, designated, past, desig);
            return Ok(Scalar::Pointer { ty: q, base, offset, designated, past, unions });
        }
        // The variable being initialized: a permitted result when it has
        // static storage duration, or (C++26) when it is a `constexpr`
        // local, constexpr-referenceable from its own initializer; the
        // address of any other automatic object is not
        // ([expr.const]/22, `constexpr A a = f();` with `a.self == &a`
        // in a function; WP-1468).
        if let (Origin::Var(d), Some(o)) = (a.origin, self.run.object)
            && d == o
            && a.live
            && (!is_local_var(b.ast(), d) || self.referenceable_from_object(b, d))
        {
            let ast = b.ast();
            // Nor does the variable itself when it is `thread_local`
            // (`S *self = this;` in an NSDMI, a `std::string`'s SSO
            // pointer): the variable is dynamically initialized, once per
            // thread, instead of from a `.tdata` image holding the main
            // thread's address.
            if ast.decls.var(d).is_some_and(|v| v.spec.tls() != kiln_ast::decl::TlsKind::None) {
                return Err(Freeze::Fault(FailKind::NotConstant));
            }
            let base = PtrBase::Decl(ast.first(d));
            let (unions, past) =
                self.frozen_union_path(b, base, offset, q, designated, past, desig);
            return Ok(Scalar::Pointer { ty: q, base, offset, designated, past, unions });
        }
        if self.run.silent {
            return Err(Freeze::Fault(FailKind::NotConstant));
        }
        let ast = b.ast();
        // `&x + 1` designates no subobject (clang's empty designator).
        let sub = pointee != a.ty || (offset != 0 && offset != u64::from(a.size));
        let what = if sub { "subobject of " } else { "" };
        let kind = if ast.types.is_reference(q) { "reference" } else { "pointer" };
        let mut notes = Vec::with_capacity(2);
        // An automatic lifetime-extended temporary is named by its
        // variable, as clang names the reference it does not evaluate
        // (`pointer to 'r'`; a structured binding's holding variable is
        // only "declared here").
        let origin = match let_local {
            Some(x) => Origin::Var(x),
            None => a.origin,
        };
        match origin {
            Origin::Var(d) | Origin::Global(d) | Origin::External(d) | Origin::Unknown(d) => {
                let mut name = String::new();
                kiln_ast::dump::AstNames::new(ast).write_diag_name(d, &mut name);
                // clang `note_constexpr_non_global`, then
                // `note_constexpr_not_static` for a `constexpr` local.
                let kind = if ast.types.is_reference(q) { "reference" } else { "pointer" };
                notes.push(Note::new(
                    loc,
                    format!("{kind} to {what}'{name}' is not a constant expression"),
                ));
                let constexpr_local = ast.decls.get(d).kind() == DeclKind::Var
                    && is_local_var(ast, d)
                    && ast.decls.var(d).is_some_and(|v| v.spec.is_constexpr())
                    && !(let_local.is_some() && ast.decls.is_holding_var(d));
                let here = if constexpr_local {
                    format!(
                        "address of non-static constexpr variable '{name}' may differ on each invocation of the enclosing function; add 'static' to give it a constant address"
                    )
                } else {
                    "declared here".to_owned()
                };
                notes.push(Note::new(ast.decls.get(d).loc(), here));
            }
            Origin::Temp(e) => {
                notes.push(Note::new(
                    loc,
                    format!("{kind} to {what}temporary is not a constant expression"),
                ));
                notes.push(Note::new(ast.exprs.get(e).loc(), "temporary created here"));
            }
            Origin::Let(t) => {
                notes.push(Note::new(
                    loc,
                    format!("{kind} to {what}temporary is not a constant expression"),
                ));
                if let Some(e) = let_mte(ast, t) {
                    notes.push(Note::new(ast.exprs.get(e).loc(), "temporary created here"));
                }
            }
            // clang's note_constexpr_dynamic_alloc, before the leak check;
            // the allocation is noted while it is live.
            Origin::Heap(e, _) => {
                notes.push(Note::new(
                    loc,
                    format!("{kind} to {what}heap-allocated object is not a constant expression"),
                ));
                if a.live {
                    notes.push(Note::new(ast.exprs.get(e).loc(), "heap allocation performed here"));
                }
            }
            _ => notes.push(Note::new(
                loc,
                "pointer to an object outside its lifetime is not a constant expression",
            )),
        }
        Err(Freeze::Notes(notes))
    }

    /// The union path ([`Scalar::Pointer`] `unions`, spec/ast.md §9.1
    /// "Union paths") of a pointer to `offset` of `base` of type `q`
    /// whose register carried union member designator `desig`: each
    /// level of the designator as its member's `FieldDecl`, kept where it
    /// is not its union's default member; a past-the-end pointer's are
    /// those of the object it is past (spec/ast.md §9.1 "Designators",
    /// C4); with the canonical past-the-end bit for it
    /// ([`kiln_ast::consts::canonical_union_pointer`]). [`UnionPath::NONE`]
    /// and `past` without a designator (no work) or without a pointee
    /// type.
    #[allow(clippy::too_many_arguments, reason = "the parts of one pointer")]
    fn frozen_union_path(
        &self,
        b: &mut dyn SemaBridge,
        base: PtrBase,
        offset: u64,
        q: QualType,
        designated: Option<QualType>,
        past: bool,
        desig: u32,
    ) -> (UnionPath, bool) {
        if desig == 0 {
            return (UnionPath::NONE, past);
        }
        self.frozen_union_path_slow(b, base, (offset, past), q, designated, desig)
    }

    #[cold]
    #[inline(never)]
    fn frozen_union_path_slow(
        &self,
        b: &mut dyn SemaBridge,
        base: PtrBase,
        (offset, past): (u64, bool),
        q: QualType,
        designated: Option<QualType>,
        desig: u32,
    ) -> (UnionPath, bool) {
        let ast = b.ast();
        let root = match base {
            PtrBase::Decl(d) | PtrBase::Temporary(d) => ast.decls.get(d).ty(),
            PtrBase::Const(c) => Some(ast.consts.ty(c)),
            _ => None,
        };
        let pointee = designated.or_else(|| ast.types.pointee(q));
        let (Some(root), Some(pointee)) = (root, pointee) else { return (UnionPath::NONE, past) };
        let sel: Vec<DeclId> = self
            .udesig
            .levels(desig)
            .filter_map(|(u, i)| self.types.fields(u).get(i as usize).map(|f| f.decl))
            .collect();
        let (path, past) =
            kiln_ast::consts::canonical_union_pointer(ast, root, offset, pointee, past, &sel);
        (b.consts().push_union_path(&path).unwrap_or(UnionPath::NONE), past)
    }

    pub(crate) fn freeze_aggregate(
        &mut self,
        b: &mut dyn SemaBridge,
        ty: OTy,
        raw: u64,
        loc: Loc,
    ) -> Result<ConstValueId, Freeze> {
        let size = self.types.size(ty) as usize;
        let mut s = std::mem::take(&mut self.scratch);
        s.bytes.clear();
        s.bytes.resize(size, 0);
        s.cover.clear();
        s.cover.resize(size, 0);
        s.relocs.clear();
        s.padding.clear();
        s.unions.clear();
        let r = self.walk(b, &mut s, ty, raw, 0, None, loc);
        let out = r.and_then(|()| {
            s.relocs.sort_unstable_by_key(|r| r.at);
            s.unions.sort_unstable_by_key(|u| (u.at, u.field));
            let mut i = 0;
            while i < size {
                if s.cover[i] == 0 {
                    let start = i;
                    while i < size && s.cover[i] == 0 {
                        s.bytes[i] = 0;
                        i += 1;
                    }
                    s.padding.push(ByteRange { start: start as u32, len: (i - start) as u32 });
                } else {
                    i += 1;
                }
            }
            let img = ByteImage {
                ty: self.types.info(ty).q,
                bytes: &s.bytes,
                relocs: &s.relocs,
                padding: &s.padding,
                unions: &s.unions,
            };
            b.consts().push_aggregate(img).map_err(|_| Freeze::Fault(FailKind::NotConstant))
        });
        self.scratch = s;
        out
    }

    fn uninit(&self, b: &dyn SemaBridge, field: Option<DeclId>, ty: OTy, loc: Loc) -> Freeze {
        if self.run.silent {
            return Freeze::Fault(FailKind::NotConstant);
        }
        let ast = b.ast();
        let named = field.filter(|&f| !ast.decls.get(f).name().is_empty());
        if let Some(f) = named {
            let mut name = String::new();
            kiln_ast::dump::AstNames::new(ast).write_name(f, &mut name);
            Freeze::Notes(vec![
                Note::new(loc, format!("subobject '{name}' is not initialized")),
                Note::new(ast.decls.get(f).loc(), "subobject declared here"),
            ])
        } else {
            let t = Self::type_name(ast, self.types.info(ty).q);
            Freeze::Notes(vec![Note::new(
                loc,
                format!("subobject of type '{t}' is not initialized"),
            )])
        }
    }

    pub(crate) fn type_name(ast: &Ast, q: QualType) -> String {
        kiln_ast::types::print_type(&ast.types, ast, q, kiln_ast::types::PrintOptions::SUGARED)
    }

    /// The constant an integer holding the address `raw` displaced by `disp`
    /// bytes (`Op::AddrInt`) freezes to: the address with its byte offset
    /// moved, as clang's `ptrtoint (gep i8 base, off)` (C23 6.6p9).
    #[cold]
    #[allow(clippy::too_many_arguments)]
    fn addr_int_of(
        &mut self,
        b: &mut dyn SemaBridge,
        q: QualType,
        t: OTy,
        (width, signed): (u8, bool),
        raw: u64,
        disp: i64,
        loc: Loc,
    ) -> Result<Scalar<'static>, Freeze> {
        if let Some(k) = crate::mem::label_diff_idx(raw) {
            return Ok(self.label_diff_of(q, t, k, disp));
        }
        let sc = self.ptr_of(b, q, t, raw, (None, 0), loc)?;
        if disp == 0 {
            return Ok(sc);
        }
        Ok(match sc {
            Scalar::Pointer { ty, base, offset, .. } => Scalar::Pointer {
                ty,
                base,
                offset: offset.wrapping_add(disp.cast_unsigned()),
                designated: None,
                past: false,
                unions: UnionPath::NONE,
            },
            Scalar::Null { .. } => {
                let w = u32::from(width);
                let m = disp.cast_unsigned() as u128 & ((1u128 << w) - 1);
                Scalar::Int { ty: q, signed, bits: IntBits::from_u128(w, m) }
            }
            _ => return Err(Freeze::Fault(FailKind::NotConstant)),
        })
    }

    /// The constant of type `q` of label address difference `k`
    /// ([`Oven::label_diffs`]) displaced by `disp`.
    #[cold]
    fn label_diff_of(&self, q: QualType, t: OTy, k: u32, disp: i64) -> Scalar<'static> {
        let (plus, minus) = self.label_diffs[k as usize];
        let size = self.types.size(t) as u8;
        Scalar::Pointer {
            ty: q,
            base: PtrBase::LabelDiff { plus, minus, size },
            offset: disp.cast_unsigned(),
            designated: None,
            past: false,
            unions: UnionPath::NONE,
        }
    }

    /// Copies the object of type `t` at `raw` into the image at byte `at`.
    /// [`Self::walk`] of an integer holding an address
    /// (`Op::InitStore` of `cce::ADDR_INT`): the address, relocated. Any
    /// other integer bytes marked as a pointer's (a part of one) have no
    /// constant form.
    #[cold]
    #[allow(clippy::too_many_arguments)]
    fn walk_addr_int(
        &mut self,
        b: &mut dyn SemaBridge,
        s: &mut Scratch,
        t: OTy,
        st: crate::mem::Sp,
        abs: u64,
        at: usize,
        loc: Loc,
    ) -> Result<(), Freeze> {
        let info = *self.types.info(t);
        let sp = self.mem.space(st);
        let whole = matches!(info.kind, TyKind::Int { width: 64, .. })
            && abs.is_multiple_of(crate::mem::GRAN)
            && sp.ptr_mark(abs) == 1;
        if !whole {
            return Err(Freeze::Fault(FailKind::NotConstant));
        }
        let raw = sp.read(abs, info.size) as u64;
        let disp = self.addr_int_disps.get(&(st, abs)).copied().unwrap_or(0);
        let TyKind::Int { width, signed } = info.kind else { unreachable!() };
        let sc = self.addr_int_of(b, info.q, t, (width, signed), raw, disp, loc)?;
        let id = b.consts().push_scalar(sc).map_err(|_| Freeze::Fault(FailKind::NotConstant))?;
        s.relocs.push(Reloc { at: at as u32, value: id });
        s.cover[at..at + info.size as usize].fill(1);
        Ok(())
    }

    fn walk(
        &mut self,
        b: &mut dyn SemaBridge,
        s: &mut Scratch,
        t: OTy,
        raw: u64,
        at: usize,
        field: Option<DeclId>,
        loc: Loc,
    ) -> Result<(), Freeze> {
        let info = *self.types.info(t);
        let p = Ptr::decode(raw);
        let Some(a) = self.alloc_any(p).copied() else {
            return Err(Freeze::Fault(FailKind::NotConstant));
        };
        if a.base == UNBACKED {
            return Err(Freeze::Fault(FailKind::NotConstant));
        }
        let st = p.space();
        let abs = u64::from(a.base) + u64::from(p.off);
        match info.kind {
            TyKind::Bool | TyKind::Int { .. } | TyKind::WideInt { .. } | TyKind::Float(_) => {
                let len = value_len(info.size, info.kind);
                if !self.label_diff_cells.is_empty()
                    && let Some(&(k, disp)) = self.label_diff_cells.get(&(st, abs))
                {
                    let sc = self.label_diff_of(info.q, t, k, disp);
                    let id = b
                        .consts()
                        .push_scalar(sc)
                        .map_err(|_| Freeze::Fault(FailKind::NotConstant))?;
                    s.relocs.push(Reloc { at: at as u32, value: id });
                    s.cover[at..at + len as usize].fill(1);
                    return Ok(());
                }
                let sp = self.mem.space(st);
                if !sp.is_init(abs, len) {
                    return Err(self.uninit(b, field, t, loc));
                }
                if sp.any_ptr(abs, len) {
                    return self.walk_addr_int(b, s, t, st, abs, at, loc);
                }
                let (a0, a1) = (abs as usize, (abs + len) as usize);
                s.bytes[at..at + len as usize].copy_from_slice(&sp.bytes[a0..a1]);
                if info.kind == TyKind::Float(kiln_ast::consts::FloatKind::X87Extended) {
                    let raw = sp.bytes[a0..a1]
                        .iter()
                        .rev()
                        .fold(0u128, |acc, &b| (acc << 8) | u128::from(b));
                    let canon = kiln_ast::consts::canonicalize_float_bits(
                        kiln_ast::consts::FloatKind::X87Extended,
                        raw,
                    );
                    s.bytes[at..at + 10].copy_from_slice(&canon.to_le_bytes()[..10]);
                }
                s.cover[at..at + len as usize].fill(1);
            }
            TyKind::Ptr(_) | TyKind::NullPtr | TyKind::Reflection => {
                let sp = self.mem.space(st);
                if !sp.is_init(abs, info.size) {
                    return Err(self.uninit(b, field, t, loc));
                }
                // A `void *` keeps the designated type of its tag, any
                // pointer its union member designator (`vm/udesig.rs`).
                let tag = self.mem.void_tag(st, abs);
                let v = sp.read(abs, info.size) | u128::from(tag) << 64;
                let sc = self.scalar_of(b, t, v, loc)?;
                let id =
                    b.consts().push_scalar(sc).map_err(|_| Freeze::Fault(FailKind::NotConstant))?;
                s.relocs.push(Reloc { at: at as u32, value: id });
                s.cover[at..at + info.size as usize].fill(1);
            }
            TyKind::MemPtr { .. } => {
                let sp = self.mem.space(st);
                if !sp.is_init(abs, info.size) {
                    return Err(self.uninit(b, field, t, loc));
                }
                let v = sp.read(abs, info.size);
                if let Some(m) = self.mp.get(v).filter(|e| e.func).map(|e| e.member) {
                    self.check_not_immediate(b, m, false, loc)?;
                }
                let id =
                    self.mp_freeze(b, t, v).map_err(|_| Freeze::Fault(FailKind::NotConstant))?;
                s.relocs.push(Reloc { at: at as u32, value: id });
                s.cover[at..at + info.size as usize].fill(1);
            }
            TyKind::BoolVec { n, .. } => {
                // The lane bytes; the bits and bytes past the last lane
                // are padding (zero in the image).
                let len = n.div_ceil(8);
                let sp = self.mem.space(st);
                if !sp.is_init(abs, len) {
                    return Err(self.uninit(b, field, t, loc));
                }
                let (a0, a1) = (abs as usize, (abs + len) as usize);
                s.bytes[at..at + len as usize].copy_from_slice(&sp.bytes[a0..a1]);
                if n % 8 != 0 {
                    s.bytes[at + len as usize - 1] &= (1u8 << (n % 8)) - 1;
                }
                s.cover[at..at + len as usize].fill(1);
            }
            TyKind::Array { elem, n } => {
                let e = *self.types.info(elem);
                let es = e.size as usize;
                if matches!(e.kind, TyKind::Int { .. } | TyKind::Bool) {
                    let len = e.size * n;
                    let sp = self.mem.space(st);
                    if sp.is_init(abs, len) && !sp.any_ptr(abs, len) {
                        let (a0, a1) = (abs as usize, (abs + len) as usize);
                        s.bytes[at..at + len as usize].copy_from_slice(&sp.bytes[a0..a1]);
                        s.cover[at..at + len as usize].fill(1);
                        return Ok(());
                    }
                }
                // clang's `CheckEvaluationResult` does not look into a
                // vector: a lane never stored (an odd-sized vector's `.hi`
                // past its end, `compile/vector.rs`) stays out of the
                // image, as padding. Use the element's value length (10 bytes
                // for x87 80-bit `long double`, not its 16-byte stride with
                // tail padding; WP-3913).
                let vector = self.types.is_vector(b.ast(), t);
                let lane_len = value_len(e.size, e.kind);
                for i in 0..n as usize {
                    let off = u64::from(p.off) + (i * es) as u64;
                    if vector && !self.mem.space(st).is_init(u64::from(a.base) + off, lane_len) {
                        continue;
                    }
                    let r = Ptr::with_off(raw, off, false);
                    self.walk(b, s, elem, r, at + i * es, field, loc)?;
                }
            }
            TyKind::Record { union, first, count, decl, .. } => {
                let (first, count) = (first as usize, count as usize);
                if !union && !self.mem.unconstructed.is_empty() {
                    self.unconstructed_base(b, raw, t, decl, first..first + count)?;
                }
                if union {
                    let key = Ptr::union_key(raw, u64::from(p.off), t);
                    let Some(i) = self.mem.active(key) else { return Ok(()) };
                    let f = self.types.fields[first + i as usize];
                    s.unions.push(UnionMember { at: at as u32, field: f.decl });
                    if self.cxx_year >= 2026
                        && f.width.is_none()
                        && matches!(self.types.kind(f.ty), TyKind::Array { .. })
                    {
                        let fr = Ptr::with_off(raw, u64::from(p.off) + f.offset, false);
                        let fa = at + f.offset as usize;
                        return self.walk_elements(b, s, f.ty, fr, fa, Some(f.decl), loc);
                    }
                    return self.walk_field(b, s, raw, at, f, loc);
                }
                for i in first..first + count {
                    let f = self.types.fields[i];
                    self.walk_field(b, s, raw, at, f, loc)?;
                }
            }
            TyKind::Void | TyKind::Func | TyKind::Opaque => {
                if info.size != 0 {
                    return Err(Freeze::Fault(FailKind::NotConstant));
                }
            }
        }
        Ok(())
    }

    /// The active array member of a union, `t` at `raw` (C++26, P3726R2
    /// [expr.const]/2): an element outside its lifetime is an inactive
    /// union elemental subobject, not a constituent value, so it is left
    /// out of the image (uncovered) instead of failing as uninitialized.
    /// An element is outside its lifetime when it holds no initialized
    /// byte (spec/oven.md "C++26 union lifetime"); an element of an
    /// element array is one too. Only this path pays the test.
    #[allow(clippy::too_many_arguments)]
    fn walk_elements(
        &mut self,
        b: &mut dyn SemaBridge,
        s: &mut Scratch,
        t: OTy,
        raw: u64,
        at: usize,
        field: Option<DeclId>,
        loc: Loc,
    ) -> Result<(), Freeze> {
        let TyKind::Array { elem, n } = self.types.kind(t) else {
            return self.walk(b, s, t, raw, at, field, loc);
        };
        let p = Ptr::decode(raw);
        let Some(a) = self.alloc_any(p).copied().filter(|a| a.base != UNBACKED) else {
            return Err(Freeze::Fault(FailKind::NotConstant));
        };
        let abs = u64::from(a.base) + u64::from(p.off);
        let es = self.types.size(elem);
        if self.mem.space(p.space()).is_init(abs, es * n) {
            return self.walk(b, s, t, raw, at, field, loc);
        }
        for i in 0..n {
            if es != 0 && !self.mem.space(p.space()).any_init(abs + i * es, es) {
                continue;
            }
            let r = Ptr::with_off(raw, u64::from(p.off) + i * es, false);
            self.walk_elements(b, s, elem, r, at + (i * es) as usize, field, loc)?;
        }
        Ok(())
    }

    /// clang `CheckEvaluationResult` of a base subobject without a value:
    /// a direct base of the class `t` (definition `rdef`, fields `range`)
    /// at `raw` whose constructor never ran, its bytes outside their
    /// lifetime (`Memory::set_unconstructed`; an empty base by identity,
    /// WP-401), is "constructor of base class 'B' is not called" at the
    /// base-specifier (WP-390); the first such base as written.
    fn unconstructed_base(
        &self,
        b: &dyn SemaBridge,
        raw: u64,
        t: OTy,
        rdef: DeclId,
        range: std::ops::Range<usize>,
    ) -> Result<(), Freeze> {
        let off = u64::from(Ptr::decode(raw).off);
        let mut dead: Vec<OTy> = Vec::new();
        for i in range {
            let f = self.types.fields[i];
            if !f.base {
                break;
            }
            let n = self.types.copy_size(f.ty);
            if n != 0 && self.mem.ended(Ptr::with_off(raw, off + f.offset, false), n) {
                dead.push(f.ty);
            }
        }
        for &(bt, o) in self.types.empty_bases(t) {
            if self.mem.empty_unconstructed(Ptr::with_off(raw, off + o, false), bt) {
                dead.push(bt);
            }
        }
        if dead.is_empty() {
            return Ok(());
        }
        if self.run.silent {
            return Err(Freeze::Fault(FailKind::NotConstant));
        }
        let ast = b.ast();
        let canon: Vec<_> =
            dead.iter().map(|&d| ast.types.canonical(self.types.info(d).q).ty()).collect();
        let spec = ast
            .decls
            .bases(rdef, &ast.lists)
            .filter(|s| !s.is_virtual)
            .find(|s| canon.contains(&ast.types.canonical(s.ty).ty()));
        let (loc, i) = match spec {
            Some(s) => {
                let c = ast.types.canonical(s.ty).ty();
                (s.loc, canon.iter().position(|&d| d == c).unwrap_or(0))
            }
            None => (ast.decls.get(rdef).loc(), 0),
        };
        let q = self.types.info(dead[i]).q;
        let name = Self::type_name(ast, q);
        Err(Freeze::Notes(vec![Note::new(
            loc,
            format!("constructor of base class '{name}' is not called"),
        )]))
    }

    fn walk_field(
        &mut self,
        b: &mut dyn SemaBridge,
        s: &mut Scratch,
        raw: u64,
        at: usize,
        f: crate::ty::FieldInfo,
        loc: Loc,
    ) -> Result<(), Freeze> {
        let p = Ptr::decode(raw);
        let fr = Ptr::with_off(raw, u64::from(p.off) + f.offset, false);
        let Some(width) = f.width else {
            // clang notes an uninitialized base by its type, a member by
            // its name.
            let named = (!f.base).then_some(f.decl);
            return self.walk(b, s, f.ty, fr, at + f.offset as usize, named, loc);
        };
        if width == 0 || b.ast().decls.get(f.decl).name().is_empty() {
            return Ok(());
        }
        let n = u64::from((f.bit + width).div_ceil(8));
        let Some(a) = self.alloc_any(p).copied().filter(|a| a.base != UNBACKED) else {
            return Err(Freeze::Fault(FailKind::NotConstant));
        };
        let abs = u64::from(a.base) + u64::from(p.off) + f.offset;
        let sp = self.mem.space(p.space());
        if !sp.is_init(abs, n)
            || a.flags & flags::INDET_BITS != 0
                && self.mem.indet_any_bits(p.space(), abs, f.bit, width)
        {
            return Err(self.uninit(b, Some(f.decl), f.ty, loc));
        }
        // The bits `[bit, bit + width)` of the bytes from `abs`, a byte at
        // a time (a wide `_BitInt` bit-field spans more than 16 bytes).
        let (lo, hi) = (f.bit, f.bit + width);
        let o = at + f.offset as usize;
        for i in 0..n as usize {
            let (b0, b1) = (i as u32 * 8, i as u32 * 8 + 8);
            let (from, to) = (lo.max(b0) - b0, hi.min(b1) - b0);
            let mask = (((1u16 << to) - 1) & !((1u16 << from) - 1)) as u8;
            s.bytes[o + i] |= sp.read(abs + i as u64, 1) as u8 & mask;
            s.cover[o + i] = 1;
        }
        Ok(())
    }

    // ---- globals ------------------------------------------------------------

    /// Resolves global `g` (first use): returns its address. `top` is the
    /// first free register (for a nested evaluation of its initializer).
    pub(crate) fn resolve_global(&mut self, b: &mut dyn SemaBridge, g: u32, top: u32) -> u64 {
        // An initializer an earlier run of the session evaluated (§5.1).
        if self.sess.is_some()
            && let Some(p) = self.session_kept_var(b, g)
        {
            return p;
        }
        self.begin_thaw_wave();
        let kind = match self.globals[g as usize].kind {
            // A fold outside a constant context reads the enclosing
            // variable, as clang's codegen folds `(&ca)->v` in the body.
            // Either resolution is provisional, so the next evaluation
            // resolves it afresh.
            GKind::Capture(d, ty) => {
                self.mark_provisional(g);
                self.note_thaw_ephemeral(false);
                if self.run.fold_outer && self.ctx_depth == 1 {
                    self.run.impure += 1;
                    self.run.rejected |= crate::FoldFlags::LAX_READ;
                    GKind::Var(d)
                } else {
                    GKind::Capture(d, ty)
                }
            }
            // As a by-copy capture: a fold outside a constant context
            // reads the variable, as before (codegen's fold of the body).
            GKind::Unrepresentable(d) => {
                self.mark_provisional(g);
                self.note_thaw_ephemeral(false);
                if self.run.fold_outer && self.ctx_depth == 1 {
                    self.run.impure += 1;
                    self.run.rejected |= crate::FoldFlags::LAX_READ;
                    GKind::Var(d)
                } else {
                    GKind::Unrepresentable(d)
                }
            }
            k => k,
        };
        let entry_nesting = self.run.nesting;
        let nesting_hits0 = self.run.nesting_hits;
        self.run.nesting_provisional.remove(&g);
        let p = match kind {
            GKind::Str(s, ty, e) => self.alloc_string(b, s, ty, e),
            GKind::Capture(d, ty) => self.closure_copy_object(d, ty),
            GKind::Unrepresentable(d) => {
                let q = var_info(b.ast(), d).ty;
                let ty = self.types.intern(b, q);
                self.external(b, ty, d)
            }
            GKind::Var(d) => {
                // A variable with no initializer yet (`extern const int
                // n;` before its definition) may get one later in the
                // translation unit: its resolution is kept for this
                // evaluation only. While it still has none, the next
                // evaluation resolves it to the same object again, so the
                // object is made once and reused: re-making it would cost a
                // static slot per evaluation (spec/oven.md "Unknown
                // references").
                let info = var_info(b.ast(), d);
                let provisional =
                    info.init.is_none() && !matches!(info.state, VarEvalState::Value(_));
                let reusable = provisional
                    && matches!(info.state, VarEvalState::NotEvaluated | VarEvalState::NotConstant);
                let ty = reusable.then(|| self.types.intern(b, info.ty));
                let reuse =
                    self.provisional_objs.get(&g).copied().filter(|&(t, p)| {
                        Some(t) == ty && self.mem.alloc_of(Ptr::decode(p)).is_ok()
                    });
                let p = if let Some((_, p)) = reuse {
                    p
                } else {
                    // P2280R4 is a defect report: every mode from C++11
                    // (as GCC; clang 22 only from C++23, WP-1527).
                    let p = self.resolve_var(b, g, d, top);
                    if self.run.var_limit.is_some() {
                        p
                    } else {
                        let p = self.bind_holding_object(b, d, p, top);
                        let p = self.bind_unknown(b, g, d, p);
                        match ty {
                            Some(t) => _ = self.provisional_objs.insert(g, (t, p)),
                            None => _ = self.provisional_objs.remove(&g),
                        }
                        p
                    }
                };
                if provisional {
                    self.mark_provisional(g);
                    if may_become_constant(b.ast(), &info) {
                        self.run.has_provisional_const = true;
                    }
                    self.note_thaw_ephemeral(false);
                }
                p
            }
        };
        if self.run.var_limit.is_some() {
            // An enclosing resource limit happened during resolution: leave the
            // global unresolved so a higher budget can retry without being
            // poisoned.
            self.globals[g as usize].state = GState::Unresolved;
            self.run.nesting_provisional.remove(&g);
            self.run.impure += 1;
            self.note_thaw_ephemeral(false);
        } else if self.run.nesting_hits != nesting_hits0 {
            // A `MAX_NESTING` cutoff happened during resolution: keep the
            // resolved object provisional at `entry_nesting` (preserving its
            // static slot) so sibling uses at the same or deeper nesting reuse
            // it in O(1), while any shallower use (`nesting < entry_nesting`)
            // re-resolves cleanly.
            self.globals[g as usize].state = GState::Resolved(p);
            self.run.nesting_provisional.insert(g, entry_nesting);
            self.run.impure += 1;
            self.note_thaw_ephemeral(false);
        } else {
            self.run.nesting_provisional.remove(&g);
            if let GState::Unresolved = self.globals[g as usize].state {
                self.globals[g as usize].state = GState::Resolved(p);
            }
        }
        if matches!(kind, GKind::Var(_))
            && matches!(self.globals[g as usize].state, GState::Resolved(_))
        {
            self.run.thaw_globals.push(g);
        }
        self.end_thaw_wave();
        p
    }

    fn alloc_string(
        &mut self,
        b: &mut dyn SemaBridge,
        s: StringLitId,
        ty: OTy,
        e: Option<ExprId>,
    ) -> u64 {
        let size = self.types.size(ty);
        let made = e.is_some_and(|e| b.ast().exprs.string_maker(e).is_some());
        let fl = if made { flags::CONST | flags::MADE_STR } else { flags::CONST };
        let p = self.mem.alloc_static(ty, size, fl, Origin::Str(s, e));
        let base = u64::from(
            self.mem.statics[(Ptr::decode(p).slot & !crate::mem::STATIC_BIT) as usize].base,
        );
        let bytes = b.ast().strings.bytes(s);
        let n = bytes.len().min(size as usize);
        let (a0, a1) = (base as usize, (base + size) as usize);
        self.mem.stat.bytes[a0..a1].fill(0);
        self.mem.stat.bytes[a0..a0 + n].copy_from_slice(&bytes[..n]);
        self.mem.stat.set_init(base, size, true);
        p
    }

    /// The static object of lifetime-extended temporary `t`, thawed from
    /// its value ([`Ast::temporary_value`]): readable if it is usable in constant
    /// expressions (a `const` temporary extended by a variable that is,
    /// [expr.const]/4), else an external object whose accesses clang
    /// reports as outside the expression that created it.
    fn resolve_let(&mut self, b: &mut dyn SemaBridge, t: DeclId, top: u32) -> u64 {
        if let Some(&p) = self.lets.get(&t) {
            return p;
        }
        self.begin_thaw_wave();
        let ast = b.ast();
        let q = ast.decls.get(t).ty().unwrap_or(QualType::INT);
        let l = ast.decls.lifetime_extended(t).copied();
        // An array temporary is const through its elements. A tuple-like
        // structured binding's prvalue `get<i>` initializes an object,
        // not a reference (CWG 3135, [`holding_object`]): it is usable
        // when that variable is potentially-constant ([expr.const.init]/4:
        // `constexpr`, or of `const` integral or enumeration type), not
        // whenever it is `const`, as a temporary extended by a reference
        // would be.
        let is_const =
            ast.types.canonical(q).has_const_bit() || ast.types.effective_quals(q).is_const();
        let usable = l.is_some_and(|l| {
            var_info(ast, l.extending).usable
                && match holding_object(ast, t) {
                    Some(r) => {
                        let c = ast.types.canonical(q);
                        let integral = ast.types.is_integral(c) || ast.types.as_enum(c).is_some();
                        ast.decls.var(r).is_some_and(|v| v.spec.is_constexpr())
                            || is_const && integral && !ast.types.effective_quals(q).is_volatile()
                    }
                    None => is_const,
                }
        });
        let value = ast.temporary_value(t);
        let evaluating_ext = value.is_none()
            && l.is_some_and(|l| {
                matches!(var_info(ast, l.extending).state, VarEvalState::Evaluating)
                    || self.run.object.is_some_and(|o| ast.first(o) == ast.first(l.extending))
            });
        let ty = self.types.intern(b, q);
        let size = self.types.size(ty);
        let hu = self.static_flags(ty);
        let p = match value {
            Some(cv) if usable => {
                let p = self.mem.alloc_static(ty, size, flags::CONST | hu, Origin::Let(t));
                self.lets.insert(t, p);
                self.thaw_into(b, cv, p, top);
                p
            }
            _ => self.mem.alloc_static(ty, size, flags::EXTERNAL | flags::CONST, Origin::Let(t)),
        };
        self.lets.insert(t, p);
        if evaluating_ext {
            self.note_thaw_ephemeral(false);
        }
        self.run.thaw_lets.push(t);
        self.end_thaw_wave();
        p
    }

    /// Forgets the references that a fold read through their noted value
    /// ([`Oven::bind_unknown`]), so that the next use notes it again.
    pub(crate) fn forget_lax_refs(&mut self) {
        while let Some(g) = self.run.lax_refs.pop() {
            self.globals[g as usize].state = GState::Unresolved;
        }
    }

    /// P2280 (C++23 [expr.const]/10): a variable of reference type not
    /// usable in constant expressions (a parameter outside its call, an
    /// `extern` reference, one whose initializer is not constant) is
    /// "treated as binding to an unspecified object of the referenced
    /// type whose lifetime ... includes the entire constant evaluation".
    /// Its external object `p` becomes a reference to that object, of
    /// origin [`Origin::Unknown`] (one per variable): naming the
    /// reference succeeds and only an access of the object is diagnosed
    /// (clang `evaluateVarDeclInit` `AllowConstexprUnknown`). A lax fold
    /// reads a reference that is not constant only because of what clang
    /// notes (`1.0 / 0.0`, [`Oven::is_noted`]) through its value instead.
    fn bind_unknown(&mut self, b: &mut dyn SemaBridge, g: u32, d: DeclId, p: u64) -> u64 {
        let pp = Ptr::decode(p);
        let Some(a) = self.mem.alloc_any(pp) else { return p };
        if !matches!(a.origin, Origin::External(x) if x == d) {
            return p;
        }
        let slot_ty = a.ty;
        let rejected = (a.flags & flags::REJECTED_MASK) >> flags::REJECTED_SHIFT;
        let mut noted = self.is_noted(crate::FoldFlags::from_bits(rejected as u8));
        let ast = b.ast();
        // The bound of an array that the initializer indexes came after the
        // verdict: it was noted there and is not here.
        if !noted && a.frame == crate::mem::LAX_READ {
            noted = ast.redecls_of(d).filter_map(|r| ast.decls.var(r)).any(|v| {
                v.spec.is_init_noted() && v.init.is_some_and(|e| names_unsized_array(ast, e))
            });
        }
        let Some(q) = ast.decls.get(d).ty() else { return p };
        if !ast.types.is_reference(q) {
            return p;
        }
        // Not constant only because of what clang notes: a lax fold reads the
        // value, as clang's code generation does. The two modes see two
        // objects, so neither resolution outlives its evaluation, nor a lax
        // one the operand of `__builtin_constant_p` it was made in.
        if noted {
            self.mark_provisional(g);
            self.note_thaw_ephemeral(false);
            if self.run.lax || self.fold_leaks {
                // The value is that of a fold, also for how a static
                // variable is initialized ([`Oven::is_noted`]).
                self.run.rejected |= crate::FoldFlags::FOLD_EXTENSION;
                self.run.impure += 1;
                self.run.noted_ref |= !self.run.lax;
                self.run.lax_refs.push(g);
                return p;
            }
        }
        // A reference to a function binds an unspecified "object" of
        // function type too ([expr.const]/10 names every reference):
        // naming it succeeds, calling it, comparing or freezing its
        // address does not (`reflect_function` throws, WP-1614).
        let Some(rq) = ast.types.pointee(q) else { return p };
        let u = if let Some(&u) = self.unknowns.get(&d) {
            u
        } else {
            let ty = self.types.intern(b, rq);
            let size = self.types.size(ty);
            if size > u64::from(u32::MAX) {
                // Not representable (32-bit offsets): naming it stays
                // diagnosed, as before C++23.
                return p;
            }
            let hu = self.static_flags(ty) & flags::HAS_UNION;
            // No bytes: every access of the object is diagnosed.
            let u = self.mem.alloc_unbacked(
                ty,
                size,
                flags::EXTERNAL | flags::CONST | hu,
                Origin::Unknown(d),
            );
            self.unknowns.insert(d, u);
            u
        };
        self.rebind_ref_slot(pp, slot_ty, d, u);
        p
    }

    /// Makes reference variable `d`'s external object `pp` (of type
    /// `slot_ty`) a constant reference to the object at `u`.
    fn rebind_ref_slot(&mut self, pp: Ptr, slot_ty: OTy, d: DeclId, u: u64) {
        let slot = (pp.slot & !crate::mem::STATIC_BIT) as usize;
        let base = u64::from(self.mem.statics[slot].base) + u64::from(pp.off);
        let len = self.types.size(slot_ty).min(8);
        let a = self.mem.alloc_of_mut(pp);
        a.flags = flags::CONST;
        a.origin = Origin::Global(d);
        self.mem.stat.write(base, len, u128::from(u));
        self.mem.stat.set_init(base, len, true);
        self.mem.stat.set_ptr(base, len, true);
    }

    /// CWG 3135: a holding variable `d` whose object is its temporary
    /// ([`holding_object`]) designates that object whether or not it is
    /// constant-initialized. When `d` resolved to an external object (its
    /// initializer is not a constant expression), its reference is
    /// rebound to the temporary's object, external too, instead of to an
    /// object of unknown value (P2280): `&b` is then the address of `b`'s
    /// object, and reading `b` is diagnosed as a read of the variable.
    fn bind_holding_object(&mut self, b: &mut dyn SemaBridge, d: DeclId, p: u64, top: u32) -> u64 {
        let pp = Ptr::decode(p);
        let Some(a) = self.mem.alloc_any(pp) else { return p };
        if !matches!(a.origin, Origin::External(x) if x == d) {
            return p;
        }
        let slot_ty = a.ty;
        let ast = b.ast();
        if !ast.decls.get(d).ty().is_some_and(|q| ast.types.is_reference(q)) {
            return p;
        }
        let Some(t) = holding_object_temp(ast, d) else { return p };
        let u = self.resolve_let(b, t, top);
        self.rebind_ref_slot(pp, slot_ty, d, u);
        p
    }

    /// `Op::UnknownThis`: the object of unknown value `this` designates
    /// as the object expression of a class member access outside a call
    /// of a member function (P2280R4, [expr.const]/10.1). Like a
    /// reference's ([`Oven::bind_unknown`]) it holds no bytes, so every
    /// access of it is diagnosed; it is made once per class and kept in
    /// [`Oven::unknowns`] under the class's declaration (no variable's).
    pub(crate) fn unknown_this(&mut self, cls: OTy) -> u64 {
        let TyKind::Record { decl, .. } = self.types.kind(cls) else { return 0 };
        if let Some(&u) = self.unknowns.get(&decl) {
            return u;
        }
        let size = self.types.size(cls);
        if size > u64::from(u32::MAX) {
            // Not representable (32-bit offsets): a null `this`, whose
            // member access is diagnosed (as for a reference, the
            // deviation of spec/oven.md "Unknown references").
            return 0;
        }
        let hu = self.static_flags(cls) & flags::HAS_UNION;
        let u = self.mem.alloc_unbacked(
            cls,
            size,
            flags::EXTERNAL | flags::CONST | hu,
            Origin::Unknown(decl),
        );
        self.unknowns.insert(decl, u);
        u
    }

    /// The object a by-copy capture of variable (or binding) `d` names
    /// in an evaluation outside a call of its lambda: the member of a
    /// closure object that does not exist there, so every access is
    /// diagnosed and its address is not constant (an unbacked external
    /// object, [expr.const]/10, [expr.prim.lambda.capture]/11); naming it
    /// without reading it is constant, as for an object of unknown value
    /// (P2280). One per variable per translation unit, kept in
    /// `Oven::unknowns` under `d` (a non-reference variable or a binding,
    /// so no reference variable's unknown object shares the key).
    pub(crate) fn closure_copy_object(&mut self, d: DeclId, ty: OTy) -> u64 {
        if let Some(&u) = self.unknowns.get(&d) {
            return u;
        }
        let size = self.types.size(ty);
        if size > u64::from(u32::MAX) {
            return 0;
        }
        let hu = self.static_flags(ty) & flags::HAS_UNION;
        let u = self.mem.alloc_unbacked(
            ty,
            size,
            flags::EXTERNAL | flags::CONST | hu,
            Origin::External(d),
        );
        self.unknowns.insert(d, u);
        u
    }

    /// The object of a variable not usable in constant expressions: every
    /// access is diagnosed, so it holds no bytes ([`Memory::alloc_unbacked`]),
    /// except a reference's pointer slot, which [`Oven::bind_unknown`]
    /// rebinds to its unknown object.
    ///
    /// [`Memory::alloc_unbacked`]: crate::mem::Memory::alloc_unbacked
    fn external(&mut self, b: &mut dyn SemaBridge, ty: OTy, d: DeclId) -> u64 {
        let size = self.types.size(ty);
        let ast = b.ast();
        let fl = flags::EXTERNAL | flags::CONST;
        if ast.decls.get(d).ty().is_some_and(|q| ast.types.is_reference(q)) {
            self.mem.alloc_static(ty, size, fl, Origin::External(d))
        } else {
            self.mem.alloc_unbacked(ty, size, fl, Origin::External(d))
        }
    }

    /// An external object for global `g` using its reusable placeholder slot so
    /// a transient `MAX_NESTING` cutoff does not leak a static slot or change
    /// the variable's address when re-resolved at a shallower depth.
    fn external_slot(&mut self, g: u32, ty: OTy, d: DeclId) -> u64 {
        let p = self.placeholder(g, ty, d);
        let a = self.mem.alloc_of_mut(Ptr::decode(p));
        a.flags = flags::EXTERNAL | flags::CONST;
        a.origin = Origin::External(d);
        a.frame = 0;
        p
    }

    fn resolve_var(&mut self, b: &mut dyn SemaBridge, g: u32, d: DeclId, top: u32) -> u64 {
        let info = var_info(b.ast(), d);
        if !info.lax {
            return self.resolve_var_in(b, g, d, top, false);
        }
        // A lax variable: one object in both modes, holding its value,
        // which only a lax fold may read (`mem::LAX_READ`; a strict read
        // faults "read of non-constexpr variable" whatever it holds), so
        // the variable has one address and a pointer to it held by a
        // usable variable (`constexpr const double *p = &d;`, resolved
        // strictly) reads it in a lax fold (spec/oven.md "Lax folds").
        // The value is the stored one, or else its initializer evaluated
        // laxly in either mode: clang's `VarDecl::evaluateValue` only
        // notes a read of a non-constexpr variable, so it keeps the value
        // of an initializer that reads another lax variable.
        if let VarEvalState::Value(cv) = info.state {
            let ty = self.types.intern(b, info.ty);
            let mut fl = flags::EXTERNAL | flags::CONST | self.static_flags(ty);
            let rej = b.ast().var_value_rejected(d);
            if rej != 0 {
                fl |= u16::from(rej) << flags::REJECTED_SHIFT;
            }
            let p = self.global_obj_for(g, ty, fl, d, crate::mem::LAX_READ);
            self.globals[g as usize].state = GState::Resolved(p);
            self.thaw_into(b, cv, p, top);
            return p;
        }
        if info.state == VarEvalState::Evaluating {
            // Mid-initialization: kept for this evaluation only.
            self.mark_provisional(g);
            if may_become_constant(b.ast(), &info) {
                self.run.has_provisional_const = true;
            }
            self.note_thaw_ephemeral(false);
        }
        let lax = (self.run.lax, self.mem.lax);
        (self.run.lax, self.mem.lax) = (true, true);
        let p = self.resolve_var_in(b, g, d, top, true);
        (self.run.lax, self.mem.lax) = lax;
        p
    }

    /// A backed static object of type `ty` for global `g` (`d`), reusing its
    /// placeholder/provisional slot when one exists outside a trial so
    /// re-resolving a provisional global neither leaks static storage nor
    /// changes its address.
    fn global_obj_for(&mut self, g: u32, ty: OTy, fl: u16, d: DeclId, frame: u32) -> u64 {
        let size = self.types.size(ty);
        let origin =
            if frame == crate::mem::LAX_READ { Origin::External(d) } else { Origin::Global(d) };
        let slot = self.globals[g as usize].slot;
        if slot != 0 && !self.mem.in_trial() {
            let p = Ptr::decode(slot);
            if let Ok(a) = self.mem.alloc_of(p)
                && a.base != UNBACKED
                && u64::from(a.size) == size
                && a.ty == ty
            {
                let base = u64::from(a.base);
                let a = self.mem.alloc_of_mut(p);
                a.flags = fl;
                a.origin = origin;
                a.frame = frame;
                self.mem.stat.set_init(base, size, false);
                self.mem.stat.set_ptr(base, size, false);
                return slot;
            }
        }
        let p = self.mem.alloc_static_in(ty, size, fl, origin, frame);
        if self.sess.is_none() && !self.mem.in_trial() {
            self.globals[g as usize].slot = p;
        }
        p
    }

    fn resolve_var_in(
        &mut self,
        b: &mut dyn SemaBridge,
        g: u32,
        d: DeclId,
        top: u32,
        lax_read: bool,
    ) -> u64 {
        let info = var_info(b.ast(), d);
        let ty = self.types.intern(b, info.ty);
        if !(info.usable || info.lax && (self.run.lax || lax_read)) {
            return self.external(b, ty, d);
        }
        let hu = self.static_flags(ty);
        match info.state {
            VarEvalState::Value(cv) => {
                let mut fl = flags::CONST | hu;
                let rej = b.ast().var_value_rejected(d);
                if rej != 0 {
                    fl |= u16::from(rej) << flags::REJECTED_SHIFT;
                }
                let p = self.global_obj_for(g, ty, fl, d, 0);
                self.globals[g as usize].state = GState::Resolved(p);
                self.thaw_into(b, cv, p, top);
                p
            }
            VarEvalState::NotConstant => match info.init {
                // Not constant-initialized: a fold reads the value of its
                // initializer evaluated non-manifestly (below), unless a
                // dynamic initializer was settled at the declaration.
                Some(init) if (info.usable || info.lax) && !info.init_final => {
                    if self.run.nesting < MAX_NESTING {
                        self.refold_var_init(b, g, d, ty, init, top, hu)
                    } else {
                        self.run.nesting_hits += 1;
                        self.external_slot(g, ty, d)
                    }
                }
                _ => self.external(b, ty, d),
            },
            VarEvalState::Evaluating => {
                // Mid-initialization: kept for this evaluation only (an
                // automatic variable has no `eval_inner` placeholder to
                // restore; WP-465).
                self.mark_provisional(g);
                if may_become_constant(b.ast(), &info) {
                    self.run.has_provisional_const = true;
                }
                self.note_thaw_ephemeral(false);
                self.global_obj_for(
                    g,
                    ty,
                    flags::CONST | flags::RESOLVING | (hu & flags::HAS_UNION),
                    d,
                    0,
                )
            }
            VarEvalState::NotEvaluated => {
                let Some(init) = info.init else { return self.external(b, ty, d) };
                if self.run.nesting >= MAX_NESTING {
                    self.run.nesting_hits += 1;
                    return self.external_slot(g, ty, d);
                }
                // Automatic non-usable `const` variables (e.g. `const double
                // x = ...`) are not constant-initialized ([expr.const]/3):
                // clang's `VarDecl::evaluateValueImpl` evaluates them outside
                // a constant context, so env-dependent FP operations decline
                // (WP-3742).
                let local = is_local_var(b.ast(), d);
                let manifest = info.usable || !local;
                let hits0 = self.run.nesting_hits;
                match self.eval_var_init(b, g, d, ty, init, top, hu, lax_read, manifest) {
                    Ok(p) => p,
                    Err(p) if self.run.var_limit.is_some() || self.run.nesting_hits != hits0 => p,
                    Err(_) if manifest && (info.usable && !lax_read || info.lax && lax_read) => {
                        self.refold_var_init(b, g, d, ty, init, top, hu)
                    }
                    Err(p) => p,
                }
            }
        }
    }

    /// The object of potentially-constant variable `d` whose constant
    /// initialization failed: clang `VarDecl::evaluateValue` then
    /// evaluates its initializer `init` non-manifestly
    /// (`__builtin_is_constant_evaluated()` false) and laxly, and a fold
    /// reads that value after noting "initializer of 'x' is not a constant
    /// expression" (`const int cx = __builtin_is_constant_evaluated() ? x
    /// : 9;` folds to 9 in `int a[cx]`, `__builtin_constant_p(cx)` and
    /// codegen). So the object is [`crate::mem::LAX_READ`]: a strict read
    /// still faults with that note (spec/oven.md "Lax folds"). A floating
    /// result that is infinite or a NaN is kept whatever the mode of the
    /// evaluation that asks first, as the object is cached (`const double
    /// inf = 1.0 / 0.0; double g = inf;`: `g` is initialized statically).
    #[allow(clippy::too_many_arguments)]
    fn refold_var_init(
        &mut self,
        b: &mut dyn SemaBridge,
        g: u32,
        d: DeclId,
        ty: OTy,
        init: ExprId,
        top: u32,
        hu: u16,
    ) -> u64 {
        let lax = (self.run.lax, self.mem.lax);
        (self.run.lax, self.mem.lax) = (true, true);
        let modes = (self.fold_float_ub, self.fold_notes);
        (self.fold_float_ub, self.fold_notes) = (modes.0 | !b.ast().lang_c, true);
        let r = self.eval_var_init(b, g, d, ty, init, top, hu, true, false);
        (self.fold_float_ub, self.fold_notes) = modes;
        (self.run.lax, self.mem.lax) = lax;
        match r {
            Ok(p) | Err(p) => p,
        }
    }

    /// Evaluates initializer `init` of global `g` (variable `d`) in its own
    /// evaluation context, manifestly constant-evaluated iff `manifest`,
    /// into a fresh static object: `Ok` holds its value (a [`crate::mem::
    /// LAX_READ`] one iff `lax_read`), `Err` an external object.
    #[allow(clippy::too_many_arguments)]
    fn eval_var_init(
        &mut self,
        b: &mut dyn SemaBridge,
        g: u32,
        d: DeclId,
        ty: OTy,
        init: ExprId,
        top: u32,
        hu: u16,
        lax_read: bool,
        manifest: bool,
    ) -> Result<u64, u64> {
        // In a session's run: nested work, under the translation unit's
        // limits and recorded (spec/eval-session.md §5.1).
        let sess = if self.sess.is_some() { self.session_var_begin(b) } else { None };
        let charge = self.run.charge_var_init && sess.is_none();
        let depth_base = if charge {
            let d0 = self.active_calls() + 1;
            if d0 >= self.budget.depth {
                if self.run.var_limit.is_none() {
                    self.run.var_limit = Some(FailKind::DepthLimit);
                }
                return Err(0);
            }
            d0
        } else {
            self.run.depth_base
        };
        self.stats.note_read_init();
        let p = self.placeholder(g, ty, d);
        self.globals[g as usize].state = GState::Resolved(p);
        let saved = (
            self.run.counters,
            self.mem.allocated,
            self.mem.peak,
            self.run.object,
            self.run.silent,
            self.run.const_context,
            self.run.fold,
            self.run.cev_warn,
            self.run.ub_check,
            self.run.contracts_off,
            self.run.depth_base,
            self.run.maxd,
            self.run.keep_notes,
            self.run.rejected,
        );
        let saved_lax = (self.run.lax, self.mem.lax);
        let saved_mem_rej = self.mem.save_rejected();
        let mark = self.mem.mark();
        // Its own evaluation context: its allocations are numbered
        // from 0, leak-checked and freed at its end.
        let heap = (self.mem.heap_allocs, self.mem.ctx);
        let ctx = self.ctx_depth;
        self.ctx_depth += 1;
        self.mem.ctx = ctx;
        self.mem.heap_allocs = 0;
        self.run.nesting += 1;
        let steps0 = if charge { saved.0.steps } else { 0 };
        self.run.counters = Counters { steps: steps0, ..Counters::default() };
        self.run.depth_base = depth_base;
        if charge {
            self.run.maxd = 0;
        }
        self.run.object = Some(d);
        self.run.silent = true;
        // Constant initialization is manifestly constant-evaluated and strict
        // when `lax_read` is false (so an enclosing lax fold can never poison
        // the TU-wide global cache); a re-fold after it failed is non-manifest
        // and lax (`lax_read == true`).
        (self.run.lax, self.mem.lax) = (lax_read, lax_read);
        self.run.const_context = manifest;
        self.run.fold = u8::from(!manifest);
        self.run.cev_warn = false;
        self.run.ub_check = false;
        // Its own initialization: its contract assertions are evaluated
        // ([expr.const.init]/4.1 ignores only the variable's own).
        self.run.contracts_off = false;
        self.run.keep_notes = false;
        self.run.rejected = crate::FoldFlags::NONE;
        self.mem.clear_rejected();
        // Computing a variable's value for a read is a hidden, second
        // evaluation of its initializer: a host call there is speculative
        // (spec/host-calls.md §4). The re-fold of a `constexpr` variable
        // whose constant initialization failed refuses it silently: that
        // failure was reported as the variable's own error, whatever the
        // call did there (refused as speculative, failed, or refused as
        // nested work of an evaluation session's run, WP-2330), so a read
        // of the variable reports it once.
        let mode = if !manifest && is_constexpr_var(b.ast(), d) {
            crate::host::HostMode::Silent
        } else {
            crate::host::HostMode::Speculative
        };
        let nesting_hits0 = self.run.nesting_hits;
        let saved_thaw = (
            std::mem::take(&mut self.run.thaw_depth),
            std::mem::take(&mut self.run.thaw_ephemeral),
            std::mem::take(&mut self.run.thaw_bound),
            std::mem::take(&mut self.run.thaw_globals),
            std::mem::take(&mut self.run.thaw_lets),
            std::mem::take(&mut self.run.thaw_consts),
        );
        let host = self.host_enter(mode);
        self.forget_lax_refs();
        let r = self.unbound(|o| o.eval_at(b, init, Some(d), top));
        self.forget_lax_refs();
        self.host_leave(host);
        (
            self.run.thaw_depth,
            self.run.thaw_ephemeral,
            self.run.thaw_bound,
            self.run.thaw_globals,
            self.run.thaw_lets,
            self.run.thaw_consts,
        ) = saved_thaw;
        let inner_heap_allocs = self.mem.heap_allocs;
        let inner_allocated = self.mem.allocated;
        let inner_peak = self.mem.peak;
        let inner_maxd = self.run.maxd;
        let var_rejected = self.current_rejected();
        self.mem.free_heap_of(ctx, &self.types);
        self.mem.release(mark, &self.types);
        self.ctx_depth -= 1;
        (self.mem.heap_allocs, self.mem.ctx) = heap;
        self.run.nesting -= 1;
        let measured = (self.run.counters, inner_peak);
        (
            self.run.counters,
            self.mem.allocated,
            self.mem.peak,
            self.run.object,
            self.run.silent,
            self.run.const_context,
            self.run.fold,
            self.run.cev_warn,
            self.run.ub_check,
            self.run.contracts_off,
            self.run.depth_base,
            self.run.maxd,
            self.run.keep_notes,
            self.run.rejected,
        ) = saved;
        (self.run.lax, self.mem.lax) = saved_lax;
        self.mem.restore_rejected(saved_mem_rej);
        if charge {
            self.run.counters.steps = measured.0.steps;
            self.run.counters.calls += measured.0.calls;
            self.run.counters.refl += measured.0.refl;
            self.mem.allocated = inner_allocated;
            self.mem.peak = self.mem.peak.max(inner_peak);
            self.mem.heap_allocs += inner_heap_allocs;
            self.run.maxd = self.run.maxd.max(inner_maxd);
        }
        let in_sess = sess.is_some();
        if let Some(sv) = sess {
            self.session_var_end(b, g, p, measured, sv);
        }
        let hit_limit = charge
            && r.as_ref().is_err_and(|f| {
                matches!(f.kind, FailKind::StepLimit | FailKind::DepthLimit | FailKind::MemoryLimit)
            });
        if hit_limit
            && let Err(ref f) = r
            && self.run.var_limit.is_none()
        {
            self.run.var_limit = Some(f.kind);
        }
        let transient = hit_limit || self.run.nesting_hits != nesting_hits0;
        // The placeholder's storage now belongs to the variable, unless this
        // resolution was tainted by a resource limit, a `MAX_NESTING` cutoff,
        // or an ephemeral thaw dependency outside a session (keep the slot for
        // retry reuse so re-resolution neither leaks static storage nor changes
        // the variable's address; `end_thaw_wave` clears it once permanent).
        if in_sess || (!transient && self.run.thaw_depth == 0) {
            self.globals[g as usize].slot = 0;
        }
        if transient {
            self.note_thaw_ephemeral(false);
        }
        let a = self.mem.alloc_of_mut(Ptr::decode(p));
        a.frame = 0;
        // At compat >= 22, an out-of-range unscoped enum conversion in a
        // constant initializer makes the variable non-constant-initialized
        // (clang 22 `VarDecl::evaluateValueImpl`, WP-3787): fail here so
        // `resolve_var_in` falls back to `refold_var_init` (`LAX_READ`).
        let rejected_const_init = self.clang_compat >= 22
            && manifest
            && !lax_read
            && var_rejected.contains(crate::FoldFlags::ENUM_RANGE);
        if let Ok(cv) = r
            && !rejected_const_init
        {
            let unverified = if self.run.checking { 0 } else { flags::UNVERIFIED_INIT };
            a.flags = a.flags & !flags::RESOLVING
                | hu
                | (u16::from(var_rejected.bits()) << flags::REJECTED_SHIFT)
                | unverified;
            if lax_read {
                a.flags |= flags::EXTERNAL;
                a.origin = Origin::External(d);
                a.frame = crate::mem::LAX_READ;
            }
            if !self.run.checking {
                self.has_unverified_vars = true;
            }
            self.thaw_into(b, cv, p, top);
            Ok(p)
        } else {
            a.flags = flags::EXTERNAL | flags::CONST;
            a.origin = Origin::External(d);
            Err(p)
        }
    }

    /// Verifies globals whose initializers were previously evaluated by
    /// `eval_var_init` during an unchecked run (or inside an `Oven::trial`),
    /// before a checked silent fold runs or resumes (WP-3772). Never touches
    /// pre-evaluated `VarEvalState::Value` globals (those carry their reliance
    /// directly from `Ast::eval_rejected`), never allocates in normal
    /// compiles, and iterates to a fixed point across multi-global waves so
    /// transitive dependencies are order-independent.
    #[cold]
    #[inline(never)]
    pub(crate) fn verify_unchecked_vars(&mut self, b: &mut dyn SemaBridge, top: u32) {
        self.has_unverified_vars = false;
        let mut wave: Vec<u32> = Vec::new();
        for (idx, g) in self.globals.iter().enumerate() {
            let GState::Resolved(p) = g.state else { continue };
            if self.run.nesting_provisional.contains_key(&(idx as u32)) {
                continue;
            }
            if self
                .mem
                .alloc_of(Ptr::decode(p))
                .is_ok_and(|a| a.flags & flags::UNVERIFIED_INIT != 0)
            {
                wave.push(idx as u32);
            }
        }
        if wave.is_empty() {
            return;
        }
        let max_passes = wave.len().min(8);
        for _ in 0..max_passes {
            let mut changed = false;
            let mut any_deferred = false;
            for &g in wave.iter().rev() {
                match self.check_global_init(b, g, top) {
                    CheckGlobal::Done(gained) => changed |= gained,
                    CheckGlobal::Deferred => any_deferred = true,
                }
            }
            if any_deferred {
                self.has_unverified_vars = true;
            }
            if wave.len() <= 1 || !changed {
                break;
            }
        }
    }

    /// Re-evaluates global `g`'s initializer in checked mode to stamp any
    /// reliance bits that an earlier unchecked `eval_var_init` could have
    /// missed (e.g. via an unverified memo hit or trial-isolated run; WP-3772).
    #[cold]
    #[inline(never)]
    fn check_global_init(&mut self, b: &mut dyn SemaBridge, g: u32, top: u32) -> CheckGlobal {
        let GState::Resolved(p) = self.globals[g as usize].state else {
            return CheckGlobal::Done(false);
        };
        let GKind::Var(d) = self.globals[g as usize].kind else {
            return CheckGlobal::Done(false);
        };
        let info = var_info(b.ast(), d);
        let Some(init) = info.init else {
            return CheckGlobal::Done(false);
        };
        if self.run.nesting >= MAX_NESTING {
            return CheckGlobal::Deferred;
        }
        let Ok(alloc) = self.mem.alloc_of(Ptr::decode(p)) else {
            return CheckGlobal::Deferred;
        };
        if alloc.flags & flags::RESOLVING != 0 {
            return CheckGlobal::Deferred;
        }
        let lax_read = alloc.frame == crate::mem::LAX_READ;
        // Clear `UNVERIFIED_INIT` up front so nested trials inside `eval_at`
        // cannot re-enter verification of `g`.
        self.mem.alloc_of_mut(Ptr::decode(p)).flags &= !flags::UNVERIFIED_INIT;

        // Match `resolve_var_in`'s `manifest` decision: `NotEvaluated` tries
        // manifest constant-init first (when usable or non-local), falling
        // back to non-manifest refold if constant-init fails.
        let try_manifest =
            info.state == VarEvalState::NotEvaluated && (info.usable || !is_local_var(b.ast(), d));
        let eval_once = |oven: &mut Self, b: &mut dyn SemaBridge, manifest: bool| {
            let saved = (
                oven.run.counters,
                oven.mem.allocated,
                oven.mem.peak,
                oven.run.object,
                oven.run.silent,
                oven.run.const_context,
                oven.run.fold,
                oven.run.fold_outer,
                oven.run.cev_warn,
                oven.run.ub_check,
                oven.run.contracts_off,
                oven.run.checking,
                oven.run.keep_notes,
                oven.mem.check_mask,
                oven.run.rejected,
                oven.run.lax,
                oven.mem.lax,
                oven.run.charge_var_init,
                oven.run.var_limit,
            );
            let saved_mem_rej = oven.mem.save_rejected();
            let mark = oven.mem.mark();
            let heap = (oven.mem.heap_allocs, oven.mem.ctx);
            let ctx = oven.ctx_depth;
            oven.ctx_depth += 1;
            oven.mem.ctx = ctx;
            oven.mem.heap_allocs = 0;
            oven.run.nesting += 1;
            oven.run.counters = Counters::default();
            oven.run.object = Some(d);
            oven.run.silent = true;
            oven.run.const_context = manifest;
            oven.run.fold = u8::from(!manifest);
            // Global initializer verification never redirects lambda captures
            // via the outer fold mode even when invoked at rest (`ctx_depth == 0`,
            // incremented to `1` above; WP-3772).
            oven.run.fold_outer = false;
            oven.run.cev_warn = false;
            oven.run.ub_check = false;
            oven.run.contracts_off = false;
            oven.run.charge_var_init = false;
            oven.run.var_limit = None;
            oven.run.checking = true;
            oven.run.keep_notes = false;
            oven.mem.set_checking(true);
            oven.run.rejected = crate::FoldFlags::NONE;
            // Derive lax mode solely from the variable's own evaluation mode
            // (`lax_read || info.lax`), never from the outer run.
            let lax = lax_read || info.lax;
            (oven.run.lax, oven.mem.lax) = (lax, lax);
            oven.mem.clear_rejected();
            let host = oven.host_enter(crate::host::HostMode::Silent);
            let r = oven.unbound(|o| o.eval_at(b, init, Some(d), top));
            oven.host_leave(host);
            let var_rejected = oven.current_rejected();
            oven.mem.free_heap_of(ctx, &oven.types);
            oven.mem.release(mark, &oven.types);
            oven.ctx_depth -= 1;
            (oven.mem.heap_allocs, oven.mem.ctx) = heap;
            oven.run.nesting -= 1;
            (
                oven.run.counters,
                oven.mem.allocated,
                oven.mem.peak,
                oven.run.object,
                oven.run.silent,
                oven.run.const_context,
                oven.run.fold,
                oven.run.fold_outer,
                oven.run.cev_warn,
                oven.run.ub_check,
                oven.run.contracts_off,
                oven.run.checking,
                oven.run.keep_notes,
                oven.mem.check_mask,
                oven.run.rejected,
                oven.run.lax,
                oven.mem.lax,
                oven.run.charge_var_init,
                oven.run.var_limit,
            ) = saved;
            oven.mem.restore_rejected(saved_mem_rej);
            (r.is_ok(), var_rejected)
        };

        let (mut ok, mut var_rejected) = eval_once(self, b, try_manifest);
        if !ok && try_manifest {
            (ok, var_rejected) = eval_once(self, b, false);
        }
        let mut gained = false;
        if ok && var_rejected.any() && self.mem.alloc_of(Ptr::decode(p)).is_ok() {
            let a = self.mem.alloc_of_mut(Ptr::decode(p));
            let add = u16::from(var_rejected.bits()) << flags::REJECTED_SHIFT;
            if a.flags & add != add {
                a.flags |= add;
                gained = true;
            }
        }
        CheckGlobal::Done(gained)
    }

    // ---- thawing ------------------------------------------------------------

    /// The type flags of a static object of type `ty` thawed from a value
    /// (its lifetime began outside the evaluation): unions, and `mutable`
    /// members whose reads are diagnosed ([expr.const]/5.9).
    fn static_flags(&self, ty: OTy) -> u16 {
        let info = self.types.info(ty);
        (if info.has_union { flags::HAS_UNION } else { 0 })
            | if info.has_mutable { flags::MUTABLE_OUTSIDE } else { 0 }
    }

    /// The static object holding stored constant `cv`.
    pub(crate) fn thaw(&mut self, b: &mut dyn SemaBridge, cv: ConstValueId, top: u32) -> u64 {
        if let Some(&p) = self.thawed.get(&cv) {
            return p;
        }
        self.begin_thaw_wave();
        let q = b.consts().ty(cv);
        let ty = self.types.intern(b, q);
        let size = self.types.size(ty);
        let hu = self.static_flags(ty);
        let p = self.mem.alloc_static(ty, size, flags::CONST | hu, Origin::Const(cv));
        self.thawed.insert(cv, p);
        self.thaw_into(b, cv, p, top);
        self.run.thaw_consts.push(cv);
        self.end_thaw_wave();
        p
    }

    /// Writes stored constant `cv` into the static object at `p`.
    pub(crate) fn thaw_into(&mut self, b: &mut dyn SemaBridge, cv: ConstValueId, p: u64, top: u32) {
        let pp = Ptr::decode(p);
        let base = u64::from(self.mem.statics[(pp.slot & !crate::mem::STATIC_BIT) as usize].base)
            + u64::from(pp.off);
        let aty = self.mem.statics[(pp.slot & !crate::mem::STATIC_BIT) as usize].ty;
        let scalar = match b.consts().get(cv) {
            ConstValue::Scalar(s) => Some(s.ty()),
            ConstValue::Aggregate(_) => None,
        };
        if scalar.is_some() {
            self.thaw_scalar(b, cv, aty, base, top);
            return;
        }
        if matches!(self.types.kind(aty), TyKind::Array { .. }) {
            self.stats.note_array_thaw();
        }
        let (relocs, unions): (Vec<Reloc>, Vec<UnionMember>) = {
            let st = b.consts();
            let Some(img) = st.aggregate(cv) else { return };
            let len = img.bytes.len() as u64;
            let a0 = base as usize;
            self.mem.stat.bytes[a0..a0 + img.bytes.len()].copy_from_slice(img.bytes);
            self.mem.stat.set_init(base, len, true);
            self.mem.stat.set_ptr(base, len, false);
            for r in img.padding {
                self.mem.stat.set_init(base + u64::from(r.start), u64::from(r.len), false);
            }
            (img.relocs.to_vec(), img.unions.to_vec())
        };
        if pp.off == 0 && self.types.info(aty).has_vptr {
            // The dynamic-type words are not part of the image.
            self.thaw_vptrs(b, crate::mem::Sp::Static, base, aty);
        }
        for r in relocs {
            let at = u64::from(r.at);
            let ty = self.deepest_at(aty, at);
            if let TyKind::MemPtr { .. } = self.types.kind(ty) {
                let v = self.mp_thaw(b, r.value);
                let n = self.types.size(ty);
                self.mem.stat.write(base + at, n, v);
                continue;
            }
            if let TyKind::Reflection = self.types.kind(ty) {
                let v = match b.consts().scalar(r.value) {
                    Some(Scalar::Reflection { id, alignment, .. }) => {
                        u128::from(id.bits_with_alignment(alignment))
                    }
                    _ => 0,
                };
                self.mem.stat.write(base + at, 8, v);
                continue;
            }
            if let Some(Scalar::Pointer { base: PtrBase::LabelDiff { .. }, .. }) =
                b.consts().scalar(r.value)
            {
                // A label address difference has no value an evaluation
                // may read (`Oven::label_diff_cells`).
                let n = value_len(self.types.size(ty), self.types.kind(ty));
                self.mem.stat.set_init(base + at, n, false);
                continue;
            }
            let v = self.thaw_pointer(b, r.value, ty, top, true);
            self.put_thawed_ptr(base + at, v);
        }
        for u in unions {
            let at = u64::from(u.at);
            let idx =
                self.types.unions(aty).iter().filter(|&(o, _)| o == at).find_map(|(_, ut)| {
                    let i = self.types.fields(ut).iter().position(|f| f.decl == u.field)?;
                    Some((i, ut))
                });
            if let Some((i, ut)) = idx {
                self.mem.union_thaw(Ptr::union_key(p, u64::from(pp.off) + at, ut), i as u32);
            }
        }
    }

    fn thaw_scalar(
        &mut self,
        b: &mut dyn SemaBridge,
        cv: ConstValueId,
        ty: OTy,
        base: u64,
        top: u32,
    ) {
        let info = *self.types.info(ty);
        let len = value_len(info.size, info.kind);
        if let TyKind::WideInt { width, signed } = info.kind {
            // Canonical limbs, extended over the object (as `Op::Wide`
            // stores them).
            let w = match b.consts().scalar(cv) {
                Some(Scalar::Int { bits, .. }) => bits.words().to_vec(),
                _ => vec![0],
            };
            let mut w = crate::bigint::extend(&w, (len / 8) as usize, false);
            crate::bigint::canon(&mut w, width, signed);
            for (i, &x) in w.iter().enumerate() {
                self.mem.stat.write(base + i as u64 * 8, 8, u128::from(x));
            }
            self.mem.stat.set_init(base, len, true);
            self.mem.stat.set_ptr(base, len, false);
            return;
        }
        let (v, is_ptr) = match b.consts().scalar(cv) {
            Some(Scalar::Int { bits, .. }) => (bits.to_u128().unwrap_or(0), false),
            Some(Scalar::Bool { value, .. }) => (u128::from(value), false),
            Some(Scalar::Float { bits, .. }) => (bits, false),
            Some(Scalar::Pointer { base: PtrBase::LabelDiff { .. }, .. }) => {
                self.mem.stat.set_init(base, len, false);
                return;
            }
            Some(Scalar::Pointer { .. }) => (0, true),
            Some(Scalar::MemberPtr { .. }) => (self.mp_thaw(b, cv), false),
            Some(Scalar::Reflection { id, alignment, .. }) => {
                (u128::from(id.bits_with_alignment(alignment)), false)
            }
            _ => (0, false),
        };
        if is_ptr {
            let v = self.thaw_ptr(b, cv, ty, top);
            self.mem.stat.set_init(base, len, true);
            self.put_thawed_ptr(base, v);
            return;
        }
        self.mem.stat.write(base, len, v);
        self.mem.stat.set_init(base, len, true);
        self.mem.stat.set_ptr(base, len, false);
    }

    /// Writes thawed pointer register value `v` (tag bits included) to
    /// static byte `abs`, with its pointer mark.
    fn put_thawed_ptr(&mut self, abs: u64, v: u128) {
        let mark = match (v as u64, (v >> 64) as u64) {
            (0, _) => 0,
            (_, tag) => self.mem.set_void_tag(crate::mem::Sp::Static, abs, tag),
        };
        self.mem.stat.write(abs, 8, u128::from(v as u64));
        self.mem.stat.set_ptr_mark(abs, 8, mark);
    }

    /// The VM pointer register value for stored pointer value `cv` of type
    /// `ty`: a `void *` that keeps its designated type gets it back as
    /// its `kbc::VOID_TAG` tag bits (spec/oven.md "Construction").
    pub(crate) fn thaw_ptr(
        &mut self,
        b: &mut dyn SemaBridge,
        cv: ConstValueId,
        ty: OTy,
        top: u32,
    ) -> u128 {
        self.thaw_pointer(b, cv, ty, top, false)
    }

    fn thaw_pointer(
        &mut self,
        b: &mut dyn SemaBridge,
        cv: ConstValueId,
        ty: OTy,
        top: u32,
        stored: bool,
    ) -> u128 {
        let Some(Scalar::Pointer { ty: sty, base, offset, designated, past, unions }) =
            b.consts().scalar(cv)
        else {
            return 0;
        };
        let tag = match designated {
            Some(d) => u128::from(self.types.intern(b, d).0 + 1) << 64,
            None => 0,
        };
        let raw = self.thaw_ptr_raw(b, base, (offset, past), ty, top, stored);
        let v = u128::from(raw) | tag;
        // A pointer into an object holding a union is tagged with every
        // union member its designator enters, the default ones too: a
        // pointer derived from it (`&p->x` of `p = &u.t`) designates the
        // same members (spec/oven.md "Freeze and thaw").
        if unions.is_none() && !self.in_union_object(raw) {
            return v;
        }
        let desig = self.thaw_union_path(b, base, (offset, past), (sty, designated), unions);
        crate::vm::udesig::with_desig(v, desig)
    }

    /// Whether `raw` points into an allocation holding a union.
    #[inline]
    fn in_union_object(&self, raw: u64) -> bool {
        self.mem.alloc_of(Ptr::decode(raw)).is_ok_and(|a| {
            a.flags & flags::HAS_UNION != 0
                || ((a.ty.0 as usize) < self.types.infos.len() && self.types.info(a.ty).has_union)
        })
    }

    /// The union member designator (`vm/udesig.rs`) of a pointer thawed
    /// with union path `p` (WP-2200): each union member its designator
    /// enters (`kiln_ast::consts::union_members_entered`: the listed one,
    /// else the default), as its union and index, outermost first.
    #[cold]
    #[inline(never)]
    fn thaw_union_path(
        &mut self,
        b: &mut dyn SemaBridge,
        base: PtrBase,
        (offset, past): (u64, bool),
        (sty, designated): (QualType, Option<QualType>),
        p: UnionPath,
    ) -> u32 {
        let sel = b.consts().union_path(p).to_vec();
        let ast = b.ast();
        let root = match base {
            PtrBase::Decl(d) | PtrBase::Temporary(d) => ast.decls.get(d).ty(),
            PtrBase::Const(c) => Some(ast.consts.ty(c)),
            _ => None,
        };
        let pointee = designated.or_else(|| ast.types.pointee(sty));
        let fields = match (root, pointee) {
            (Some(r), Some(pt)) => {
                kiln_ast::consts::union_members_entered(ast, r, offset, pt, past, &sel)
            }
            _ => sel,
        };
        let mut t = 0;
        for f in fields {
            let ast = b.ast();
            let Some(parent) = ast.decls.get(f).ctx() else { continue };
            let Some(rq) = ast.decls.get(ast.first(parent)).ty() else { continue };
            let u = self.types.intern(b, rq);
            let Some(i) = self.types.fields(u).iter().position(|x| x.decl == f) else { continue };
            t = self.udesig.extend(t, u, i as u32);
        }
        t
    }

    /// A pointer stored in an aggregate, whether initialized directly or
    /// thawed from a relocation, needs the target's identity, layout and
    /// extent. Following the pointers in its value here would
    /// recursively thaw the entire graph, including cycles. Reserve the
    /// ordinary initializer slot and leave the global unresolved until a
    /// name or a loaded pointer needs it. Scalar pointer variables use
    /// the eager path (WP-7020).
    pub(crate) fn reserve_pointee(&mut self, b: &mut dyn SemaBridge, g: u32) -> Option<u64> {
        let GKind::Var(d) = self.globals[g as usize].kind else { return None };
        let info = var_info(b.ast(), d);
        if !(info.usable || info.lax)
            || info.init.is_none()
            || info.init_final
            || matches!(info.state, VarEvalState::Evaluating)
        {
            return None;
        }
        let ty = self.types.intern(b, info.ty);
        if !self.types.info(ty).has_ptr {
            return None;
        }
        let slot = self.globals[g as usize].slot;
        if slot != 0
            && self
                .mem
                .alloc_of(Ptr::decode(slot))
                .is_ok_and(|a| a.ty == ty && a.flags & flags::RESOLVING != 0)
        {
            return Some(slot);
        }
        Some(self.placeholder(g, ty, d))
    }

    /// When a stored pointer enters a register, make its target available
    /// to all the operations that can use it (including builtins and
    /// aggregate copies). During initialization the object's current
    /// binding takes precedence over its reserved address.
    pub(crate) fn loaded_pointer(&mut self, b: &mut dyn SemaBridge, v: u128, fb: usize) -> u128 {
        let p = Ptr::decode(v as u64);
        let Ok(a) = self.mem.alloc_of(p) else { return v };
        if a.flags & flags::RESOLVING == 0 {
            return v;
        }
        let Origin::Global(d) = a.origin else { return v };
        let g = self.global_map[&d];
        let addr = match self.globals[g as usize].state {
            GState::Unresolved => {
                let cur = self.stack.last().unwrap().func;
                let top = fb + self.funcs[cur as usize].nregs as usize + 1;
                self.resolve_global(b, g, top as u32)
            }
            // A trial can resolve the object into fresh storage. The
            // list still holds the reserved address on subsequent loads.
            GState::Resolved(addr) => addr,
            GState::Bound(addr) => {
                // As for GlobalAddr, a read during construction sees the
                // current object and cannot be memoized across bindings.
                self.run.impure += 1;
                addr
            }
        };
        v & !u128::from(u64::MAX) | u128::from(Ptr::with_off(addr, u64::from(p.off), p.past))
    }

    fn thaw_ptr_raw(
        &mut self,
        b: &mut dyn SemaBridge,
        base: PtrBase,
        (offset, past): (u64, bool),
        ty: OTy,
        top: u32,
        stored: bool,
    ) -> u64 {
        let pointee = match self.types.kind(ty) {
            TyKind::Ptr(p) => Some(p),
            _ => None,
        };
        let root = match base {
            PtrBase::Function(d) => {
                let f = self.func_index(b.ast(), d);
                return fn_ptr(f);
            }
            PtrBase::Decl(d) => {
                let g = self.global_index(b.ast(), d);
                let state = self.globals[g as usize].state;
                let (p, check_eph) = match state {
                    GState::Bound(p) => {
                        self.run.impure += 1;
                        self.note_thaw_ephemeral(true);
                        (p, false)
                    }
                    GState::Resolved(p) => {
                        let p = if !self.run.nesting_provisional.is_empty()
                            && let Some(&prov_depth) = self.run.nesting_provisional.get(&g)
                        {
                            if self.run.nesting < prov_depth {
                                self.run.nesting_provisional.remove(&g);
                                self.globals[g as usize].state = GState::Unresolved;
                                self.resolve_global(b, g, top)
                            } else {
                                self.run.nesting_hits += 1;
                                self.run.impure += 1;
                                self.note_thaw_ephemeral(false);
                                p
                            }
                        } else {
                            p
                        };
                        (p, true)
                    }
                    GState::Unresolved if stored && let Some(p) = self.reserve_pointee(b, g) => {
                        // The reservation is stable. The table stores no
                        // value or binding of the target: loaded_pointer
                        // follows the current binding at each use.
                        (p, false)
                    }
                    GState::Unresolved => (self.resolve_global(b, g, top), true),
                };
                if check_eph {
                    let (eph, bound) = self.is_ephemeral_global(g, p);
                    if eph {
                        if bound {
                            self.run.impure += 1;
                        }
                        self.note_thaw_ephemeral(bound);
                    }
                }
                p
            }
            // The object of the literal's own evaluation: a pointer frozen
            // from `"a"` thaws to the object `"a"` creates, so it compares
            // equal to itself and unspecified to other literals.
            PtrBase::StringLit { lit, origin } => {
                let ast = b.ast();
                let (enc, units) = (ast.strings.encoding(lit), ast.strings.unit_count(lit));
                let cq = match enc {
                    StringEncoding::Ordinary => QualType::CHAR,
                    StringEncoding::Utf8 => QualType::CHAR8,
                    StringEncoding::Utf16 => QualType::CHAR16,
                    StringEncoding::Utf32 => QualType::CHAR32,
                    StringEncoding::Wide16 | StringEncoding::Wide32 => QualType::WCHAR,
                };
                let g = match self.lit_exprs.get(&origin) {
                    Some(&g) => g,
                    None => {
                        let et = self.types.intern(b, cq);
                        let at = self.types.array_of(et, units + 1);
                        self.string_expr_index(origin, lit, at)
                    }
                };
                match self.globals[g as usize].state {
                    GState::Resolved(p) | GState::Bound(p) => p,
                    GState::Unresolved => self.resolve_global(b, g, top),
                }
            }
            PtrBase::Const(c) => {
                let p = self.thaw(b, c, top);
                if !self.run.provisional_thawed.is_empty()
                    && self.run.provisional_thawed.contains(&c)
                {
                    let bound = !self.run.bound_tainted_thawed.is_empty()
                        && self.run.bound_tainted_thawed.contains(&c);
                    if bound {
                        self.run.impure += 1;
                    }
                    self.note_thaw_ephemeral(bound);
                }
                p
            }
            PtrBase::Temporary(d) => {
                let p = self.resolve_let(b, d, top);
                if !self.run.provisional_lets.is_empty() && self.run.provisional_lets.contains(&d) {
                    let bound = !self.run.bound_tainted_lets.is_empty()
                        && self.run.bound_tainted_lets.contains(&d);
                    if bound {
                        self.run.impure += 1;
                    }
                    self.note_thaw_ephemeral(bound);
                }
                p
            }
            // The one object `typeid` evaluates to, so a thawed `&typeid(T)`
            // compares equal to a fresh one.
            PtrBase::TypeInfo(q) => self.type_info(q, pointee.unwrap_or(ty)),
            PtrBase::Label { origin, .. } => self.label_addr(b, origin),
            // An integer cast to a pointer points at nothing again
            // (`mem::NOWHERE`, frame slot 0, the integer its offset).
            // Never thawed as a pointer (`thaw_scalar`); points at nothing.
            PtrBase::LabelDiff { .. } => return crate::mem::NOWHERE,
            PtrBase::Absolute => {
                let off = u32::try_from(offset).unwrap_or(u32::MAX);
                return Ptr::with_off(crate::mem::NOWHERE, u64::from(off), false);
            }
        };
        let rp = Ptr::decode(root);
        let Some(a) = self.alloc_any(rp).copied() else { return root };
        // A stored past-the-end bit (`Scalar::Pointer` `past`), else one
        // inferred: at the end of the complete object, or where no
        // subobject of the pointee type starts. An array of unknown bound
        // has no end.
        let past = past
            || !(self.types.kind(a.ty) == TyKind::Opaque && self.is_unsized_array(b.ast(), root))
                && match pointee {
                    Some(pt) if !matches!(self.types.kind(pt), TyKind::Void | TyKind::Opaque) => {
                        offset >= u64::from(a.size) || !self.types.has_subobject(a.ty, offset, pt)
                    }
                    _ => offset >= u64::from(a.size),
                };
        Ptr::with_off(root, offset, past)
    }
}

/// Whether an array whose bound was unknown where initializer `e` was
/// written is named in it, whatever completed the array since.
fn names_unsized_array(ast: &Ast, e: ExprId) -> bool {
    let mut stack = vec![e];
    while let Some(x) = stack.pop() {
        let ty = ast.exprs.get(x).ty();
        if matches!(ast.types.canonical_view(ty), kiln_ast::types::TypeView::IncompleteArray(_)) {
            return true;
        }
        ast.exprs.children_into(x, &ast.lists, &mut stack);
    }
    false
}

fn ast_first(b: &dyn SemaBridge, d: DeclId) -> DeclId {
    b.ast().first(d)
}

/// The `MaterializeTemporaryExpr` that created static temporary `t` (in
/// its extending variable's initializer), for "temporary created here".
pub(crate) fn let_mte(ast: &Ast, t: DeclId) -> Option<ExprId> {
    let ext = ast.decls.lifetime_extended(t)?.extending;
    let init = ast.redecls_of(ext).find_map(|r| ast.decls.var(r).and_then(|v| v.init))?;
    let mut work = vec![init];
    while let Some(e) = work.pop() {
        if ast.exprs.get(e).kind() == ExprKind::MaterializeTemporaryExpr
            && ast.exprs.lifetime_extended_temporary(e) == Some(t)
        {
            return Some(e);
        }
        ast.exprs.children_into(e, &ast.lists, &mut work);
    }
    None
}

/// clang's `Expr::getExprLoc` for an evaluation root, as far as it
/// differs from kiln's node location: wrappers are looked through, a
/// `CallExpr` is at its callee's start and a `CXXMemberCallExpr` at the
/// member name.
pub(crate) fn expr_loc(ast: &Ast, mut e: ExprId) -> Loc {
    let x = &ast.exprs;
    loop {
        let k = x.get(e).kind();
        e = match k {
            ExprKind::ConstantExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ImplicitCastExpr => x.operand(e),
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr => {
                let c = x.callee(e);
                let c =
                    if x.get(c).kind() == ExprKind::ImplicitCastExpr { x.operand(c) } else { c };
                let ck = x.get(c).kind();
                if ck == ExprKind::DeclRefExpr {
                    return ast.templates.expr_begin.get(c).copied().unwrap_or(x.get(c).loc());
                }
                if ck == ExprKind::MemberExpr {
                    return x.get(c).loc();
                }
                return x.get(e).loc();
            }
            _ => return x.get(e).loc(),
        };
    }
}
