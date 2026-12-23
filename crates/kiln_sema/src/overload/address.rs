//! The address of an overloaded function ([over.over];
//! spec/sema-overload.md §2.9): an `UnresolvedLookupExpr` (possibly
//! parenthesized, possibly under `&`) used where a target type is known
//! resolves to the function whose type matches it; without a target it is
//! "reference to overloaded function could not be resolved".

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::{DeclRefExtra, ExprFlags, ExprKind, UnaryOp};
use kiln_ast::types::{ExcSpec, TypeView};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_source::Loc;

use crate::Sema;
use crate::templ::concepts::ClauseCheck;
use crate::type_diff::DiffArgs as _;

type CandRange = Option<(usize, u32, usize, usize)>;

/// How a failed resolution is reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AddrCtx {
    /// An implicit conversion (initialization, assignment, argument,
    /// return, C-style cast): "does not match required type".
    Convert,
    /// `static_cast` / a cast to `void`: "cannot be {cast} to type"
    /// (the selector of `sema_addr_ovl_cast`: 0 `cast`, 1 `static_cast`).
    Cast(u8),
    /// `reinterpret_cast`: "`reinterpret_cast` cannot resolve overloaded
    /// function".
    Reinterpret,
}

/// A numbering key ([`crate::lambda::ManglingState`]) in which a function
/// template-id's resolutions numbered the lambdas of its templates'
/// signatures ([`OverloadScratch::template_id_numbers`]).
///
/// [`OverloadScratch::template_id_numbers`]: crate::overload::OverloadScratch::template_id_numbers
#[derive(Debug, Clone, kiln_snap::Snap)]
pub(crate) struct IdNumber {
    key: (DeclId, String),
    /// The last number given before the early resolution.
    before: u32,
    /// The last number the template-id's resolutions gave.
    reached: u32,
}

/// Snapshot of the enclosing full-expression's pending uses taken around a
/// speculative trial ([`Sema::take_pending_uses`]).
pub(crate) struct PendingUsesGuard {
    deleted: Vec<crate::class::PendingDeleted>,
    warnings: Vec<(ExprId, DeclId, Vec<Diag>)>,
    uses: Vec<crate::class::PendingTidUse>,
}

impl Sema<'_, '_> {
    /// The `UnresolvedLookupExpr` an expression of overloaded-function
    /// type names (through parentheses and one `&`), and whether it is
    /// under `&`.
    pub(crate) fn overload_operand(&self, e: ExprId) -> Option<(ExprId, bool)> {
        if self.ast.exprs.get(e).ty() != QualType::OVERLOAD {
            return None;
        }
        let mut x = self.ignore_parens(e);
        let mut addr = false;
        if self.ast.exprs.get(x).kind() == ExprKind::UnaryOperator
            && self.ast.exprs.unary_op(x) == UnaryOp::AddrOf
        {
            addr = true;
            x = self.ignore_parens(self.ast.exprs.operand(x));
        }
        (self.ast.exprs.get(x).kind() == ExprKind::UnresolvedLookupExpr).then_some((x, addr))
    }

    /// The implicit member overload set (`f` for `this->f`, kiln's
    /// `UnresolvedMemberExpr`) an expression of overloaded-function type
    /// names (through parentheses and one `&`), and whether it is under
    /// `&`: with a target, [over.over]/1 selects a static member function
    /// from it, and the implicit object is dropped (clang's
    /// `FixOverloadedFunctionReference` of an implicit
    /// `UnresolvedMemberExpr`).
    pub(crate) fn implicit_member_operand(&self, e: ExprId) -> Option<(ExprId, bool)> {
        if self.ast.exprs.get(e).ty() != QualType::OVERLOAD {
            return None;
        }
        let mut x = self.ignore_parens(e);
        let mut addr = false;
        if self.ast.exprs.get(x).kind() == ExprKind::UnaryOperator
            && self.ast.exprs.unary_op(x) == UnaryOp::AddrOf
        {
            addr = true;
            x = self.ignore_parens(self.ast.exprs.operand(x));
        }
        let x = self.member_overload(x)?;
        let m = self.ovl.members.get(&x)?;
        // An instantiated `f` is rebuilt as `this->f` with an implicit
        // `this` (spec/sema-overload.md §2.3).
        let implicit = m.implicit
            || (self.ast.exprs.get(m.base).kind() == ExprKind::CXXThisExpr
                && self.ast.exprs.this_is_implicit(m.base));
        (implicit && m.targs.is_none()).then_some((x, addr))
    }

    /// The overloaded member access `e` names (through parentheses and one
    /// `&`), when `e` has `QualType::OVERLOAD`.
    pub(crate) fn member_overload_operand(&self, e: ExprId) -> Option<ExprId> {
        if self.ast.exprs.get(e).ty() != QualType::OVERLOAD {
            return None;
        }
        self.member_overload(self.addr_operand(e))
    }

    /// The matching static members of the implicit member overload set
    /// `x` for `target`, with their found declarations: a non-static
    /// member is named by an unqualified name only in a call
    /// ([expr.prim.id.general]/4, [expr.unary.op]/4). Without a matching
    /// non-template, the specializations of its static member function
    /// templates deduced from the target ([over.over]/3, /5; deduced
    /// either way, see [`Self::prefer_non_templates`]).
    fn implicit_member_candidates(&mut self, x: ExprId, target: QualType) -> Vec<(DeclId, DeclId)> {
        let fnty = self.address_target(target);
        if fnty.1 {
            return Vec::new();
        }
        let cands = self.set_candidates(x);
        let direct: Vec<(DeclId, DeclId)> =
            cands.into_iter().filter(|&(d, _)| self.address_matches(d, fnty)).collect();
        self.select_address_candidates(x, direct, target)
    }

    /// [over.over]/5: the matching non-templates when there are any,
    /// else the matching specializations. clang deduces the templates
    /// either way (`FindAllFunctionsThatMatchTargetTypeExactly` visits
    /// every candidate, then `EliminateAllTemplateMatches`), and the
    /// deduction substitutes their signatures, numbering the lambdas in
    /// them (spec/sema-lambda.md §3.5, WP-1143): callers compute both.
    ///
    /// Before that (CWG2918), the non-templates whose constraints are not
    /// satisfied are eliminated (a specialization's were checked by its
    /// deduction, [temp.deduct.general]/5), and of the rest one is
    /// eliminated when another is more partial-ordering-constrained
    /// ([temp.constr.order]/7: the same non-object parameter-type-lists,
    /// direct members of the same class, the same object parameter
    /// type). `loc` is where satisfaction is checked.
    ///
    /// Eliminated candidates (constrained non-templates beaten by partial
    /// ordering, template candidates eliminated by a matching non-template,
    /// or ambiguous sets) have their collected substitution attempts demoted
    /// to [`DelegationRole::Attempt`] so only the selected candidate's keys
    /// remain `Produced` (spec/ast.md §18.14.12, WP-5479).
    fn prefer_non_templates(
        &mut self,
        direct: Vec<(DeclId, DeclId)>,
        templates: Vec<(DeclId, DeclId, CandRange)>,
        loc: Loc,
    ) -> Vec<(DeclId, DeclId)> {
        // Fast path: no constrained candidate, nothing to eliminate.
        let mut kept_direct: Vec<(DeclId, DeclId, CandRange)>;
        if direct.iter().any(|&(d, _)| self.ast.templates.trailing_requires.get(d).is_some()) {
            kept_direct = Vec::with_capacity(direct.len());
            for (d, f) in direct {
                let mark = self.collector_attempt_mark();
                let ok = match self.check_function_constraints(d, loc) {
                    ClauseCheck::Unsatisfied(_) => false,
                    // Not checked: an address taken in a pattern, whose
                    // set is resolved again at the instantiation.
                    ClauseCheck::Satisfied | ClauseCheck::NotChecked => true,
                };
                if ok {
                    let range = self.end_collector_range(mark);
                    kept_direct.push((d, f, range));
                } else {
                    self.end_collector_attempt_mark(mark, false);
                }
            }
            if kept_direct.len() > 1 {
                let fs: Vec<DeclId> = kept_direct.iter().map(|&(d, _, _)| d).collect();
                let beaten: Vec<bool> = fs
                    .iter()
                    .map(|&f0| fs.iter().any(|&f| f != f0 && self.more_po_constrained(f, f0)))
                    .collect();
                let mut survivors = Vec::with_capacity(kept_direct.len());
                for ((d, f, range), is_beaten) in kept_direct.into_iter().zip(beaten) {
                    if is_beaten {
                        self.demote_collector_range(range);
                    } else {
                        survivors.push((d, f, range));
                    }
                }
                kept_direct = survivors;
            }
            if kept_direct.len() > 1 {
                for &(_, _, range) in &kept_direct {
                    self.demote_collector_range(range);
                }
            }
        } else {
            kept_direct = direct.into_iter().map(|(d, f)| (d, f, None)).collect();
        }
        if kept_direct.is_empty() {
            if templates.len() != 1 {
                for &(_, _, range) in &templates {
                    self.demote_collector_range(range);
                }
            }
            templates.into_iter().map(|(d, f, _)| (d, f)).collect()
        } else {
            for &(_, _, range) in &templates {
                self.demote_collector_range(range);
            }
            kept_direct.into_iter().map(|(d, f, _)| (d, f)).collect()
        }
    }

    /// Whether the constraints of non-template function `f` are
    /// satisfied (none counts as satisfied, and so does a clause that is
    /// not checked, of a name in a pattern: the placeholder is deduced
    /// again at the instantiation).
    pub(crate) fn function_constraints_satisfied(&mut self, f: DeclId, loc: Loc) -> bool {
        let mark = self.collector_attempt_mark();
        let ok = match self.check_function_constraints(f, loc) {
            ClauseCheck::Unsatisfied(_) => false,
            ClauseCheck::Satisfied | ClauseCheck::NotChecked => true,
        };
        self.end_collector_attempt_mark(mark, ok);
        ok
    }

    /// [temp.constr.order]/7 (CWG2918): non-template `f1` is more
    /// partial-ordering-constrained than `f2`.
    fn more_po_constrained(&mut self, f1: DeclId, f2: DeclId) -> bool {
        let r1: Vec<ExprId> =
            self.ast.templates.trailing_requires.get(f1).copied().into_iter().collect();
        let r2: Vec<ExprId> =
            self.ast.templates.trailing_requires.get(f2).copied().into_iter().collect();
        if r1.is_empty() && r2.is_empty() {
            return false;
        }
        let member = |s: &Self, f: DeclId| s.kind_of(f) != DeclKind::Function;
        if member(self, f1) != member(self, f2)
            || (member(self, f1)
                && self.ast.decls.get(f1).ctx().map(|c| self.ast.first(c))
                    != self.ast.decls.get(f2).ctx().map(|c| self.ast.first(c)))
        {
            return false;
        }
        self.same_param_type_lists(f1, f2, false) && self.more_constrained(f1, &r1, f2, &r2)
    }

    /// Whether the implicit member overload set `x` has a static member
    /// function or static member function template: clang's
    /// `UnresolvedMemberExpr` is then of overloaded type (not
    /// `hasOnlyNonStaticMemberFunctions`) and a target type resolves it;
    /// otherwise it is a bound member that can only be called.
    fn has_static_member(&self, x: ExprId) -> bool {
        self.member_overload_decls(x)
            .iter()
            .any(|&d| self.is_static_method(self.templated_or_self(d)))
    }

    /// Whether the member overload set `x` is a template-id with at least
    /// one static member function template.
    pub(crate) fn has_static_member_template(&self, x: ExprId) -> bool {
        self.ovl.members.get(&x).is_some_and(|m| {
            m.targs.is_some()
                && m.decls.iter().any(|&d| {
                    self.kind_of(d) == DeclKind::FunctionTemplate
                        && self.is_static_method(self.templated_or_self(d))
                })
        })
    }

    /// The candidates (function, found declaration) of the overload set
    /// `key`, an `UnresolvedLookupExpr` or an implicit member overload
    /// set, in candidate order, without invalid declarations.
    fn set_candidates(&self, key: ExprId) -> Vec<(DeclId, DeclId)> {
        let Some(m) = self.ovl.members.get(&key) else { return self.ule_candidates(key) };
        m.decls
            .iter()
            .enumerate()
            .map(|(i, &d)| (d, m.found.get(i).copied().unwrap_or(d)))
            .filter(|&(d, _)| !self.is_invalid_candidate(d))
            .collect()
    }

