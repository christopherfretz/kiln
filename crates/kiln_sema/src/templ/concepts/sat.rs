//! Constraint satisfaction (spec/sema-templates.md §8.3, §8.7;
//! [temp.constr.constr], [temp.constr.atomic]).
//!
//! Satisfaction is expression-based, as clang's: the top-level `&&`
//! and `||` of a constraint (through parentheses) are conjunctions and
//! disjunctions; every other expression is an atomic constraint,
//! substituted under a SFINAE frame and evaluated by the Oven with
//! [`EvalKind::Constraint`]. A concept-id is checked once per
//! `(concept, canonical arguments)` and memoized.

use kiln_ast::expr::{BinaryOp, ExprKind};
use kiln_ast::ids::{ArgListId, RawId};
use kiln_ast::types::{ArgView, BuiltinType, TemplateArg, TypeFlags};
use kiln_ast::written_refs::SkipReason;
use kiln_ast::written_refs::{
    KeySpelling, RootSlot, SpellingRest, SubstDelegation, SubstKind, SubstOutcome as KeyOutcome,
    WrittenRefs,
};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_oven::{EvalContext, EvalKind};
use kiln_source::Loc;

use super::{AtomKey, SatId, SatRecord, Satisfaction};
use crate::Sema;
use crate::templ::args::{LevelMode, MultiLevelArgs};
use crate::templ::stack::FrameKind;
use crate::templ::subst::{SubstFail, SubstResult, Substituter};

/// Deepest note chain rendered (the chains are acyclic; this bounds
/// the recursion).
const MAX_NOTE_DEPTH: u32 = 64;

/// What a constraint substitution gives: `f`'s result and the SFINAE
/// frame's outcome (the first error, if one was kept).
type SubstOutcome<R> = (Option<R>, Result<(), Option<Diag>>);

/// The parts of a constraint-expression ([`Sema::constraint_step`]).
#[derive(Copy, Clone, Debug)]
pub(crate) enum ConstraintStep {
    Paren(ExprId),
    /// The conversion to `bool` of an operand that is not an atom itself.
    Cast(ExprId),
    /// `&&` or `||` with its operands.
    Operator(BinaryOp, ExprId, ExprId),
    Atom,
}

impl Sema<'_, '_> {
    /// The associated constraints of template `tmpl` in order
    /// ([temp.constr.decl]/3, as clang 19 orders them): each template
    /// parameter's immediately-declared constraint, the template-head's
    /// requires-clause, the trailing requires-clause.
    pub(crate) fn associated_constraints(&self, tmpl: DeclId) -> Vec<ExprId> {
        if let Some(&(pattern, _)) = self.inst.concepts.member_constraints.get(&tmpl)
            && pattern != tmpl
            && self.ast.template_info(tmpl).is_some()
        {
            return self.associated_constraints(pattern);
        }
        let mut out = Vec::new();
        let Some(info) = self.ast.template_info(tmpl).copied() else { return out };
        let pl = *self.ast.templates.param_list(info.params);
        self.head_constraints(pl.params, pl.requires, &mut out);
        if let Some(f) = self.templated_function(tmpl)
            && let Some(&r) = self.ast.templates.trailing_requires.get(f)
        {
            out.push(r);
        }
        out
    }

    /// A template-head's constraints: each template parameter's
    /// immediately-declared constraint, then its requires-clause
    /// ([temp.constr.decl]/3.1, /3.2). Satisfaction checks them in this
    /// order and stops at the first unsatisfied one, so a type-constraint
    /// guards the substitution into the requires-clause. An abbreviated
    /// function template's invented parameters ([dcl.fct]/22) are template
    /// parameters too and come before the requires-clause, as in clang 19
    /// (the standard lists them after it, /3.3; GCC follows that).
    pub(crate) fn head_constraints(
        &self,
        params: kiln_ast::ids::ListId,
        requires: Option<ExprId>,
        out: &mut Vec<ExprId>,
    ) {
        for p in self.ast.lists.iter::<DeclId>(params) {
            if let Some(c) = self.ast.template_parm(p).and_then(|i| i.constraint) {
                out.push(c);
            }
        }
        if let Some(r) = requires {
            out.push(r);
        }
    }

    /// Checks the satisfaction of concept-id `c<args>` (`args` converted,
    /// sugared), memoized on the canonical arguments (§8.3).
    pub(crate) fn check_concept(&mut self, c: DeclId, args: ArgListId, loc: Loc) -> SatId {
        let _t = self.trace_satisfaction(loc);
        let c = self.ast.first(c);
        let key = (c, self.ast.types.canonical_args(args));
        if self.key_edges_open()
            && !self.ast.types.arg_list_flags(key.1).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
        {
            self.key_scope_delegate(SubstKind::Satisfaction, key.0, key.1, 0);
        }
        self.query_sat_cached(key, true, loc, c, args, |s| {
            if s.inst.concepts.checking.contains(&key) {
                let d =
                    s.diag(DiagId::sema_constraint_depends_on_self, loc).arg(s.spec_name(c, args));
                s.emit(d);
                let id = s.inst.concepts.push(Satisfaction { ok: false, records: Vec::new() });
                return (id, false, None);
            }
            s.inst.concepts.counters.count += 1;
            let Some(e) = s.ast.template_info(c).and_then(|i| i.constraint) else {
                let id = s.inst.concepts.push(Satisfaction { ok: true, records: Vec::new() });
                return (id, true, None);
            };
            let depth = s.template_param_depth(c);
            let a: Vec<TemplateArg> = s.ast.types.args(args).to_vec();
            let levels = s.prior_levels(c, depth, &a);
            let printed = s.diags.error_count();
            s.inst.concepts.checking.push(key);
            let sat = s.satisfy(c, &[e], &levels, args, loc, Some(key));
            s.inst.concepts.checking.pop();
            let hard_err = !sat.ok && sat.records.is_empty();
            let id = s.inst.concepts.push(sat);
            // Clang 22 caches hard-error satisfaction once a diagnostic was
            // printed; clang 19 re-checks on each use. Never cache a hard error
            // that emitted no diagnostic (e.g. held in a speculative capture).
            let cached = !hard_err || (s.clang_compat >= 22 && s.diags.error_count() > printed);
            (id, cached, None)
        })
    }

    /// Checks the associated constraints of template `tmpl` (or of a
    /// partial specialization, `exprs` its constraints) for `levels`,
    /// `shown` the arguments the frame prints. Memoized on
    /// `(tmpl, canonical shown)` when `levels` has a single level.
    pub(crate) fn check_constraints(
        &mut self,
        tmpl: DeclId,
        exprs: &[ExprId],
        levels: &MultiLevelArgs,
        shown: ArgListId,
        loc: Loc,
    ) -> SatId {
        if exprs.is_empty() {
            return self.satisfied_id();
        }
        let _t = self.trace_satisfaction(loc);
        // A redeclared member template: the pattern's constraints with
        // the specialization's levels outside the template's own.
        let remapped;
        let (levels, remapped_member) = if let Some((_, outer)) =
            self.inst.concepts.member_constraints.get(&tmpl)
            && self.ast.template_info(tmpl).is_some()
            && let Some(own) = levels.levels.last()
        {
            let mut m = outer.clone();
            m.levels.push(*own);
            remapped = m;
            (&remapped, true)
        } else {
            (levels, false)
        };
        // A constrained local entity inside a function (`member_constraints`
        // + `constraint_has_enclosing_fn`) bypasses the cross-entity
        // `atom_cache` so distinct `template for` iterations cannot share
        // iteration-local atoms, while fixing its outer levels on `tmpl`
        // itself lets repeated calls to the same instantiated lambda or
        // local-class member hit `sat_cache` (WP-3953).
        let local_member_fixed = (remapped_member
            || (self.ast.template_info(tmpl).is_none()
                && self.inst.concepts.member_constraints.contains_key(&tmpl)))
            && self.constraint_has_enclosing_fn(tmpl);
        let key = (tmpl, self.ast.types.canonical_args(shown));
        if self.key_edges_open() && !self.levels_dependent(levels) {
            self.key_scope_delegate(SubstKind::Satisfaction, self.ast.first(tmpl), key.1, 0);
        }
        let cacheable = levels.levels.len() == 1
            || (local_member_fixed
                && !self.levels_dependent(levels)
                && self.inst.concepts.partial_access.is_none());
        let alias_rows = self.records_written_refs()
            && self.kind_of(tmpl) == kiln_ast::decl::DeclKind::TypeAliasTemplate;
        self.query_sat_cached(key, cacheable, loc, tmpl, shown, |s| {
            // A constraint whose satisfaction needs itself (a constructor
            // template constrained on `__is_constructible` of its own class,
            // asked for the same arguments) is unsatisfied, as in clang's
            // `err_constraint_depends_on_self`, instead of recursing forever.
            if cacheable && s.inst.concepts.checking.contains(&key) {
                let d = s
                    .diag(DiagId::sema_constraint_depends_on_self, s.expr_loc(exprs[0]))
                    .arg(s.expr_text_as_written(exprs[0]));
                s.emit(d);
                let id = s.inst.concepts.push(Satisfaction { ok: false, records: Vec::new() });
                return (id, false, None);
            }
            s.inst.concepts.counters.count += 1;
            if cacheable {
                s.inst.concepts.checking.push(key);
            }
            let printed = s.diags.error_count();
            let sfinae_before = s.sfinae_errors();
            let memo = alias_rows && cacheable && s.begin_alias_written_memo(tmpl);
            let sat = s.satisfy(tmpl, exprs, levels, shown, loc, cacheable.then_some(key));
            let facts = s.finish_alias_written_memo(memo, false);
            if cacheable {
                s.inst.concepts.checking.pop();
            }
            let hard_err = !sat.ok && sat.records.is_empty();
            let id = s.inst.concepts.push(sat);
            // Clang 22 caches hard-error satisfaction once a diagnostic was
            // printed; clang 19 re-checks on each use. Never cache a hard error
            // that emitted no diagnostic (e.g. held in a speculative capture).
            let cache_ok = if hard_err {
                s.clang_compat >= 22 && s.diags.error_count() > printed
            } else {
                // A non-hard satisfaction that printed an error is cached on
                // purpose, since the program already fails.
                levels.levels.len() == 1 || s.sfinae_errors() == sfinae_before
            };
            (id, cache_ok, facts)
        })
    }

    /// clang's `CheckConstraintSatisfaction` time-trace event (spec/driver.md
    /// "Time trace"; the detail is the template-id's location, cache hits
    /// included). A concept-id met while the enclosing check substitutes
    /// its atoms (the innermost frame past atom substitutions is that
    /// check's) records none:
    /// clang 22 normalizes it into the enclosing check.
    fn trace_satisfaction(&self, loc: Loc) -> Option<kiln_source::trace::Scope> {
        if !kiln_source::trace::enabled()
            || self
                .inst
                .stack
                .frames
                .iter()
                .rev()
                .find(|f| !f.kind.is_constraint_substitution())
                .is_some_and(|f| {
                    matches!(f.kind, FrameKind::ConstraintsCheck | FrameKind::ConceptCheck)
                })
        {
            return None;
        }
        Some(kiln_source::trace::Scope::with_detail("CheckConstraintSatisfaction", || {
            kiln_source::trace::range_detail(self.diags.sm(), loc, loc)
        }))
    }

