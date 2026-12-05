//! `decltype` ([dcl.type.decltype]), `decltype(auto)` and deduced return
//! types ([dcl.spec.auto], [dcl.type.auto.deduct]; spec/sema.md §4.3.1).

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::{ExprFlags, ExprKind, ValueCategory};
use kiln_ast::types::{AutoKeyword, Quals, TypeFlags, TypeView};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::DiagId;
use kiln_source::Loc;

use crate::Sema;

/// A call whose incomplete class prvalue result is checked at the end of
/// the enclosing `decltype` operand ([dcl.type.decltype]/2).
#[derive(Clone, Copy, Debug)]
pub(crate) struct DeferredCall {
    /// The call's location (its node's).
    pub loc: Loc,
    /// The result type.
    pub ty: QualType,
    /// The function the callee names.
    pub callee: Option<DeclId>,
    /// Where the callee begins (the diagnostic's location).
    pub at: Loc,
}

/// Marker bit on `Sema::decltype_calls` depth entries pushed by
/// [`Sema::enter_noexcept_expr`] (WP-3956): clears clang's `LambdaContextDecl`
/// without matching `decltype`'s `depth == self.unevaluated` checks.
const NOEXCEPT_EXPR_BIT: u32 = 1 << 31;

/// Whether a `noexcept` function type converts to a potentially-throwing
/// function pattern (`[temp.deduct.call]/4.3`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum FnExcConv {
    /// Allow `noexcept` -> potentially-throwing conversion (variable/return `auto` deduction).
    AllowNothrowToThrowing,
    /// Require exact exception-specification equality (template parameter placeholder matching).
    Exact,
}

/// Options controlling [`Sema::deduce_match_in`].
#[derive(Clone, Copy)]
struct DeduceMatchOpts {
    /// Whether `[conv.qual]` allows `p` to add cv-qualifiers absent from `a`
    /// at this level.
    allow_qual: bool,
    /// True once below the top-level pointer, member pointer, or reference.
    ptr_level: bool,
    /// True once below a pointer, member pointer, or function type (CWG 1584).
    under_ptr: bool,
    /// Exception-specification matching policy for function types.
    fn_exc: FnExcConv,
}

impl DeduceMatchOpts {
    const fn descend_ptr(self, pq: Quals) -> Self {
        Self {
            allow_qual: self.allow_qual && (!self.ptr_level || pq.contains(Quals::CONST)),
            ptr_level: true,
            under_ptr: true,
            fn_exc: self.fn_exc,
        }
    }

    const fn check_ptr_quals(self, pq: Quals, aq: Quals) -> bool {
        !self.ptr_level || (pq.contains(aq) && (self.allow_qual || aq.contains(pq)))
    }
}

impl Sema<'_, '_> {
    /// Enters the operand of `decltype(e)`: unevaluated, calls of an
    /// incomplete class result deferred ([dcl.type.decltype]/2), and clang's
    /// `LambdaContextDecl` cleared (WP-3956).
    pub fn enter_decltype(&mut self) {
        self.enter_unevaluated();
        self.decltype_calls.push((self.unevaluated, Vec::new()));
    }

    /// Leaves the operand `e` (`None` after a parse error) of
    /// `decltype(e)`: the deferred calls other than `e` itself (under
    /// parentheses and as the right operand of a comma) need a complete
    /// result type (clang `ActOnDecltypeExpression`).
    pub fn exit_decltype(&mut self, e: Option<ExprId>) {
        self.exit_unevaluated();
        let Some((_, calls)) = self.decltype_calls.pop() else { return };
        if calls.is_empty() {
            return;
        }
        let exempt = e.and_then(|e| self.decltype_top_call(e));
        for c in calls {
            if Some(c.loc) != exempt && self.check_call_return(c) {
                // The destructor check `maybe_bind_temporary` deferred.
                if let Some(class) =
                    self.ast.types.as_record(c.ty).and_then(|r| self.ast.definition(r))
                {
                    let _ = self.check_temporary_dtor(class, c.ty, c.at);
                }
            }
        }
    }

    /// Enters the operand of `noexcept(e)`: unevaluated, with clang's
    /// `LambdaContextDecl` cleared (WP-3956).
    pub fn enter_noexcept_expr(&mut self) {
        self.enter_unevaluated();
        self.decltype_calls.push((self.unevaluated | NOEXCEPT_EXPR_BIT, Vec::new()));
    }

    /// Leaves the operand of `noexcept(e)`.
    pub fn exit_noexcept_expr(&mut self) {
        self.exit_unevaluated();
        let _ = self.decltype_calls.pop();
    }

    /// The location of the call `e` denotes for [dcl.type.decltype]/2.
    fn decltype_top_call(&self, e: ExprId) -> Option<Loc> {
        let mut e = e;
        for _ in 0..1024 {
            let n = self.ast.exprs.get(e);
            match n.kind() {
                ExprKind::ParenExpr => e = self.ast.exprs.operand(e),
                ExprKind::BinaryOperator
                    if self.ast.exprs.binary_op(e) == kiln_ast::expr::BinaryOp::Comma =>
                {
                    e = self.ast.exprs.operands(e)[1];
                }
                ExprKind::CallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr => return Some(n.loc()),
                _ => return None,
            }
        }
        None
    }

    /// clang's `CheckCallReturnType`: a prvalue result needs a complete
    /// type ([expr.call]/14). False after reporting that it does not.
    pub(crate) fn check_call_return(&mut self, c: DeferredCall) -> bool {
        if self.require_complete(c.ty, c.loc) {
            return true;
        }
        let msg = match c.callee {
            Some(d) => {
                let name = self.decl_name(d);
                let note = self
                    .diag(DiagId::note_entity_declared_at, self.ast.decls.get(d).loc())
                    .arg(format!("'{name}'"));
                self.diag(DiagId::sema_call_incomplete_return, c.at)
                    .arg(format!("'{name}'"))
                    .arg(self.ty_arg(c.ty))
                    .with_note(note)
            }
            None => {
                self.diag(DiagId::sema_call_function_incomplete_return, c.at).arg(self.ty_arg(c.ty))
            }
        };
        self.emit(self.incomplete_note(msg, c.ty));
        false
    }

