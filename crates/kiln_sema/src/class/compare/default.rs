//! Explicitly defaulted comparison operators: the declaration checks of
//! [class.compare.default] and the implicit `operator==` of a defaulted
//! `operator<=>` ([class.compare.default]/4; spec/sema-class.md §4.12).

use kiln_ast::decl::{
    ConstexprKind, DeclFlags, DeclKind, DeclMisc, Defaulted, DefinitionBits, FnSpec, FriendKind,
};
use kiln_ast::friend_form::FriendBindingRule;
use kiln_ast::names::{DeclName, DeclNameView, OverloadedOperator as OO};
use kiln_ast::types::{BuiltinType, ExcSpec, FuncProto, Quals, RefQual, TypeView};
use kiln_ast::written_refs::SubstKind;
use kiln_ast::{DeclHead, DeclId, QualType};
use kiln_diag::DiagId;
use kiln_source::Loc;

use super::{CmpOrdRoutes, CmpUsage};
use crate::Sema;
use crate::overload::oper::rewritten_of;
use crate::type_diff::DiffArgs as _;

/// The kind of a defaulted comparison (clang `DefaultedComparisonKind`);
/// the discriminant is the `{0:equality|three-way|equality|relational}`
/// diagnostic select.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CmpKind {
    /// `operator==`.
    Equal = 0,
    /// `operator<=>`.
    ThreeWay = 1,
    /// `operator!=`.
    NotEqual = 2,
    /// `operator<`, `>`, `<=`, `>=`.
    Relational = 3,
}

impl CmpKind {
    /// The diagnostic select.
    pub(crate) const fn index(self) -> u8 {
        self as u8
    }

    /// `==` and `<=>`, compared subobject-wise ([class.eq],
    /// [class.spaceship]); the others are secondary ([class.compare.secondary]).
    pub(crate) const fn is_primary(self) -> bool {
        matches!(self, CmpKind::Equal | CmpKind::ThreeWay)
    }
}

/// The comparison kind of operator `op`.
pub(crate) fn cmp_kind_of(op: OO) -> Option<CmpKind> {
    Some(match op {
        OO::EqualEqual => CmpKind::Equal,
        OO::Spaceship => CmpKind::ThreeWay,
        OO::ExclaimEqual => CmpKind::NotEqual,
        OO::Less | OO::Greater | OO::LessEqual | OO::GreaterEqual => CmpKind::Relational,
        _ => return None,
    })
}

impl Sema<'_, '_> {
    /// The overloaded operator function `f` is, if any.
    pub(crate) fn fn_operator(&self, f: DeclId) -> Option<OO> {
        match self.ast.names.view(self.ast.decls.get(f).name()) {
            DeclNameView::Operator(op) => Some(op),
            _ => None,
        }
    }

    /// The comparison kind of function `f` (an operator function).
    pub(crate) fn cmp_kind(&self, f: DeclId) -> Option<CmpKind> {
        self.fn_operator(f).and_then(cmp_kind_of)
    }

    /// Whether `f` is an explicitly defaulted comparison operator (or the
    /// implicit `operator==` of one).
    pub(crate) fn is_defaulted_cmp(&self, f: DeclId) -> bool {
        self.cmp_kind(f).is_some() && self.fn_spec(self.ast.first(f)).defaulted() != Defaulted::No
            || self.special.cmp.default_loc.contains_key(&self.ast.first(f))
    }

    /// The class a defaulted comparison `f` compares: its lexical class,
    /// else (an out-of-line member) its class.
    pub(crate) fn cmp_class(&self, f: DeclId) -> Option<DeclId> {
        let lex = self.ast.decls.lexical_ctx(f)?;
        if self.ast.decls.record(lex).is_some() {
            return Some(self.class_def(lex));
        }
        if self.kind_of(f) == DeclKind::CXXMethod {
            return self.ast.decls.get(f).ctx().map(|c| self.class_def(c));
        }
        // A non-member defaulted outside its class: the class of its
        // first parameter.
        let p = *self.param_decls(f).first()?;
        let t = self.ast.decls.get(p).ty()?;
        let t = self.non_reference(t);
        self.ast.types.as_record(t).map(|r| self.class_def(r))
    }