    /// The satisfaction of the trailing requires-clause of non-template
    /// function `f` ([over.match.viable]/3), when `f` is a member of a
    /// class template specialization redeclared from a constrained
    /// member of the pattern, or a non-templated function whose clause
    /// was diagnosed but is still checked with no arguments, as in clang
    /// ([dcl.decl.general]/5; else `None`: nothing to check, or the
    /// arguments are dependent).
    pub(crate) fn check_function_constraints(&mut self, f: DeclId, loc: Loc) -> Option<SatId> {
        let &r = self.ast.templates.trailing_requires.get(f)?;
        if self.inst.concepts.untemplated_requires.contains(&f) {
            let none = MultiLevelArgs::new();
            return Some(self.check_constraints(f, &[r], &none, ArgListId::EMPTY, loc));
        }
        let (_, outer) = self.inst.concepts.member_constraints.get(&f)?;
        if self.levels_dependent(outer) {
            return None;
        }
        // A function in a dependent context (a member of a local class in
        // a generic lambda's pattern, rebuilt when the enclosing template
        // was instantiated) is checked when that context is instantiated,
        // as clang's `CheckFunctionConstraints` does.
        let mut c = self.ast.decls.get(f).ctx();
        while let Some(d) = c {
            if self.is_dependent_decl_context(d) {
                return None;
            }
            c = self.ast.decls.get(d).ctx();
        }
        let outer = outer.clone();
        let shown = outer.levels.last().map_or(ArgListId::EMPTY, |l| l.args);
        let sp = Self::sat_spelling_of(shown, 0, false, SpellingRest::Specialization);
        Some(self.with_sat_spelling(sp, |s| s.check_constraints(f, &[r], &outer, shown, loc)))
    }

    /// A reference to non-template function `f` outside overload
    /// resolution requires its constraints satisfied
    /// ([expr.prim.id.general]/4, clang `DiagnoseUseOfDecl`'s
    /// `err_reference_to_function_with_unsatisfied_constraints`);
    /// whether it diagnosed.
    pub(crate) fn diagnose_unsatisfied_use(&mut self, f: DeclId, loc: Loc) -> bool {
        if self.ast.templates.trailing_requires.get(f).is_none() {
            return false;
        }
        let Some(sat) = self.check_function_constraints(f, loc) else { return false };
        if self.sat_ok(sat) {
            return false;
        }
        // The check itself was ill-formed (a hard error, already
        // diagnosed): clang's `CheckFunctionConstraints` fails and the
        // use is not diagnosed again (WP-1448).
        if self.sat_hard_error_diagnosed(sat) {
            return true;
        }
        let d =
            self.diag(DiagId::sema_reference_to_unsatisfied_function, loc).arg(self.decl_arg(f));
        let d = self.with_sat_notes(d, sat);
        self.emit(d);
        true
    }

    /// Whether the associated constraints of function template `tmpl`
    /// hold for its own level's arguments `args`, the outer levels being
    /// its context's ([temp.names]/9, [over.over]/5: a template-id naming
    /// a function template specialization without a call). Nothing is
    /// diagnosed but a hard error in the check, after which it is `None`.
    pub(crate) fn function_template_args_satisfied(
        &mut self,
        tmpl: DeclId,
        args: ArgListId,
        loc: Loc,
    ) -> Option<bool> {
        let constraints = self.associated_constraints(tmpl);
        if constraints.is_empty() {
            return Some(true);
        }
        let depth = self.template_param_depth(tmpl);
        let a: Vec<TemplateArg> = self.ast.types.args(args).to_vec();
        let levels = self.prior_levels(tmpl, depth, &a);
        let sat = self.check_constraints(tmpl, &constraints, &levels, args, loc);
        if self.sat_ok(sat) {
            return Some(true);
        }
        (!self.sat_hard_error_diagnosed(sat)).then_some(false)
    }

    /// [temp.names]/9 (clang's `EnsureTemplateArgumentListConstraints`):
    /// a template-id naming a class, variable or alias template
    /// specialization requires its associated constraints satisfied.
    /// `sel` picks the kind in the error (0 class, 2 variable, 3 alias).
    #[allow(clippy::result_unit_err, reason = "`Err` means already diagnosed")]
    pub(crate) fn ensure_template_constraints(
        &mut self,
        tmpl: DeclId,
        args: ArgListId,
        sel: u32,
        loc: Loc,
    ) -> Result<(), ()> {
        let constraints = self.associated_constraints(tmpl);
        if constraints.is_empty() {
            return Ok(());
        }
        let depth = self.template_param_depth(tmpl);
        let a: Vec<TemplateArg> = self.ast.types.args(args).to_vec();
        let levels = self.prior_levels(tmpl, depth, &a);
        let first = self.ast.first(tmpl);
        let sp =
            self.templ.conv_done.filter(|c| c.template == first && c.args == args).and_then(|c| {
                Self::sat_spelling_of(args, c.written, c.formed, SpellingRest::Default)
            });
        let sat = self
            .with_sat_spelling(sp, |s| s.check_constraints(tmpl, &constraints, &levels, args, loc));
        if self.sat_ok(sat) {
            return Ok(());
        }
        if self.sat_hard_error_diagnosed(sat) {
            return Err(());
        }
        let d = self
            .diag(DiagId::sema_template_constraints_not_satisfied, loc)
            .arg(sel)
            // clang names the underlying template decl unqualified (the
            // written qualifier is not part of the checked template name).
            .arg(self.decl_name_str(self.ast.decls.get(tmpl).name()))
            .arg(self.template_args_desc(tmpl, args));
        let d = self.with_sat_notes(d, sat);
        self.emit(d);
        Err(())
    }

    /// The partial specialization of `tmpl` a partial specialization
    /// declaration with arguments `canonical` and template-head `head`
    /// redeclares: same arguments and equivalent constraints
    /// ([temp.spec.partial.general]/2, [temp.over.link]/6; constraints
    /// compared by equivalence, WP-116).
    pub(crate) fn find_partial_decl(
        &self,
        tmpl: DeclId,
        canonical: ArgListId,
        head: kiln_ast::ids::TemplateParamListId,
    ) -> Option<u32> {
        let i = self.ast.templates.find_partial(tmpl, canonical)?;
        let sig = self.head_signature(head);
        let rows = self.ast.templates.partials_of(tmpl);
        std::iter::once(i).chain(rows.iter().copied()).find(|&r| {
            self.ast.templates.partial(r).is_some_and(|p| {
                p.canonical == canonical && {
                    let other = self.head_signature(p.params);
                    other.len() == sig.len()
                        && other.iter().zip(&sig).all(|(&a, &b)| self.exprs_equivalent(a, b))
                }
            })
        })
    }

    /// Whether template-heads `a` and `b` have equivalent associated
    /// constraints ([temp.over.link]/6-7).
    pub(crate) fn head_signatures_equivalent(
        &self,
        a: kiln_ast::ids::TemplateParamListId,
        b: kiln_ast::ids::TemplateParamListId,
    ) -> bool {
        let (x, y) = (self.head_signature(a), self.head_signature(b));
        x.len() == y.len() && x.iter().zip(&y).all(|(&p, &q)| self.exprs_equivalent(p, q))
    }

    /// The associated constraints of template-head `head`
    /// ([temp.constr.decl]/3), in order.
    fn head_signature(&self, head: kiln_ast::ids::TemplateParamListId) -> Vec<ExprId> {
        let l = *self.ast.templates.param_list(head);
        let mut c = Vec::new();
        self.head_constraints(l.params, l.requires, &mut c);
        c
    }

    /// A satisfied result.
    pub(crate) fn satisfied_id(&mut self) -> SatId {
        self.inst.concepts.push(Satisfaction { ok: true, records: Vec::new() })
    }

    /// Whether unsatisfied `id` failed by a hard error diagnosed while
    /// checking it ([temp.constr.atomic]/3: an atomic constraint not of
    /// type `bool`, or not a constant expression): such a failure leaves
    /// no record to explain it.
    pub(crate) fn sat_hard_error(&self, id: SatId) -> bool {
        let s = self.inst.concepts.sat(id);
        !s.ok && s.records.is_empty()
    }

    /// Whether [`Self::sat_hard_error`] holds and a diagnostic has actually
    /// been emitted (or held in an active capture), so suppressing a
    /// follow-on "constraints not satisfied" diagnostic cannot silently
    /// accept invalid code or leave codegen with an undiagnosed error.
    pub(crate) fn sat_hard_error_diagnosed(&self, id: SatId) -> bool {
        self.sat_hard_error(id)
            && (self.diags.error_count() > 0 || self.diag_capture.borrow().is_some())
    }

    /// Whether satisfaction `id` holds.
    pub(crate) fn sat_ok(&self, id: SatId) -> bool {
        self.inst.concepts.sat(id).ok
    }

    /// The function whose constraints `entity` holds: `entity` itself, or a
    /// function template's pattern. Its constraints are checked from the
    /// function (clang `CheckFunctionConstraints`), so its access as a
    /// member or friend applies: a hidden friend's requires-clause may name
    /// a private member (an iterator adaptor's hidden-friend
    /// `operator-`). Lookup is unaffected: a function adds no scope.
    fn constrained_function(&self, entity: DeclId) -> Option<DeclId> {
        match self.ast.template_info(entity) {
            Some(info) => info.pattern.filter(|&p| self.ast.decls.function(p).is_some()),
            None => self.ast.decls.function(entity).is_some().then_some(entity),
        }
    }