    /// `_Atomic ( t )` (C11 6.7.2.4, a clang extension in C++): the atomic
    /// type of `t`, or `None` after diagnosing an array, function,
    /// reference, atomic, cv-qualified or `_BitInt` `t` (clang
    /// `BuildAtomicType`, which rejects every bit-precise integer type).
    /// A dependent `t` is checked at instantiation.
    pub fn act_on_atomic_type(&mut self, t: QualType, loc: Loc) -> Option<QualType> {
        if t == QualType::ERROR {
            return None;
        }
        let dependent = self.ast.types.qflags(t).intersects(TypeFlags::DEPENDENT);
        if !dependent {
            let c = self.ast.types.canonical(t);
            let bad = match self.ast.types.view(c.ty()) {
                _ if self.ast.types.is_array(c) => Some(0),
                TypeView::Function(_) => Some(1),
                TypeView::LValueRef(_) | TypeView::RValueRef(_) => Some(2),
                TypeView::Atomic(_) => Some(3),
                _ if !c.quals().is_empty() => Some(4),
                TypeView::BitInt { .. } => Some(5),
                _ => None,
            };
            if let Some(k) = bad {
                let msg = self
                    .diag(DiagId::sema_atomic_specifier_bad_type, loc)
                    .arg(k.to_string())
                    .arg(self.ty_arg(t));
                self.emit(msg);
                return None;
            }
        }
        let r = self.ast.types.atomic(t);
        // Where substitution diagnoses the operand (§5.8 written
        // locations): the `_Atomic` of the template definition.
        if dependent {
            self.note_written_loc(crate::templ::written::WrittenKey::Type(r), loc);
        }
        Some(r)
    }

    /// `decltype ( e )` ([dcl.type.decltype]/1): the type `decltype(e)`
    /// sugar over the computed type, or `None` when `e` is erroneous.
    /// `e` was parsed as an unevaluated operand.
    pub fn act_on_decltype(&mut self, e: ExprId, _loc: Loc, _rparen: Loc) -> Option<QualType> {
        let e = self.resolve_single_overload_candidate(e);
        if self.is_err_expr(e) || self.check_overload_use(e) {
            return None;
        }
        // `decltype(C::f)` of a non-static member function: the operand is
        // a full-expression ([intro.execution]/5) naming the member without
        // an object ([expr.prim.id.general]/4), diagnosed here so that a
        // substitution fails in its SFINAE context ([temp.deduct.general]/8).
        let x = self.ignore_parens(e);
        if let Some(r) = self.member_refs.get(&x).copied()
            && r.error
            && self.kind_of(r.decl) == DeclKind::CXXMethod
        {
            self.member_refs.remove(&x);
            self.error(DiagId::sema_member_call_without_object, self.eloc(x));
            return None;
        }
        // A bound member function or builtin function operand can only be
        // called ([expr.ref]/7.3.2); clang's `CheckPlaceholderExpr` rejects
        // it, so a substitution forming one fails ([temp.deduct.general]/8).
        // Outside SFINAE a bound member function taking no arguments is
        // recovered as its call (WP-832).
        let e = self.recover_bound_member(e);
        if self.is_err_expr(e) || self.check_builtin_fn_use(e) {
            return None;
        }
        self.check_unevaluated_side_effects(e);
        // An instantiation-dependent operand: the type is computed at
        // instantiation, canonically `DependentDecltype` (clang's
        // `getDecltypeType`; the underlying type is `<dependent type>` for a
        // type-dependent operand).
        let deps = self.ast.exprs.get(e).deps();
        if deps.contains(kiln_ast::expr::ExprDeps::INSTANTIATION)
            && !self.names_template_local(e, deps)
        {
            let u = if deps.contains(kiln_ast::expr::ExprDeps::TYPE) {
                QualType::DEPENDENT
            } else {
                self.decltype_of(e)
            };
            let p = self.dependent_profile(e);
            return Some(self.ast.types.decltype_type(e, u, Some(p)));
        }
        let u = self.decltype_of(e);
        Some(self.ast.types.decltype_type(e, u, None))
    }