    /// Whether the current context is in the body of a member function
    /// defined inside its class (lexically there, not out of line).
    fn in_inline_member_body(&self) -> bool {
        let Some(f) = self.enclosing_function(self.ctx) else { return false };
        let n = self.ast.decls.get(f);
        matches!(
            n.kind(),
            DeclKind::CXXMethod
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
                | DeclKind::CXXConversion
        ) && self.ast.decls.lexical_ctx(f) == n.ctx()
    }

    /// The name of the overload set `key` (see [`Self::set_candidates`]).
    fn set_name(&self, key: ExprId) -> String {
        match self.ovl.members.get(&key) {
            Some(m) => self.decl_name_str(m.name),
            None => self.decl_name_str(self.ast.unresolved_name(key)),
        }
    }

    /// The function type a target type asks an overload set for
    /// ([over.over]/1: the pointee of a pointer or reference to function
    /// or of a pointer to member function, or a function type), else the
    /// target itself; and whether it is a pointer to member.
    pub(crate) fn address_target(&self, target: QualType) -> (QualType, bool) {
        let t = &self.ast.types;
        let mut c = t.canonical(target);
        if let TypeView::LValueRef(p) | TypeView::RValueRef(p) = t.canonical_view(c) {
            c = t.canonical(p);
        }
        match t.canonical_view(c) {
            TypeView::Pointer(p) if t.is_function(p) => (t.canonical(p).without_quals(), false),
            TypeView::MemberPointer { pointee, .. } if t.is_function(pointee) => {
                (t.canonical(pointee).without_quals(), true)
            }
            _ => (c.without_quals(), false),
        }
    }

    /// The candidates of `ule` (function, found declaration), in
    /// candidate order, without invalid declarations.
    pub(crate) fn ule_candidates(&self, ule: ExprId) -> Vec<(DeclId, DeclId)> {
        let extra = self.ovl.ule_found.get(&ule);
        self.ast
            .unresolved_decls(ule)
            .iter()
            .enumerate()
            .map(|(i, &d)| {
                let f = extra
                    .and_then(|x| x.found.get(i).copied())
                    .filter(|&f| f != d)
                    .or_else(|| self.ast.unresolved_shadow(ule, i))
                    .unwrap_or(d);
                (d, f)
            })
            .filter(|&(d, _)| !self.is_invalid_candidate(d))
            .collect()
    }

    /// Whether the non-template function `d` matches the function type
    /// `fnty` ([over.over]/2, /5): equal, or equal after the function
    /// pointer conversion. Non-static members match only a pointer to
    /// member function, the others only a non-member target.
    fn address_matches(&mut self, d: DeclId, (fnty, member): (QualType, bool)) -> bool {
        // clang `checkAddressOfFunctionIsAvailable`: never a function
        // with `pass_object_size` parameters (WP-803).
        // WP-1745: never a non-default `target` version
        // (clang `AddMatchingNonTemplateFunction`).
        if !matches!(self.kind_of(d), DeclKind::Function | DeclKind::CXXMethod)
            || self.is_implicit_object_member(d) != member
            || !self.ast.pass_object_size_params(d).is_empty()
            || self.is_nonviable_multiversion(d)
        {
            return false;
        }
        if !self.ast.types.is_function(fnty) {
            return false;
        }
        let Some(t0) = self.ast.decls.get(d).ty() else { return false };
        let t = self.ast.types.canonical(t0);
        if self.ast.types.same_type(t, fnty) {
            return true;
        }
        // An implicit exception specification not yet computed (a
        // defaulted `operator=`, [except.spec]/8) is part of the type
        // compared: resolve it first (clang AddMatchingNonTemplateFunction
        // calls ResolveExceptionSpec), then compare its updated type.
        let at = self.ast.decls.get(d).loc();
        self.resolve_exc_for_type(d, at);
        let t = match self.ast.decls.get(d).ty() {
            Some(t1) if t1 != t0 => {
                let t = self.ast.types.canonical(t1);
                if self.ast.types.same_type(t, fnty) {
                    return true;
                }
                t
            }
            _ => t,
        };
        crate::conv::is_function_conversion(self, t, fnty)
    }

    /// Whether the specialization `d` matches the function type `fnty`
    /// ignoring the exception specifications: deduction from the
    /// address of a function template selects it, and the conversion
    /// that follows checks the exception specification
    /// ([temp.deduct.funcaddr]; clang's `isSameOrCompatibleFunctionType`).
    fn address_matches_ignoring_exc(
        &mut self,
        d: DeclId,
        (fnty, member): (QualType, bool),
    ) -> bool {
        if self.address_matches(d, (fnty, member)) {
            return true;
        }
        if self.is_implicit_object_member(d) != member || !self.ast.types.is_function(fnty) {
            return false;
        }
        let Some(t) = self.ast.decls.get(d).ty() else { return false };
        let t = self.ast.types.canonical(t);
        let (a, b) = (self.without_exc_spec(t), self.without_exc_spec(fnty));
        self.ast.types.same_type(a, b)
    }

    /// The function type `f` with no exception specification.
    fn without_exc_spec(&mut self, f: QualType) -> QualType {
        let Some(p) = self.ast.types.proto(f).copied() else { return f };
        let params = self.ast.types.params(&p).to_vec();
        self.ast.types.function(p.ret(), &params, p.info(), ExcSpec::None)
    }

    /// The matching non-template candidates of `ule` for `target`.
    fn address_candidates(&mut self, ule: ExprId, target: QualType) -> Vec<(DeclId, DeclId)> {
        // [over.over]/3 via clang: explicit template arguments skip the
        // non-templates (only a typo-corrected set has both).
        if self.ast.templates.expr_targs.get(ule).is_some() {
            return Vec::new();
        }
        let cands = self.ule_candidates(ule);
        self.matching_candidates(cands, target)
    }

    /// Of `cands`, the non-templates matching `target`.
    fn matching_candidates(
        &mut self,
        cands: Vec<(DeclId, DeclId)>,
        target: QualType,
    ) -> Vec<(DeclId, DeclId)> {
        let fnty = self.address_target(target);
        cands.into_iter().filter(|&(d, _)| self.address_matches(d, fnty)).collect()
    }

    /// Deduces the template candidates of `ule` and selects against `direct`
    /// ([over.over]/3, /5) inside a single selection-place attempt collector
    /// so every eliminated candidate's attempts are demoted before attachment
    /// (spec/ast.md §18.14.12, WP-5479).
    fn select_address_candidates(
        &mut self,
        ule: ExprId,
        direct: Vec<(DeclId, DeclId)>,
        target: QualType,
    ) -> Vec<(DeclId, DeclId)> {
        let explicit = self.ast.templates.expr_targs.get(ule).copied();
        let loc = self.ast.exprs.get(ule).loc();
        let cands = self.set_candidates(ule);
        let place = self
            .pending_written_ref(ule)
            .map(|w| crate::performer::Performer::written_expr(w, loc))
            .or_else(|| self.expr_row_performer(ule));
        self.select_address_candidates_with(direct, cands, explicit, loc, target, place)
    }

    fn select_address_candidates_with(
        &mut self,
        direct: Vec<(DeclId, DeclId)>,
        cands: Vec<(DeclId, DeclId)>,
        explicit: Option<kiln_ast::ids::ArgListId>,
        loc: Loc,
        target: QualType,
        place: Option<crate::performer::Performer>,
    ) -> Vec<(DeclId, DeclId)> {
        let run = |s: &mut Self| {
            let templates = s.template_candidates(cands, explicit, loc, target);
            s.prefer_non_templates(direct, templates, loc)
        };
        if place.is_some() {
            self.with_collected_selection_place(place, run)
        } else if !self.has_attempt_collector() && self.push_attempt_collector() {
            let out = run(self);
            let attempts = self.pop_attempt_collector();
            self.propagate_selection_attempts(attempts);
            out
        } else {
            run(self)
        }
    }

    /// Of `cands`, the specializations of the templates deduced from
    /// `target` (with the `explicit` template arguments) that match it,
    /// the most specialized kept, paired with each survivor's collector range.
    fn template_candidates(
        &mut self,
        cands: Vec<(DeclId, DeclId)>,
        explicit: Option<kiln_ast::ids::ArgListId>,
        loc: Loc,
        target: QualType,
    ) -> Vec<(DeclId, DeclId, CandRange)> {
        let (fnty, member) = self.address_target(target);
        if !self.ast.types.is_function(fnty) {
            return Vec::new();
        }
        let mut out: Vec<(DeclId, DeclId, DeclId, CandRange)> = Vec::new();
        for (d, f) in cands {
            // clang `AddMatchingTemplateFunction`: only the templates
            // whose kind of member the target can point to are deduced.
            if self.kind_of(d) != DeclKind::FunctionTemplate
                || self.is_implicit_object_member(self.templated_or_self(d)) != member
            {
                continue;
            }
            let mark = self.collector_attempt_mark();
            let Ok(spec) = self.deduce_funcaddr(d, explicit, fnty, loc) else {
                self.end_collector_attempt_mark(mark, false);
                continue;
            };
            // A dependent noexcept-specifier left uninstantiated by the
            // deduction (DR1330) is part of the type compared now.
            self.resolve_exc_for_type(spec, loc);
            if self.address_matches_ignoring_exc(spec, (fnty, member)) {
                let range = self.end_collector_range(mark);
                out.push((spec, f, d, range));
            } else {
                self.end_collector_attempt_mark(mark, false);
            }
        }
        if out.len() > 1 {
            let n = match self.ast.types.canonical_view(fnty) {
                TypeView::Function(p) => p.num_params() as usize,
                _ => 0,
            };
            let keep: Vec<bool> = (0..out.len())
                .map(|i| {
                    (0..out.len()).all(|j| i == j || self.more_specialized(out[i].2, out[j].2, n))
                })
                .collect();
            if let Some(i) = keep.iter().position(|&k| k) {
                for (j, &(_, _, _, range)) in out.iter().enumerate() {
                    if j != i {
                        self.demote_collector_range(range);
                    }
                }
                return vec![(out[i].0, out[i].1, out[i].3)];
            }
        }
        out.into_iter().map(|(s, f, _, r)| (s, f, r)).collect()
    }

    /// The candidates of the overloaded member access `x` matching the
    /// non-member `target` ([over.over]/2-3; P2418's
    /// `__output_buffer<C>{..., __prepare_write, ...}`): only its static
    /// member functions can (a non-static one needs `&C::f`). Templates
    /// only when no non-template matches (deduced either way, see
    /// [`Self::prefer_non_templates`]).
    fn member_address_candidates(&mut self, x: ExprId, target: QualType) -> Vec<(DeclId, DeclId)> {
        let Some(m) = self.ovl.members.get(&x) else { return Vec::new() };
        let (explicit, loc) = (m.targs, self.ast.exprs.get(x).loc());
        let cands: Vec<(DeclId, DeclId)> = m
            .decls
            .iter()
            .copied()
            .zip(m.found.iter().copied())
            .filter(|&(d, _)| !self.is_invalid_candidate(d))
            .collect();
        if self.address_target(target).1 {
            return Vec::new();
        }
        let found = if explicit.is_some() {
            Vec::new()
        } else {
            self.matching_candidates(cands.clone(), target)
        };
        let place = self
            .pending_written_ref(x)
            .map(|w| crate::performer::Performer::written_expr(w, loc))
            .or_else(|| self.expr_row_performer(x));
        self.select_address_candidates_with(found, cands, explicit, loc, target, place)
    }