    /// Checks `exprs` in order under a `ConstraintsCheck` frame; `unit`:
    /// the satisfaction cache's key of a cached check, which is a unit in
    /// an evaluation session's run (spec/eval-session.md §5.1 `Sat`).
    fn satisfy(
        &mut self,
        entity: DeclId,
        exprs: &[ExprId],
        levels: &MultiLevelArgs,
        shown: ArgListId,
        loc: Loc,
        unit: Option<(DeclId, ArgListId)>,
    ) -> Satisfaction {
        // The caller's spelling of `shown` (spec/ast.md §18.14.13), for
        // this check's key only: nested checks set their own.
        let spelling = self.templ.sat_spelling.take();
        let kind = if self.ast.decls.get(entity).kind() == kiln_ast::decl::DeclKind::Concept {
            FrameKind::ConceptCheck
        } else {
            FrameKind::ConstraintsCheck
        };
        if !self.push_inst_frame(kind, entity, entity, loc) {
            return Satisfaction { ok: false, records: Vec::new() };
        }
        self.set_frame_args(shown);
        let window = unit.and_then(|_| self.sess_unit_begin());
        // Names in the constraints are looked up from the entity's
        // definition context, not from where satisfaction is checked
        // ([temp.constr.atomic]/3 substitutes into the template's
        // expression; [temp.dep.candidate]): libc++'s
        // `__unqualified_swappable_with` must see its poison-pill `swap`
        // when `swappable<T>` is checked from inside namespace std. A
        // function's are checked from the function itself
        // ([`Sema::constrained_function`]).
        let func = self.constrained_function(entity);
        let ctx = func.unwrap_or_else(|| self.ast.decls.get(entity).ctx().unwrap_or(self.ast.tu));
        // With concrete arguments that substitution is final: the
        // function is no dependent context for the source-location
        // builtins in it ([`Sema::srcloc_ctx`]).
        let final_fn = func.filter(|_| !self.levels_dependent(levels));
        let srcloc = std::mem::replace(&mut self.srcloc.satisfying, final_fn.map(|f| (f, None)));
        // Satisfaction checks access also while an explicit
        // specialization's candidates are deduced (clang 22, §6.9).
        let suppress = self.inst.suppress_access.replace(false);
        let (ok, mut records) = self.in_inst_context(ctx, |s| {
            let identity = s.satisfaction_key(entity, levels, shown);
            // A key that is committed already keeps its account.
            let trivial = identity.filter(|&d| {
                let refs = &s.ast.written_refs;
                refs.subst_key_of(d.kind, d.template, d.args, 0).is_none()
                    && s.delegation_trivial(d)
                    // A head bit that can still be charged needs a key to
                    // wait on it.
                    && (refs.is_judged_check(d)
                        || !s.late_pending(crate::written_keys::LateNode::Extent(d.template)))
            });
            let key = identity.filter(|_| trivial.is_none()).and_then(|d| {
                s.key_scope_open_with_region(d.kind, d.template, entity, d.args, 0, None)
            });
            if let (Some(id), Some(sp)) = (key, spelling) {
                let written = usize::from(sp.written);
                s.key_scope_set_spelling(id, sp.args, written, sp.formed, sp.rest);
            }
            let outside = s.key_scopes.outside_kept_check;
            if trivial.is_some_and(|d| s.ast.written_refs.is_judged_check(d)) {
                s.key_scopes.outside_kept_check = s.key_scopes.scopes.len() as u32;
            }
            let errors = s.errors_so_far();
            let mut roots = key.filter(|&id| s.key_scope_records(id)).map(|_| Vec::new());
            let mut records = Vec::new();
            let mut ok = true;
            for &e in exprs {
                if !ok {
                    s.skip_constraint_roots(e, &mut roots, 0, Some(true));
                } else if !s.sat_expr(entity, e, levels, &mut records, &mut roots, 0) {
                    ok = false;
                    if roots.is_none() {
                        break;
                    }
                }
            }
            s.key_scopes.outside_kept_check = outside;
            let completed = (ok || !records.is_empty()) && s.errors_so_far() == errors;
            if let Some(id) = key {
                if let Some(roots) = roots {
                    s.key_scope_set_root(id, &roots);
                }
                let outcome = if ok { KeyOutcome::Substituted } else { KeyOutcome::Unsatisfied };
                let committed = s.key_scope_close_as(id, completed, outcome);
                s.remember_selection_satisfaction(committed, entity, levels, shown, loc);
            }
            if completed {
                s.note_completed_written_substitution(identity);
                // Trivial once and for all (spec/ast.md §18.14.4).
                if let Some(d) = trivial {
                    s.ast.written_refs.note_judged_check(d.template, d.args);
                }
            }
            (ok, records)
        });
        self.inst.suppress_access.set(suppress);
        self.srcloc.satisfying = srcloc;
        if let Some((d, a)) = unit {
            self.sess_window_end(crate::session::Key::Sat(d, a), window);
        }
        self.pop_inst_frame();
        if ok {
            records.clear();
        }
        Satisfaction { ok, records }
    }

    /// The signature of implicit guide `guide` failed for the canonical
    /// `args`. Before clang 22 that comes before the constraints are
    /// checked, and a guide has no `Deduction` key that could say so: its
    /// satisfaction key does, unsatisfied with a failed root, as when a
    /// check at level 22 meets the failure (WP-5685). It evaluates nothing.
    pub(crate) fn record_unchecked_guide(&mut self, guide: DeclId, args: ArgListId) {
        let (kind, template) = (SubstKind::Satisfaction, self.ast.first(guide));
        let d = SubstDelegation { kind, template, args, extra: 0 };
        let dependent = TypeFlags::DEPENDENT_INSTANTIATION
            | TypeFlags::INSTANTIATION_DEPENDENT
            | TypeFlags::UNEXPANDED_PACK;
        if !self.ast.written_refs.subst_keys_on()
            || !WrittenRefs::checks_implicit_guide(&self.ast, d)
            || self.ast.types.arg_list_flags(args).intersects(dependent)
        {
            return;
        }
        let clauses = self.associated_constraints(guide);
        if clauses.is_empty() {
            return;
        }
        self.key_scope_delegate(kind, template, args, 0);
        let owner = self.inst.stack.frames.last().map_or(0, |f| f.key_scope);
        if self.ast.written_refs.subst_delegation_key(d).is_some() {
            self.note_subst_key_use(d);
        } else if let Some(id) =
            self.key_scope_open_with_region(kind, template, guide, args, 0, None)
        {
            // What was not looked at is this key's, not its reader's.
            let mut roots = Some(Vec::new());
            for e in clauses {
                self.skip_constraint_roots(e, &mut roots, 0, None);
            }
            // The guide's own frame is gone: the innermost one is the
            // reader's and stays with the reader's key.
            if let Some(f) = self.inst.stack.frames.last_mut() {
                f.key_scope = owner;
            }
            let mut roots = roots.unwrap_or_default();
            if let Some(first) = roots.first_mut() {
                *first = RootSlot::FAILED;
            }
            self.key_scope_set_root(id, &roots);
            let _ = self.key_scope_close_as(id, true, KeyOutcome::Unsatisfied);
            self.note_completed_written_substitution(Some(d));
        }
    }

    /// Rechecks the reached copy of a single constraint part in the
    /// verifier's private semantic state. Keep the constraint evaluator's
    /// normal short-circuiting and access context.
    pub(crate) fn sweep_selection_constraint(
        &mut self,
        entity: DeclId,
        pattern: DeclId,
        expr: ExprId,
        levels: &MultiLevelArgs,
        shown: ArgListId,
        at: Loc,
    ) -> bool {
        self.inst.concepts.atom_cache.clear();
        let saved = self.inst.concepts.member_constraints.insert(entity, (pattern, levels.clone()));
        let ok = self.satisfy(entity, &[expr], levels, shown, at, None).ok;
        if let Some(saved) = saved {
            self.inst.concepts.member_constraints.insert(entity, saved);
        } else {
            self.inst.concepts.member_constraints.remove(&entity);
        }
        ok
    }

    /// A satisfaction check's spelling of its arguments `args`
    /// (§18.14.13): `written` leading positions written (or `formed`),
    /// the rest from `rest`. Nothing for no arguments.
    pub(crate) fn sat_spelling_of(
        args: ArgListId,
        written: usize,
        formed: bool,
        rest: SpellingRest,
    ) -> Option<KeySpelling> {
        (args != ArgListId::EMPTY).then(|| KeySpelling {
            args,
            written: u16::try_from(written).unwrap_or(u16::MAX),
            rest,
            formed,
            root: None,
            run_start: 0,
            order_dependent: false,
        })
    }

    /// Runs `f` (one satisfaction check) with `sp` the spelling of the
    /// arguments its key opens with (§18.14.13).
    pub(crate) fn with_sat_spelling<T>(
        &mut self,
        sp: Option<KeySpelling>,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let saved = std::mem::replace(&mut self.templ.sat_spelling, sp);
        let r = f(self);
        self.templ.sat_spelling = saved;
        r
    }

    fn satisfaction_key(
        &self,
        entity: DeclId,
        levels: &MultiLevelArgs,
        shown: ArgListId,
    ) -> Option<SubstDelegation> {
        use kiln_ast::decl::DeclKind;

        if !self.ast.written_refs.subst_keys_on()
            || matches!(
                self.kind_of(entity),
                DeclKind::TranslationUnit | DeclKind::RequiresExprBody
            )
            || self.levels_dependent(levels)
            || self.ast.types.arg_list_flags(shown).contains(TypeFlags::UNEXPANDED_PACK)
        {
            return None;
        }
        Some(SubstDelegation {
            kind: SubstKind::Satisfaction,
            template: self.ast.first(entity),
            args: self.ast.types.canonical_args(shown),
            extra: 0,
        })
    }

    /// Whether constraint expression `e` is satisfied
    /// ([temp.constr.op]); failures append their notes to `recs`.
    fn sat_expr(
        &mut self,
        entity: DeclId,
        e: ExprId,
        levels: &MultiLevelArgs,
        recs: &mut Vec<SatRecord>,
        roots: &mut Option<Vec<RootSlot>>,
        depth: u32,
    ) -> bool {
        if depth > 256 {
            return self.sat_atom(entity, e, levels, recs, roots);
        }
        match self.constraint_step(e) {
            ConstraintStep::Paren(o) | ConstraintStep::Cast(o) => {
                self.sat_expr(entity, o, levels, recs, roots, depth + 1)
            }
            ConstraintStep::Operator(BinaryOp::LAnd, l, r) => {
                if !self.sat_expr(entity, l, levels, recs, roots, depth + 1) {
                    self.skip_constraint_roots(r, roots, depth + 1, Some(true));
                    return false;
                }
                self.sat_expr(entity, r, levels, recs, roots, depth + 1)
            }
            ConstraintStep::Operator(_, l, r) => {
                let mark = recs.len();
                if self.sat_expr(entity, l, levels, recs, roots, depth + 1) {
                    self.skip_constraint_roots(r, roots, depth + 1, Some(false));
                    return true;
                }
                if self.sat_expr(entity, r, levels, recs, roots, depth + 1) {
                    recs.truncate(mark);
                    return true;
                }
                false
            }
            ConstraintStep::Atom => self.sat_atom(entity, e, levels, recs, roots),
        }
    }

    /// Where the constraint-expression `e` splits into atomic constraints
    /// ([temp.constr.normal]/1): at parentheses and at the operators `&&` and
    /// `||` only. `!`, `?:` and a concept-id are atoms here, the last with a
    /// satisfaction of its own. Every walk that decides a constraint operand
    /// by operand uses this.
    pub(crate) fn constraint_step(&self, e: ExprId) -> ConstraintStep {
        let ex = &self.ast.exprs;
        match ex.get(e).kind() {
            ExprKind::ParenExpr => ConstraintStep::Paren(ex.operand(e)),
            ExprKind::BinaryOperator
                if matches!(ex.binary_op(e), BinaryOp::LAnd | BinaryOp::LOr) =>
            {
                let [l, r] = ex.operands(e);
                ConstraintStep::Operator(ex.binary_op(e), l, r)
            }
            ExprKind::ImplicitCastExpr if ex.get(e).ty() == QualType::BOOL => {
                let o = ex.operand(e);
                let k = ex.get(self.ignore_parens(o)).kind();
                if k == ExprKind::BinaryOperator || k == ExprKind::ParenExpr {
                    ConstraintStep::Cast(o)
                } else {
                    ConstraintStep::Atom
                }
            }
            _ => ConstraintStep::Atom,
        }
    }