    /// Whether an evaluation of `f`, a defaulted comparison, may run a body
    /// that is not built-in (WP-5824): a comparison of a base, or of a member
    /// (or array element) of class or enumeration type; a declared return
    /// type that is a class other than a comparison category (the result is
    /// converted to it); a parameter of class type taken by value (a
    /// secondary operator copies into it). A secondary operator (`!=`, `<`,
    /// ...) runs the class's own `==` or `<=>`: a built-in one when the class
    /// declares one, a member or a friend, that is defaulted and runs none.
    /// A `<=>` also evaluates `cmp != 0` for each member, and a relational
    /// operator `(x <=> y) @ 0`, with an operator that a user may have
    /// declared ([`Self::cmp_result_operator_found`]); the functions of
    /// `std`'s comparison category types are taken as built-in. Read from the
    /// class and the lookups at its `= default`, not from the synthesized
    /// body: that one exists only after a use in an evaluated operand outside
    /// a template, so an account of it would follow what other code precedes
    /// the reader.
    pub(crate) fn defaulted_cmp_may_run_bodies(&self, f: DeclId) -> bool {
        if !self.is_defaulted_cmp(f) {
            return false;
        }
        let Some(class) = self.cmp_class(f) else { return true };
        let by_value = |&p: &DeclId| {
            self.ast.decls.get(p).ty().is_none_or(|t| self.ast.types.as_record(t).is_some())
        };
        if self.cmp_returns_other_class(f)
            || self.param_decls(f).iter().any(by_value)
            || self.cmp_result_operator_found(f)
        {
            return true;
        }
        let called = match self.cmp_kind(f) {
            Some(CmpKind::Equal | CmpKind::ThreeWay) => None,
            Some(CmpKind::NotEqual) => Some(OO::EqualEqual),
            Some(CmpKind::Relational) => Some(OO::Spaceship),
            None => return true,
        };
        if called.is_some() {
            let mut own: Vec<DeclId> = self.ast.decls.members(class).collect();
            own.extend(self.friends_of(class));
            own.retain(|&d| self.fn_operator(d) == called);
            // A friend defined in the class is a member and a friend.
            own.sort_unstable();
            own.dedup();
            return match own[..] {
                // Primary: no further step.
                [g] => !self.is_defaulted_cmp(g) || self.defaulted_cmp_may_run_bodies(g),
                _ => true,
            };
        }
        let ast = &self.ast;
        let mut records = vec![class];
        while let Some(r) = records.pop() {
            if ast.decls.bases(r, &ast.lists).next().is_some() {
                return true;
            }
            for m in ast.decls.members(r).filter(|&m| self.kind_of(m) == DeclKind::Field) {
                let Some(mut ty) = ast.decls.get(m).ty() else { return true };
                while let Some(e) = ast.types.element(ty) {
                    ty = e;
                }
                match ast.types.as_record(ty) {
                    // An anonymous struct's members are compared in place.
                    Some(c) if self.defn_bits(c).contains(DefinitionBits::ANONYMOUS) => {
                        records.push(self.class_def(c));
                    }
                    Some(_) => return true,
                    None if ast.types.as_enum(ty).is_some() || ast.types.is_dependent(ty) => {
                        return true;
                    }
                    None => {}
                }
            }
        }
        false
    }

    /// Whether the lookups at the `= default` of comparison `f` found an
    /// operator that could compare a comparison category with `0` better than
    /// the category's own friends, which they never find: `!=` or a rewritten
    /// `==` for `<=>`, the operator itself for a relational one. One of its
    /// parameters takes the category without a user's conversion, as the
    /// friends do, and the other takes `0`: also without one, except for `!=`,
    /// which is preferred to a rewritten `==` when the conversions tie. No
    /// overload resolution is done: any such function counts, whether or not
    /// it is chosen, and so do lookups that are not known.
    fn cmp_result_operator_found(&self, f: DeclId) -> bool {
        let names = match (self.cmp_kind(f), self.fn_operator(f)) {
            (Some(CmpKind::ThreeWay), _) => [OO::ExclaimEqual, OO::EqualEqual],
            (Some(CmpKind::Relational), Some(op)) => [op, op],
            _ => return false,
        };
        let Some(found) = self.cmp_lookups_of(self.ast.first(f)) else { return true };
        let types = &self.ast.types;
        found.iter().any(|&(d, _)| {
            let g = self.templated_or_self(self.ast.strip_shadow(d));
            let Some(op) = self.fn_operator(g).filter(|o| names.contains(o)) else {
                return false;
            };
            let ty = |p: DeclId| self.ast.decls.get(p).ty().map(|t| self.non_reference(t));
            let [Some(a), Some(b)] =
                self.param_decls(g).into_iter().map(ty).collect::<Vec<_>>()[..]
            else {
                return true;
            };
            // A specialization of a class template is never deduced from either.
            let class = |t| {
                types.as_record(t).is_some()
                    || matches!(
                        types.canonical_view(t),
                        TypeView::TemplateSpecialization { .. }
                            | TypeView::InjectedClassName { .. }
                    )
            };
            let category =
                |t| self.cmp_category_of(t).is_some() || types.is_dependent(t) && !class(t);
            // `0` converts to `std`'s parameter by a user's conversion, and so it
            // may to a class here: a tie, which `!=` wins over the rewritten `==`.
            let zero = |t| {
                if class(t) {
                    op == OO::ExclaimEqual && !types.is_dependent(t)
                } else {
                    types.as_enum(t).is_none()
                }
            };
            category(a) && zero(b) || category(b) && zero(a)
        })
    }

    /// Whether comparison `f` returns something else than `bool`, `auto` or
    /// a comparison category of `std`.
    fn cmp_returns_other_class(&self, f: DeclId) -> bool {
        let types = &self.ast.types;
        let ret = self.ast.decls.get(f).ty().and_then(|t| types.proto(t)).map(FuncProto::ret);
        ret.is_none_or(|t| {
            self.cmp_category_of(t).is_none()
                && types.builtin(t) != Some(BuiltinType::Bool)
                && !matches!(types.canonical_view(t), TypeView::Auto { .. })
        })
    }