    /// The function an expression of overloaded-function type `e`
    /// resolves to for `target`, silently (an implicit conversion
    /// sequence's query, [over.ics.scs]/… via [over.over]). Selects as
    /// [`Sema::resolve_address_of_overloaded`] does, so a function
    /// template's specialization deduced from each candidate's parameter
    /// type is a match too ([over.over]/3; clang's
    /// `ResolveAddressOfOverloadedFunction` from `TryImplicitConversion`).
    pub(crate) fn address_match(&mut self, e: ExprId, target: QualType) -> Option<DeclId> {
        if let Some((x, _)) = self.implicit_member_operand(e) {
            let r = match self.implicit_member_candidates(x, target).as_slice() {
                [(d, _)] => Some(*d),
                _ => None,
            };
            let explicit = self.ast.templates.expr_targs.get(x).copied();
            self.discard_explicit_nttp_resolutions(explicit);
            return r;
        }
        if let Some(x) = self.member_overload_operand(e) {
            let r = match self.member_address_candidates(x, target)[..] {
                [(d, _)] => Some(d),
                _ => None,
            };
            let explicit = self.ovl.members.get(&x).and_then(|m| m.targs);
            self.discard_explicit_nttp_resolutions(explicit);
            return r;
        }
        let (ule, addr) = self.overload_operand(e)?;
        let (fnty, _) = self.address_target(target);
        if !self.ast.types.is_function(fnty) && self.ast.templates.expr_targs.get(ule).is_some() {
            let d = self.single_template_spec(ule).map(|(d, _)| d)?;
            let loc = self.ast.exprs.get(ule).loc();
            if self.has_undeduced_return_type(d) && !self.try_deduce_return_type(d, loc) {
                return None;
            }
            if self.is_implicit_object_member(d) && !addr {
                return None;
            }
            return Some(d);
        }
        let direct = self.address_candidates(ule, target);
        let r = match self.select_address_candidates(ule, direct, target).as_slice() {
            [(d, _)] => Some(*d),
            _ => None,
        };
        let explicit = self.ast.templates.expr_targs.get(ule).copied();
        self.discard_explicit_nttp_resolutions(explicit);
        r
    }

    /// The one specialization the function template-id `ule` names
    /// without a call or a target type ([over.over]/3 via
    /// [temp.arg.explicit]/4): of its templates, exactly one has every
    /// template argument explicit or defaulted (clang's
    /// `ResolveSingleFunctionTemplateSpecialization`).
    pub(crate) fn single_template_spec(&mut self, ule: ExprId) -> Option<(DeclId, DeclId)> {
        let r = self.single_template_spec_counted(ule).0;
        let explicit = self.ast.templates.expr_targs.get(ule).copied();
        self.discard_explicit_nttp_resolutions(explicit);
        r
    }

    /// [`Self::single_template_spec`], with whether any of the set's
    /// templates was deduced (an ambiguous set formed specializations).
    fn single_template_spec_counted(&mut self, ule: ExprId) -> (Option<(DeclId, DeclId)>, bool) {
        let Some(explicit) = self.ast.templates.expr_targs.get(ule).copied() else {
            return (None, false);
        };
        if self
            .ast
            .types
            .arg_list_flags(explicit)
            .intersects(kiln_ast::types::TypeFlags::DEPENDENT_INSTANTIATION)
        {
            return (None, false);
        }
        let loc = self.ast.exprs.get(ule).loc();
        let place = self
            .pending_written_ref(ule)
            .map(|w| crate::performer::Performer::written_expr(w, loc))
            .or_else(|| self.expr_row_performer(ule));
        let run = |s: &mut Self| {
            let mut found = Vec::new();
            let mut ranges = Vec::new();
            for (d, f) in s.ule_candidates(ule) {
                // A template-id names only templates: a non-template found
                // with them is not a candidate (clang's template-name lookup
                // filters it out, `FilterAcceptableTemplateNames`).
                if s.kind_of(d) != DeclKind::FunctionTemplate {
                    continue;
                }
                let mark = s.collector_attempt_mark();
                let Ok(spec) = s.deduce_explicit_only(d, Some(explicit), loc) else {
                    s.end_collector_attempt_mark(mark, false);
                    continue;
                };
                let range = s.end_collector_range(mark);
                found.push((spec, f, d));
                ranges.push(range);
            }
            let any = !found.is_empty();
            let winner = s.most_specialized_spec(&found);
            for (&(spec, _, _), &range) in found.iter().zip(&ranges) {
                if winner.is_none_or(|(ws, _)| ws != spec) {
                    s.demote_collector_range(range);
                }
            }
            (winner, any)
        };
        if place.is_some() {
            self.with_collected_selection_place(place, run)
        } else if !self.has_attempt_collector() && self.push_attempt_collector() {
            let out = run(self);
            let attempts = self.pop_attempt_collector();
            self.propagate_selection_attempts(attempts);
            out
        } else {
            run(self)
        }
    }

    /// Of the specializations `found` (specialization, found
    /// declaration, template) a template-id names without a target, the
    /// one more constrained than every other (CWG2918; clang's
    /// `ResolveSingleFunctionTemplateSpecialization` keeps a second match
    /// only through `getMoreConstrainedFunction`): `&f<X>` of
    /// `template<Class T> f(T)` and `template<Empty T> f(T)` names the
    /// second, by [temp.func.order]/6.2 once the function types are
    /// ordered ([temp.deduct.partial]/3.3). Two specializations whose
    /// parameter-type-lists differ are never ordered: `&f<int>` of
    /// `template<class T> T f(T)` and `template<class T> T* f(T*)` is
    /// ambiguous, though the second template is more specialized.
    fn most_specialized_spec(
        &mut self,
        found: &[(DeclId, DeclId, DeclId)],
    ) -> Option<(DeclId, DeclId)> {
        if found.len() < 2 {
            return found.first().map(|&(s, f, _)| (s, f));
        }
        let n = found
            .iter()
            .filter_map(|&(s, _, _)| self.ast.types.proto(self.ast.decls.get(s).ty()?))
            .map(|p| p.num_params() as usize)
            .max()
            .unwrap_or(0);
        let i = (0..found.len()).find(|&i| {
            (0..found.len()).all(|j| {
                i == j
                    || self.same_param_type_lists(found[i].0, found[j].0, false)
                        && self.more_specialized(found[i].2, found[j].2, n)
            })
        })?;
        Some((found[i].0, found[i].1))
    }

    /// Whether the overload set `e` (an `UnresolvedLookupExpr`, an implicit
    /// member set, or a member overload set) contains any function template
    /// candidate.
    pub(crate) fn overload_has_template_candidate(&self, e: ExprId) -> bool {
        let key = self
            .overload_operand(e)
            .or_else(|| self.implicit_member_operand(e))
            .map(|(x, _)| x)
            .or_else(|| self.member_overload(e));
        key.is_some_and(|x| {
            self.set_candidates(x)
                .into_iter()
                .any(|(d, _)| self.kind_of(d) == DeclKind::FunctionTemplate)
        })
    }

    /// Whether template argument `arg` directly contains a lambda expression
    /// or closure type (e.g. `decltype([]{})` or `auto F = []{}`), so that
    /// substituting it as a default template argument creates a distinct
    /// closure type per resolution.
    fn template_arg_has_lambda(&self, arg: kiln_ast::types::TemplateArg, depth: u8) -> bool {
        if depth == 0 {
            return false;
        }
        match arg.view() {
            kiln_ast::types::ArgView::Type(q) => self.type_has_lambda(q, depth - 1),
            kiln_ast::types::ArgView::Expr { expr, .. } => self.expr_has_lambda(expr, depth - 1),
            kiln_ast::types::ArgView::Pack(list) => self
                .ast
                .types
                .args(list)
                .iter()
                .any(|&a| self.template_arg_has_lambda(a, depth - 1)),
            _ => false,
        }
    }

    fn type_has_lambda(&self, q: QualType, depth: u8) -> bool {
        if depth == 0 {
            return false;
        }
        let t = &self.ast.types;
        match t.view(q.ty()) {
            TypeView::Record(r) => self.ast.decls.record(r).is_some_and(|rd| rd.lambda.is_some()),
            TypeView::Decltype { expr, underlying } => {
                self.expr_has_lambda(expr, depth - 1) || self.type_has_lambda(underlying, depth - 1)
            }
            TypeView::Pointer(p)
            | TypeView::LValueRef(p)
            | TypeView::RValueRef(p)
            | TypeView::Paren(p)
            | TypeView::PackExpansion { pattern: p, .. }
            | TypeView::Elaborated { named: p, .. } => self.type_has_lambda(p, depth - 1),
            TypeView::TemplateSpecialization { args, .. } => self
                .ast
                .types
                .args(args)
                .iter()
                .any(|&a| self.template_arg_has_lambda(a, depth - 1)),
            _ => false,
        }
    }

    fn expr_has_lambda(&self, e: ExprId, depth: u8) -> bool {
        if depth == 0 {
            return false;
        }
        let n = self.ast.exprs.get(e);
        match n.kind() {
            ExprKind::LambdaExpr => true,
            ExprKind::ParenExpr | ExprKind::UnaryOperator | ExprKind::ImplicitCastExpr => {
                self.expr_has_lambda(self.ast.exprs.operand(e), depth - 1)
            }
            _ => self.type_has_lambda(n.ty(), depth - 1),
        }
    }

    /// Whether resolving template-id `ule` from its explicit arguments alone
    /// may substitute a default template argument containing a lambda.
    /// Such a template-id produces a distinct closure type on every
    /// resolution and must stay deferred until its use site (just as clang
    /// never resolves a template-id early).
    fn ule_may_use_default_lambda(&self, ule: ExprId) -> bool {
        let Some(explicit) = self.ast.templates.expr_targs.get(ule).copied() else {
            return false;
        };
        let explicit_len = self.ast.types.args(explicit).len();
        for (d, _) in self.ule_candidates(ule) {
            if self.kind_of(d) != DeclKind::FunctionTemplate {
                continue;
            }
            let head = self.head_template(d);
            let params = self.template_params(head);
            if params.len() <= explicit_len {
                continue;
            }
            if params[..explicit_len]
                .iter()
                .any(|&p| self.ast.template_parm(p).is_some_and(|x| x.pack))
            {
                continue;
            }
            for &p in &params[explicit_len..] {
                if let Some(def) = self.template_default(p)
                    && self.template_arg_has_lambda(def, 8)
                {
                    return true;
                }
            }
        }
        false
    }

    /// Of `entries`, the numbers a resolution of the template-id `ule` gave,
    /// those in the signatures of its templates (numbered in their
    /// patterns, spec/sema-lambda.md §3.5) or in a default template argument
    /// (`template_default`); not those of unrelated templates whose
    /// specializations the substitution formed.
    fn template_id_probe_keys(
        &self,
        ule: ExprId,
        entries: Vec<crate::lambda::ProbeEntry>,
    ) -> Vec<(DeclId, String)> {
        if entries.is_empty() {
            return Vec::new();
        }
        let patterns: Vec<DeclId> = self
            .ule_candidates(ule)
            .into_iter()
            .filter(|&(d, _)| self.kind_of(d) == DeclKind::FunctionTemplate)
            .filter_map(|(d, _)| self.templated_function(d))
            .collect();
        entries
            .into_iter()
            .filter(|e| e.template_default || patterns.contains(&e.key.0))
            .map(|e| e.key)
            .collect()
    }

    /// Records the numbers `keys` (one entry per number) that the early
    /// resolution of a function template-id to `r` gave
    /// ([`OverloadScratch::template_id_numbers`]).
    ///
    /// [`OverloadScratch::template_id_numbers`]: crate::overload::OverloadScratch::template_id_numbers
    fn record_id_numbers(&mut self, r: ExprId, keys: &[(DeclId, String)]) {
        let mut out: Vec<IdNumber> = Vec::new();
        for k in keys {
            if let Some(x) = out.iter_mut().find(|x| &x.key == k) {
                x.before = x.before.saturating_sub(1);
                continue;
            }
            let reached = self.lambda_mangle.number_of(k);
            out.push(IdNumber { key: k.clone(), before: reached.saturating_sub(1), reached });
        }
        if !out.is_empty() {
            let _ = self.ovl.template_id_numbers.insert(r, out);
        }
    }

    /// Runs `f`, the first resolution of the template-id resolved early
    /// to `r` against a target that deduces another specialization
    /// ([over.over]/1): clang never formed the one resolved early, so
    /// its first resolution at the use forms the target's. `f` takes the
    /// early resolution's numbers over, and the numbers given since (the
    /// re-runs', whose closures are discarded) stay given
    /// (spec/sema-lambda.md §3.5, WP-1170). Without a current record `f`
    /// numbers after them.
    pub(crate) fn taking_over_numbers<R>(
        &mut self,
        r: ExprId,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let rec =
            self.ovl.template_id_numbers.remove(&r).filter(|rec| {
                rec.iter().all(|x| self.lambda_mangle.number_of(&x.key) == x.reached)
            });
        for x in rec.iter().flatten() {
            self.lambda_mangle.set_number(&x.key, x.before);
        }
        let out = f(self);
        for x in rec.iter().flatten() {
            let n = self.lambda_mangle.number_of(&x.key).max(x.reached);
            self.lambda_mangle.set_number(&x.key, n);
        }
        out
    }