    /// Reserve the same atom slots as `sat_expr` for a short-circuited arm:
    /// the right of an unsatisfied `&&` (`Some(true)`) or of a satisfied
    /// `||`. `None`: a clause that nothing was decided about.
    fn skip_constraint_roots(
        &mut self,
        e: ExprId,
        roots: &mut Option<Vec<RootSlot>>,
        depth: u32,
        conjunct: Option<bool>,
    ) {
        if roots.is_none() {
            return;
        }
        if depth <= 256 {
            match self.constraint_step(e) {
                ConstraintStep::Paren(o) | ConstraintStep::Cast(o) => {
                    self.skip_constraint_roots(o, roots, depth + 1, conjunct);
                    return;
                }
                ConstraintStep::Operator(_, left, right) => {
                    self.skip_constraint_roots(left, roots, depth + 1, conjunct);
                    self.skip_constraint_roots(right, roots, depth + 1, conjunct);
                    return;
                }
                ConstraintStep::Atom => {}
            }
        }
        match conjunct {
            Some(conjunct) => self.note_skipped_arm(e, conjunct),
            None => self.note_skipped_operand(e, SkipReason::Unknown, true),
        }
        let lookups = self.short_circuited_constraint_lookups(self.expr_range(e));
        if let Some(saved) = roots {
            saved.push(RootSlot::short_circuited(lookups));
        }
    }

    /// Whether atomic constraint `e` is satisfied
    /// ([temp.constr.atomic]/3), through the §8.3 `atom_cache`: an atom
    /// with the same canonical arguments is evaluated once across every
    /// concept and constrained template that reaches it (a change in
    /// result is ill-formed NDR, [temp.constr.atomic]/3). An evaluation
    /// that emitted an error, or whose arguments are dependent, is not
    /// cached, so its diagnostics are not lost on a later hit.
    fn sat_atom(
        &mut self,
        entity: DeclId,
        e: ExprId,
        levels: &MultiLevelArgs,
        recs: &mut Vec<SatRecord>,
        roots: &mut Option<Vec<RootSlot>>,
    ) -> bool {
        let watch = self.miss_watch();
        let ok = self.sat_atom_unwatched(entity, e, levels, recs, roots);
        self.end_miss_watch(watch, SkipReason::MissInConstraint, |s| {
            (s.begin_loc(e), Some(s.ast.end_loc(e)))
        });
        ok
    }

    /// [`Self::sat_atom`] without the place of a miss.
    #[allow(clippy::too_many_lines, reason = "one cache probe, evaluation and commit sequence")]
    fn sat_atom_unwatched(
        &mut self,
        entity: DeclId,
        e: ExprId,
        levels: &MultiLevelArgs,
        recs: &mut Vec<SatRecord>,
        roots: &mut Option<Vec<RootSlot>>,
    ) -> bool {
        if let Some(&(c, mask)) = self.inst.concepts.poisoned.last()
            && c == entity
        {
            // An atom of a concept checked with a partly failed parameter
            // mapping: one naming a failed parameter is not satisfied
            // (its substitution failed, [temp.constr.atomic]/3; the
            // failure's note is the concept-id's); a concept-id passes
            // the mapping on argument by argument. A concept-id of a form
            // that does not (a parameter pack: `C<T, T>` of
            // `template<class T, class... A> concept C`) is one atom for
            // this: naming a failed parameter, it is not satisfied, rather
            // than substituted with the failed argument (which left it
            // value-dependent; WP-1571).
            let mut root = RootSlot::FAILED;
            if let Some(ok) = self.sat_concept_id_partial(
                entity,
                e,
                levels,
                None,
                recs,
                roots.is_some().then_some(&mut root),
            ) {
                if let Some(roots) = roots {
                    roots.push(root);
                }
                return ok;
            }
            let level = self.template_param_depth(c);
            if self.used_template_params(e, level).is_none_or(|u| u & mask != 0) {
                if let Some(roots) = roots {
                    roots.push(root);
                }
                return false;
            }
        }
        let cacheable = !self.levels_dependent(levels)
            && !self.constraint_has_enclosing_fn(entity)
            && self.inst.concepts.nested_locals.last().is_none_or(|&(b, _)| b != entity);
        let key: Option<AtomKey> = cacheable.then(|| {
            let args =
                levels.levels.iter().map(|l| self.ast.types.canonical_args(l.args)).collect();
            (e, args)
        });
        let alias_rows = self.records_written_refs()
            && self.kind_of(entity) == kiln_ast::decl::DeclKind::TypeAliasTemplate;
        let keyed_atom =
            roots.as_ref().and_then(|_| self.key_scopes.atoms.get(key.as_ref()?).cloned());
        if (roots.is_none() || keyed_atom.is_some())
            && let Some(k) = &key
            && let Some((ok, r)) = self.inst.concepts.atom_cache.get(k)
        {
            self.inst.concepts.counters.atom_hits += 1;
            recs.extend(r.iter().cloned());
            let ok = *ok;
            let replayed_atom = if let (Some(roots), Some(atom)) = (roots.as_mut(), keyed_atom) {
                roots.push(atom.root);
                self.replay_keyed_atom(&atom);
                Some(atom)
            } else {
                None
            };
            self.read_atom_memo_bit(k, replayed_atom.as_deref());
            if alias_rows && let Some(facts) = self.written_memos.atom.get(k).cloned() {
                self.replay_alias_written_memo(&facts, entity);
            }
            // Satisfied or not by an earlier unit of an evaluation
            // session's run: this check reaches it (spec/eval-session.md
            // §5.1 `Atom`).
            if self.eval_replay.is_some() {
                let unit = crate::session::Key::Atom(k.0, k.1.clone().into_boxed_slice());
                let loc = self.begin_loc(e);
                self.sess_reach_at(&unit, loc);
            }
            return ok;
        }
        self.inst.concepts.counters.atoms += 1;
        let errors = self.errors_so_far();
        let mut mine = Vec::new();
        let window = key.as_ref().and_then(|_| self.sess_unit_begin_frameless());
        let memo = alias_rows && key.is_some() && self.begin_alias_written_memo(entity);
        let mark = (roots.is_some() && key.is_some()).then(|| self.key_scope_mark()).flatten();
        let account = key.as_ref().and_then(|_| self.begin_memo_account(entity));
        let mut root = RootSlot::FAILED;
        let ok = self.sat_atom_uncached(
            entity,
            e,
            levels,
            &mut mine,
            roots.is_some().then_some(&mut root),
        );
        let (direct_charged, waits) = self.end_memo_account(account);
        if direct_charged {
            self.charge_var_init_reads_for_memo();
        }
        if let Some(roots) = roots.as_mut() {
            roots.push(root);
        }
        let facts = self.finish_alias_written_memo(memo, false);
        if window.is_some()
            && let Some(k) = &key
        {
            let unit = crate::session::Key::Atom(k.0, k.1.clone().into_boxed_slice());
            self.sess_window_end(unit, window);
        }
        if let Some(k) = key
            && self.errors_so_far() == errors
            && (ok || !mine.is_empty())
        {
            self.record_sat_atom_memo(
                entity,
                k,
                ok,
                &mine,
                facts,
                mark,
                root,
                direct_charged,
                waits,
            );
        }
        recs.extend(mine);
        ok
    }

    /// Persists the written-reference memo taint / late-wait bit, keyed-atom
    /// replay entry, and `atom_cache` entry for a freshly evaluated atomic
    /// constraint `k` of `entity` (WP-5094), and touches `entity`'s
    /// instantiation verdict on a new fill (WP-5265).
    #[allow(clippy::too_many_arguments, reason = "internal cache-commit helper for sat_atom")]
    fn record_sat_atom_memo(
        &mut self,
        entity: DeclId,
        k: AtomKey,
        ok: bool,
        mine: &[SatRecord],
        facts: Option<std::sync::Arc<[crate::written_memos::WrittenMemoFact]>>,
        mark: Option<crate::written_keys::KeyScopeMark>,
        root: RootSlot,
        direct_charged: bool,
        mut waits: Option<crate::written_keys::LateEdge>,
    ) {
        if let Some(facts) = facts {
            self.written_memos.atom.insert(k.clone(), facts);
        }
        let mut charged = direct_charged;
        if let Some(m) = mark {
            let (deleg_charged, deleg_wait) = self.atom_delegations_account_since(m);
            if deleg_charged {
                charged = true;
                waits = None;
            } else if !charged && let Some(dw) = deleg_wait {
                waits = self.merge_late_edges(waits, dw);
            }
            if let Some(atom) = self.keyed_atom_since(m, root, direct_charged) {
                self.key_scopes.atoms.insert(k.clone(), std::sync::Arc::new(atom));
            }
        }
        if charged {
            let _ = self.templ.atom_memo_miss.insert(k.clone());
            if !self.templ.atom_memo_late.is_empty() {
                let _ = self.templ.atom_memo_late.remove(&k);
            }
        } else if !self.templ.atom_memo_miss.contains(&k) {
            match waits {
                Some(edge) => {
                    let _ = self.templ.atom_memo_late.insert(k.clone(), edge);
                }
                None => {
                    if !self.templ.atom_memo_late.is_empty() {
                        let _ = self.templ.atom_memo_late.remove(&k);
                    }
                }
            }
        }
        if self.inst.concepts.atom_cache.insert(k, (ok, mine.to_vec())).is_none() {
            self.ast.written_refs.note_instantiation_touch(entity, entity);
            // A fill in a quiet window keeps no written facts for a
            // later hit to copy (spec/ast.md §18.19).
            self.ast.written_refs.note_quiet_fill();
        }
    }

    /// What a trailing requires-clause of `entity` may name besides
    /// template parameters: the pattern function whose parameters are in
    /// scope ([basic.scope.param]/1), if it has any, and the type of
    /// `this` in a non-static member function ([expr.prim.this]/2).
    /// Both `None` without a trailing requires-clause.
    fn constraint_function_scope(&mut self, entity: DeclId) -> (Option<DeclId>, Option<QualType>) {
        let pattern = match self.inst.concepts.member_constraints.get(&entity) {
            Some(&(p, _)) => p,
            None => entity,
        };
        let function_of = |s: &Self, d: DeclId| match s.kind_of(d) {
            kiln_ast::decl::DeclKind::FunctionTemplate => s.templated_function(d),
            k if k.is_function() => Some(d),
            _ => None,
        };
        let Some(f) = function_of(self, pattern) else { return (None, None) };
        if self.ast.templates.trailing_requires.get(f).is_none() {
            return (None, None);
        }
        // A lambda's conversion function shares the call operator's
        // trailing requires-clause ([expr.prim.lambda.closure]/9); the
        // parameters that clause may name are the call operator's. The
        // implicit `operator==` of a defaulted `operator<=>` shares that
        // function's ([class.compare.default]/4).
        let param_fn = if self.kind_of(f) == kiln_ast::decl::DeclKind::CXXConversion
            && let Some(c) = self.ast.decls.get(f).ctx()
            && let Some(l) = self.ast.closure_lambda(c)
            && let Some(op) = self.ast.exprs.lambdas.get(l).call_op
        {
            op
        } else {
            self.implicit_equality_source(f).unwrap_or(f)
        };
        let params = self.ast.decls.function(param_fn).map_or(0, |x| self.ast.lists.len(x.params));
        let this_ty = function_of(self, entity).and_then(|g| {
            if self.is_lambda_call_op(g) {
                let closure = self.ast.decls.get(g).ctx()?;
                let id = self.ast.closure_lambda(closure)?;
                self.closure_enclosing_this(closure, id, false)
            } else {
                self.method_this_type(g)
            }
        });
        ((params > 0).then_some(param_fn), this_ty)
    }