    /// `= default` on comparison operator `f` (clang `SetDeclDefaulted`
    /// for a comparison; [class.compare.default]/1). `loc` is the
    /// `default` keyword.
    pub(crate) fn defaulted_comparison(&mut self, f: DeclId, loc: Loc) {
        let Some(k) = self.cmp_kind(f) else { return };
        if self.ast.described_template(f).is_some() {
            self.error(DiagId::sema_defaulted_cmp_template, loc);
            return;
        }
        self.ast.decls.mark_function(f, FnSpec::new().with_defaulted(Defaulted::Explicit));
        let first = self.ast.first(f);
        let _ = self.special.cmp.default_loc.insert(first, (f, loc));
        // An instantiation has its pattern's (`cmp_lookups_of`).
        let from_pattern = self
            .ast
            .instantiated_from(first)
            .is_some_and(|p| self.fn_spec(self.ast.first(p)).defaulted() == Defaulted::Explicit);
        if self.inst.stack.is_empty() && !from_pattern {
            self.capture_cmp_lookups(f);
        }
        let lex = self.ast.decls.lexical_ctx(f);
        if self.classes.iter().any(|c| Some(c.record) == lex) {
            // Checked when the lexical class is complete.
            self.special.defaulted.push((f, loc));
            return;
        }
        if self.ast.decls.get(f).has(DeclFlags::DEPENDENT_CTX) {
            return;
        }
        if self.kind_of(f) == DeclKind::CXXMethod {
            let pattern = self.ast.instantiated_from(f).unwrap_or(f);
            // Defaulted on its first declaration: checked with its class.
            if self.fn_spec(self.ast.first(pattern)).defaulted() != Defaulted::No {
                return;
            }
        }
        let from = self.ctx;
        if self.check_defaulted_comparison(f, k, from) {
            let _ = self.special.cmp.invalid.insert(first);
        } else {
            self.define_defaulted_comparison(f, loc);
        }
    }

    /// The unqualified operator lookups a defaulted comparison's
    /// subobject comparisons use, captured at its `= default` (clang
    /// `lookupOperatorsForDefaultedFunction`).
    pub(crate) fn capture_cmp_lookups(&mut self, f: DeclId) {
        let first = self.ast.first(f);
        let Some(op) = self.fn_operator(f) else { return };
        let mut ops = vec![op];
        if let Some(r) = rewritten_of(op) {
            ops.push(r);
        }
        if op == OO::Spaceship {
            ops.extend([OO::ExclaimEqual, OO::Less, OO::EqualEqual]);
        }
        let mut out: Vec<(DeclId, DeclId)> = Vec::new();
        let rec = self.records_written_refs();
        let mut routes: Vec<CmpOrdRoutes> = Vec::new();
        for o in ops {
            let dn = DeclName::operator(o);
            let (found, p) = if rec {
                let (found, p) = self.lookup_operator_name_provenance(dn);
                (found, Some(p))
            } else {
                (self.lookup_operator_name(dn), None)
            };
            for (d, fd) in found.decls.iter().copied().zip(found.found.iter().copied()) {
                if !out.iter().any(|&(x, _)| x == d) {
                    out.push((d, fd));
                }
            }
            if let Some(p) = p {
                self.cmp_ord_routes(dn, &found.decls, &p, &mut routes);
            }
        }
        let _ = self.special.cmp.lookups.insert(first, out);
        if rec {
            let _ = self.special.cmp.ord_routes.insert(first, routes);
        }
    }

    /// The ordinary-lookup routes of each non-member function among
    /// `decls`, which the operator lookup of `dn` with walk provenance `p`
    /// found at a defaulted comparison's `= default` (spec/ast.md
    /// §18.16.4, WP-3957): the routes an operator expression written there
    /// would get, so a subobject row's routes do not depend on where the
    /// body is analyzed.
    fn cmp_ord_routes(
        &mut self,
        dn: DeclName,
        decls: &[DeclId],
        p: &crate::lookup::WalkProvenance,
        out: &mut Vec<CmpOrdRoutes>,
    ) {
        let mut own: Option<Vec<DeclId>> = None;
        for &d in decls {
            let target = self.ast.strip_shadow(d);
            let key = self.ast.first(target);
            if out.iter().any(|r| r.key == key) || self.is_member_or_builtin_fn(target) {
                continue;
            }
            if own.is_none() {
                own = Some(
                    (!p.in_block)
                        .then(|| p.scope.map(|scope| self.namespace_scope_raws(scope, dn)))
                        .flatten()
                        .unwrap_or_else(|| p.block_raws.clone()),
                );
            }
            let raws = own.as_deref().unwrap_or_default();
            let (routes, complete) = self.collect_ordinary_routes_with_raws(key, p, raws);
            let udir = if !p.udirs.is_empty() && self.in_namespace_scope(target) {
                self.written_udir_of(key, dn, p)
            } else {
                None
            };
            out.push(CmpOrdRoutes { key, udir, complete, routes });
        }
    }

    /// The operator lookups of defaulted comparison `f` (a first
    /// declaration): its own, else the ones captured at the `= default`
    /// of the pattern it is instantiated from (clang copies them,
    /// `SubstDefaultedFunction`), so they are stored once (WP-5557).
    pub(crate) fn cmp_lookups_of(&self, f: DeclId) -> Option<&[(DeclId, DeclId)]> {
        let lookups = &self.special.cmp.lookups;
        self.cmp_patterns(f).find_map(|d| lookups.get(&d)).map(Vec::as_slice)
    }