    /// Runs `f`, a re-run of the resolution of the template-id resolved
    /// early to `r`, keeping [`IdNumber::reached`] current. A number
    /// given in those keys by anything else since (another
    /// specialization's signature) leaves the record stale: it is
    /// dropped, and a retarget then numbers after it.
    fn rerun_numbering<R>(&mut self, r: ExprId, f: impl FnOnce(&mut Self) -> R) -> R {
        let Some(mut rec) = self.ovl.template_id_numbers.remove(&r) else { return f(self) };
        let current = rec.iter().all(|x| self.lambda_mangle.number_of(&x.key) == x.reached);
        let out = f(self);
        if current {
            for x in &mut rec {
                x.reached = self.lambda_mangle.number_of(&x.key);
            }
            let _ = self.ovl.template_id_numbers.insert(r, rec);
        }
        out
    }

    /// The one specialization the member template-id `x` (an overloaded
    /// member access with explicit template arguments) names without a
    /// call or a target type, with its found declaration: as
    /// [`Sema::single_template_spec`] over the member set (clang's
    /// `ResolveSingleFunctionTemplateSpecialization` of an
    /// `UnresolvedMemberExpr`).
    pub(crate) fn single_member_template_spec(&mut self, x: ExprId) -> Option<(DeclId, DeclId)> {
        let m = self.ovl.members.get(&x)?;
        let explicit = m.targs?;
        let cands: Vec<(DeclId, DeclId)> =
            m.decls.iter().copied().zip(m.found.iter().copied()).collect();
        let loc = self.ast.exprs.get(x).loc();
        let mut found = Vec::new();
        for (d, f) in cands {
            if self.kind_of(d) != DeclKind::FunctionTemplate
                || self.ast.decls.get(d).has(DeclFlags::INVALID)
            {
                continue;
            }
            let Ok(spec) = self.deduce_explicit_only(d, Some(explicit), loc) else { continue };
            found.push((spec, f, d));
        }
        self.most_specialized_spec(&found)
    }

    /// [`Sema::resolve_single_template_id`] of a template-id that is the
    /// whole operand of a unary `&` when `address_operand` (`&C::f<A>`):
    /// a non-static member's access is then checked as for forming a
    /// pointer to member ([class.protected]: the naming class, not
    /// `*this`'s, must be the context's class or derived from it).
    pub fn resolve_single_template_id_in(&mut self, e: ExprId, address_operand: bool) -> ExprId {
        let saved = std::mem::replace(&mut self.address_operand, address_operand);
        let r = self.resolve_single_template_id(e);
        self.address_operand = saved;
        r
    }

    /// Whether function `d` has a placeholder return type (`auto`,
    /// `decltype(auto)`, constrained `C auto`, ...) not yet deduced from
    /// its definition.
    pub(crate) fn has_undeduced_return_type(&self, d: DeclId) -> bool {
        self.ast
            .decls
            .get(d)
            .ty()
            .and_then(|ty| self.ast.types.proto(ty))
            .is_some_and(|p| self.contains_undeduced_auto(p.ret()))
    }

    /// `e`, a function template-id not called: the `DeclRefExpr` naming
    /// the one specialization it names ([over.over]/3), else `e`.
    pub fn resolve_single_template_id(&mut self, e: ExprId) -> ExprId {
        let node = self.ast.exprs.get(e);
        if node.kind() != ExprKind::UnresolvedLookupExpr {
            return e;
        }
        // [temp.dep.expr]/3, [over.over]/1: keep a type-dependent template-id
        // unresolved until instantiation whenever instantiation or target
        // deduction can still select a different overload (multiple
        // candidates, a static member template, or the operand of unary `&`).
        // A sole non-static member template-id not under `&` (e.g.
        // `F::tm<long>` inside a class template pattern) still resolves at
        // definition time so invalid uncalled / no-object uses diagnose there,
        // matching clang.
        if node.ty() == QualType::DEPENDENT {
            let cands = self.ule_candidates(e);
            let sole_non_static_member = !self.address_operand
                && cands.len() == 1
                && self.kind_of(cands[0].0) == DeclKind::FunctionTemplate
                && self.is_class_member_ref(self.templated_or_self(cands[0].0));
            if !sole_non_static_member {
                return e;
            }
        }
        // A template-id whose omitted template parameter has a lambda in its
        // default template argument yields a fresh closure type on every
        // resolution. Keep it unresolved until its use site so the final
        // resolution (perform step) selects the specialization matching
        // clang, without forming a throwaway specialization here.
        if self.ule_may_use_default_lambda(e) {
            return e;
        }
        // Keep a multi-template function template-id in a non-type template
        // parameter default argument as an `UnresolvedLookupExpr`, matching
        // clang and keeping `TemplateTables::defaults`, AST, PCH and BMI
        // independent of use order (WP-5035). Single-template template-ids
        // still resolve early as before.
        if (self.templ.nttp_default_parse || self.templ.member_head_default)
            && self.ule_has_multiple_function_templates(e)
        {
            return e;
        }
        // clang resolves the template-id only where it is used: the
        // numbers of a resolution that deduced nothing are taken back
        // (an overload set the target resolves numbers its own,
        // spec/sema-lambda.md §3.5); those of a resolution that formed a
        // specialization stand for clang's first resolution at the use.
        let outer = self.lambda_mangle.begin_probe();
        let (found, any) = self.single_template_spec_counted(e);
        let entries = self.lambda_mangle.end_probe_keys(outer);
        let has_default_lambda = entries.iter().any(|x| x.template_default);
        let keys = self.template_id_probe_keys(e, entries);
        let rollback = |s: &mut Self| {
            let explicit = s.ast.templates.expr_targs.get(e).copied();
            s.discard_explicit_nttp_resolutions(explicit);
            for k in &keys {
                let n = s.lambda_mangle.number_of(k);
                s.lambda_mangle.set_number(k, n.saturating_sub(1));
            }
        };
        if has_default_lambda {
            rollback(self);
            return e;
        }
        let Some((d, f)) = found else {
            let explicit = self.ast.templates.expr_targs.get(e).copied();
            self.discard_explicit_nttp_resolutions(explicit);
            if !any {
                for k in &keys {
                    let n = self.lambda_mangle.number_of(k);
                    self.lambda_mangle.set_number(k, n.saturating_sub(1));
                }
            }
            return e;
        };
        // [temp.deduct.funcaddr]/2 (WP-4841): when the sole specialization
        // named by explicit arguments alone still has an undeduced
        // placeholder return type, building its reference now would deduce
        // its return type and instantiate its body before any enclosing
        // `[over.over]` target can reject its parameters or select another
        // overload. Keep the `UnresolvedLookupExpr` unresolved until a
        // target type arrives or a no-target context resolves it late.
        if self.has_undeduced_return_type(d) {
            rollback(self);
            return e;
        }
        // A non-static member specialization would rewrite the template-id
        // into a bound-member `this->m<...>` (capturing `this` and rejecting
        // `&m<...>` before a target type arrives). When the overload set also
        // contains a static member template, keep `e` unresolved so
        // `[over.over]` can select the static template against the target.
        if self.is_class_member_ref(d)
            && !self.address_operand
            && self.ule_candidates(e).iter().any(|&(c, _)| {
                self.kind_of(c) == DeclKind::FunctionTemplate
                    && self.is_static_method(self.templated_or_self(c))
            })
        {
            rollback(self);
            return e;
        }
        let naming = self.ovl.ule_found.get(&e).and_then(|x| x.naming);
        let nns = self.ast.templates.expr_nns.get(e).copied();
        let loc = self.ast.exprs.get(e).loc();
        // The warnings its signature's substitution held back wait for the
        // use too: an initialization the specialization does not convert
        // to drops them ([`Sema::template_id_no_match`]).
        let held = if self.inst.stack.is_sfinae() {
            Vec::new()
        } else {
            self.take_suppressed_diags(d, loc)
        };
        let saved_defer = self.deferring_template_id_use.replace(e);
        let r = self.finish_overload_ref(d, f, naming, loc, nns, e, false);
        self.deferring_template_id_use = saved_defer;
        if !held.is_empty() {
            if self.is_err_expr(r) {
                self.emit_held_warnings(held);
            } else {
                self.defer_template_id_warnings(r, d, held);
            }
        }
        // A deleted specialization waits for its use, qualified or not
        // (spec/sema-overload.md "Locations").
        if self.is_deleted_fn(d) && !self.is_err_expr(r) && !self.is_class_member_ref(d) {
            let at = self.begin_loc(e);
            self.defer_deleted_template_id(d, r, at);
        } else {
            self.note_function_name_use(d, r, loc, nns.is_none());
        }
        let _ = self.ovl.template_id_refs.insert(r, e);
        self.record_id_numbers(r, &keys);
        r
    }

    /// `e`, a function template-id resolved early
    /// ([`Sema::resolve_single_template_id`]), possibly parenthesized and
    /// under `&`, resolved once more for `target`: clang keeps the
    /// template-id an overload set and runs
    /// `ResolveAddressOfOverloadedFunction` at each step of a conversion
    /// that meets it (the implicit conversion sequence, the
    /// initialization's check, its perform step, `auto` deduction), and
    /// each run deduces the set's templates again
    /// (`AddressOfFunctionResolver`): from `target`'s function type
    /// ([temp.deduct.funcaddr], `FindAllFunctionsThatMatchTargetTypeExactly`),
    /// or from the explicit arguments alone for a target that is not one
    /// (`ResolveSingleFunctionTemplateSpecialization`). Kiln's resolution
    /// is the one already made; only the deductions' side effect is
    /// clang's: the explicit-argument step substitutes the signature, so
    /// each run numbers the lambdas in it (spec/sema-lambda.md §3.5,
    /// WP-1142). A class target is no [over.over] target.
    pub(crate) fn rerun_template_id_resolution(&mut self, e: ExprId, target: QualType) {
        let Some((r, ule)) = self.overload_rerun_operand(e) else { return };
        let explicit = self.ast.templates.expr_targs.get(ule).copied();
        let to = self.non_reference(target);
        if self.ast.types.as_record(to).is_some() || self.is_dependent_type(target) {
            return;
        }
        let (fnty, member) = self.address_target(target);
        if !self.ast.types.is_function(fnty) {
            if explicit.is_some() {
                self.rerun_numbering(r, |s| {
                    s.holding_pending_uses(|s| {
                        let _ = s.single_template_spec(ule);
                    });
                });
            }
            return;
        }
        if explicit.is_none() && !self.overload_has_template_candidate(ule) {
            return;
        }
        let loc = self.ast.exprs.get(ule).loc();
        let mismatched = r != ule
            && self
                .referenced_decl_of_callee(r)
                .is_some_and(|d| !self.address_matches(d, (fnty, member)));
        let ule_loc = self.ast.exprs.get(ule).loc();
        let rerun_place = self
            .pending_written_ref(ule)
            .map(|w| crate::performer::Performer::written_expr(w, ule_loc))
            .or_else(|| self.expr_row_performer(ule));
        let run = |s: &mut Self| {
            s.with_collected_selection_place(rerun_place, |s| {
                s.holding_pending_uses(|s| {
                    let mark = s.collector_attempt_mark();
                    for (d, _) in s.ule_candidates(ule) {
                        // `AddMatchingTemplateFunction` deduces only the
                        // templates whose kind of member the target can point
                        // to.
                        if s.kind_of(d) != DeclKind::FunctionTemplate
                            || s.is_implicit_object_member(s.templated_or_self(d)) != member
                        {
                            continue;
                        }
                        let _ = s.deduce_funcaddr(d, explicit, fnty, loc);
                    }
                    s.end_collector_attempt_mark(mark, false);
                    s.discard_explicit_nttp_resolutions(explicit);
                });
            });
        };
        if mismatched {
            self.taking_over_numbers(r, run);
        } else {
            self.rerun_numbering(r, run);
        }
    }