    /// The context pairs a constraint of `entity` is substituted with. A
    /// member of a class template specialization: names of the pattern
    /// class are looked up in the specialization. A friend defined in one
    /// (a hidden friend of a member class such as `view<V>::iterator`,
    /// [temp.friend]/1) maps the classes of the class that declared it,
    /// its lexical context, so the members of the enclosing
    /// specializations it names resolve ([temp.dep.type]).
    fn constraint_context_pairs(&mut self, entity: DeclId) -> Vec<(DeclId, DeclId)> {
        let class = self.inst_lexical_class(entity);
        if self.kind_of(class) == kiln_ast::decl::DeclKind::CXXRecord {
            self.inst_context_pairs(class)
        } else {
            Vec::new()
        }
    }

    /// The pattern call operator and `entity`'s, when `entity` is (the
    /// template of) a call operator substituted from a lambda with
    /// init-captures, which its constraints may name (P2036).
    pub(crate) fn constraint_lambda_captures(&self, entity: DeclId) -> Option<(DeclId, DeclId)> {
        let &(pattern, _) = self.inst.concepts.member_constraints.get(&entity)?;
        let function_of = |d: DeclId| match self.kind_of(d) {
            kiln_ast::decl::DeclKind::FunctionTemplate => self.templated_function(d),
            k if k.is_function() => Some(d),
            _ => None,
        };
        let (p, n) = (function_of(pattern)?, function_of(entity)?);
        let l = self.lambda_of_call_op(p)?;
        self.ast.exprs.lambdas.get(l).captures.iter().any(|c| c.init).then_some((p, n))
    }

    /// Returns the captured enclosing-local mappings for constrained local
    /// entity `entity` stored on the outermost open function (`FnState`), if
    /// any (WP-3975, WP-3981).
    pub(crate) fn open_fn_constraint_locals(
        &self,
        entity: DeclId,
    ) -> Option<Vec<(DeclId, crate::templ::subst::DeclOrPack)>> {
        self.fn_saved
            .iter()
            .find_map(|s| s.func.as_ref())
            .or(self.func.as_ref())
            .and_then(|f| f.member_constraint_locals.get(&entity).cloned())
    }

    /// Records captured enclosing-local mappings for constrained local entity
    /// `entity` on the outermost open function (`FnState`), so they remain
    /// live across nested lambdas until the enclosing function completes
    /// (WP-3975, WP-3981).
    pub(crate) fn insert_open_fn_constraint_locals(
        &mut self,
        entity: DeclId,
        locals: Vec<(DeclId, crate::templ::subst::DeclOrPack)>,
    ) {
        if let Some(f) =
            self.fn_saved.iter_mut().find_map(|s| s.func.as_mut()).or(self.func.as_mut())
        {
            f.member_constraint_locals.insert(entity, locals);
        }
    }

    /// Whether `entity` is a constrained local entity (a lambda call operator
    /// or member of a local class) substituted inside an enclosing function
    /// whose parameters or locals (e.g. `template for` iteration variables or
    /// local `constexpr` variables) its constraints may name. When true, the
    /// pattern atom and template arguments alone do not determine the atom's
    /// value, so [`Self::sat_atom`] bypasses `atom_cache` (WP-3953).
    pub(crate) fn constraint_has_enclosing_fn(&self, entity: DeclId) -> bool {
        let Some(&(pat, _)) = self.inst.concepts.member_constraints.get(&entity) else {
            return false;
        };
        let function_of = |d: DeclId| match self.kind_of(d) {
            kiln_ast::decl::DeclKind::FunctionTemplate => self.templated_function(d),
            k if k.is_function() => Some(d),
            _ => None,
        };
        let (Some(mut p), Some(mut n)) = (function_of(pat), function_of(entity)) else {
            return false;
        };
        if p == n {
            return false;
        }
        let parent_skip_req = |d: DeclId| -> Option<DeclId> {
            let mut c = self.ast.decls.get(d).ctx()?;
            while self.kind_of(c) == kiln_ast::decl::DeclKind::RequiresExprBody {
                c = self.ast.decls.get(c).ctx()?;
            }
            Some(c)
        };
        while let (Some(pc), Some(nc)) = (parent_skip_req(p), parent_skip_req(n)) {
            (p, n) = (pc, nc);
            if self.kind_of(p) != self.kind_of(n) {
                return false;
            }
            if self.kind_of(p).is_function() {
                return true;
            }
            if p == n {
                return false;
            }
        }
        false
    }

    /// Errors emitted or captured by the enclosing SFINAE trap so far.
    fn errors_so_far(&self) -> u64 {
        let trapped = self.inst.sfinae.borrow().last().map_or(0, |s| s.errors);
        u64::from(self.diags.error_count()) + u64::from(trapped)
    }

    fn sat_atom_uncached(
        &mut self,
        entity: DeclId,
        e: ExprId,
        levels: &MultiLevelArgs,
        recs: &mut Vec<SatRecord>,
        root: Option<&mut RootSlot>,
    ) -> bool {
        // An atom diagnosed where it was written (a non-`bool` atom in a
        // requires-clause) is not satisfied, silently.
        if self.has_errors_in(e) {
            return false;
        }
        self.account_atom_variables(e);
        let loc = self.begin_loc(e);
        // Atomic constraints are manifestly constant-evaluated ([expr.const]/22,
        // [temp.constr.atomic]/3; clang `CheckConstraintSatisfaction`'s
        // `ConstantEvaluated` context): substitute in constant-evaluated context
        // so neither shared nor dependent-rebuilt immediate calls in unselected
        // branches are treated as immediate invocations.
        let r = self.constraint_subst(entity, levels, loc, |sub| sub.constant_operand(e).ok());
        let Some((r, st)) = r else {
            return false;
        };
        let x = match (r, st) {
            (Some(x), Ok(())) => x,
            (_, st) => {
                let first = st.err().flatten();
                // A construct the substituter does not handle yet is a
                // hard error: assuming either answer could accept an
                // invalid program or pick the wrong overload.
                if let Some(d) = first
                    .as_ref()
                    // kiln-gap: check
                    .filter(|d| d.id() == Some(DiagId::sema_unimplemented_template_feature))
                {
                    self.emit(d.clone());
                    return false;
                }
                if let Some(ok) =
                    self.sat_concept_id_partial(entity, e, levels, Some(loc), recs, root)
                {
                    return ok;
                }
                self.note_skipped_operand(e, SkipReason::Unknown, false);
                let at = first.as_ref().map_or(loc, Diag::loc);
                let level = self.diags.clang_compat();
                let msg = first.map(|d| format!(": {}", d.message_at(level))).unwrap_or_default();
                recs.push(SatRecord {
                    id: DiagId::note_substituted_constraint_ill_formed,
                    loc: at,
                    select: false,
                    args: vec![msg],
                    nested: None,
                });
                return false;
            }
        };
        if self.has_errors_in(x) {
            return false;
        }
        if self.expr_is_value_dependent(x) {
            // Dependent arguments (an enclosing template's parameters are
            // retained): checked again when instantiated, as clang treats
            // constraints with dependent arguments as satisfied.
            if self.levels_dependent(levels) {
                return true;
            }
            // Concrete arguments reach every level the atom names (a
            // lambda in a generic lambda in a template:
            // `Substituter::record_member_constraints`; a function in a
            // dependent context is not checked,
            // `check_function_constraints`), so a dependent result is a
            // substitution that missed a level. clang asserts here
            // (`EvaluateAsConstantExpr` of a value-dependent atom); kiln
            // reports an internal error instead of guessing an answer,
            // unless an earlier error explains it.
            if self.diags.error_count() == 0 {
                let d = self
                    .diag(DiagId::sema_constraint_left_dependent, loc)
                    .arg(self.expr_text_as_written(e));
                self.emit(d);
            }
            return false;
        }
        let ty = self.ety(x);
        if self.ast.types.builtin(ty) != Some(BuiltinType::Bool) {
            let d = self.diag(DiagId::sema_non_bool_atomic_constraint, loc).arg(self.ty_arg(ty));
            self.emit(d);
            return false;
        }
        let c = crate::conv::contextually_convert_to_bool(self, x).unwrap_or(x);
        if let Some(root) = root {
            *root = RootSlot::expr(c);
        }
        match self.eval_const(c, EvalContext::new(EvalKind::Constraint, loc)) {
            Ok(v) if self.const_truth(v) == Some(true) => true,
            Ok(_) => {
                let r = self.false_atom_records(x);
                recs.extend(r);
                false
            }
            Err(f) => {
                self.emit_non_constant_constraint(loc, f);
                false
            }
        }
    }

    /// Reports a non-constant atomic constraint at `loc`, attaching the Oven
    /// failure notes (`with_failure_notes`, matching clang 19 and 22).
    pub(crate) fn emit_non_constant_constraint(&mut self, loc: Loc, f: kiln_oven::EvalFailure) {
        let d = self.diag(DiagId::sema_non_constant_constraint, loc);
        let d = Self::with_failure_notes(d, f);
        self.emit(d);
    }

    /// Whether the constraint-expression `e` of a nested requirement
    /// ([expr.prim.req.nested]/1) is satisfied for `levels` when it did not
    /// substitute as a whole: it is checked by the rules of satisfaction
    /// ([temp.constr.constr]), atom by atom, so a concept-id whose failed
    /// argument no atom names is satisfied (`requires C<T>;` with an
    /// invalid default argument of `C` its atoms do not use; clang 22
    /// and GCC 16.1 agree). `body` is the requires-expression's body;
    /// `locals` is what its substitution made of the pattern's locals, so
    /// an atom naming a local parameter (`requires !C<decltype(t.f())>;`
    /// in `requires(T& t)`) names the substituted one
    /// ([expr.prim.req.general]/5) and its failure makes the atom
    /// unsatisfied instead of leaving it dependent.
    pub(crate) fn sat_nested_requirement(
        &mut self,
        body: DeclId,
        e: ExprId,
        levels: &MultiLevelArgs,
        locals: Vec<(DeclId, crate::templ::subst::DeclOrPack)>,
    ) -> bool {
        let mut recs = Vec::new();
        self.inst.concepts.nested_locals.push((body, locals));
        let r = self.sat_expr(body, e, levels, &mut recs, &mut None, 0);
        self.inst.concepts.nested_locals.pop();
        r
    }

    /// Whether atom `e` is a concept-id of a concept (not of a concept
    /// template parameter).
    fn is_concept_id_atom(&self, e: ExprId) -> bool {
        let x = self.ignore_paren_imp_casts(e);
        let n = *self.ast.exprs.get(x);
        n.kind() == ExprKind::ConceptSpecializationExpr
            && DeclId::from_raw(n.a()).is_some_and(|c| {
                self.kind_of(self.ast.first(c)) == kiln_ast::decl::DeclKind::Concept
            })
    }