    /// Whether the `decltype` operand `e` (with dependence `deps`) is
    /// instantiation-dependent only through references to variables or
    /// parameters with automatic storage of a template whose types are
    /// not dependent (`std::vector<int> V; decltype(V)`, `decltype((V))`,
    /// `decltype(t + 1)` of an `int t` parameter of a function template).
    /// Such a reference is instantiation-dependent only so that
    /// instantiation rebinds it to the instantiated local (`decl_deps`);
    /// clang's `computeDependence(DeclRefExpr *)` does not make it so, so
    /// the `decltype` is not dependent: `decltype(V)::iterator` names a
    /// member of a known class ([temp.dep.type]/7, LLVM's
    /// MappedIteratorTest.cpp), and a signature's `decltype(t + 1)`
    /// mangles as `i`, not `DTplfp_Li1EE` (spec/abi.md §8.15, WP-1736).
    fn names_template_local(&self, e: ExprId, deps: kiln_ast::expr::ExprDeps) -> bool {
        if deps != kiln_ast::expr::ExprDeps::INSTANTIATION {
            return false;
        }
        let mut stack = vec![e];
        let mut kids = Vec::new();
        while let Some(x) = stack.pop() {
            let n = *self.ast.exprs.get(x);
            let d = n.deps();
            if !d.contains(kiln_ast::expr::ExprDeps::INSTANTIATION) {
                continue;
            }
            if d != kiln_ast::expr::ExprDeps::INSTANTIATION
                || self.ast.types.qflags(n.ty()).intersects(
                    TypeFlags::DEPENDENT_INSTANTIATION
                        | TypeFlags::UNEXPANDED_PACK
                        | TypeFlags::UNDEDUCED,
                )
            {
                return false;
            }
            match n.kind() {
                ExprKind::DeclRefExpr => {
                    if !self.is_template_local(x) {
                        return false;
                    }
                }
                // A member of a class local to the template is a source
                // of its own.
                ExprKind::MemberExpr
                    if self.ast.decls.get(self.ast.exprs.decl(x)).has(DeclFlags::DEPENDENT_CTX) =>
                {
                    return false;
                }
                // The forms whose dependence is their operands' alone.
                ExprKind::ParenExpr
                | ExprKind::ImplicitCastExpr
                | ExprKind::UnaryOperator
                | ExprKind::BinaryOperator
                | ExprKind::CompoundAssignOperator
                | ExprKind::ConditionalOperator
                | ExprKind::ArraySubscriptExpr
                | ExprKind::CallExpr
                | ExprKind::CXXOperatorCallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::MemberExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::ConstantExpr => {
                    kids.clear();
                    self.ast.exprs.children_into(x, &self.ast.lists, &mut kids);
                    let before = stack.len();
                    stack.extend(kids.iter().copied().filter(|&k| {
                        self.ast
                            .exprs
                            .get(k)
                            .deps()
                            .contains(kiln_ast::expr::ExprDeps::INSTANTIATION)
                    }));
                    // No operand explains the dependence: the node has a
                    // source of its own (a qualifier, template arguments).
                    if stack.len() == before {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }

    /// Whether the `DeclRefExpr` `x` names a variable or parameter with
    /// automatic storage whose type is not dependent.
    fn is_template_local(&self, x: ExprId) -> bool {
        if self
            .ast
            .exprs
            .decl_ref_extra(x)
            .is_some_and(|r| r.qualifier.is_some() || r.template_args.is_some())
        {
            return false;
        }
        let d = self.ast.exprs.decl(x);
        matches!(self.kind_of(d), DeclKind::Var | DeclKind::ParmVar)
            && self.has_local_storage(d)
            && self.ast.decls.get(d).ty().is_some_and(|t| {
                !self.ast.types.qflags(t).intersects(
                    TypeFlags::DEPENDENT_INSTANTIATION
                        | TypeFlags::UNEXPANDED_PACK
                        | TypeFlags::UNDEDUCED,
                )
            })
    }

    /// The type `decltype(e)` denotes ([dcl.type.decltype]/1): the
    /// declared type of an unparenthesized id-expression or class member
    /// access; otherwise `T&&` for an xvalue, `T&` for an lvalue and `T`
    /// for a prvalue.
    pub(crate) fn decltype_of(&mut self, e: ExprId) -> QualType {
        let n = *self.ast.exprs.get(e);
        if matches!(n.kind(), ExprKind::DeclRefExpr | ExprKind::MemberExpr) {
            let d = self.ast.exprs.decl(e);
            // An enumerator inside its enumeration's body has the type
            // of its initializing value ([dcl.enum]/5).
            if let Some(t) = self.enumerator_pre_brace_type(d) {
                return t;
            }
            if let Some(t) = self.ast.decls.get(d).ty() {
                return t;
            }
        }
        // An unparenthesized splice-expression designating an object: the
        // object's type ([dcl.type.decltype]/1.4), not a reference to it.
        // A variable or a member subobject is named by a reference above
        // and has its declared type.
        if self.splice_objects.contains(&e) {
            return n.ty();
        }
        if n.kind() == ExprKind::SubstNonTypeTemplateParmExpr
            && self.ast.types.as_record(n.ty()).is_some()
            && !n.has(ExprFlags::REFERENCE_PARAMETER)
            && (self.names_template_param_object(self.ast.exprs.subst_replacement(e))
                || self.nttp_never_reference(self.ast.exprs.subst_parameter(e)))
        {
            // A template parameter object ([temp.param]/8): the
            // parameter's (deduced) class type, without the `const` of
            // the object ([dcl.type.decltype]/1.3). A parameter of
            // reference type (`const X &`, `auto &`, or `decltype(auto)`
            // deduced as one) names its argument: the reference type.
            return crate::conv::strip_cv(self, n.ty());
        }
        match n.value_category() {
            ValueCategory::LValue => self.ast.types.lvalue_ref_to(n.ty()),
            ValueCategory::XValue => self.ast.types.rvalue_ref_to(n.ty()),
            ValueCategory::PRValue => n.ty(),
        }
    }

    /// Whether non-type parameter `p` is never a reference: typed by a
    /// non-dependent non-reference type, or by `auto` (`C auto`), which
    /// deduces as a variable does ([temp.param]/6, [dcl.type.auto.deduct]).
    /// Its class-type argument is a template parameter object even when
    /// the substituted argument is still the written one (a
    /// type-constraint's `Of<sp> auto`, whose `sp` names the variable;
    /// WP-1217).
    fn nttp_never_reference(&self, p: DeclId) -> bool {
        let Some(t) = self.ast.decls.get(p).ty() else { return false };
        let t = self.ast.types.canonical(t);
        match self.ast.types.view(t.ty()) {
            TypeView::Auto { keyword: AutoKeyword::Auto, deduced: None, .. } => true,
            _ => !self.ast.types.is_dependent(t) && !self.ast.types.is_reference(t),
        }
    }

    /// Whether `e` (a substituted non-type template argument) names a
    /// template parameter object ([temp.param]/8).
    fn names_template_param_object(&self, e: ExprId) -> bool {
        let x = &self.ast.exprs;
        x.get(e).kind() == ExprKind::DeclRefExpr
            && self.kind_of(x.decl(e)) == DeclKind::TemplateParamObject
    }

    /// The keyword of an undeduced placeholder type `q` (`auto`,
    /// `decltype(auto)`), if `q` is one (looking through a top-level
    /// address space so `AS1 auto` deduces as a top-level placeholder).
    pub(crate) fn undeduced_keyword(&self, q: QualType) -> Option<AutoKeyword> {
        let c = self.ast.types.without_addr_space(self.ast.types.canonical(q));
        match self.ast.types.view(c.ty()) {
            TypeView::Auto { keyword, deduced: None, .. } => Some(keyword),
            _ => None,
        }
    }

    /// Whether `q` is an rvalue reference to an unqualified undeduced
    /// `auto` or `__auto_type`, which can collapse when deduction supplies a reference.
    pub(crate) fn is_auto_forwarding_reference(&self, q: QualType) -> bool {
        let t = &self.ast.types;
        let TypeView::RValueRef(p) = t.canonical_view(q) else { return false };
        matches!(self.undeduced_keyword(p), Some(AutoKeyword::Auto | AutoKeyword::GnuAutoType))
            && t.canonical(p).quals().is_empty()
            && t.addr_space(p) == kiln_ast::types::AddrSpace::DEFAULT
    }

    /// The type deduced for the placeholder `declared` from `e`
    /// ([dcl.type.auto.deduct]/4): for `auto`, the decayed type of `e`
    /// without top-level qualifiers (cv and address space), plus the
    /// qualifiers written on `declared`; for `decltype(auto)`,
    /// `decltype(e)`.
    pub(crate) fn deduce_placeholder(&mut self, declared: QualType, e: ExprId) -> QualType {
        if self.is_err_expr(e) {
            return QualType::ERROR;
        }
        if self.undeduced_keyword(declared) == Some(AutoKeyword::DecltypeAuto) {
            // `decltype(auto)` admits no written cv; the only qualifier is
            // the `const` `constexpr` adds ([dcl.constexpr]/6), which a
            // reference ignores.
            let t = self.decltype_of(e);
            if t == QualType::ERROR || self.ast.types.is_reference(t) {
                return t;
            }
            let q = declared.quals();
            let t = if q.is_empty() { t } else { self.ast.types.qualify(t, q) };
            let space = self.ast.types.addr_space(declared);
            return if space == kiln_ast::types::AddrSpace::DEFAULT {
                t
            } else {
                self.ast.types.with_addr_space(t, space)
            };
        }
        let ety = self.ast.exprs.get(e).ty();
        let t = &self.ast.types;
        let base = if t.is_array(ety) {
            let el = t.element(ety).unwrap_or(QualType::ERROR);
            self.ast.types.pointer_to(el)
        } else if t.is_function(ety) {
            self.ast.types.pointer_to(ety)
        } else {
            crate::conv::strip_cv(self, ety)
        };
        let q = declared.quals();
        let base = if q.is_empty() { base } else { self.ast.types.qualify(base, q) };
        let space = self.ast.types.addr_space(declared);
        if space == kiln_ast::types::AddrSpace::DEFAULT {
            base
        } else {
            self.ast.types.with_addr_space(base, space)
        }
    }

    /// True if `q` is an undeduced `auto` under zero or more pointer and
    /// reference declarators and function return types (`auto`, `const
    /// auto &`, `auto **`, `auto (*)(int) -> auto`, ...;
    /// [dcl.spec.auto.general]/3, [`Sema::placeholder_step`]).
    pub(crate) fn contains_undeduced_auto(&self, q: QualType) -> bool {
        self.contained_placeholder(q).is_some()
    }

    /// The type deduced for a declared type `declared` containing a
    /// placeholder from initializer `e` ([dcl.type.auto.deduct]/4): a
    /// top-level placeholder as [`Self::deduce_placeholder`]; otherwise
    /// template argument deduction from a call ([temp.deduct.call]/2-4)
    /// with `auto` as the template parameter, restricted to the pointer
    /// and reference declarators [`Self::contains_undeduced_auto`]
    /// admits. `None` when deduction fails (the caller reports).
    pub(crate) fn deduce_from(&mut self, declared: QualType, e: ExprId) -> Option<QualType> {
        // A function template-id resolved early: clang's `DeduceAutoType`
        // resolves it again (`ResolveOverloadForDeduction`, or
        // `CheckPlaceholderExpr` for `decltype(auto)`).
        self.rerun_template_id_single(e);
        if self.undeduced_keyword(declared).is_some() {
            return Some(self.deduce_placeholder(declared, e));
        }
        if self.is_err_expr(e) {
            return Some(QualType::ERROR);
        }
        let n = *self.ast.exprs.get(e);
        self.deduce_from_parts(declared, n.ty(), n.value_category() == ValueCategory::LValue)
    }

    /// [`Self::deduce_from`] for an initializer of type `ety`, an lvalue
    /// if `lvalue`, below a top-level placeholder.
    pub(crate) fn deduce_from_parts(
        &mut self,
        declared: QualType,
        ety: QualType,
        lvalue: bool,
    ) -> Option<QualType> {
        let t = &self.ast.types;
        // The declarator's own reference node keeps its pointee's sugar
        // (`auto (&r) = x;` is `int (&)`, WP-191).
        let view = match t.view(declared.ty()) {
            v @ (TypeView::LValueRef(_) | TypeView::RValueRef(_)) => v,
            _ => t.canonical_view(declared),
        };
        match view {
            TypeView::LValueRef(p) | TypeView::RValueRef(p) => {
                let rref = matches!(t.canonical_view(declared), TypeView::RValueRef(_));
                // A forwarding reference `auto &&` bound to an lvalue
                // deduces `A &` ([temp.deduct.call]/3); the reference
                // collapses ([dcl.ref]/7).
                if lvalue && self.is_auto_forwarding_reference(declared) {
                    return Some(self.ast.types.lvalue_ref_to(ety));
                }
                let inner = self.deduce_match_in(
                    p,
                    ety,
                    DeduceMatchOpts {
                        allow_qual: true,
                        ptr_level: true,
                        under_ptr: false,
                        fn_exc: FnExcConv::AllowNothrowToThrowing,
                    },
                )?;
                Some(if rref {
                    self.ast.types.rvalue_ref_to(inner)
                } else {
                    self.ast.types.lvalue_ref_to(inner)
                })
            }
            _ => {
                // A non-reference P: A decays and loses its top-level cv
                // and address space ([temp.deduct.call]/2).
                let a = if t.is_array(ety) {
                    let el = t.element(ety).unwrap_or(QualType::ERROR);
                    self.ast.types.pointer_to(el)
                } else if t.is_function(ety) {
                    self.ast.types.pointer_to(ety)
                } else {
                    crate::conv::strip_cv(self, ety)
                };
                let space = self.ast.types.addr_space(declared);
                if space != kiln_ast::types::AddrSpace::DEFAULT {
                    let inner_p = self.ast.types.without_addr_space(declared);
                    let r = self.deduce_match(inner_p, a)?;
                    return Some(self.ast.types.with_addr_space(r, space));
                }
                self.deduce_match(declared, a)
            }
        }
    }

    /// The type deduced for `declared` from an lvalue of function type
    /// `fty` (the static member function specialization a member
    /// template-id names, [temp.deduct.call]/6 via [over.over]/3):
    /// `decltype(auto)` gives `fty &` (clang deduces from the resolved
    /// member access), `auto` the decayed pointer.
    pub(crate) fn deduce_from_function_lvalue(
        &mut self,
        declared: QualType,
        fty: QualType,
    ) -> Option<QualType> {
        match self.undeduced_keyword(declared) {
            Some(AutoKeyword::DecltypeAuto) => Some(self.ast.types.lvalue_ref_to(fty)),
            Some(_) => {
                let p = self.ast.types.pointer_to(fty);
                let q = declared.quals();
                let p = if q.is_empty() { p } else { self.ast.types.qualify(p, q) };
                let space = self.ast.types.addr_space(declared);
                Some(if space == kiln_ast::types::AddrSpace::DEFAULT {
                    p
                } else {
                    self.ast.types.with_addr_space(p, space)
                })
            }
            None => self.deduce_from_parts(declared, fty, true),
        }
    }

    /// Matches `p` (pointers, member pointers, arrays, references and
    /// function return types down to a placeholder) against `a`, returning
    /// `p` with the placeholder replaced; the placeholder deduces `a`
    /// without the cv-qualifiers written on it where [temp.deduct.call]/4.2
    /// and [conv.qual] allow extra qualification. `p`'s own top-level cv is
    /// the caller's.
    pub(crate) fn deduce_match(&mut self, p: QualType, a: QualType) -> Option<QualType> {
        self.deduce_match_in(
            p,
            a,
            DeduceMatchOpts {
                allow_qual: true,
                ptr_level: false,
                under_ptr: false,
                fn_exc: FnExcConv::AllowNothrowToThrowing,
            },
        )
    }

    /// Like [`Self::deduce_match`], but requires exact exception-specification
    /// equality (no `noexcept` -> potentially-throwing function-pointer
    /// conversion). Used by template-parameter placeholder matching
    /// ([`Sema::nttp_placeholder_matches`]) so placeholder function-pointer
    /// partial specializations match consistently with fixed and dependent ones.
    pub(crate) fn deduce_match_exact_exc(&mut self, p: QualType, a: QualType) -> Option<QualType> {
        self.deduce_match_in(
            p,
            a,
            DeduceMatchOpts {
                allow_qual: true,
                ptr_level: false,
                under_ptr: false,
                fn_exc: FnExcConv::Exact,
            },
        )
    }

    /// Recursive worker for [`Self::deduce_match`] and [`Self::deduce_match_exact_exc`].
    fn deduce_match_in(
        &mut self,
        p: QualType,
        a: QualType,
        opts: DeduceMatchOpts,
    ) -> Option<QualType> {
        let t = &self.ast.types;
        let pq = t.canonical(p).quals();
        // Declarator parentheses and pointers are matched as written, so
        // their sugar survives (`auto (*p) = &x;` is `int (*)`, WP-191).
        let view = match t.view(p.ty()) {
            TypeView::Paren(inner) => {
                let r = self.deduce_match_in(inner, a, opts)?;
                let r = self.ast.types.paren_type(r);
                return Some(if p.quals().is_empty() {
                    r
                } else {
                    self.ast.types.qualify(r, p.quals())
                });
            }
            v @ (TypeView::Pointer(_)
            | TypeView::MemberPointer { .. }
            | TypeView::Function(_)
            | TypeView::ConstantArray(_)
            | TypeView::ExtQual { .. }) => v,
            _ => t.view(t.canonical(p).ty()),
        };
        match view {
            TypeView::ExtQual { base, word } => {
                if t.addr_space(a).0 != word {
                    return None;
                }
                let pb = QualType::new(base.ty(), base.quals_bits() | pq.bits());
                let inner = self.deduce_match_in(pb, t.without_addr_space(a), opts)?;
                Some(self.ast.types.with_addr_space(inner, kiln_ast::types::AddrSpace(word)))
            }
            TypeView::Auto { keyword, deduced: None, concept, args, pack } => self
                .deduce_match_auto(
                    a,
                    pq,
                    keyword,
                    concept,
                    args,
                    pack,
                    opts.allow_qual,
                    opts.under_ptr,
                ),
            TypeView::Pointer(pp) => {
                let TypeView::Pointer(ap) = t.canonical_view(a) else { return None };
                if !opts.check_ptr_quals(pq, t.canonical(a).quals()) {
                    return None;
                }
                let inner = self.deduce_match_in(pp, ap, opts.descend_ptr(pq))?;
                let r = self.ast.types.pointer_to(inner);
                Some(if pq.is_empty() { r } else { self.ast.types.qualify(r, pq) })
            }
            // `auto Q::*` against `int R::*`: the classes match exactly
            // (no derived-to-base adjustment, [temp.deduct.call]/4), the
            // pointee recurses. The written class keeps its sugar.
            TypeView::MemberPointer { pointee, class } => {
                let TypeView::MemberPointer { pointee: ap, class: ac } = t.canonical_view(a) else {
                    return None;
                };
                if t.canonical(class.into()).ty() != t.canonical(ac.into()).ty()
                    || !opts.check_ptr_quals(pq, t.canonical(a).quals())
                {
                    return None;
                }
                let inner = self.deduce_match_in(pointee, ap, opts.descend_ptr(pq))?;
                let r = self.ast.types.member_pointer(inner, class);
                Some(if pq.is_empty() { r } else { self.ast.types.qualify(r, pq) })
            }
            // A reference matches the same reference kind; below a function
            // return type `allow_qual` is already false.
            TypeView::LValueRef(pp) | TypeView::RValueRef(pp) => {
                let lref = matches!(view, TypeView::LValueRef(_));
                let next = DeduceMatchOpts {
                    ptr_level: true,
                    under_ptr: opts.ptr_level && opts.under_ptr,
                    ..opts
                };
                let inner = match t.canonical_view(a) {
                    TypeView::LValueRef(ap) if lref => self.deduce_match_in(pp, ap, next)?,
                    TypeView::RValueRef(ap) if !lref => self.deduce_match_in(pp, ap, next)?,
                    _ => return None,
                };
                Some(if lref {
                    self.ast.types.lvalue_ref_to(inner)
                } else {
                    self.ast.types.rvalue_ref_to(inner)
                })
            }
            TypeView::Function(pf) => self.deduce_match_function(pf, a, opts.fn_exc),
            TypeView::ConstantArray(pa) => {
                let TypeView::ConstantArray(aa) = t.canonical_view(a) else { return None };
                (pa.size == aa.size).then_some(())?;
                let inner = self.deduce_match_in(pa.elem, aa.elem, opts)?;
                Some(self.ast.types.constant_array(inner, pa.size, pa.size_expr))
            }
            TypeView::IncompleteArray(pe) => {
                let TypeView::IncompleteArray(ae) = t.canonical_view(a) else { return None };
                let inner = self.deduce_match_in(pe, ae, opts)?;
                Some(self.ast.types.incomplete_array(inner))
            }
            _ => None,
        }
    }

    /// Leaf `auto` match for [`Self::deduce_match_in`]: enforces CWG 1584
    /// under pointers/member pointers and `[conv.qual]` when `allow_qual` is
    /// false.
    #[allow(clippy::too_many_arguments, reason = "unpacked Auto type fields plus match state")]
    fn deduce_match_auto(
        &mut self,
        a: QualType,
        pq: Quals,
        keyword: AutoKeyword,
        concept: Option<DeclId>,
        args: Option<kiln_ast::ids::ArgListId>,
        pack: bool,
        allow_qual: bool,
        under_ptr: bool,
    ) -> Option<QualType> {
        let t = &self.ast.types;
        // CWG 1584: a cv-qualified placeholder under a pointer or member
        // pointer cannot match a function type (`const auto *` from
        // `int (*)(int)`).
        if under_ptr && !pq.is_empty() && matches!(t.canonical_view(a), TypeView::Function(_)) {
            return None;
        }
        let aq = t.effective_quals(a);
        if !allow_qual && !aq.contains(pq) {
            return None;
        }
        let rest = Quals::from_bits(aq.bits() & !pq.bits());
        let base = self.ast.types.unqualified(a);
        let mut leaf = if rest.is_empty() { base } else { self.ast.types.qualify(base, rest) };
        // An array keeps the deduced `auto` as sugar, as clang's `AutoType`
        // does: the declarator then prints without parentheses (`int &[2]`,
        // not `int (&)[2]`). The cv written on the placeholder comes off the
        // element type ([basic.type.qualifier]/3).
        if self.ast.types.is_array(leaf) {
            let c = self.ast.types.canonical(a);
            let u = self.ast.types.unqualified(c);
            let u = self.ast.types.canonical(u);
            let el = if rest.is_empty() { u } else { self.ast.types.qualify(u, rest) };
            leaf = self.ast.types.auto_type(keyword, Some(el), concept, args, pack);
        }
        Some(if pq.is_empty() { leaf } else { self.ast.types.qualify(leaf, pq) })
    }

    /// [`Self::deduce_match`] for a function type `pf` whose return type
    /// holds the placeholder (`auto (*p)(int) -> auto = f;`,
    /// [temp.deduct.type]/8 `T (T)`): `a` must be a function type with
    /// the same parameters, variadic-ness, cv- and ref-qualifiers; the
    /// return types match recursively. The result keeps `pf`'s sugar and
    /// exception specification (a non-throwing `a` converts to a
    /// potentially-throwing `pf`, [temp.deduct.call]/4.3, not back).
    fn deduce_match_function(
        &mut self,
        pf: kiln_ast::types::FuncProto,
        a: QualType,
        fn_exc: FnExcConv,
    ) -> Option<QualType> {
        let t = &self.ast.types;
        let TypeView::Function(af) = t.canonical_view(a) else { return None };
        let pinfo = pf.info().with_trailing_return(false);
        let ainfo = af.info().with_trailing_return(false);
        let pexc = t.canonical_exc(t.exc_spec(&pf));
        let aexc = t.canonical_exc(t.exc_spec(&af));
        let canon_params: Vec<QualType> =
            t.params(&pf).iter().map(|&x| t.canonical(x).without_quals()).collect();
        let exc_ok = pexc == aexc
            || (fn_exc == FnExcConv::AllowNothrowToThrowing
                && aexc == kiln_ast::types::ExcSpec::Nothrow);
        if pinfo != ainfo || canon_params.as_slice() != t.params(&af) || !exc_ok {
            return None;
        }
        let ret = self.deduce_match_in(
            pf.ret(),
            af.ret(),
            DeduceMatchOpts { allow_qual: false, ptr_level: true, under_ptr: true, fn_exc },
        )?;
        let declared_params = self.ast.types.params(&pf).to_vec();
        let exc = self.ast.types.exc_spec(&pf);
        Some(self.ast.types.function(ret, &declared_params, pf.info(), exc))
    }

    /// `return e;` (or `return;` when `value` is `None`) in a function
    /// with a deduced return type ([dcl.spec.auto.general]/9,
    /// [dcl.type.auto.deduct]/2.3). Deduces the return type from the
    /// first return statement and checks later ones against it; returns
    /// the (deduced) return type to convert `value` to. `value` has not
    /// been through the implicit move yet.
    pub(crate) fn deduce_return(&mut self, value: Option<ExprId>, loc: Loc) -> QualType {
        let Some(state) = self.func.as_ref() else { return QualType::ERROR };
        let (fdecl, ret, done) = (state.decl, state.ret, state.deduced);
        let Some(declared) = state.auto_ret else { return ret };
        let kw = self.undeduced_keyword(declared).unwrap_or(AutoKeyword::Auto);
        // In a templated function (a dependent context) deduction happens
        // when the definition is instantiated, even from a return statement
        // with a non-type-dependent operand ([dcl.spec.auto.general]/12;
        // clang's `DeduceFunctionTypeFromReturnExpr` skips a dependent
        // context). Only the instantiation's non-discarded returns then
        // participate ([stmt.if]/2), so `if constexpr (c) return; else
        // return 1;` deduces per specialization. The declared type keeps
        // its placeholder (clang prints `auto`).
        if self.in_template() || value.is_some_and(|e| self.expr_is_type_dependent(e)) {
            // In the pattern of an expansion statement of a non-template
            // function, its expansions deduce.
            let templated = self.in_template_outside_expansions();
            if let Some(st) = self.func.as_mut()
                && templated
                && !st.deduced
            {
                st.deduced = true;
                st.ret = QualType::DEPENDENT;
            }
            return QualType::DEPENDENT;
        }
        let deduced = match value {
            None => QualType::VOID,
            Some(e) if kw == AutoKeyword::DecltypeAuto => {
                // An implicitly movable entity named by a parenthesized
                // id-expression is an xvalue ([expr.prim.id.unqual]/4,
                // C++23): `decltype((x))` is then `T&&`. Before C++23 it
                // stays an lvalue (`T&`), as in clang.
                let moved = self.implicit_move(e);
                if self.ast.exprs.get(e).kind() == ExprKind::DeclRefExpr
                    || self.std < kiln_lex::Std::Cxx23
                {
                    self.decltype_of(e)
                } else {
                    self.decltype_of(moved)
                }
            }
            Some(e) => {
                if let Some(t) = self.deduce_from(declared, e) {
                    t
                } else {
                    let msg = self
                        .diag(DiagId::sema_auto_fn_deduction_failure, self.ast.exprs.get(e).loc())
                        .arg(self.ty_arg(declared))
                        .arg(self.ty_arg(self.ast.exprs.get(e).ty()));
                    self.emit(msg);
                    QualType::ERROR
                }
            }
        };
        if !done {
            if !self.is_error_type(deduced) && !self.ast.types.is_dependent(deduced) {
                // An instantiation's diagnostic points at its pattern's
                // type-constraint.
                let pattern = self.ast.instantiated_from(fdecl).or_else(|| {
                    let (_, s) = self.ast.spec_info(fdecl)?;
                    let from = s.from;
                    self.pattern_of(from)
                });
                let locs = &self.inst.concepts.placeholder_locs;
                let at = locs
                    .get(&fdecl)
                    .or_else(|| pattern.and_then(|p| locs.get(&p)))
                    .copied()
                    .unwrap_or_else(|| {
                        let l = self.ast.decls.get(fdecl).loc();
                        (l, l)
                    });
                let _ = self.check_placeholder_constraint(declared, deduced, at);
            }
            self.set_deduced_return(fdecl, deduced);
            return deduced;
        }
        if !self.is_error_type(deduced)
            && !self.is_error_type(ret)
            && !self.ast.types.is_dependent(ret)
            && self.ast.types.canonical(deduced) != self.ast.types.canonical(ret)
        {
            let sel = u8::from(kw == AutoKeyword::DecltypeAuto);
            let msg = self
                .diag(DiagId::sema_auto_fn_different_deductions, loc)
                .arg(sel)
                .arg(self.ty_arg(deduced))
                .arg(self.ty_arg(ret));
            self.emit(msg);
            // clang drops the return statement (`StmtError`): its operand
            // is not converted to the earlier deduction.
            return QualType::ERROR;
        }
        ret
    }

    /// Records `ret` as the deduced return type of function `f` and of
    /// all its redeclarations (clang's `adjustDeducedFunctionResultType`
    /// updates every redeclaration's type); the declared placeholder
    /// return type is kept for matching later redeclarations
    /// ([`Sema::declared_fn_type`]).
    pub(crate) fn set_deduced_return(&mut self, f: DeclId, ret: QualType) {
        if let Some(state) = self.func.as_mut()
            && state.decl == f
        {
            state.ret = ret;
            state.deduced = true;
        }
        let Some(fty) = self.ast.decls.get(f).ty() else { return };
        // Through the sugar of a written default calling convention
        // (WP-1858), which the deduced type keeps.
        let TypeView::Function(p) = self.ast.types.view(self.ast.types.desugar_top(fty).ty())
        else {
            return;
        };
        let params = self.ast.types.params(&p).to_vec();
        let exc = self.ast.types.exc_spec(&p);
        let first = self.ast.first(f);
        let placeholder = self.contains_undeduced_auto(p.ret());
        if placeholder {
            self.declared_returns.entry(first).or_insert(p.ret());
        }
        let write_ret = placeholder && self.ast.types.has_written_exprs(p.ret());
        let nty = self.ast.types.function(ret, &params, p.info(), exc);
        let nty = self.with_cc_sugar_of(nty, fty);
        let redecls: Vec<DeclId> = self.ast.redecls_of(f).collect();
        let deduced = kiln_ast::decl::FnSpec::new().with_return_deduced(true);
        for d in redecls {
            let d_fty = self.ast.decls.get(d).ty();
            self.ast.decls.set_ty(d, nty);
            // The linkage looks at the type as written (clang
            // `getLVForNamespaceScopeDecl`), which a deduced return type
            // is not part of.
            if placeholder && self.ast.decls.function(d).is_some() {
                self.ast.decls.mark_function(d, deduced);
                if write_ret {
                    self.builder().set_written_decl_type(d, d_fty.unwrap_or(fty));
                }
            }
        }
        self.finish_source_locs(f);
    }

    /// The type of function `f` as declared: with the placeholder return
    /// type it was declared with when that has been deduced since
    /// ([dcl.spec.auto.general]/13: a redeclaration uses the placeholder,
    /// not the deduced type; clang's `getDeclaredReturnType`).
    pub(crate) fn declared_fn_type(&mut self, f: DeclId) -> Option<QualType> {
        let fty = self.ast.decls.get(f).ty()?;
        let Some(&ret) = self.declared_returns.get(&self.ast.first(f)) else { return Some(fty) };
        let TypeView::Function(p) = self.ast.types.view(self.ast.types.desugar_top(fty).ty())
        else {
            return Some(fty);
        };
        let params = self.ast.types.params(&p).to_vec();
        let exc = self.ast.types.exc_spec(&p);
        let t = self.ast.types.function(ret, &params, p.info(), exc);
        Some(self.with_cc_sugar_of(t, fty))
    }

    /// A redeclaration of type `ty` (declared with a placeholder return
    /// type) of function `prev`, whose return type was deduced: `ty` with
    /// the deduced return type (clang's `MergeFunctionDecl`).
    pub(crate) fn adopt_deduced_return(&mut self, prev: DeclId, ty: QualType) -> QualType {
        let Some(prev_ty) = self.ast.decls.get(prev).ty() else { return ty };
        let Some(deduced) = self.ast.types.proto(prev_ty).map(kiln_ast::types::FuncProto::ret)
        else {
            return ty;
        };
        let TypeView::Function(p) = self.ast.types.view(self.ast.types.desugar_top(ty).ty()) else {
            return ty;
        };
        if !self.contains_undeduced_auto(p.ret()) || self.contains_undeduced_auto(deduced) {
            return ty;
        }
        let params = self.ast.types.params(&p).to_vec();
        let exc = self.ast.types.exc_spec(&p);
        let t = self.ast.types.function(deduced, &params, p.info(), exc);
        self.with_cc_sugar_of(t, ty)
    }

    /// Uses of a function whose return type is still undeduced
    /// ([dcl.spec.auto.general]/11): reports and returns true.
    /// A member of a class template specialization is instantiated first
    /// (clang's `DeduceReturnType`; [dcl.spec.auto.general]/12 deduces
    /// when the definition is instantiated).
    pub(crate) fn check_undeduced_use(&mut self, d: DeclId, loc: Loc) -> bool {
        let undeduced = |s: &Self| {
            let fty = s.ast.decls.get(d).ty()?;
            let ret = s.ast.types.proto(fty).map(kiln_ast::types::FuncProto::ret)?;
            s.contains_undeduced_auto(ret).then_some(())
        };
        if undeduced(self).is_none() {
            // Order-independence (WP-4263): if `d` had a deduced return type
            // in its pattern that was already deduced earlier in the TU, this
            // use still depends on `d`'s definition for return-type deduction.
            if self.inst.anon_window.tracking
                && let Some(pat) = self.ast.instantiated_from(d)
                && let Some(pty) = self.ast.decls.get(pat).ty()
                && let Some(pret) = self.ast.types.proto(pty).map(kiln_ast::types::FuncProto::ret)
                && self.contains_undeduced_auto(pret)
            {
                self.note_anon_request(d);
            }
            return false;
        }
        if self.ast.instantiated_from(d).is_some() {
            self.instantiate_function_definition(d, loc);
            if undeduced(self).is_none() {
                return false;
            }
        }
        // The definition may come from another redeclaration: a friend
        // declared without a body in one class template specialization
        // and defined in another (`friend auto f(key<N>) { ... }`, the
        // stateful-metaprogramming type map of std::execution
        // implementations). Its definition is instantiated with the class
        // that defines it ([temp.inst]/4 makes it available when needed;
        // clang's `FunctionDecl::isDefined` counts a declaration
        // instantiated from a friend definition), and the deduced type is
        // shared by every redeclaration.
        let others: Vec<DeclId> = self.ast.redecls_of(d).filter(|&r| r != d).collect();
        for r in others {
            let Some(pattern) = self.ast.instantiated_from(r) else { continue };
            if self.ast.definition(pattern).is_none() {
                continue;
            }
            self.instantiate_function_definition(r, loc);
            if undeduced(self).is_none() {
                return false;
            }
        }
        if self.undeduced_dependent_use(d) {
            return false;
        }
        let name = self.decl_name(d);
        let note = self
            .diag(DiagId::note_entity_declared_at, self.ast.decls.get(d).loc())
            .arg(format!("'{name}'"));
        let msg =
            self.diag(DiagId::sema_auto_fn_used_before_defined, loc).arg(name).with_note(note);
        self.emit(msg);
        true
    }

    /// True if a use of `d` inside a template definition, whose return
    /// type is still undeduced, is dependent: `d` is declared in the
    /// templated class being defined, so its definition is instantiated
    /// (and the type deduced) with each specialization. The reference is
    /// type-dependent (clang accepts `using C = decltype(get());` after
    /// `static auto get() { ... }` in a class template; libc++
    /// `move_iterator::__get_iter_concept`). So is a specialization of
    /// a member function template of that class (`compute<true>()` in a
    /// static member's initializer, before the member template's body is
    /// parsed; Boost.Hana `detail::flatten_indices`): its enclosing
    /// arguments are the class's dependent ones.
    pub(crate) fn undeduced_dependent_use(&self, d: DeclId) -> bool {
        let dependent = |x: DeclId| self.ast.decls.get(x).has(DeclFlags::DEPENDENT_CTX);
        self.in_template()
            && (dependent(d) || self.spec_args(d).is_some_and(|(t, _)| dependent(t)))
            && self.ast.decls.get(d).ty().is_some_and(|fty| {
                self.ast.types.proto(fty).is_some_and(|p| self.contains_undeduced_auto(p.ret()))
            })
    }
}