    /// Operand of [`Self::rerun_template_id_resolution`]: a function
    /// template-id (resolved early or still an `UnresolvedLookupExpr`), or
    /// any unresolved `UnresolvedLookupExpr` overload set (whose function
    /// template candidates may substitute default template arguments
    /// containing lambdas even without explicit template arguments).
    fn overload_rerun_operand(&self, e: ExprId) -> Option<(ExprId, ExprId)> {
        if let Some(pair) = self.template_id_operand(e) {
            return Some(pair);
        }
        let x = self.addr_operand(e);
        let n = self.ast.exprs.get(x);
        (n.kind() == ExprKind::UnresolvedLookupExpr
            && n.ty() == QualType::OVERLOAD
            && !self.ovl.members.contains_key(&x))
        .then_some((x, x))
    }

    /// `e`, an overload set's resolution, possibly parenthesized and
    /// under `&`, is no longer resolved again as a function template-id
    /// ([`Self::rerun_template_id_resolution`]).
    pub(crate) fn forget_template_id(&mut self, e: ExprId) {
        if !self.ovl.template_id_refs.is_empty() {
            let x = self.addr_operand(e);
            let _ = self.ovl.template_id_refs.remove(&x);
        }
    }

    /// Whether `e` is a function template-id whose resolutions number
    /// the closures of its template's signature
    /// ([`Self::rerun_template_id_resolution`]): `Some(true)` when it is
    /// still an overload set (a conversion resolves it), `Some(false)`
    /// when it was resolved early.
    pub(crate) fn template_id_arg(&self, e: ExprId) -> Option<bool> {
        self.template_id_operand(e).map(|(r, ule)| r == ule)
    }

    /// The function template-id operand `e` is, possibly parenthesized
    /// and under `&`: the reference it was resolved to (or the
    /// template-id itself, still an overload set) and its
    /// `UnresolvedLookupExpr`. Re-runs of clang's resolution apply to
    /// both: clang resolves a template-id at each step that meets it,
    /// whether or not its explicit arguments alone name one
    /// specialization (spec/sema-lambda.md §3.5, WP-1170).
    fn template_id_operand(&self, e: ExprId) -> Option<(ExprId, ExprId)> {
        let x = self.addr_operand(e);
        let n = self.ast.exprs.get(x);
        if n.kind() == ExprKind::UnresolvedLookupExpr {
            return (n.ty() == QualType::OVERLOAD
                && self.ast.templates.expr_targs.get(x).is_some()
                && !self.ovl.members.contains_key(&x))
            .then_some((x, x));
        }
        if self.ovl.template_id_refs.is_empty() {
            return None;
        }
        self.ovl.template_id_refs.get(&x).map(|&u| (x, u))
    }