    /// `f` (a first declaration), the pattern it is instantiated from, that
    /// one's pattern, and so on.
    fn cmp_patterns(&self, f: DeclId) -> impl Iterator<Item = DeclId> + '_ {
        std::iter::successors(Some(f), |&d| {
            self.ast.instantiated_from(d).map(|p| self.ast.first(p)).filter(|&p| p != d)
        })
    }

    /// The ordinary-lookup routes of defaulted comparison `f` (a first
    /// declaration): its own, else those of the pattern whose `= default`
    /// captured them (WP-5557). Only a key can differ: the function a
    /// block-scope declaration of the pattern became in the instantiation,
    /// at the same place in both `lookups`.
    pub(crate) fn cmp_ord_routes_of(&self, f: DeclId) -> Option<Vec<CmpOrdRoutes>> {
        let cmp = &self.special.cmp;
        let mut chain = Vec::new();
        let mut routes = self.cmp_patterns(f).find_map(|d| {
            chain.push(d);
            cmp.ord_routes.get(&d).cloned()
        })?;
        let key = |d: DeclId| self.ast.first(self.ast.strip_shadow(d));
        for w in chain.windows(2).rev() {
            // Only a comparison whose lookups were mapped has its own.
            let Some(to) = cmp.lookups.get(&w[0]) else { continue };
            let from = self.cmp_lookups_of(w[1])?;
            if to.len() != from.len() {
                return None;
            }
            for r in &mut routes {
                if let Some(i) = from.iter().position(|&(d, _)| key(d) == r.key) {
                    r.key = key(to[i].0);
                }
            }
        }
        Some(routes)
    }

    /// The return type `f` was declared with (a deduced `auto` keeps its
    /// placeholder).
    pub(crate) fn declared_ret(&self, f: DeclId) -> QualType {
        let first = self.ast.first(f);
        if let Some(&r) = self.declared_returns.get(&first) {
            return r;
        }
        let ty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        self.ast.types.proto(ty).map_or(QualType::ERROR, FuncProto::ret)
    }

    /// Rebuilds the type of function `f` with prototype info `info`.
    fn set_fn_info(
        &mut self,
        f: DeclId,
        info: impl FnOnce(kiln_ast::types::FuncInfo) -> kiln_ast::types::FuncInfo,
    ) {
        let Some(fty) = self.ast.decls.get(f).ty() else { return };
        let TypeView::Function(p) = self.ast.types.view(self.ast.types.desugar_top(fty).ty())
        else {
            return;
        };
        let params = self.ast.types.params(&p).to_vec();
        let exc = self.ast.types.exc_spec(&p);
        let nty = self.ast.types.function(p.ret(), &params, info(p.info()), exc);
        let nty = self.with_cc_sugar_of(nty, fty);
        self.ast.decls.set_ty(f, nty);
    }

    /// clang `CheckExplicitlyDefaultedComparison`: the declaration checks
    /// of defaulted comparison `f` of kind `k` ([class.compare.default]/1,
    /// [class.eq]/1, [class.spaceship]/2, [class.compare.secondary]/1),
    /// then deletion, the deduced `<=>` return type, `constexpr` and the
    /// implicit exception specification. `from` is the context the
    /// subobject comparisons are resolved in. True if ill-formed.
    #[allow(clippy::too_many_lines, reason = "clang's checks, in its order")]
    pub(crate) fn check_defaulted_comparison(
        &mut self,
        f: DeclId,
        k: CmpKind,
        from: DeclId,
    ) -> bool {
        let floc = self.ast.decls.get(f).loc();
        let implicit = self.ast.decls.get(f).has(DeclFlags::IMPLICIT);
        let is_method = self.kind_of(f) == DeclKind::CXXMethod;
        let lex = self.ast.decls.lexical_ctx(f);
        let lex_is_record = lex.is_some_and(|l| self.ast.decls.record(l).is_some());
        let mut rd = lex.filter(|_| lex_is_record).map(|l| self.class_def(l));
        let params = self.param_decls(f);
        let explicit_obj = self.has_explicit_object(f);
        if is_method {
            let info = self.fn_info_of(f);
            if info.ref_qual() == RefQual::RValue {
                self.error(DiagId::sema_defaulted_cmp_ref_qual, floc);
                self.set_fn_info(f, |i| i.with_ref_qual(RefQual::None));
            }
            if rd.is_none() {
                rd = self.ast.decls.get(f).ctx().map(|c| self.class_def(c));
            }
            let (obj_const, lref, obj_param) = if explicit_obj {
                let p0 = params[0];
                let t = self.ast.decls.get(p0).ty().unwrap_or(QualType::ERROR);
                match self.ast.types.canonical_view(t) {
                    TypeView::LValueRef(i) => {
                        (self.ast.types.effective_quals(i).is_const(), true, Some((p0, i)))
                    }
                    TypeView::RValueRef(i) => {
                        (self.ast.types.effective_quals(i).is_const(), false, None)
                    }
                    _ => (self.ast.types.effective_quals(t).is_const(), false, None),
                }
            } else {
                (self.fn_info_of(f).this_quals().is_const(), false, None)
            };
            if !obj_const && (!explicit_obj || lref) {
                if !implicit {
                    let at = obj_param.map_or(floc, |(p, _)| self.ast.decls.get(p).loc());
                    let d = self.diag(DiagId::sema_defaulted_cmp_non_const, at).arg(k.index());
                    self.emit(d);
                }
                if let Some((p0, inner)) = obj_param {
                    let c = self.ast.types.qualify(inner, Quals::CONST);
                    let r = self.ast.types.lvalue_ref_to(c);
                    self.ast.decls.set_ty(p0, r);
                    // The function type's parameter follows.
                    if let Some(fty) = self.ast.decls.get(f).ty()
                        && let TypeView::Function(p) =
                            self.ast.types.view(self.ast.types.desugar_top(fty).ty())
                    {
                        let mut ps = self.ast.types.params(&p).to_vec();
                        let exc = self.ast.types.exc_spec(&p);
                        if let Some(x) = ps.first_mut() {
                            *x = r;
                        }
                        let nty = self.ast.types.function(p.ret(), &ps, p.info(), exc);
                        let nty = self.with_cc_sugar_of(nty, fty);
                        self.ast.decls.set_ty(f, nty);
                    }
                } else {
                    self.set_fn_info(f, |i| {
                        let q = i.this_quals();
                        i.with_this_quals(Quals::from_bits(q.bits() | Quals::CONST.bits()))
                    });
                }
            }
            if !explicit_obj && self.fn_info_of(f).this_quals().is_volatile() {
                self.error(DiagId::sema_defaulted_cmp_volatile, floc);
                self.set_fn_info(f, |i| {
                    let q = i.this_quals();
                    i.with_this_quals(Quals::from_bits(q.bits() & !Quals::VOLATILE.bits()))
                });
            }
        }
        if params.len() - usize::from(explicit_obj) != if is_method { 1 } else { 2 } {
            // Already diagnosed as an ill-formed operator declaration.
            return true;
        }
        // [class.compare.default]/1: an explicit object parameter is the
        // first of the two, so `(this C, C)` compares by value (clang
        // `CheckExplicitlyDefaultedComparison` checks every parameter).
        let cmp_params = params;
        let mut known: Option<QualType> = None;
        for &p in &cmp_params {
            let pty = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
            if let Some(kt) = known {
                if !self.ast.types.same_type(kt, pty) {
                    let d = self
                        .diag(DiagId::sema_defaulted_cmp_param_mismatch, floc)
                        .arg(k.index())
                        .diff_args(self, kt, pty);
                    self.emit(d);
                    return true;
                }
                continue;
            }
            let mut cty = pty;
            let mut ok = !is_method || explicit_obj;
            let mut expected = rd.map(|r| self.class_type(r));
            if let TypeView::LValueRef(i) = self.ast.types.canonical_view(pty) {
                cty = i;
                expected = expected.map(|e| self.ast.types.qualify(e, Quals::CONST));
                ok = true;
            }
            if !ok {
            } else if let Some(r) = rd {
                let dependent = self.ast.decls.get(r).has(DeclFlags::DEPENDENT_CTX)
                    || self.is_dependent_type(self.class_type(r));
                if !dependent && !expected.is_some_and(|e| self.ast.types.same_type(cty, e)) {
                    ok = false;
                }
            } else if let Some(r) = self.ast.types.as_record(cty) {
                rd = Some(self.class_def(r));
            } else {
                ok = false;
            }
            if !ok {
                if !implicit {
                    let d = if let Some(r) = rd {
                        let plain = self.class_type(r);
                        let c = self.ast.types.qualify(plain, Quals::CONST);
                        let rt = self.ast.types.lvalue_ref_to(c);
                        self.diag(DiagId::sema_defaulted_cmp_param, floc)
                            .arg(k.index())
                            .arg(self.ty_arg(pty))
                            .arg(self.ty_arg(rt))
                            .arg(u8::from(!is_method))
                            .arg(self.ty_arg(plain))
                    } else {
                        self.diag(DiagId::sema_defaulted_cmp_param_unknown, floc)
                            .arg(k.index())
                            .arg(self.ty_arg(pty))
                    };
                    self.emit(d);
                }
                return true;
            }
            known = Some(pty);
        }
        let Some(rd) = rd else { return true };
        if !is_method && !lex_is_record {
            let rty = self.class_type(rd);
            if !self.is_complete(rty) {
                let d = self
                    .diag(DiagId::sema_defaulted_cmp_not_friend, floc)
                    .arg(k.index())
                    .arg(1u8)
                    .arg(self.decl_arg(rd));
                let d = self.incomplete_note(d, rty);
                self.emit(d);
                return true;
            }
            let first = self.ast.first(f);
            if !self.friends_of(rd).iter().any(|&x| self.ast.first(x) == first) {
                let d = self
                    .diag(DiagId::sema_defaulted_cmp_not_friend, floc)
                    .arg(k.index())
                    .arg(0u8)
                    .arg(self.decl_arg(rd));
                let d =
                    d.with_note(self.diag(DiagId::note_declared_at, self.ast.decls.get(rd).loc()));
                self.emit(d);
                return true;
            }
        }
        let ret = self.declared_ret(f);
        if k != CmpKind::ThreeWay
            && !self.is_dependent_type(ret)
            && !self.ast.types.same_type(ret, QualType::BOOL)
        {
            let d = self
                .diag(DiagId::sema_defaulted_cmp_return, floc)
                .arg(k.index())
                .arg(self.ty_arg(ret));
            self.emit(d);
            return true;
        }
        if k == CmpKind::ThreeWay && self.contains_deduced(ret) && !self.is_unconstrained_auto(ret)
        {
            let d = self
                .diag(DiagId::sema_defaulted_cmp_deduced_return, floc)
                .arg(k.index())
                .arg(self.ty_arg(ret));
            self.emit(d);
            return true;
        }
        if self.ast.decls.get(rd).has(DeclFlags::DEPENDENT_CTX)
            || self.is_dependent_type(self.class_type(rd))
        {
            return false;
        }
        let (info, _) = self.analyze_cmp(f, k, rd, from, false);
        let first = self.ast.first(f) == f;
        // An out-of-line defaulted member of a class template relocates the
        // specialization's sole `DeclId` to the out-of-line pattern, so check
        // the pattern's first declaration as well.
        let first_defaulted = first
            && self
                .ast
                .instantiated_from(f)
                .is_none_or(|p| self.fn_spec(self.ast.first(p)).defaulted() != Defaulted::No);
        if !first_defaulted {
            if info.deleted {
                let what = if implicit {
                    "the corresponding implicit 'operator==' for this defaulted 'operator<=>'"
                        .to_owned()
                } else {
                    let w = ["equality", "three-way", "equality", "relational"][k.index() as usize];
                    format!("this {w} comparison operator")
                };
                let mut d = self.diag(DiagId::sema_defaulted_cmp_non_first_deletes, floc).arg(what);
                for n in self.analyze_cmp(f, k, rd, from, true).1 {
                    d = d.with_note(n);
                }
                self.emit(d);
                return true;
            }
            if !first && lex_is_record {
                let d =
                    self.diag(DiagId::sema_defaulted_cmp_non_first_in_class, floc).arg(k.index());
                let prev = self.ast.prev(f).unwrap_or(f);
                let d = self.note_prev(d, prev, false);
                self.emit(d);
                return true;
            }
        }
        if info.deleted {
            self.ast.decls.mark_function(f, FnSpec::new().with_deleted(true));
            if self.inst.stack.is_empty() && !implicit {
                let mut d = self.diag(DiagId::sema_defaulted_cmp_deleted, floc).arg(k.index());
                for n in self.analyze_cmp(f, k, rd, from, true).1 {
                    d = d.with_note(n);
                }
                if let Some(&(_, l)) = self.special.cmp.default_loc.get(&self.ast.first(f)) {
                    d = d.with_note(self.diag(DiagId::note_replace_default_with_delete, l));
                }
                self.emit(d);
            }
            return false;
        }
        if k == CmpKind::ThreeWay && self.is_undeduced_auto(ret) && !self.has_deduced_return(f) {
            // todo: the begin location of the declared return type (clang
            // `getReturnTypeSourceRange().getBegin()`), not recorded.
            let Some(cat) = self.cmp_category_type(info.category, floc, CmpUsage::Defaulted) else {
                return true;
            };
            self.set_deduced_return(f, cat);
        }
        let ck = self.fn_spec(f).constexpr_kind();
        if ck != ConstexprKind::None && !info.constexpr && self.std < kiln_lex::Std::Cxx23 {
            // [dcl.fct.def.default]/3 before C++23 (P2448): a `constexpr`
            // or `consteval` defaulted comparison must be
            // constexpr-compatible (clang
            // `err_defaulted_comparison_constexpr_mismatch`, at the
            // declaration's begin).
            let at = self
                .constexpr_begin_locs
                .get(&f)
                .or_else(|| {
                    self.ast.instantiated_from(f).and_then(|p| self.constexpr_begin_locs.get(&p))
                })
                .copied()
                .unwrap_or(floc);
            // The implicit `operator==` reports at its `operator<=>`, under
            // its own id (one error per id and location, spec/diag.md).
            let consteval = u8::from(ck == ConstexprKind::Consteval);
            let mut d = if implicit {
                self.diag(DiagId::sema_defaulted_cmp_constexpr_mismatch_implicit, at).arg(consteval)
            } else {
                self.diag(DiagId::sema_defaulted_cmp_constexpr_mismatch, at)
                    .arg(k.index())
                    .arg(consteval)
            };
            for n in self.explain_cmp_not_constexpr(f, k, rd, from) {
                d = d.with_note(n);
            }
            self.emit(d);
        }
        if first_defaulted && ck == ConstexprKind::None && info.constexpr {
            self.ast
                .decls
                .mark_function(f, FnSpec::new().with_constexpr_kind(ConstexprKind::Constexpr));
        }
        let fty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        if self.written_exc_spec(fty) == ExcSpec::None {
            let t = self.with_exc_spec(fty, ExcSpec::Deferred(f));
            self.ast.decls.set_ty(f, t);
        }
        false
    }

    /// The prototype info of function `f`.
    pub(crate) fn fn_info_of(&self, f: DeclId) -> kiln_ast::types::FuncInfo {
        let ty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        self.ast.types.proto(ty).map(FuncProto::info).unwrap_or_default()
    }

    /// Whether the return type of `f` is no longer a placeholder.
    fn has_deduced_return(&self, f: DeclId) -> bool {
        let ty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        self.ast.types.proto(ty).is_some_and(|p| !self.contains_deduced(p.ret()))
    }

    /// Whether `q` contains a placeholder type (clang
    /// `getContainedDeducedType`, walking every declarator
    /// [`Sema::placeholder_step`] handles).
    pub(crate) fn contains_deduced(&self, q: QualType) -> bool {
        let mut cur = q;
        for _ in 0..256 {
            match self.ast.types.canonical_view(cur) {
                TypeView::Auto { deduced: None, .. }
                | TypeView::DeducedTemplateSpecialization { .. } => return true,
                _ => {
                    let Some(next) = self.placeholder_step(cur) else { return false };
                    cur = next;
                }
            }
        }
        false
    }

    /// Whether `q` is exactly an unqualified, unconstrained `auto`.
    fn is_unconstrained_auto(&self, q: QualType) -> bool {
        q.quals_bits() == 0
            && matches!(
                self.ast.types.view(self.ast.types.canonical(q).ty()),
                TypeView::Auto {
                    keyword: kiln_ast::types::AutoKeyword::Auto,
                    deduced: None,
                    concept: None,
                    ..
                }
            )
            && self.ast.types.canonical(q).quals_bits() == 0
    }

    /// clang `findImplicitlyDeclaredEqualityComparisons` +
    /// `DeclareImplicitEqualityComparison` ([class.compare.default]/4): at
    /// the `}` of class `r`, if it declares no `operator==`, an implicit
    /// `operator==` for each explicitly defaulted `operator<=>`, with the
    /// same parameters, access and `constexpr`ness and return type `bool`.
    /// A friend's goes to `friends` (the class's friend list, not yet set).
    pub(crate) fn declare_implicit_equality(&mut self, r: DeclId, friends: &mut Vec<DeclId>) {
        let eq = DeclName::operator(OO::EqualEqual);
        let ss = DeclName::operator(OO::Spaceship);
        let members: Vec<DeclId> = self.ast.decls.members(r).collect();
        if members.iter().any(|&m| self.ast.decls.get(m).name() == eq) {
            return;
        }
        if friends.iter().any(|&f| {
            self.ast.decls.get(f).kind().is_function() && self.ast.decls.get(f).name() == eq
        }) {
            return;
        }
        let is_candidate = |s: &Self, f: DeclId| {
            s.ast.decls.get(f).name() == ss
                && !s.ast.decls.get(f).has(DeclFlags::INVALID)
                && s.ast.described_template(f).is_none()
                && s.fn_spec(f).defaulted() == Defaulted::Explicit
                && s.special.cmp.default_loc.get(&s.ast.first(f)).is_some_and(|&(d, _)| d == f)
        };
        let mut spaceships: Vec<DeclId> = Vec::new();
        for &fr in friends.iter() {
            let latest = self
                .ast
                .redecls_of(fr)
                .find(|&d| self.ast.decls.lexical_ctx(d).is_some_and(|l| self.class_def(l) == r));
            if let Some(d) = latest
                && is_candidate(self, d)
            {
                spaceships.push(d);
            }
        }
        for &m in &members {
            if self.ast.decls.get(m).kind() == DeclKind::CXXMethod && is_candidate(self, m) {
                spaceships.push(m);
            }
        }
        for s in spaceships {
            let eq_fn = self.declare_implicit_equality_for(r, s);
            if self.ast.decls.get(eq_fn).misc().friend() != FriendKind::None {
                let loc = self.ast.decls.get(s).loc();
                let fd = self.with_class_dependence(r, |this| {
                    this.builder().friend(r, loc, kiln_ast::decl::FriendTarget::Decl(eq_fn))
                });
                self.record_friend_binding(fd, FriendBindingRule::Implicit, Some(eq_fn), false);
                friends.push(eq_fn);
            }
        }
    }

    fn declare_implicit_equality_for(&mut self, r: DeclId, s: DeclId) -> DeclId {
        let eq = DeclName::operator(OO::EqualEqual);
        let n = self.ast.decls.get(s);
        let loc = n.loc();
        let access = n.misc().access();
        let sctx = n.ctx().unwrap_or(self.ast.tu);
        let sty = n.ty().unwrap_or(QualType::ERROR);
        let (params, info, exc) = match self.ast.types.view(sty.ty()) {
            TypeView::Function(p) => {
                (self.ast.types.params(&p).to_vec(), p.info(), self.ast.types.exc_spec(&p))
            }
            _ => (Vec::new(), kiln_ast::types::FuncInfo::new(), ExcSpec::None),
        };
        let exc = match exc {
            ExcSpec::Deferred(_) => ExcSpec::None,
            e => e,
        };
        let fty =
            self.ast.types.function(QualType::BOOL, &params, info.with_trailing_return(false), exc);
        let src_spec = self.fn_spec(s);
        let spec = FnSpec::new()
            .with_implicit_inline(true)
            .with_constexpr_kind(src_spec.constexpr_kind())
            .with_defaulted(Defaulted::Explicit)
            .with_explicit_object(src_spec.has_explicit_object());
        let sparams = self.param_decls(s);
        let sfirst = self.ast.first(s);
        let s_fp = self.special.fp_at_decl.get(&sfirst).copied();
        let f = if self.ast.decls.get(s).kind() == DeclKind::CXXMethod {
            let h = DeclHead::new(r, eq, loc).flags(DeclFlags::IMPLICIT).access(access);
            self.declare_implicit_member_with_fp(
                h,
                DeclKind::CXXMethod,
                fty,
                spec,
                s_fp,
                |this, f| this.clone_eq_params(f, &sparams),
            )
        } else {
            let h = DeclHead::new(sctx, eq, loc)
                .lexical(r)
                .misc(DeclMisc::default().with_friend(FriendKind::Undeclared))
                .flags(DeclFlags::IMPLICIT);
            self.with_class_dependence(r, |this| {
                let f = this.builder().function(h, DeclKind::Function, fty, spec, None);
                if let Some(fp) = s_fp {
                    let _ = this.special.fp_at_decl.insert(f, fp);
                }
                let ps = this.clone_eq_params(f, &sparams);
                if !ps.is_empty() {
                    let _ = this.builder().set_params(f, &ps);
                }
                f
            })
        };
        if let Some(&l) = self.constexpr_begin_locs.get(&s) {
            let _ = self.constexpr_begin_locs.insert(f, l);
        }
        let place = self.decl_type_performer(s);
        if place.is_placed() {
            self.note_decl_type_place(f, Some(place));
        }
        if let Some(&(_, dl)) = self.special.cmp.default_loc.get(&sfirst) {
            let _ = self.special.cmp.default_loc.insert(f, (f, dl));
            self.special.defaulted.push((f, dl));
        }
        // In a specialization these are only mapped ones; the pattern's
        // implicit `==`, linked below, has the rest (`cmp_lookups_of`).
        if let Some(l) = self.special.cmp.lookups.get(&sfirst).cloned() {
            let _ = self.special.cmp.lookups.insert(f, l);
        }
        if let Some(r) = self.special.cmp.ord_routes.get(&sfirst).cloned() {
            let _ = self.special.cmp.ord_routes.insert(f, r);
        }
        // [class.compare.default]/4: "the same ... trailing
        // requires-clause" as the `<=>`; it is checked with the
        // specialization's arguments, as the `<=>`'s is.
        if let Some(&req) = self.ast.templates.trailing_requires.get(s) {
            let _ = self.ast.templates.trailing_requires.insert(f, req);
            self.share_constraint_region(s, f);
        }
        if self.inst.concepts.untemplated_requires.contains(&s) {
            let _ = self.inst.concepts.untemplated_requires.insert(f);
        }
        let pattern_eq = self
            .ast
            .instantiated_from(s)
            .and_then(|ps| self.special.cmp.implicit_eq.get(&ps).copied());
        if let Some((_, args)) = self.inst.concepts.member_constraints.get(&s).cloned() {
            let _ =
                self.inst.concepts.member_constraints.insert(f, (pattern_eq.unwrap_or(f), args));
        }
        if let Some(ls) = self.open_fn_constraint_locals(s) {
            self.insert_open_fn_constraint_locals(f, ls);
        }
        // A specialization's implicit `==` is instantiated from its
        // pattern's (clang `InstantiateClass` instantiates the pattern's
        // implicit declaration; spec/sema-class.md §4.12).
        if let Some(pe) = pattern_eq {
            self.builder().member_of_spec(r, f, pe);
        }
        let _ = self.special.cmp.implicit_eq.insert(s, f);
        f
    }

    /// Gives the implicit `operator==` `f` of a templated class the entries
    /// of the trailing requires-clause it has from `s` as written, so that
    /// its satisfaction keys have an account (spec/ast.md §18.14.11).
    fn share_constraint_region(&mut self, s: DeclId, f: DeclId) {
        let refs = &mut self.ast.written_refs;
        if !refs.subst_keys_on() || !self.inst.stack.is_empty() {
            return;
        }
        let spans: Vec<_> = refs
            .subst_region_spans(s)
            .iter()
            .copied()
            .filter(|x| x.part.belongs_to(SubstKind::Satisfaction))
            .collect();
        if !spans.is_empty() {
            refs.set_subst_region(f, &spans);
        }
    }

    /// The defaulted `operator<=>` whose trailing requires-clause the
    /// implicit `operator==` `f` has ([class.compare.default]/4): the
    /// parameters the clause names are that function's. For an `==` that
    /// is not linked to a pattern's, the `<=>`'s pattern, which has the
    /// clause as written.
    pub(crate) fn implicit_equality_source(&self, f: DeclId) -> Option<DeclId> {
        let n = self.ast.decls.get(f);
        if !n.has(DeclFlags::IMPLICIT) || n.name() != DeclName::operator(OO::EqualEqual) {
            return None;
        }
        // Both are lexical members of the class, a friend too.
        let class = self.ast.decls.lexical_ctx(f)?;
        let implicit_eq = &self.special.cmp.implicit_eq;
        let s = self.ast.decls.members(class).find(|s| implicit_eq.get(s) == Some(&f))?;
        Some(self.inst.concepts.member_constraints.get(&s).map_or(s, |&(p, _)| p))
    }

    fn clone_eq_params(&mut self, f: DeclId, sparams: &[DeclId]) -> Vec<DeclId> {
        sparams
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                let pn = self.ast.decls.get(p);
                let (name, ploc, pty) = (pn.name(), pn.loc(), pn.ty().unwrap_or(QualType::ERROR));
                let i = u16::try_from(i).unwrap_or(u16::MAX);
                self.builder().param(f, name, ploc, pty, i, 0)
            })
            .collect()
    }

    /// Whether `m` is the `FriendDecl` of an implicit friend `operator==`
    /// ([class.compare.default]/4): a class template's specialization
    /// does not instantiate it but declares its own, linked to the
    /// pattern's (spec/sema-class.md §4.12 *Templates*).
    pub(crate) fn is_implicit_friend(&self, m: DeclId) -> bool {
        self.ast.decls.get(m).kind() == DeclKind::Friend
            && matches!(self.ast.decls.friend_target(m),
                kiln_ast::decl::FriendTarget::Decl(t) if self.ast.decls.get(t).has(DeclFlags::IMPLICIT))
    }
}