    /// The atom `e`, a concept-id `C<A...>` of `entity`'s constraints,
    /// whose arguments do not all substitute ([temp.constr.normal]/1.4,
    /// [temp.constr.atomic]/3). The normal form of the concept-id is
    /// `C`'s constraint with `A...` substituted into the parameter
    /// mapping of each atom, which holds only the parameters that atom
    /// names ([temp.constr.atomic]/1), so a failed argument makes only
    /// the atoms naming its parameter unsatisfied: `Void<T> || A42<U>`
    /// with `U := void&` is satisfied by its left operand (clang 22 and
    /// GCC 16.1 check the mapping atom by atom as well). Each argument is
    /// substituted on its own (one naming a parameter that already failed
    /// fails too, unsubstituted), then `C`'s constraint is checked with
    /// the failed parameters marked. On failure the substitution note
    /// comes first, then the notes of the other false atoms, as clang's.
    /// A defaulted argument is substituted from the concept's default
    /// with the arguments before it ([temp.arg.general]/9), so an invalid
    /// default makes only the atoms naming its parameter unsatisfied
    /// (`template<class T, class U = typename T::type> concept C = true`
    /// is satisfied by `C auto` for `int`, GCC 16.1; clang 22 rejects).
    /// A trailing parameter pack takes the remaining arguments as one
    /// group: when one fails, or names a failed parameter of the
    /// enclosing concept, the atoms naming the pack are unsatisfied and
    /// the others are evaluated (WP-1579).
    /// `None` when no argument fails on its own, or the concept-id has a
    /// form this does not cover (a pack expansion before the pack's
    /// position): the caller keeps the whole-atom
    /// answer. Only reached after a substitution failure, so the
    /// satisfied path is unchanged.
    #[allow(
        clippy::too_many_lines,
        reason = "keep partial mapping and failure accounting together"
    )]
    fn sat_concept_id_partial(
        &mut self,
        entity: DeclId,
        e: ExprId,
        levels: &MultiLevelArgs,
        loc: Option<Loc>,
        recs: &mut Vec<SatRecord>,
        root: Option<&mut RootSlot>,
    ) -> Option<bool> {
        use kiln_ast::decl::DeclKind;
        if !self.is_concept_id_atom(e) {
            return None;
        }
        let x = self.ignore_paren_imp_casts(e);
        let n = *self.ast.exprs.get(x);
        let c = self.ast.first(DeclId::from_raw(n.a())?);
        let written: Vec<TemplateArg> = self.ast.types.args(ArgListId::from_raw(n.b())?).to_vec();
        let params = self.template_params(c).clone();
        // The parameters before a trailing pack take one argument each,
        // written or defaulted; the pack takes the rest, substituted as
        // one group (expanding a pack expansion among them).
        let pack =
            params.last().is_some_and(|&p| self.ast.template_parm(p).is_some_and(|i| i.pack));
        let fixed = params.len() - usize::from(pack);
        if !self.partial_concept_id_form(&params, &written, pack, fixed) {
            return None;
        }
        let ce = self.ast.template_info(c).and_then(|i| i.constraint)?;
        let at = loc.unwrap_or_else(|| self.begin_loc(e));
        let outer = self.inst.concepts.poisoned.last().copied().filter(|&(p, _)| p == entity);
        let outer_level = outer.map(|(p, _)| self.template_param_depth(p));
        let poisoned = |s: &Self, a: TemplateArg| match (outer, outer_level) {
            (Some((_, m)), Some(level)) => {
                s.used_template_params_in_arg(a, level).is_none_or(|u| u & m != 0)
            }
            _ => false,
        };
        let depth = self.template_param_depth(c);
        let mut mask = 0u64;
        let mut first: Option<Diag> = None;
        let mut args = Vec::with_capacity(params.len());
        let mut unkeyed_nttp_type = false;
        // Each group's written names follow the previous group's (§5.8).
        let mut after = at;
        // The `NttpType` keys the conversion opens spell their prior
        // arguments as the concept-id's, formed by the substitution, up to
        // a default (spec/ast.md §18.14.13).
        let saved_conv = self.enter_conv_spelling(c, true);
        // Why the loop stopped early: `None` (keep the whole-atom answer)
        // or `Some(false)`.
        let mut stop: Option<Option<bool>> = None;
        'conv: for (i, &p) in params.iter().enumerate() {
            let group: &[TemplateArg] = if i < fixed {
                written.get(i).map_or(&[], std::slice::from_ref)
            } else {
                written.get(fixed..).unwrap_or(&[])
            };
            let r = if i < fixed && group.is_empty() {
                // A default argument ([temp.arg.general]/9) is substituted
                // with the concept's arguments before it; one naming a
                // failed parameter fails too.
                self.note_conv_default(i);
                let Some(def) = self.template_default(p) else {
                    stop = Some(None);
                    break 'conv;
                };
                if self.used_template_params_in_arg(def, depth).is_none_or(|u| u & mask != 0) {
                    mask |= 1 << i;
                    args.push(TemplateArg::NULL);
                    continue;
                }
                if mask != 0 {
                    // The default is substituted in the mapped concept's
                    // frame, outside the caller's lookup scope. Keep the
                    // caller incomplete until that substitution has a key.
                    self.note_key_scope_miss();
                }
                let prior = args.clone();
                let dep_nttp = self.kind_of(p) == DeclKind::NonTypeTemplateParm
                    && self
                        .ast
                        .decls
                        .get(p)
                        .ty()
                        .is_some_and(|ty| self.is_instantiation_dependent_type(ty));
                let caller = dep_nttp.then(|| self.written_key_scope()).flatten();
                let out = self.in_sfinae(FrameKind::ConstraintSubstitution, c, None, at, |s| {
                    s.default_template_arg(c, depth, p, def, at, &prior).ok()
                });
                if mask == 0 && dep_nttp {
                    self.link_partial_concept_nttp_type(
                        caller,
                        c,
                        p,
                        &prior,
                        &mut unkeyed_nttp_type,
                    );
                }
                out
            } else {
                if group.iter().any(|&a| poisoned(self, a)) {
                    mask |= 1 << i;
                    args.push(TemplateArg::NULL);
                    continue;
                }
                let ctx = (at, &mut after);
                let r = self.subst_concept_arg_group(entity, levels, ctx, group, i >= fixed);
                match r {
                    Some((Some(a), Ok(()))) if self.kind_of(p) == DeclKind::NonTypeTemplateParm => {
                        self.convert_concept_arg(
                            c,
                            depth,
                            p,
                            a,
                            at,
                            &args,
                            mask,
                            &mut unkeyed_nttp_type,
                        )
                    }
                    r => r,
                }
            };
            match r {
                Some((Some(a), Ok(()))) => args.push(a),
                Some((_, st)) => {
                    if first.is_none() {
                        first = st.err().flatten();
                    }
                    mask |= 1 << i;
                    args.push(TemplateArg::NULL);
                }
                None => {
                    stop = Some(Some(false));
                    break 'conv;
                }
            }
        }
        self.templ.conv_spelling = saved_conv;
        if let Some(r) = stop {
            return r;
        }
        if mask == 0 {
            return None;
        }
        if unkeyed_nttp_type {
            self.note_key_scope_miss();
        }
        // The positions written in the concept-id: each fixed one with an
        // argument, and the pack's group (spec/ast.md §18.14.13).
        let written_n = if written.len() >= fixed { params.len() } else { written.len() };
        let s = self.satisfy_partial_mapping(c, ce, &args, (mask, written_n), at, root);
        if s.ok {
            return Some(true);
        }
        if let Some(d) = first {
            let level = self.diags.clang_compat();
            recs.push(SatRecord {
                id: DiagId::note_substituted_constraint_ill_formed,
                loc: d.loc(),
                select: false,
                args: vec![format!(": {}", d.message_at(level))],
                nested: None,
            });
        }
        recs.extend(s.records);
        Some(false)
    }

    fn satisfy_partial_mapping(
        &mut self,
        concept: DeclId,
        constraint: ExprId,
        args: &[TemplateArg],
        (mask, written): (u64, usize),
        at: Loc,
        root: Option<&mut RootSlot>,
    ) -> Satisfaction {
        let depth = self.template_param_depth(concept);
        let levels = self.prior_levels(concept, depth, args);
        let shown = self.ast.types.arg_list(args);
        if let Some(d) = self.satisfaction_key(concept, &levels, shown) {
            // Null argument slots identify the failed parameters and cannot
            // collide with a fully converted mapping's key.
            self.key_scope_delegate(d.kind, d.template, d.args, d.extra);
        } else {
            self.note_key_scope_miss();
        }
        self.inst.concepts.poisoned.push((concept, mask));
        // The mapped concept-id's arguments, formed by substituting the
        // ones the normalized constraint wrote; a failed slot has none.
        let sp = Self::sat_spelling_of(shown, written, true, SpellingRest::Default);
        let sat = self
            .with_sat_spelling(sp, |s| s.satisfy(concept, &[constraint], &levels, shown, at, None));
        self.inst.concepts.poisoned.pop();
        if let Some(root) = root {
            // The concept-id did not rebuild as an expression. The
            // delegated key holds the atoms whose result this node records.
            *root = RootSlot::expr(self.builder().bool_literal(QualType::BOOL, sat.ok, at));
        }
        sat
    }

    /// Whether [`Self::sat_concept_id_partial`] covers a concept-id with
    /// template parameters `params` (a trailing pack if `pack`, `fixed`
    /// before it) and written arguments `written`: at most 64 of each, no
    /// extra argument, no pack before the last parameter, no pack
    /// expansion before the pack's position, and a default for every
    /// fixed parameter without a written argument.
    fn partial_concept_id_form(
        &self,
        params: &[DeclId],
        written: &[TemplateArg],
        pack: bool,
        fixed: usize,
    ) -> bool {
        params.len() <= 64
            && written.len() <= 64
            && (pack || written.len() <= params.len())
            && !params[..fixed].iter().any(|&p| self.ast.template_parm(p).is_some_and(|i| i.pack))
            && !written.iter().take(fixed).any(|&a| self.is_pack_expansion_arg(a))
            && params[written.len().min(fixed)..fixed]
                .iter()
                .all(|&p| self.template_default(p).is_some())
    }

    /// The substituted argument `a` of non-type parameter `p` of concept
    /// `c` in [`Self::sat_concept_id_partial`], converted to the
    /// parameter's type ([temp.arg.nontype]/2) with the arguments `prior`
    /// before it, in a SFINAE frame; a trailing pack's elements one by
    /// one. A narrowing or a type mismatch fails it as a failed
    /// substitution does, and so does a parameter type naming a failed
    /// parameter (in `mask`). Neither gives a "substituted constraint
    /// expression is ill-formed" note (clang 22 names none for it).
    #[allow(clippy::too_many_arguments, reason = "the parameter, its argument and the context")]
    fn convert_concept_arg(
        &mut self,
        c: DeclId,
        depth: u16,
        p: DeclId,
        a: TemplateArg,
        at: Loc,
        prior: &[TemplateArg],
        mask: u64,
        unkeyed_type: &mut bool,
    ) -> Option<SubstOutcome<TemplateArg>> {
        let ty = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
        if mask != 0
            && self
                .used_template_params_in_arg(TemplateArg::ty(ty), depth)
                .is_none_or(|u| u & mask != 0)
        {
            return Some((None, Ok(())));
        }
        let dep_nttp = self.is_instantiation_dependent_type(ty);
        let caller = dep_nttp.then(|| self.written_key_scope()).flatten();
        let (a, st) = self.in_sfinae(FrameKind::ConstraintSubstitution, c, None, at, |s| {
            if let ArgView::Pack(l) = a.view() {
                let xs = s.ast.types.args(l).to_vec();
                let mut out = Vec::with_capacity(xs.len());
                for x in xs {
                    let res = s
                        .check_template_arg(c, depth, p, x, at, prior)
                        .ok()
                        .map(|checked| checked.arg);
                    s.discard_resolved_nttp_exprs(&[x]);
                    out.push(res?);
                }
                Some(TemplateArg::pack(s.ast.types.arg_list(&out)))
            } else {
                let res =
                    s.check_template_arg(c, depth, p, a, at, prior).ok().map(|checked| checked.arg);
                s.discard_resolved_nttp_exprs(&[a]);
                res
            }
        })?;
        if dep_nttp {
            self.link_partial_concept_nttp_type(caller, c, p, prior, unkeyed_type);
        }
        let st = if a.is_none() { Ok(()) } else { st };
        Some((a, st))
    }

    fn link_partial_concept_nttp_type(
        &mut self,
        caller: Option<crate::written_keys::KeyScopeId>,
        c: DeclId,
        p: DeclId,
        prior: &[TemplateArg],
        unkeyed_type: &mut bool,
    ) {
        use kiln_ast::written_refs::{SubstDelegation, WrittenRefs};

        if !self.ast.written_refs.subst_keys_on() {
            return;
        }
        let source = WrittenRefs::subst_written_decl(&self.ast, p);
        let prior_list = self.ast.types.arg_list(prior);
        let d = SubstDelegation {
            kind: SubstKind::NttpType,
            template: self.ast.first(c),
            args: self.ast.types.canonical_args(prior_list),
            extra: source.raw(),
        };
        if self.ast.written_refs.is_delegation_linked(&self.ast, d) {
            if let Some(scope) = caller {
                self.key_scope_delegate_to(scope, d.kind, d.template, d.args, d.extra);
            }
        } else {
            *unkeyed_type = true;
        }
    }

    /// The written arguments `group` of one parameter of a concept-id in
    /// [`Self::sat_concept_id_partial`], substituted with `levels`: one
    /// argument, or (`pack`) the trailing pack's group as one pack
    /// argument (a group written as a single pack stays that pack). Its
    /// dependent names are their occurrences from `after` on, which then
    /// moves past the ones it used (spec/sema-templates.md §5.8).
    fn subst_concept_arg_group(
        &mut self,
        entity: DeclId,
        levels: &MultiLevelArgs,
        (at, after): (Loc, &mut Loc),
        group: &[TemplateArg],
        pack: bool,
    ) -> Option<SubstOutcome<TemplateArg>> {
        let list = self.ast.types.arg_list(group);
        let scope = crate::templ::written::WrittenScope {
            bound: *after,
            ..crate::templ::written::WrittenScope::after(at)
        };
        let mut mark = None;
        let r = self.constraint_subst(entity, levels, at, |sub| {
            sub.with_written_scope(scope, |s| {
                let l = s.args(list, at).ok();
                mark = s.written_mark();
                l
            })
        });
        if let Some(m) = mark {
            *after = (*after).max(m.with_offset(1));
        }
        r.map(|(l, st)| {
            let l = l.and_then(|l| {
                let xs = self.ast.types.args(l);
                if pack {
                    match (group, xs) {
                        ([g], [x])
                            if matches!(g.view(), ArgView::Pack(_))
                                && matches!(x.view(), ArgView::Pack(_)) =>
                        {
                            Some(*x)
                        }
                        _ => Some(TemplateArg::pack(l)),
                    }
                } else {
                    (xs.len() == 1).then(|| xs[0])
                }
            });
            (l, st)
        })
    }

    /// Runs `f` on a [`Substituter`] for the constraints of `entity`
    /// under `levels`, in a SFINAE frame (the setup an atom's substitution
    /// needs: the function parameters and `this` a trailing
    /// requires-clause may name, the specialization's context pairs, the
    /// lookup context and access of the template).
    fn constraint_subst<R>(
        &mut self,
        entity: DeclId,
        levels: &MultiLevelArgs,
        loc: Loc,
        f: impl FnOnce(&mut Substituter<'_, '_, '_>) -> Option<R>,
    ) -> Option<SubstOutcome<R>> {
        let (params_of, this_ty) = self.constraint_function_scope(entity);
        let pairs = self.constraint_context_pairs(entity);
        if let Some(t) = this_ty {
            self.nsdmi_this.push((entity, t));
        }
        let access =
            self.inst.concepts.partial_access.filter(|&(p, _)| p == entity).map(|(_, c)| c);
        let lambdas: Vec<_> = self
            .constraint_lambda_captures(entity)
            .into_iter()
            .flat_map(|(p, n)| [p, n])
            .filter_map(|f| self.lambda_of_call_op(f))
            .collect();
        let pushed = lambdas.len();
        self.inst.concepts.lambda_constraint.extend(lambdas);
        // A nested requirement's atoms checked one by one name the
        // requires-expression's substituted parameters.
        let nested: Vec<(DeclId, crate::templ::subst::DeclOrPack)> = self
            .inst
            .concepts
            .nested_locals
            .last()
            .filter(|&&(b, _)| b == entity)
            .map(|(_, l)| l.clone())
            .unwrap_or_default();
        let run = |s: &mut Self| {
            let saved = s.access_ctx;
            s.access_ctx = access.or(saved);
            let r = s.in_sfinae(FrameKind::ConstraintSubstitution, entity, None, loc, |s| {
                let captured = s.open_fn_constraint_locals(entity);
                let mut sub = Substituter::new(s, levels);
                sub.map_contexts(&pairs);
                if let Some(captured) = captured {
                    sub.locals.extend(captured);
                }
                if let Some(f) = params_of {
                    sub.seed_function_params(f).ok()?;
                }
                sub.seed_init_captures(entity);
                sub.seed_enclosing_params(entity);
                sub.locals.extend(nested.iter().copied());
                f(&mut sub)
            });
            s.access_ctx = saved;
            r
        };
        // The names of a concept or a namespace-scope template's
        // constraints are looked up again from where they were written,
        // not from where satisfaction is checked ([temp.point]/1,
        // [temp.dep.candidate]): `swap(a, b)` in libc++'s
        // `ranges::__swap` concepts must find the deleted poison pill, not
        // `std::swap`, when checked from namespace `std`. A function's are
        // looked up there too, but from the function itself (its access).
        let r = match self.ast.decls.get(entity).ctx() {
            Some(c)
                if this_ty.is_none() && self.kind_of(c) == kiln_ast::decl::DeclKind::Namespace =>
            {
                self.in_inst_context(self.constrained_function(entity).unwrap_or(c), run)
            }
            _ => run(self),
        };
        let kept = self.inst.concepts.lambda_constraint.len() - pushed;
        self.inst.concepts.lambda_constraint.truncate(kept);
        if this_ty.is_some() {
            self.nsdmi_this.pop();
        }
        r
    }

    /// True if substituting `levels` leaves template parameters behind: a
    /// retained level or a dependent argument.
    pub(crate) fn levels_dependent(&self, levels: &MultiLevelArgs) -> bool {
        levels.levels.iter().any(|l| {
            l.mode == LevelMode::Retain
                || self.ast.types.args(l.args).iter().any(|&a| {
                    self.ast.types.arg_flags(a).intersects(
                        TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::INSTANTIATION_DEPENDENT,
                    )
                })
        })
    }

    /// The records of a `&&` / `||` chain left in a substituted atom
    /// (`false_atom_records`).
    fn logical_chain_records(&mut self, inner: ExprId) -> Vec<SatRecord> {
        // Clang recurses into both sides of a false `&&` (into the
        // right one only when the left is true) and of a false
        // `||`: every false operand of the chain, in order. The
        // chain of one operator is walked iteratively (a fold
        // over a long pack nests deeply).
        let op = self.ast.exprs.binary_op(inner);
        let mut leaves = Vec::new();
        let mut stack = vec![inner];
        while let Some(e) = stack.pop() {
            let e = self.ignore_paren_imp_casts(e);
            if self.ast.exprs.get(e).kind() == ExprKind::BinaryOperator
                && self.ast.exprs.binary_op(e) == op
            {
                let [l, r] = self.ast.exprs.operands(e);
                stack.push(r);
                stack.push(l);
            } else {
                leaves.push(e);
            }
        }
        let mut recs = Vec::new();
        for e in leaves {
            // clang `EvaluateKnownConstInt`: manifestly
            // constant-evaluated, as the constraint was (WP-1943).
            if op == BinaryOp::LOr || self.fold_int_manifest(e).is_none_or(|v| v == 0) {
                recs.extend(self.false_atom_records(e));
            }
        }
        recs
    }

    /// The notes explaining why the (substituted, non-dependent) atomic
    /// constraint `x` evaluated to false (§8.7).
    pub(crate) fn false_atom_records(&mut self, x: ExprId) -> Vec<SatRecord> {
        let inner = self.ignore_paren_imp_casts(x);
        let n = *self.ast.exprs.get(inner);
        let at = self.begin_loc(inner);
        match n.kind() {
            ExprKind::ConceptSpecializationExpr => {
                let nested = self.inst.concepts.expr_sat.get(&inner).copied();
                let c = DeclId::from_raw(n.a());
                let written = ArgListId::from_raw(n.b());
                if let (Some(c), Some(w)) = (c, written) {
                    let args = self.ast.types.args(w).to_vec();
                    if let [a] = args[..]
                        && !matches!(a.view(), ArgView::Pack(_))
                    {
                        return vec![SatRecord {
                            id: DiagId::note_single_arg_concept_false,
                            loc: self.eloc(inner),
                            select: true,
                            // clang 19 quotes a type argument, not a
                            // value; clang 22 quotes both.
                            args: vec![
                                // A type is quoted with its `aka` (`'decltype(1)'
                                // (aka 'int')`, [temp.param]/5).
                                if let ArgView::Type(t) = a.view() {
                                    self.ty_arg(t)
                                } else if self.clang_compat >= 22
                                    || matches!(
                                        a.view(),
                                        ArgView::Type(_)
                                            | ArgView::Template(_)
                                            | ArgView::TemplateExpansion { .. }
                                    )
                                {
                                    format!("'{}'", self.arg_str(a))
                                } else {
                                    self.arg_str(a)
                                },
                                self.decl_name(c),
                            ],
                            nested,
                        }];
                    }
                }
                vec![SatRecord {
                    id: DiagId::note_atomic_constraint_false,
                    loc: self.eloc(inner),
                    select: true,
                    args: vec![self.expr_text(inner)],
                    nested,
                }]
            }
            ExprKind::RequiresExpr => {
                if let Some(&id) = self.inst.concepts.expr_sat.get(&inner) {
                    let r = self.inst.concepts.sat(id).records.clone();
                    if !r.is_empty() {
                        return r;
                    }
                }
                vec![SatRecord {
                    id: DiagId::note_atomic_constraint_false,
                    loc: at,
                    select: true,
                    args: vec![self.expr_text(inner)],
                    nested: None,
                }]
            }
            // A `&&` or `||` left in the substituted atom (an expanded fold
            // over a pack the normal form does not split, such as an
            // enclosing template's): the operands that made it false, as
            // clang's `diagnoseWellFormedUnsatisfiedConstraintExpr` ("and"
            // after the first).
            ExprKind::BinaryOperator
                if matches!(self.ast.exprs.binary_op(inner), BinaryOp::LAnd | BinaryOp::LOr) =>
            {
                self.logical_chain_records(inner)
            }
            _ => {
                if let Some((op, l, r)) = self.comparison_parts(inner)
                    && matches!(op, "<" | ">" | "<=" | ">=" | "==" | "!=")
                    && self.ast.types.is_integral(self.ety(l))
                    && self.ast.types.is_integral(self.ety(r))
                    // clang `EvaluateAsInt(InConstantContext=true)`, as
                    // the constraint was evaluated (WP-1943).
                    && let (Some(lv), Some(rv)) =
                        (self.fold_int_manifest(l), self.fold_int_manifest(r))
                {
                    return vec![SatRecord {
                        id: DiagId::note_atomic_constraint_false_elaborated,
                        loc: at,
                        select: true,
                        args: vec![
                            self.expr_text(inner),
                            lv.to_string(),
                            op.to_string(),
                            rv.to_string(),
                        ],
                        nested: None,
                    }];
                }
                let mut recs = vec![SatRecord {
                    id: DiagId::note_atomic_constraint_false,
                    loc: at,
                    select: true,
                    args: vec![self.expr_text(inner)],
                    nested: None,
                }];
                recs.extend(self.trait_explanation(inner, at));
                recs
            }
        }
    }

    /// `e` as source text (clang's `printPretty`, canonical types).
    pub(crate) fn expr_text(&self, e: ExprId) -> String {
        let n = *self.ast.exprs.get(e);
        if n.kind() == ExprKind::ConceptSpecializationExpr
            && let (Some(c), Some(l)) = (DeclId::from_raw(n.a()), ArgListId::from_raw(n.b()))
        {
            let args: Vec<String> =
                self.ast.types.args(l).iter().map(|&a| self.arg_str(a)).collect();
            return format!("{}<{}>", self.decl_name(c), args.join(", "));
        }
        let mut s = String::new();
        kiln_ast::types::TypeNames::write_expr(
            &kiln_ast::dump::AstNames::new(&self.ast).canonical_expr_types(),
            e,
            &mut s,
        );
        s
    }

    /// `e` as written (clang's `printPretty` with the default policy,
    /// as an expression requirement's substitution failure prints it).
    pub(crate) fn expr_text_as_written(&self, e: ExprId) -> String {
        let mut s = String::new();
        kiln_ast::types::TypeNames::write_expr(
            &kiln_ast::dump::AstNames::new(&self.ast),
            e,
            &mut s,
        );
        s
    }

    /// The notes of satisfaction `id`, as a chain starting "because".
    pub(crate) fn sat_notes(&self, id: SatId) -> Vec<Diag> {
        let mut out = Vec::new();
        self.render_records(&self.inst.concepts.sat(id).records, &mut out, 0);
        out
    }

    /// The notes of `recs`, as a chain starting "because".
    pub(crate) fn render_records(&self, recs: &[SatRecord], out: &mut Vec<Diag>, depth: u32) {
        if depth > MAX_NOTE_DEPTH {
            return;
        }
        for (i, r) in recs.iter().enumerate() {
            let mut d = self.diag(r.id, r.loc);
            if r.select {
                d = d.arg(u32::from(i == 0));
            }
            for a in &r.args {
                d = d.arg(a);
            }
            out.push(d);
            if let Some(n) = r.nested {
                self.render_records(&self.inst.concepts.sat(n).records, out, depth + 1);
            }
        }
    }

    /// `d` with the notes of satisfaction `id` attached.
    pub(crate) fn with_sat_notes(&self, mut d: Diag, id: SatId) -> Diag {
        for n in self.sat_notes(id) {
            d = d.with_note(n);
        }
        d
    }

    /// Whether the concept was declared and its definition is still
    /// being parsed (Clang 22's `CheckConceptUseInDefinition`).
    pub(crate) fn concept_definition_pending(&self, concept: DeclId) -> bool {
        self.ast.template_info(self.ast.first(concept)).is_some_and(|i| i.constraint.is_none())
    }

    /// Diagnoses the reference to a concept from its own definition.
    pub(crate) fn diagnose_concept_self_reference(&self, concept: DeclId, loc: Loc) {
        let note = self.diag(DiagId::note_declared_at, self.decl_loc(self.ast.first(concept)));
        self.emit(self.diag(DiagId::sema_concept_self_reference, loc).with_note(note));
    }

    /// Forms the concept-id `c<written>`: a non-dependent one is checked
    /// now ([temp.names]/9), its satisfaction recorded on the expression.
    pub(crate) fn build_concept_id(
        &mut self,
        c: DeclId,
        written: ArgListId,
        arg_locs: &[Loc],
        loc: Loc,
    ) -> Result<ExprId, ()> {
        let (e, args) = self.form_concept_id(c, written, arg_locs, loc)?;
        Ok(self.finish_concept_id(c, e, args, loc))
    }

    /// Forms a concept-id and returns the converted arguments if it is
    /// ready for satisfaction. A compound requirement traps failures of
    /// substitution and argument conversion before checking satisfaction.
    pub(super) fn form_concept_id(
        &mut self,
        c: DeclId,
        written: ArgListId,
        arg_locs: &[Loc],
        loc: Loc,
    ) -> Result<(ExprId, Option<ArgListId>), ()> {
        let c = self.ast.first(c);
        let in_definition = self.concept_definition_pending(c);
        // [basic.link]/14: a concept-name names its concept (a TU-local
        // one in a module interface, WP-1845).
        if !in_definition {
            self.module_note_use(c, loc);
            // A concept-name reads the concept's definition (spec/ast.md
            // §18.14.11, WP-5062).
            self.probe_named_extent(c);
        }
        let args: Vec<TemplateArg> = self.ast.types.args(written).to_vec();
        // Dependent, not merely instantiation-dependent, arguments defer
        // the check (clang `anyDependentTemplateArguments`): `C<TC<N>>`
        // with `N` a constant local of a function template is checked at
        // the definition (spec/sema-templates.md §5.3).
        let dep = self.ast.types.arg_list_flags(written).intersects(TypeFlags::DEPENDENT)
            || args.iter().any(|&a| self.is_pack_expansion_arg(a));
        let converted = if dep {
            // Checked against the parameters even so (clang
            // `CheckTemplateArgumentList`; spec/sema-templates.md §3.2).
            self.check_dependent_template_args_at(c, &args, arg_locs, loc)?;
            None
        } else {
            Some(self.check_template_args(c, &args, arg_locs, loc)?)
        };
        // A concept cannot name itself while its constraint is being
        // parsed. Clang checks the template arguments before this.
        if in_definition {
            self.diagnose_concept_self_reference(c, loc);
            self.discard_resolved_nttp_exprs(&args);
            return Ok((self.act_on_error_expr(&[], loc), None));
        }
        let Some(conv) = converted else {
            let e = self.builder().concept_spec_expr(c, written, QualType::BOOL, loc);
            return Ok((e, None));
        };
        // A concept whose definition was diagnosed (a non-`bool` atom) is
        // invalid: naming it is an error expression, already diagnosed
        // (clang's invalid `ConceptDecl`).
        if self
            .ast
            .template_info(c)
            .and_then(|i| i.constraint)
            .is_some_and(|x| self.has_errors_in(x))
        {
            self.discard_resolved_nttp_exprs(&args);
            return Ok((self.act_on_error_expr(&[], loc), None));
        }
        let written = self.resolved_written_arg_list(&args);
        let e = self.builder().concept_spec_expr(c, written, QualType::BOOL, loc);
        Ok((e, Some(conv.sugared)))
    }

    /// Checks a formed concept-id once its arguments are non-dependent.
    pub(super) fn finish_concept_id(
        &mut self,
        c: DeclId,
        e: ExprId,
        args: Option<ArgListId>,
        loc: Loc,
    ) -> ExprId {
        let Some(args) = args else { return e };
        let first = self.ast.first(c);
        let conv = self.templ.conv_done.filter(|x| x.template == first && x.args == args);
        // Satisfaction depends on the canonical arguments only: sugar
        // naming a function template's block-scope constants
        // (instantiation-dependent, not dependent) is dropped, so the
        // atoms see concrete arguments ([temp.constr.atomic]/3).
        let args = self.settle_inst_sugar(args);
        let sp = conv
            .and_then(|x| Self::sat_spelling_of(args, x.written, x.formed, SpellingRest::Default));
        let sat = self.with_sat_spelling(sp, |s| s.check_concept(c, args, loc));
        let ok = self.sat_ok(sat);
        let _ = self.ast.exprs.set_satisfied(e, ok);
        self.inst.concepts.expr_sat.insert(e, sat);
        e
    }
}