    /// Runs `f`, a re-resolution of a template-id the enclosing
    /// full-expression already holds, with that full-expression's pending
    /// uses (a deleted specialization, held-back warnings, provisional
    /// template-id uses) set aside: an explicit non-type argument's
    /// conversion completes a constant full-expression
    /// ([`Sema::act_on_constant_full_expr`]), which would otherwise report
    /// them inside the deduction's SFINAE trap, losing them. They are
    /// reported at the enclosing full-expression's end.
    pub(crate) fn holding_pending_uses<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved = self.take_pending_uses();
        let r = f(self);
        let inner = std::mem::replace(&mut self.special.pending_deleted, saved.deleted);
        self.special.pending_deleted.extend(inner);
        let inner = std::mem::replace(&mut self.special.pending_tid_warnings, saved.warnings);
        self.special.pending_tid_warnings.extend(inner);
        let inner = std::mem::replace(&mut self.special.pending_tid_uses, saved.uses);
        self.special.pending_tid_uses.extend(inner);
        r
    }

    /// Takes the enclosing full-expression's pending uses so a speculative
    /// trial cannot consume, drop, or leak them. Pair with
    /// [`Self::restore_pending_uses_discarding`].
    pub(crate) fn take_pending_uses(&mut self) -> PendingUsesGuard {
        PendingUsesGuard {
            deleted: std::mem::take(&mut self.special.pending_deleted),
            warnings: std::mem::take(&mut self.special.pending_tid_warnings),
            uses: std::mem::take(&mut self.special.pending_tid_uses),
        }
    }

    /// Restores the pending uses saved by [`Self::take_pending_uses`],
    /// discarding any provisional entries queued during the speculative trial.
    pub(crate) fn restore_pending_uses_discarding(&mut self, saved: PendingUsesGuard) {
        self.special.pending_deleted = saved.deleted;
        self.special.pending_tid_warnings = saved.warnings;
        self.special.pending_tid_uses = saved.uses;
    }

    /// Runs a speculative trial `f` whose result is discarded: sets aside the
    /// enclosing full-expression's pending uses before `f` and restores them
    /// afterwards (discarding anything `f` queued), so the trial can neither
    /// consume nor leak provisional template-id uses, warnings, or deleted
    /// diagnostics.
    pub(crate) fn discarding_pending_uses<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved = self.take_pending_uses();
        let r = f(self);
        self.restore_pending_uses_discarding(saved);
        r
    }

    /// `e`, a function template-id resolved early, possibly parenthesized
    /// and under `&`, resolved once more without a function target type:
    /// clang's `ResolveSingleFunctionTemplateSpecialization`, which
    /// deduces each of its templates from the explicit arguments alone
    /// (numbering the lambdas of their signatures again, as
    /// [`Self::rerun_template_id_resolution`]). A deduction from a
    /// function-like `P` (`ResolveOverloadForDeduction`) deduces the same
    /// templates the same way: the early resolution leaves at most one
    /// that succeeds, so neither stops early.
    pub(crate) fn rerun_template_id_single(&mut self, e: ExprId) {
        if let Some((r, ule)) = self.template_id_operand(e) {
            self.rerun_numbering(r, |s| {
                s.holding_pending_uses(|s| {
                    let _ = s.single_template_spec(ule);
                });
            });
        }
    }

    /// The overload set (its `UnresolvedLookupExpr`) the operand `e`
    /// is, possibly parenthesized and under `&`, a function template-id
    /// resolved early included (clang keeps it an overload set).
    pub(crate) fn overload_set_of(&self, e: ExprId) -> Option<ExprId> {
        if let Some((u, _)) = self.overload_operand(e) {
            return Some(u);
        }
        self.ovl.template_id_refs.get(&self.addr_operand(e)).copied()
    }

    /// `e` without parentheses and one `&` (the reference a function
    /// template-id resolved early is, under them).
    pub(crate) fn addr_operand(&self, e: ExprId) -> ExprId {
        let x = self.ignore_parens(e);
        if self.ast.exprs.get(x).kind() == ExprKind::UnaryOperator
            && self.ast.exprs.unary_op(x) == UnaryOp::AddrOf
        {
            return self.ignore_parens(self.ast.exprs.operand(x));
        }
        x
    }

    /// The name of the overload set an argument `e` is
    /// ([`Sema::overload_set_of`]): clang's
    /// `note_ovl_candidate_bad_overload`.
    pub(crate) fn overload_arg_name(&self, e: ExprId) -> Option<String> {
        self.overload_set_of(e).map(|u| self.decl_name_str(self.ast.unresolved_name(u)))
    }

    /// [over.over]: resolves the overload set `e` (a ULE, possibly in
    /// parentheses and under `&`) against `target`: the expression with
    /// the ULE replaced by a `DeclRefExpr` to the selected function, or
    /// `None` (after diagnosing when `complain`, as `ctx` says).
    pub(crate) fn resolve_address_of_overloaded(
        &mut self,
        e: ExprId,
        target: QualType,
        complain: bool,
        ctx: AddrCtx,
        at: Loc,
    ) -> Option<ExprId> {
        self.resolve_address_of_overloaded_noted(e, target, complain, ctx, at, None)
    }

    /// Resolves a deferred function template-id `e` when `ctx` is a
    /// conversion to a non-function target (`bool`, `int`, NTTP, ...), as
    /// clang's `ResolveSingleFunctionTemplateSpecialization` does.
    fn resolve_non_fn_target_template_id(
        &mut self,
        e: ExprId,
        ule: ExprId,
        target: QualType,
        ctx: AddrCtx,
    ) -> Option<ExprId> {
        if ctx == AddrCtx::Convert
            && !self.ast.types.is_function(self.address_target(target).0)
            && self.ast.templates.expr_targs.get(ule).is_some()
        {
            self.resolve_single_template_id_at_use(e)
        } else {
            None
        }
    }

    /// [`Sema::resolve_address_of_overloaded`] with `extra` appended to
    /// the failure's notes (clang's `emitBadConversionNotes`: "passing
    /// argument to parameter 'p' here" for a default argument).
    #[allow(
        clippy::too_many_lines,
        reason = "resolves implicit-member and free overload addresses plus attempt links"
    )]
    pub(crate) fn resolve_address_of_overloaded_noted(
        &mut self,
        e: ExprId,
        target: QualType,
        complain: bool,
        ctx: AddrCtx,
        at: Loc,
        extra: Option<Diag>,
    ) -> Option<ExprId> {
        let (ule, matches) = if let Some((x, addr)) = self.implicit_member_operand(e) {
            let wref = self.pending_written_ref(x);
            let wspec = wref.is_none() && self.pending_written_spec(x);
            if wspec {
                self.ast.written_refs.watch_spec_last(x);
            }
            let collecting = self.push_attempt_collector();
            let matches = self.implicit_member_candidates(x, target);
            let attempts = if collecting {
                self.pop_attempt_collector()
            } else {
                crate::written_keys::AttemptBuf::new()
            };
            if let [(d, f)] = matches[..] {
                let m = &self.ovl.members[&x];
                let (naming, nns) = (m.naming, m.nns);
                let loc = self.ast.exprs.get(x).loc();
                let r = self.finish_overload_ref(d, f, Some(naming), loc, nns, x, false);
                if let Some(w) = wref {
                    self.attach_selection_attempts(
                        crate::performer::Performer::written_expr(w, loc),
                        attempts,
                    );
                } else if wspec {
                    let sid = self.ast.written_refs.take_spec_last(x);
                    let _ = self.ast.written_refs.take_subst_last(x);
                    self.ast.written_refs.unwatch_spec_last(x);
                    if let Some(id) = sid {
                        self.attach_selection_attempts(
                            crate::performer::Performer::spec_expr(id, loc),
                            attempts,
                        );
                    } else {
                        self.propagate_selection_attempts(attempts);
                    }
                } else {
                    self.propagate_selection_attempts(attempts);
                }
                let at = self.begin_loc(e);
                self.note_function_name_use(d, r, at, nns.is_none());
                return Some(self.rebuild_over(e, x, r));
            }
            if wspec {
                self.ast.written_refs.unwatch_spec_last(x);
            }
            if let Some(w) = wref {
                let loc = self.ast.exprs.get(x).loc();
                self.attach_selection_attempts(
                    crate::performer::Performer::written_expr(w, loc),
                    attempts,
                );
            } else {
                self.propagate_selection_attempts(attempts);
            }
            let explicit = self.ast.templates.expr_targs.get(x).copied();
            self.discard_explicit_nttp_resolutions(explicit);
            if !complain {
                return None;
            }
            // clang: `&f` is a lookup of the name and `f` with a static
            // member an overloaded `UnresolvedMemberExpr`, both resolved
            // against a non-member target as below; otherwise `f` is a
            // bound member function, which can only be called.
            if self.address_target(target).1 || !(addr || self.has_static_member(x)) {
                self.check_overload_use(e);
                return None;
            }
            (x, matches)
        } else {
            let Some((ule, addr)) = self.overload_operand(e) else {
                if let Some(x) = self.member_overload_operand(e) {
                    return self.resolve_member_address(e, x, target, complain, ctx, at);
                }
                if complain {
                    self.check_overload_use(e);
                }
                return None;
            };
            if let Some(r) = self.resolve_non_fn_target_template_id(e, ule, target, ctx) {
                return Some(r);
            }
            let wref = self.pending_written_ref(ule);
            let wspec = wref.is_none() && self.pending_written_spec(ule);
            if wspec {
                self.ast.written_refs.watch_spec_last(ule);
            }
            let collecting = self.push_attempt_collector();
            // [over.over]/3: a function template's specialization deduced
            // from the target ([temp.deduct.funcaddr]); /5: a non-template
            // beats it, and of several the more specialized.
            let direct = self.address_candidates(ule, target);
            let matches = self.select_address_candidates(ule, direct, target);
            let attempts = if collecting {
                self.pop_attempt_collector()
            } else {
                crate::written_keys::AttemptBuf::new()
            };
            if let [(d, f)] = matches[..] {
                let naming = self.ovl.ule_found.get(&ule).and_then(|x| x.naming);
                let nns = self.ast.templates.expr_nns.get(ule).copied();
                let loc = self.ast.exprs.get(ule).loc();
                // `&C::f` names a pointer to member ([class.protected]).
                let saved = std::mem::replace(&mut self.address_operand, addr);
                let r = self.finish_overload_ref(d, f, naming, loc, nns, ule, false);
                self.address_operand = saved;
                if let Some(w) = wref {
                    self.attach_selection_attempts(
                        crate::performer::Performer::written_expr(w, loc),
                        attempts,
                    );
                } else if wspec {
                    let sid = self.ast.written_refs.take_spec_last(ule);
                    let _ = self.ast.written_refs.take_subst_last(ule);
                    self.ast.written_refs.unwatch_spec_last(ule);
                    if let Some(id) = sid {
                        self.attach_selection_attempts(
                            crate::performer::Performer::spec_expr(id, loc),
                            attempts,
                        );
                    } else {
                        self.propagate_selection_attempts(attempts);
                    }
                } else {
                    self.propagate_selection_attempts(attempts);
                }
                // clang diagnoses a deleted function at the start of the
                // whole operand (its `&` or parenthesis).
                let at = self.begin_loc(e);
                self.note_function_name_use(d, r, at, nns.is_none());
                // A template-id stays an overload set for clang: the steps
                // after this one resolve it again (numbering the lambdas
                // of its signature, [`Self::rerun_template_id_resolution`]).
                if self.ast.templates.expr_targs.get(ule).is_some()
                    && !self.is_err_expr(r)
                    && self.ast.spec_info(d).is_some()
                {
                    let _ = self.ovl.template_id_refs.insert(r, ule);
                }
                return Some(self.rebuild_over(e, ule, r));
            }
            if wspec {
                self.ast.written_refs.unwatch_spec_last(ule);
            }
            if let Some(w) = wref {
                let loc = self.ast.exprs.get(ule).loc();
                self.attach_selection_attempts(
                    crate::performer::Performer::written_expr(w, loc),
                    attempts,
                );
            } else {
                self.propagate_selection_attempts(attempts);
            }
            let explicit = self.ast.templates.expr_targs.get(ule).copied();
            self.discard_explicit_nttp_resolutions(explicit);
            if !complain {
                return None;
            }
            (ule, matches)
        };
        let mut cands = self.set_candidates(ule);
        if self.ovl.members.contains_key(&ule) && self.in_inline_member_body() {
            // clang finds the name through the class scope still open
            // around an inline member body (its `IdResolver` chain, the
            // last declared first); out of line, through the class's
            // lookup table, in declaration order.
            cands.reverse();
        }
        let name = self.set_name(ule);
        let loc = self.begin_loc(ule);
        if matches.len() > 1 {
            let msg = self.diag(DiagId::sema_addr_ovl_ambiguous, loc).arg(name);
            let notes: Vec<Diag> =
                matches.iter().map(|&(d, _)| self.plain_candidate_note(d)).collect();
            self.emit(notes.into_iter().fold(msg, Diag::with_note));
            return None;
        }
        let (fnty, _) = self.address_target(target);
        let (msg, detailed) = match ctx {
            AddrCtx::Convert => (
                self.diag(DiagId::sema_addr_ovl_no_match, loc).arg(name).arg(self.ty_arg(fnty)),
                true,
            ),
            AddrCtx::Cast(which) => (
                self.diag(DiagId::sema_addr_ovl_cast, at)
                    .arg(name)
                    .arg(which)
                    .arg(self.ty_arg(target)),
                false,
            ),
            AddrCtx::Reinterpret => (
                self.diag(DiagId::sema_addr_ovl_reinterpret, at).arg(name).arg(self.ty_arg(target)),
                false,
            ),
        };
        let mut notes = self.addr_no_match_notes(ule, &cands, fnty, detailed, loc);
        notes.extend(extra);
        self.emit(notes.into_iter().fold(msg, Diag::with_note));
        None
    }

    /// The notes of "address of overloaded function does not match" for
    /// the overload set `ule` (see [`Self::set_candidates`]) with
    /// candidates `cands` against function type `fnty` (clang
    /// `ComplainNoMatchesFound`; `detailed`: an initialization, whose
    /// failed deductions and type mismatches are noted; `loc`, the name's
    /// start): with deduction failures, the non-template candidates in
    /// lookup order, then the failed templates by position
    /// ([temp.deduct.funcaddr]; clang's `DiagnoseBadDeduction`);
    /// otherwise every candidate in order.
    fn addr_no_match_notes(
        &mut self,
        ule: ExprId,
        cands: &[(DeclId, DeclId)],
        fnty: QualType,
        detailed: bool,
        loc: Loc,
    ) -> Vec<Diag> {
        let fn_target = detailed && self.ast.types.is_function(fnty);
        let explicit = self.ast.templates.expr_targs.get(ule).copied();
        let mut failed: Vec<(Loc, Diag)> = Vec::new();
        if detailed {
            let ule_loc = self.ast.exprs.get(ule).loc();
            let note_place = self
                .pending_written_ref(ule)
                .map(|w| crate::performer::Performer::written_expr(w, ule_loc))
                .or_else(|| self.expr_row_performer(ule));
            self.with_collected_selection_place(note_place, |s| {
                for &(d, _) in cands {
                    if s.kind_of(d) != DeclKind::FunctionTemplate {
                        continue;
                    }
                    let at = s.ast.decls.get(d).loc();
                    let mark = s.collector_attempt_mark();
                    match s.deduce_funcaddr(d, explicit, fnty, loc) {
                        Err(f) if f.tdk != crate::templ::deduce::Tdk::Invalid => {
                            failed.push((at, s.deduction_note(d, &f, at)));
                        }
                        // A specialization whose type differs from the target's
                        // in what deduction does not compare (the calling
                        // convention, GNU `noreturn`, the Swift parameter ABIs):
                        // clang's `DeduceTemplateArguments` checks it against
                        // `ArgFunctionType` (`isSameOrCompatibleFunctionType`)
                        // and notes the pair (WP-1857).
                        Ok(spec) => {
                            let member = s.is_implicit_object_member(s.templated_or_self(d));
                            if !s.address_matches_ignoring_exc(spec, (fnty, member))
                                && let Some(sty) = s.ast.decls.get(spec).ty()
                            {
                                let n = s
                                    .diag(DiagId::note_deduction_non_deduced_mismatch, at)
                                    .diff_args(s, sty, fnty);
                                failed.push((at, n));
                            }
                        }
                        Err(_) => {}
                    }
                    s.end_collector_attempt_mark(mark, false);
                }
            });
            self.discard_explicit_nttp_resolutions(explicit);
        }
        let mut notes: Vec<Diag> = Vec::with_capacity(cands.len());
        for &(d, _) in cands {
            let tmpl = self.kind_of(d) == DeclKind::FunctionTemplate;
            if tmpl && !failed.is_empty() {
                continue;
            }
            notes.push(if fn_target && !tmpl {
                self.mismatch_note(d, fnty)
            } else {
                self.plain_candidate_note(d)
            });
        }
        failed.sort_by_key(|&(at, _)| at);
        notes.extend(failed.into_iter().map(|(_, n)| n));
        notes
    }

    /// [over.over]/1: an initialization (or `return`) of `to`, a
    /// pointer or reference to function or a pointer to member function,
    /// by `e`, a function template-id resolved early
    /// ([`Sema::resolve_single_template_id`]) whose specialization does
    /// not convert: clang keeps the template-id an overload set and finds
    /// no match for the target, so the specialization is never used (its
    /// held-back substitution warnings are dropped). The diagnostic's
    /// parts: the name's start, the name, the target function type and
    /// the notes.
    pub(crate) fn template_id_no_match(
        &mut self,
        e: ExprId,
        to: QualType,
    ) -> Option<(Loc, String, QualType, Vec<Diag>)> {
        let ule = self.overload_set_of(e)?;
        let (fnty, _) = self.address_target(to);
        if !self.ast.types.is_function(fnty) || self.ast.templates.expr_targs.get(ule).is_none() {
            return None;
        }
        self.drop_template_id_warnings(e);
        self.drop_template_id_use(e);
        let loc = self.begin_loc(ule);
        let name = self.decl_name_str(self.ast.unresolved_name(ule));
        let cands = self.ule_candidates(ule);
        let notes = self.addr_no_match_notes(ule, &cands, fnty, true, loc);
        Some((loc, name, fnty, notes))
    }

    /// [over.over]/1: `e`, a function template-id resolved early to the
    /// one specialization its explicit arguments alone name
    /// ([`Sema::resolve_single_template_id`]), that does not convert to
    /// `to` (a pointer or reference to function or a pointer to member
    /// function): clang keeps the template-id an overload set, so the
    /// target selects among every template of the set, deducing the
    /// arguments the template-id leaves out from the target (`&f<1>` to
    /// `void (*)(void*, int)` with `f<int, class T>(void*, T)` beside
    /// `f<int>(void*)`). The resolved expression, or `None` (silently)
    /// when the target selects no single function.
    pub(crate) fn retarget_template_id(&mut self, e: ExprId, to: QualType) -> Option<ExprId> {
        let ule = self.overload_set_of(e)?;
        let (fnty, member) = self.address_target(to);
        if !self.ast.types.is_function(fnty)
            || self.ast.templates.expr_targs.get(ule).is_none()
            || self.ast.exprs.get(ule).ty() != QualType::OVERLOAD
        {
            return None;
        }
        let at = self.begin_loc(ule);
        // clang never formed the specialization resolved early: its
        // first resolution at this use forms the one the target deduces.
        // That resolution takes the early one's numbers, and the numbers
        // given since (the re-runs', whose closures are discarded) stay
        // given (spec/sema-lambda.md §3.5, WP-1170).
        let early = self.addr_operand(e);
        let is_member_expr = self.ast.exprs.get(early).kind() == ExprKind::MemberExpr;
        // `&s.f<args>` through an explicit object can never form a pointer
        // to non-static member function ([expr.unary.op]/4, WP-4831).
        if member && is_member_expr {
            return None;
        }
        let r = self.taking_over_numbers(early, |s| {
            s.resolve_address_of_overloaded(ule, to, false, AddrCtx::Convert, at)
        })?;
        // Drop the early specialization's provisional use BEFORE `rebuild_over`
        // so rebuilding `&` around a retargeted member template-id does not
        // have its own newly-deferred use wiped out under the same `ule`.
        self.drop_template_id_use(e);
        // Keep the member-access base (so `&make_s().sf<int>` evaluates
        // its object expression) and its qualifier/template-args metadata.
        let r = if is_member_expr && self.ast.exprs.get(r).kind() == ExprKind::DeclRefExpr {
            let d = self.ast.exprs.decl(r);
            let ty = self.ast.exprs.get(r).ty();
            let base = self.ast.exprs.operand(early);
            let arrow = self.ast.exprs.get(early).has(ExprFlags::ARROW);
            let loc = self.ast.exprs.get(early).loc();
            let early_extra = self.ast.exprs.decl_ref_extra(early).copied();
            let r_extra = self.ast.exprs.decl_ref_extra(r).copied();
            let qualifier = early_extra.and_then(|x| x.qualifier);
            let found_decl = r_extra.and_then(|x| x.found_decl);
            let template_args = early_extra
                .and_then(|x| x.template_args)
                .or_else(|| r_extra.and_then(|x| x.template_args));
            let extra = (qualifier.is_some() || found_decl.is_some() || template_args.is_some())
                .then_some(DeclRefExtra { qualifier, template_args, found_decl });
            let mem = self.build_member_expr(base, d, ty, arrow, loc, extra);
            self.keep_template_id_end(early, mem);
            let _ = self.ovl.template_id_refs.remove(&r);
            let _ = self.ovl.template_id_refs.insert(mem, ule);
            mem
        } else {
            r
        };
        // The operand's parentheses and `&` stay around the new
        // resolution: `&S::m<int>` is a pointer to member
        // ([expr.unary.op]/4), not the member function it names.
        let r = if early == ule || early == e { r } else { self.rebuild_over(e, early, r) };
        self.drop_template_id_warnings(e);
        self.repoint_written_name(early, r);
        Some(r)
    }

    /// The operand of a `static_cast` (or of a C-style or functional
    /// cast, which tries one first) to `to`: `e` itself, or, when `e` is
    /// a function template-id resolved early to a specialization whose
    /// type `to` does not ask for, the template-id resolved against `to`
    /// ([`Self::retarget_template_id`]): clang's `TryStaticImplicitCast`
    /// initializes the target from the set, so `(FP)f<int>` names the
    /// specialization `FP` deduces rather than reinterpreting the one the
    /// explicit arguments alone give ([expr.static.cast]/4, [over.over]/1).
    pub(crate) fn retarget_cast_operand(&mut self, e: ExprId, to: QualType) -> ExprId {
        if self.mismatched_template_id(e, to).is_none() {
            return e;
        }
        self.retarget_template_id(e, to).unwrap_or(e)
    }

    /// The overload set (its `UnresolvedLookupExpr`) of `e`, a function
    /// template-id resolved early, possibly parenthesized and under `&`,
    /// when its specialization is not the function the function-like
    /// target `to` asks for ([over.over]/1): clang keeps the template-id
    /// a set, so the target deduces among its templates instead
    /// ([`Self::retarget_template_id`]).
    pub(crate) fn mismatched_template_id(&mut self, e: ExprId, to: QualType) -> Option<ExprId> {
        if self.ovl.template_id_refs.is_empty() {
            return None;
        }
        let r = self.addr_operand(e);
        let &ule = self.ovl.template_id_refs.get(&r)?;
        let target = self.address_target(to);
        if !self.ast.types.is_function(target.0)
            || self.ast.exprs.get(ule).ty() != QualType::OVERLOAD
            || (target.1 && self.ast.exprs.get(r).kind() == ExprKind::MemberExpr)
        {
            return None;
        }
        let d = self.referenced_decl_of_callee(r)?;
        (!self.address_matches(d, target)).then_some(ule)
    }

    /// [`Sema::resolve_address_of_overloaded`] of the overloaded member
    /// access `x` (`e` is it, possibly parenthesized). As clang's
    /// `ResolveAddressOfOverloadedFunction`: a static winner named
    /// through an explicit object (`this->f`, `o.f`) is "cannot create a
    /// non-constant pointer to member function" at the access
    /// (`IsStaticMemberFunctionFromBoundPointer`), unless it is a
    /// template-id; no match lists every
    /// candidate, the last declared first.
    #[allow(
        clippy::too_many_lines,
        reason = "resolves member overload addresses with diagnostics and attempt links"
    )]
    fn resolve_member_address(
        &mut self,
        e: ExprId,
        x: ExprId,
        target: QualType,
        complain: bool,
        ctx: AddrCtx,
        at: Loc,
    ) -> Option<ExprId> {
        let wref = self.pending_written_ref(x);
        let wspec = wref.is_none() && self.pending_written_spec(x);
        if wspec {
            self.ast.written_refs.watch_spec_last(x);
        }
        let collecting = self.push_attempt_collector();
        let matches = self.member_address_candidates(x, target);
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        let loc = self.ast.exprs.get(x).loc();
        if let [(d, f)] = matches[..] {
            let m = self.ovl.members.remove(&x)?;
            // A template-id is resolved to its specialization first
            // (clang's `ResolveSingleFunctionTemplateSpecialization`), so
            // `o.f<K>` names the static member without the error.
            if !m.implicit && m.targs.is_none() && self.is_static_method(d) {
                if wspec {
                    self.ast.written_refs.unwatch_spec_last(x);
                }
                if let Some(w) = wref {
                    self.attach_selection_attempts(
                        crate::performer::Performer::written_expr(w, loc),
                        attempts,
                    );
                } else {
                    self.propagate_selection_attempts(attempts);
                }
                if !complain {
                    self.ovl.members.insert(x, m);
                    return None;
                }
                let b = self.begin_loc(x);
                self.emit(self.diag(DiagId::sema_nonconst_member_fn_ptr, b));
                return Some(self.recover_err(&[m.base], loc));
            }
            self.resolve_written_ref(x, d, Some(f), Some(m.naming));
            if let Some(w) = wref {
                self.attach_selection_attempts(
                    crate::performer::Performer::written_expr(w, loc),
                    attempts,
                );
            } else if wspec {
                let sid = self.ast.written_refs.take_spec_last(x);
                let _ = self.ast.written_refs.take_subst_last(x);
                self.ast.written_refs.unwatch_spec_last(x);
                if let Some(id) = sid {
                    self.attach_selection_attempts(
                        crate::performer::Performer::spec_expr(id, loc),
                        attempts,
                    );
                } else {
                    self.propagate_selection_attempts(attempts);
                }
            } else {
                self.propagate_selection_attempts(attempts);
            }
            let r = self.finish_member_winner(&m, d, f, loc);
            self.retarget_written_ref(x, r);
            self.keep_template_id_end(x, r);
            return Some(self.rebuild_over(e, x, r));
        }
        if wspec {
            self.ast.written_refs.unwatch_spec_last(x);
        }
        if let Some(w) = wref {
            self.attach_selection_attempts(
                crate::performer::Performer::written_expr(w, loc),
                attempts,
            );
        } else {
            self.propagate_selection_attempts(attempts);
        }
        let explicit = self.ovl.members.get(&x).and_then(|m| m.targs);
        self.discard_explicit_nttp_resolutions(explicit);
        if !complain {
            return None;
        }
        // A set of only implicit object member functions has clang's
        // bound-member type: whatever the target, it can only be called
        // ([expr.ref]/7.3.2; `CheckPlaceholderExpr` diagnoses it before
        // the conversion, WP-788).
        if self.member_set_needs_call(x) {
            let at = self.paren_loc_of(e, x);
            self.diagnose_member_set_not_called_at(x, false, at);
            return None;
        }
        // Casting an overloaded member template-id to `void` (e.g.
        // `(void)&s.mix2<int>` or `(void)&s.nz<int>` where explicit args
        // alone pick a non-static specialization) resolves that
        // specialization first as clang's `CheckToVoid` does, then
        // diagnoses the bound member function without the zero-argument
        // call hint.
        if self.ast.types.is_void(target)
            && let Some((d, _)) = self.single_member_template_spec(x)
            && !self.is_static_method(d)
        {
            let msg = self.diag(DiagId::sema_bound_member_not_called, self.eloc(x)).arg(0u8);
            self.emit(msg);
            return None;
        }
        let m = self.ovl.members.get(&x)?;
        let name = self.decl_name_str(m.name);
        let mut cands = m.decls.clone();
        cands.reverse();
        let b = self.begin_loc(x);
        let (fnty, _) = self.address_target(target);
        let (msg, detailed) = if matches.len() > 1 {
            (self.diag(DiagId::sema_addr_ovl_ambiguous, b).arg(name), false)
        } else {
            match ctx {
                AddrCtx::Convert => (
                    self.diag(DiagId::sema_addr_ovl_no_match, b).arg(name).arg(self.ty_arg(fnty)),
                    true,
                ),
                AddrCtx::Cast(which) => (
                    self.diag(DiagId::sema_addr_ovl_cast, at)
                        .arg(name)
                        .arg(which)
                        .arg(self.ty_arg(target)),
                    false,
                ),
                AddrCtx::Reinterpret => (
                    self.diag(DiagId::sema_addr_ovl_reinterpret, at)
                        .arg(name)
                        .arg(self.ty_arg(target)),
                    false,
                ),
            }
        };
        let fn_target = detailed && self.ast.types.is_function(fnty);
        let notes: Vec<Diag> = if matches.len() > 1 {
            matches.iter().map(|&(d, _)| self.plain_candidate_note(d)).collect()
        } else {
            cands
                .iter()
                .map(|&d| {
                    if fn_target && self.kind_of(d) != DeclKind::FunctionTemplate {
                        self.mismatch_note(d, fnty)
                    } else {
                        self.plain_candidate_note(d)
                    }
                })
                .collect()
        };
        self.emit(notes.into_iter().fold(msg, Diag::with_note));
        None
    }

    /// A simple assignment from the overload set `e` to `to` whose
    /// selection does not convert (none, several, or a specialization
    /// deduced ignoring its exception specification): clang's
    /// "assigning to 'T' from incompatible type '<overloaded function
    /// type>'" with every candidate noted (`NoteAllOverloadCandidates`:
    /// a non-template's type mismatch, a template plainly).
    pub(crate) fn diagnose_overload_assign(&mut self, e: ExprId, to: QualType) {
        let Some(ule) = self.overload_set_of(e) else { return };
        let loc = self.begin_loc(e);
        let msg = self
            .diag(DiagId::sema_assign_incompatible, loc)
            .arg(self.ty_arg(to))
            .arg(self.ty_arg(QualType::OVERLOAD));
        let notes = self.overload_assign_notes(ule, to);
        self.emit(notes.into_iter().fold(msg, Diag::with_note));
    }

    /// The candidate notes of an assignment from the overload set `ule`
    /// to `to` ([`Sema::diagnose_overload_assign`]).
    pub(crate) fn overload_assign_notes(&mut self, ule: ExprId, to: QualType) -> Vec<Diag> {
        let (fnty, _) = self.address_target(to);
        let fn_target = self.ast.types.is_function(fnty);
        // A template-id names only the templates.
        let tid = self.ast.templates.expr_targs.get(ule).is_some();
        self.ule_candidates(ule)
            .into_iter()
            .filter(|&(d, _)| !tid || self.kind_of(d) == DeclKind::FunctionTemplate)
            .map(|(d, _)| {
                if fn_target && self.kind_of(d) != DeclKind::FunctionTemplate {
                    self.mismatch_note(d, fnty)
                } else {
                    self.plain_candidate_note(d)
                }
            })
            .collect()
    }

    /// `e` with its overload set `ule` replaced by `r` (parentheses and
    /// `&` rebuilt around it).
    pub(crate) fn rebuild_over(&mut self, e: ExprId, ule: ExprId, r: ExprId) -> ExprId {
        if e == ule {
            return r;
        }
        let n = *self.ast.exprs.get(e);
        match n.kind() {
            ExprKind::ParenExpr => {
                let inner = self.ast.exprs.operand(e);
                let x = self.rebuild_over(inner, ule, r);
                let rp = self.ast.exprs.end_loc(e).unwrap_or(n.loc());
                self.builder().paren(x, n.loc(), rp)
            }
            ExprKind::UnaryOperator => {
                let inner = self.ast.exprs.operand(e);
                let x = self.rebuild_over(inner, ule, r);
                // `&C::m` of a non-static member: a pointer to member.
                self.act_on_unary(UnaryOp::AddrOf, x, n.loc())
            }
            _ => r,
        }
    }

    /// `e` (parentheses around an overloaded name) with the name replaced
    /// by its resolution `r`.
    pub(crate) fn rebuild_parens(&mut self, e: ExprId, r: ExprId) -> ExprId {
        let n = *self.ast.exprs.get(e);
        if n.kind() != ExprKind::ParenExpr {
            return r;
        }
        let x = self.rebuild_parens(self.ast.exprs.operand(e), r);
        let rp = self.ast.exprs.end_loc(e).unwrap_or(n.loc());
        self.builder().paren(x, n.loc(), rp)
    }

    /// "candidate function" at `d`.
    pub(crate) fn plain_candidate_note(&self, d: DeclId) -> Diag {
        let loc = self.ast.decls.get(d).loc();
        let kind = if self.kind_of(d) == DeclKind::FunctionTemplate {
            "function template"
        } else {
            self.implicit_assign_kind(d)
        };
        self.diag(DiagId::note_ovl_candidate, loc).arg(kind)
    }

    /// "function", or the implicit copy/move assignment operator phrase
    /// of clang's `select_ovl_candidate_kind` for an implicitly declared
    /// one.
    fn implicit_assign_kind(&self, d: DeclId) -> &'static str {
        if !self.ast.decls.get(d).has(DeclFlags::IMPLICIT) {
            return "function";
        }
        match self.special_kind_of(d) {
            Some(crate::class::SpecialKind::MoveAssign) => {
                "function (the implicit move assignment operator)"
            }
            Some(crate::class::SpecialKind::CopyAssign) => {
                "function (the implicit copy assignment operator)"
            }
            _ => "function",
        }
    }

    /// The note for candidate `d` whose type does not match the function
    /// type `want` (clang `HandleFunctionTypeMismatch`): the parameter
    /// count, then the first differing parameter, then the return type,
    /// then the exception specification; otherwise plain.
    fn mismatch_note(&self, d: DeclId, want: QualType) -> Diag {
        self.mismatch_note_as(d, want, self.implicit_assign_kind(d))
    }

    /// [`Self::mismatch_note`] for a candidate of kind `kind` ("function",
    /// "constructor (the implicit copy constructor)", ...).
    pub(crate) fn mismatch_note_as(&self, d: DeclId, want: QualType, kind: &str) -> Diag {
        let loc = self.ast.decls.get(d).loc();
        let t = &self.ast.types;
        let has = self.ast.decls.get(d).ty().map(|x| t.canonical(x));
        let (Some(hp), Some(wp)) = (has.and_then(|h| t.proto(h)).copied(), t.proto(want).copied())
        else {
            return self.plain_candidate_note_as(d, kind);
        };
        let (hs, ws) = (t.params(&hp), t.params(&wp));
        if hs.len() != ws.len() {
            return self
                .diag(DiagId::note_ovl_candidate_fn_arity, loc)
                .arg(kind)
                .arg(ws.len().to_string())
                .arg(hs.len().to_string());
        }
        for (i, (&h, &w)) in hs.iter().zip(ws).enumerate() {
            if !t.same_unqualified(h, w) {
                let mut expected = self.ty_arg(w);
                let mut actual = self.ty_arg(h);
                if expected == actual {
                    let expected_canonical = self.ty_canonical_str(w);
                    let actual_canonical = self.ty_canonical_str(h);
                    if expected_canonical != actual_canonical {
                        expected = format!("'{}' (aka '{expected_canonical}')", self.ty_str(w));
                        actual = format!("'{}' (aka '{actual_canonical}')", self.ty_str(h));
                    }
                }
                return self
                    .diag(DiagId::note_ovl_candidate_fn_param, loc)
                    .arg(kind)
                    .arg(crate::expr::ordinal(i + 1))
                    .arg(expected)
                    .arg(actual);
            }
        }
        if !t.same_type(hp.ret(), wp.ret()) {
            return self
                .diag(DiagId::note_ovl_candidate_fn_return, loc)
                .arg(kind)
                .arg(self.ty_arg(wp.ret()))
                .arg(self.ty_arg(hp.ret()));
        }
        if t.exc_spec(&hp).is_nothrow() != t.exc_spec(&wp).is_nothrow() {
            return self.diag(DiagId::note_ovl_candidate_fn_noexcept, loc).arg(kind);
        }
        self.plain_candidate_note_as(d, kind)
    }

    /// "candidate `kind`" at `d` ([`Self::plain_candidate_note`] for a
    /// function).
    fn plain_candidate_note_as(&self, d: DeclId, kind: &str) -> Diag {
        if kind == "function" {
            return self.plain_candidate_note(d);
        }
        self.diag(DiagId::note_ovl_candidate, self.ast.decls.get(d).loc()).arg(kind)
    }

    /// The one non-template function or static member function (and its
    /// found declaration) of the overload set `e`, explicit template
    /// arguments ignored: clang's `resolveAddressOfSingleOverloadCandidate`.
    /// Only typo correction builds a set of a non-template with template
    /// arguments (spec/sema.md "Undeclared template-ids").
    /// `e` may be parenthesized and under `&` ([`Sema::overload_operand`]);
    /// the result is the set's `UnresolvedLookupExpr`, the function and
    /// its found declaration.
    pub(crate) fn single_overload_candidate(&self, e: ExprId) -> Option<(ExprId, DeclId, DeclId)> {
        let (ule, _) = self.overload_operand(e)?;
        // Those whose address can be taken (WP-803: not one with
        // `pass_object_size` parameters).
        let mut cands = self.ule_candidates(ule);
        cands.retain(|&(d, _)| self.ast.pass_object_size_params(d).is_empty());
        let [(d, found)] = cands[..] else { return None };
        (matches!(self.kind_of(d), DeclKind::Function | DeclKind::CXXMethod)
            && !self.is_class_member_ref(d))
        .then_some((ule, d, found))
    }

    /// Late resolution of a deferred function template-id `e` (possibly
    /// parenthesized and under `&`) in a context without a function target
    /// type ([over.over]/3 via [temp.arg.explicit]/4; clang's
    /// `ResolveSingleFunctionTemplateSpecialization`): deduces its sole
    /// specialization from explicit arguments, attempts placeholder return
    /// type deduction without diagnosing an undefined body, and builds the
    /// resolved reference with immediate use effects. Returns `None` if `e`
    /// is not a template-id naming a single specialization with a usable
    /// return type.
    pub(crate) fn resolve_single_template_id_at_use(&mut self, e: ExprId) -> Option<ExprId> {
        let (ule, addr) = self.overload_operand(e)?;
        let explicit = self.ast.templates.expr_targs.get(ule).copied()?;
        let Some((d, found)) = self.single_template_spec_counted(ule).0 else {
            self.discard_explicit_nttp_resolutions(Some(explicit));
            return None;
        };
        let loc = self.ast.exprs.get(ule).loc();
        if self.has_undeduced_return_type(d) && !self.try_deduce_return_type(d, loc) {
            self.discard_explicit_nttp_resolutions(Some(explicit));
            return None;
        }
        let naming = self.ovl.ule_found.get(&ule).and_then(|x| x.naming);
        let nns = self.ast.templates.expr_nns.get(ule).copied();
        let held = if self.inst.stack.is_sfinae() {
            Vec::new()
        } else {
            self.take_suppressed_diags(d, loc)
        };
        let saved = std::mem::replace(&mut self.address_operand, addr);
        let r = self.finish_overload_ref(d, found, naming, loc, nns, ule, false);
        self.address_operand = saved;
        if !held.is_empty() {
            self.emit_held_warnings(held);
        }
        let at = self.begin_loc(e);
        self.note_function_name_use(d, r, at, nns.is_none());
        if !self.is_err_expr(r) && self.ast.spec_info(d).is_some() {
            let _ = self.ovl.template_id_refs.insert(r, ule);
        }
        Some(self.rebuild_over(e, ule, r))
    }

    /// An operand `e` that is an overload set of one non-template
    /// function ([`Sema::single_overload_candidate`]) or a deferred
    /// function template-id naming one specialization
    /// ([`Sema::resolve_single_template_id_at_use`]): the reference to
    /// that function (clang's `resolveAndFixAddressOfSingleOverloadCandidate`
    /// and `ResolveSingleFunctionTemplateSpecialization` in
    /// `CheckPlaceholderExpr`), else `e`.
    pub(crate) fn resolve_single_overload_candidate(&mut self, e: ExprId) -> ExprId {
        if let Some((ule, d, found)) = self.single_overload_candidate(e) {
            let naming = self.ovl.ule_found.get(&ule).and_then(|x| x.naming);
            let nns = self.ast.templates.expr_nns.get(ule).copied();
            let loc = self.ast.exprs.get(ule).loc();
            let r = self.finish_overload_ref(d, found, naming, loc, nns, ule, true);
            return self.rebuild_over(e, ule, r);
        }
        self.resolve_single_template_id_at_use(e).unwrap_or(e)
    }

    /// An expression of overloaded-function type used without a target
    /// ([over.over]/1): "reference to overloaded function could not be
    /// resolved" with a "possible target for call" per candidate. True
    /// if `e` was one (and is now diagnosed).
    pub(crate) fn check_overload_use(&mut self, e: ExprId) -> bool {
        let member =
            self.member_overload(e).or_else(|| self.implicit_member_operand(e).map(|p| p.0));
        if let Some(x) = member {
            let at = self.paren_loc_of(e, x);
            self.diagnose_member_set_not_called_at(x, false, at);
            return true;
        }
        if let Some(x) = self.member_overload_operand(e) {
            let loc = self.begin_loc(e);
            let msg = self.diag(DiagId::sema_ovl_unresolvable, loc).arg(0u8);
            let notes: Vec<Diag> = self
                .member_overload_decls(x)
                .iter()
                .map(|&d| self.diag(DiagId::note_possible_target, self.ast.decls.get(d).loc()))
                .collect();
            self.emit(notes.into_iter().fold(msg, Diag::with_note));
            return true;
        }
        let Some((ule, _)) = self.overload_operand(e) else { return false };
        let loc = self.begin_loc(e);
        let msg = self.diag(DiagId::sema_ovl_unresolvable, loc).arg(0u8);
        let notes: Vec<Diag> = self
            .ule_candidates(ule)
            .iter()
            .map(|&(d, _)| self.diag(DiagId::note_possible_target, self.ast.decls.get(d).loc()))
            .collect();
        self.emit(notes.into_iter().fold(msg, Diag::with_note));
        true
    }

    /// The member overload set `x` used other than called ([expr.ref]/7.3.2:
    /// a non-static member function can only be called): "reference to
    /// non-static member function must be called" with a "possible
    /// target for call" per member. The "did you mean to call it with no
    /// arguments?" hint follows clang's `isExprCallable`: the members
    /// callable with no arguments (a template's pattern counts) all
    /// return the same type, and there is one; never in a SFINAE
    /// context. True when the hint was given (clang then recovers by
    /// the call, [`Sema::recover_not_called`]).
    /// Whether member overload set `x` holds only implicit object member
    /// functions: clang gives it the bound-member type, so whatever the
    /// target it can only be called ([expr.ref]/7.3.2).
    pub(crate) fn member_set_needs_call(&self, x: ExprId) -> bool {
        self.member_overload_decls(x)
            .iter()
            .all(|&d| self.is_implicit_object_member(self.templated_or_self(d)))
    }

    /// Where clang reports a member overload set `x` that `e` is,
    /// possibly parenthesized: at the outermost parenthesis (the
    /// `OverloadExpr` keeps its parentheses, `(g.o)`), else at `x`.
    pub(crate) fn paren_loc_of(&self, e: ExprId, x: ExprId) -> Loc {
        if self.ignore_parens(e) == x { self.eloc(e) } else { self.eloc(x) }
    }

    /// `again` exempts it from deduplication, for the report clang
    /// repeats when the initializer it was deduced from is then converted
    /// (`auto a = g.f;`); reported at `at` ([`Self::paren_loc_of`]).
    pub(crate) fn diagnose_member_set_not_called_at(
        &mut self,
        x: ExprId,
        again: bool,
        at: Loc,
    ) -> bool {
        let decls = self.member_overload_decls(x).to_vec();
        let mut ret: Option<QualType> = None;
        let mut no_args = true;
        for &d in &decls {
            let f = self.templated_or_self(d);
            if self.fn_min_args(f) != 0 {
                continue;
            }
            let r = self.ast.decls.get(f).ty().and_then(|t| {
                let types = &self.ast.types;
                types
                    .proto_of(t.ty())
                    .or_else(|| types.proto(t))
                    .map(kiln_ast::types::FuncProto::ret)
            });
            let r = r.map(|r| self.ast.types.canonical(r));
            match (ret, r) {
                (None, Some(r)) => ret = Some(r),
                (Some(p), Some(r)) if p == r => {}
                _ => no_args = false,
            }
        }
        // clang's `tryExprAsCall` tries no call on a type-dependent
        // access (the object is the current instantiation in a template
        // body: `this->f`, `F::tm<long>`), so it gives no hint there.
        let dependent = self.ovl.members.get(&x).is_some_and(|m| {
            self.ast.exprs.get(m.base).is_type_dependent() || self.is_dependent_type(m.obj_ty)
        });
        let no_args = no_args && ret.is_some() && !dependent && !self.inst.stack.is_sfinae();
        let msg = self.diag(DiagId::sema_bound_member_not_called, at).arg(u8::from(no_args));
        let msg = if again { msg.allow_duplicate() } else { msg };
        let notes: Vec<Diag> = decls
            .iter()
            .map(|&d| self.diag(DiagId::note_possible_target, self.ast.decls.get(d).loc()))
            .collect();
        self.emit(notes.into_iter().fold(msg, Diag::with_note));
        no_args
    }
}