impl Substituter<'_, '_, '_> {
    /// Substitutes into concept-id `e` and checks it once non-dependent.
    pub(crate) fn concept_id_expr(&mut self, e: ExprId, loc: Loc) -> SubstResult<ExprId> {
        let n = *self.sema.ast.exprs.get(e);
        let (Some(c), Some(l)) = (DeclId::from_raw(n.a()), ArgListId::from_raw(n.b())) else {
            return Err(SubstFail);
        };
        // `C<args>` with `C` a concept template parameter (P2841R7).
        if let Some(r) = self.ttp_template_id(e, c, loc) {
            return r;
        }
        let (nl, spellings) = if let Some(&written) = self.sema.ast.templates.expr_targs.get(e) {
            self.concept_args_with_spellings(l, written, loc)?
        } else {
            (self.args(l, loc)?, Vec::new())
        };
        let at = self.sema.ast.exprs.get(e).loc();
        let r = self.sema.build_concept_id(c, nl, &[], at).map_err(|()| SubstFail)?;
        if !spellings.is_empty()
            && let Some(checked) = self.sema.ast.exprs.concept_spec_args(r)
        {
            let mut args = self.sema.ast.types.args(checked).to_vec();
            for (arg, spelling) in args.iter_mut().zip(spellings) {
                if let Some(ty) = spelling {
                    *arg = TemplateArg::ty(ty);
                }
            }
            let written = self.sema.ast.types.arg_list(&args);
            let _ = self.sema.ast.templates.expr_targs.insert(r, written);
        }
        // The written qualifier stays with the concept-id (it prints in
        // a failed `static_assert`'s requirement).
        if let Some(&q) = self.sema.ast.templates.expr_nns.get(e) {
            let q = self.nns(q, loc)?;
            self.sema.set_template_id_qualifier(r, q);
        }
        Ok(r)
    }

    /// Substitute both views of a concept-id whose injected class names
    /// serve as template template arguments. The converted template is
    /// checked for satisfaction. Its substituted type spelling is used
    /// by the mangler. Track the positions as other arguments expand.
    fn concept_args_with_spellings(
        &mut self,
        converted: ArgListId,
        written: ArgListId,
        loc: Loc,
    ) -> SubstResult<(ArgListId, Vec<Option<QualType>>)> {
        let count = self.sema.ast.types.args(converted).len();
        let mut args = Vec::with_capacity(count);
        let mut spellings = Vec::with_capacity(count);
        for i in 0..count {
            let a = self.sema.ast.types.args(converted)[i];
            if let Some(elements) = self.expand_arg(a, loc)? {
                args.extend(elements);
                spellings.resize(args.len(), None);
                continue;
            }
            let spelling = match self.sema.ast.types.args(written).get(i).map(TemplateArg::view) {
                Some(ArgView::Type(ty)) if matches!(a.view(), ArgView::Template(_)) => {
                    Some(self.ty(ty, loc)?)
                }
                _ => None,
            };
            args.push(self.template_arg(a, loc)?);
            spellings.push(spelling);
        }
        Ok((self.sema.ast.types.arg_list(&args), spellings))
    }
}
