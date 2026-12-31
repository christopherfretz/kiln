//! The single writer of `DeclFlags::USED` and the odr-use records
//! (spec/sema.md §5.2 "Odr-use records (WP-5133)"; the query is
//! `Ast::odr_use`, spec/ast.md §29.6).

use kiln_ast::decl::{DeclFlags, VarStorage};
use kiln_ast::expr::{CastKind, ExprKind};
use kiln_ast::odr_uses::{self, OdrUseKind};
use kiln_ast::{DeclId, ExprId};
use kiln_diag::DiagId;
use kiln_source::Loc;

use crate::Sema;

impl Sema<'_, '_> {
    /// Marks `d` used: sets `DeclFlags::USED` on its first declaration
    /// (clang's `markUsed`) and, while recording, records the use with
    /// its location and kind (spec/sema.md §5.2, the table of mark sites).
    /// A mark with no location of its own is located at the entity.
    pub(crate) fn mark_used_as(&mut self, d: DeclId, loc: Option<Loc>, kind: OdrUseKind) {
        let f = self.ast.first(d);
        self.mark_used_on(f, loc, kind);
    }

    /// The only writer of `DeclFlags::USED` (lint V3, `xtask` `odr_use_lint`):
    /// sets it on `target` itself. [`Sema::mark_used_as`] passes the first
    /// declaration; an image's replay of the flags it carries passes the
    /// declaration the image marked (`bmi_image::image_flags`). Nothing uses
    /// a retired variable (spec/ast.md §5.1): a use of the default argument
    /// or default member initializer it was made for marks it again.
    pub(crate) fn mark_used_on(&mut self, target: DeclId, loc: Option<Loc>, kind: OdrUseKind) {
        if self.ast.decls.var_is_retired(target) {
            return;
        }
        // Any mark after publication invalidates the proof, even when the
        // caller will never request object code.
        if self.ast.templates.has_skipped_checks()
            && let Some((_, check)) = self.ast.templates.skipped_for(self.ast.first(target))
        {
            let note =
                self.diag(DiagId::note_instantiation_required_here, check.request).arg(0_u32);
            let error = self
                .diag(DiagId::sema_sizeof_incomplete, check.at)
                .arg("sizeof")
                .arg(check.ty.clone())
                .with_note(note);
            // This check belongs to the completed unit, outside any
            // substitution or speculative diagnostic capture.
            error.emit(self.diags);
        }
        self.ast.decls.set_flags(target, DeclFlags::USED);
        if self.ast.odr_uses.is_on() {
            let f = self.ast.first(target);
            self.note_odr_use(f, loc, kind);
        }
    }

    /// Runs `f`, which builds a use the source does not write (a
    /// range-based `for`'s functions, a structured binding's `get`, the
    /// coroutine protocol, a conversion function or literal operator
    /// call): the names it resolves at this instantiation depth are
    /// recorded `Implicit` (spec/ast.md §29.6.4). An instantiation `f`
    /// runs is deeper, so its own names stay `Named`.
    pub(crate) fn odr_implicit<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved = self.odr_implicit_at.replace(self.inst.stack.len());
        let r = f(self);
        self.odr_implicit_at = saved;
        r
    }

    /// Whether what is built now is a use the source does not write
    /// ([`Sema::odr_implicit`] at this depth: an instantiation it causes
    /// is written in its template): a call built now names no written
    /// callee (spec/diag.md §10.6).
    pub(crate) fn in_unwritten_use(&self) -> bool {
        self.odr_implicit_at == Some(self.inst.stack.len())
    }

    /// The kind of a record for a name resolved now: `Implicit` inside
    /// [`Sema::odr_implicit`] at its depth, else `Named`.
    pub(crate) fn odr_name_kind(&self) -> OdrUseKind {
        if self.in_unwritten_use() { OdrUseKind::Implicit } else { OdrUseKind::Named }
    }

    /// The holder of a record made now (spec/ast.md §29.6.3): the
    /// function whose body, mem-initializers or default arguments are
    /// being analysed (a lambda's call operator, an implicitly defined
    /// member), else the variable or static data member whose
    /// initializer is.
    fn odr_holder(&self) -> Option<DeclId> {
        self.odr_holder_fn
            .or_else(|| self.func.as_ref().map(|s| s.decl))
            .or(self.depr_init)
            .or(self.member_depr_init)
    }

    /// Records a mark of `f`, a first declaration, without touching
    /// `USED`: the record of [`Sema::mark_used_on`], and the record-only
    /// sites (`Recursive`). An odr kind on a specialization, on a member
    /// of one, on a local of an instantiated function or on a member of a
    /// rebuilt closure is also recorded as `ViaSpecialization` on each
    /// templated entity of its chain (`odr_uses::pattern_chain`).
    #[cold]
    pub(crate) fn note_odr_use(&mut self, f: DeclId, loc: Option<Loc>, kind: OdrUseKind) {
        if !odr_uses::is_entity(&self.ast, f) {
            return;
        }
        #[cfg(feature = "odr-verify-mutation")]
        if self.odr_mutation_drops(f) {
            return;
        }
        let loc = loc.unwrap_or_else(|| self.ast.decls.get(f).loc());
        if kind.is_odr()
            && let Some(field) = self.odr_dmi_field()
        {
            // Made directly in a default member initializer: it counts
            // once an initialization consumes the initializer
            // (spec/sema.md §5.2 "Default member initializers").
            self.ast.odr_uses.note_dmi(field, f, loc, kind);
            return;
        }
        let holder = (kind != OdrUseKind::DefaultMemberInit).then(|| self.odr_holder()).flatten();
        self.ast.odr_uses.note(f, loc, holder, None, kind);
        if !kind.is_odr() {
            return;
        }
        for p in odr_uses::pattern_chain(&self.ast, f) {
            self.ast.odr_uses.note(p, loc, holder, None, OdrUseKind::ViaSpecialization);
        }
    }

    /// The mutation of the verifier's test (feature
    /// `odr-verify-mutation`, which only `kiln_parse`'s and `kiln_codegen`'s
    /// tests enable): an entity named `odr_verify_dropped_mark` loses
    /// every record, as if its mark site were missing, and
    /// `KILN_VERIFY_ODR_USES` must report it (spec/ast.md §29.6.10).
    #[cfg(feature = "odr-verify-mutation")]
    fn odr_mutation_drops(&self, f: DeclId) -> bool {
        self.ast
            .decls
            .get(f)
            .name()
            .as_ident()
            .is_some_and(|s| self.ast.symbols().as_str(s) == "odr_verify_dropped_mark")
    }

    /// Whether `d` is named `name`: the other mutations of the verifier's
    /// test. A function named `odr_verify_dropped_unit` records no
    /// instantiated unit, so the pattern witnesses its definition holds
    /// give nothing (D3), as if [`Sema::note_odr_instantiated`] missed it;
    /// a block-scope declaration named `odr_verify_dropped_edge` gets no
    /// declared-from edge ([`Sema::note_odr_local_link`]). V1 must report
    /// each.
    #[cfg(feature = "odr-verify-mutation")]
    fn odr_mutation_named(&self, d: DeclId, name: &str) -> bool {
        self.ast
            .decls
            .get(d)
            .name()
            .as_ident()
            .is_some_and(|s| self.ast.symbols().as_str(s) == name)
    }

    /// The odr-use check over the definitions of the unit (V1 of
    /// `KILN_VERIFY_ODR_USES`, spec/ast.md §29.6.10): each entity that a
    /// definition odr-uses while the query answers `NotUsed` is an error
    /// `drv_verify_odr_uses` naming the entity, how the node carries it
    /// and the definition. Skipped when the unit has errors (the query
    /// answers `Unknown(invalid-unit)` then).
    pub fn report_odr_use_faults(&self) {
        if !self.ast.odr_uses.is_on() || self.diags.error_count() > 0 {
            return;
        }
        let faults = kiln_abi::odr_verify::verify_definitions(&self.ast);
        if faults.is_empty() {
            return;
        }
        let names = kiln_ast::dump::AstNames::for_keys(&self.ast, self.diags.sm());
        for f in faults {
            let what = if f.site == kiln_abi::odr_verify::OdrSite::Unlinked {
                "has no declared-from edge"
            } else {
                "answers not-used"
            };
            let msg = format!(
                "V1: {:?} ({}) in the definition of {:?} {what}",
                names.decl_key(f.entity),
                f.site.name(),
                names.decl_key(f.holder)
            );
            self.diag(DiagId::drv_verify_odr_uses, f.loc).arg(msg).emit(self.diags);
        }
    }

    /// The field whose default member initializer is being analysed,
    /// when a mark made now is made directly in it: not in the body of a
    /// lambda written there and not in an instantiation it triggers.
    pub(crate) fn odr_dmi_field(&self) -> Option<DeclId> {
        let &(field, func, depth, _) = self.odr_dmi.last()?;
        (self.func.as_ref().map(|s| s.decl) == func && self.inst.stack.len() == depth)
            .then_some(field)
    }

    /// Starts the default member initializer of `field` (while
    /// recording): its direct marks are kept per field.
    pub(crate) fn begin_odr_dmi(&mut self, field: DeclId) {
        if self.ast.odr_uses.is_on() {
            let f = self.ast.first(field);
            let func = self.func.as_ref().map(|s| s.decl);
            let marks = self.ast.odr_uses.dmi_marks();
            self.odr_dmi.push((f, func, self.inst.stack.len(), marks));
        }
    }

    /// Ends the default member initializer of `field`. At the end of an
    /// outermost one the marks of the variables retired in it go.
    pub(crate) fn end_odr_dmi(&mut self, field: DeclId) {
        let f = self.ast.first(field);
        let Some(&(x, .., marks)) = self.odr_dmi.last() else { return };
        if x != f {
            return;
        }
        self.odr_dmi.pop();
        if self.odr_dmi.is_empty() {
            let decls = &self.ast.decls;
            self.ast.odr_uses.forget_dmi_marks(marks, |d| decls.var_is_retired(d));
        }
    }

    /// An initialization consumes the default member initializer of
    /// `field` (`Builder::default_init`).
    pub(crate) fn note_odr_dmi_consumed(&mut self, field: DeclId) {
        if self.ast.odr_uses.is_on() {
            let f = self.ast.first(field);
            self.ast.odr_uses.note_dmi_consumed(f);
        }
    }

    /// Records that the block-scope declaration `inst` of an instantiation
    /// was declared from the template definition's declaration `pattern`
    /// (the substituter's map of locals), for D3 and the roll-up
    /// (`OdrUses::note_decl_edge`, spec/ast.md §29.6.5). The edge is
    /// between the entities, whatever they are: the instantiation's own
    /// (a block-scope variable definition) or one with linkage that the
    /// declaration redeclares (an `extern` variable, a function), which
    /// several templates may declare. No edge when both declarations
    /// declare the same entity: a witness on it is its own.
    pub(crate) fn note_odr_local_link(&mut self, inst: DeclId, pattern: DeclId) {
        if !self.ast.odr_uses.is_on() || inst == pattern || !self.ast.is_function_local(inst) {
            return;
        }
        let (i, p) = (self.ast.first(inst), self.ast.first(pattern));
        if i == p || !odr_uses::is_entity(&self.ast, i) || !odr_uses::is_entity(&self.ast, p) {
            return;
        }
        #[cfg(feature = "odr-verify-mutation")]
        if self.odr_mutation_named(i, "odr_verify_dropped_edge") {
            return;
        }
        // Declared by this one declaration: a variable local to the
        // function, not redeclarable (no `extern`), with no link of its own.
        let own = self.ast.is_function_local(i)
            && self.ast.instantiated_from(i).is_none()
            && self.ast.decls.var(i).is_some_and(|v| v.spec.storage() != VarStorage::Extern);
        self.ast.odr_uses.note_decl_edge(i, p, own);
    }

    /// Records that the body of `f`, a function instantiated from a
    /// pattern, is being instantiated: the pattern witnesses whose unit
    /// is the end of its `instantiated_from` chain are held (D3).
    #[cold]
    pub(crate) fn note_odr_instantiated(&mut self, f: DeclId) {
        #[cfg(feature = "odr-verify-mutation")]
        if self.odr_mutation_named(f, "odr_verify_dropped_unit") {
            return;
        }
        let p = odr_uses::pattern_end(&self.ast, self.ast.first(f));
        self.ast.odr_uses.note_instantiated(p);
    }

    /// The holder and the instantiation unit of a pattern witness formed
    /// now. The unit is the outermost function enclosing the naming (a
    /// local class member or a closure's call operator counts with the
    /// function that contains it, whose instantiation instantiates it);
    /// `None` outside a function body: a template-head, class scope, a
    /// default argument, an initializer. A body of a lambda that is not
    /// generic, written there (or a local class in one), is outside a
    /// function body too: its call operator is instantiated with the
    /// enclosing initializer or argument, never as a function definition
    /// of its own, so no instantiated unit is recorded for it
    /// ([`Sema::note_odr_instantiated`]); the witness has no unit, and is
    /// used (`odr_closure_outside_body`).
    fn odr_pattern_context(&self) -> (Option<DeclId>, Option<DeclId>) {
        let holder = self.odr_holder();
        let mut unit = self.func.as_ref().map(|s| s.decl);
        if let Some(h) = unit {
            let mut c = self.ast.decls.get(h).ctx();
            for _ in 0..256 {
                let Some(x) = c else { break };
                if self.ast.decls.get(x).kind().is_function() {
                    unit = Some(x);
                }
                c = self.ast.decls.get(x).ctx();
            }
        }
        let unit = unit.filter(|&u| !odr_closure_outside_body(&self.ast, u));
        (holder, unit.map(|u| self.ast.first(u)))
    }

    /// Records a pattern witness: `d` is named at `loc` in a
    /// potentially-evaluated position of a template definition, outside a
    /// statement known to be discarded (spec/sema.md §5.2 "Pattern
    /// witnesses").
    ///
    /// `kind` is the kind the mark would have outside a template: an
    /// `Implicit` witness is remembered, so that an instantiation which
    /// keeps the expression marks the entity `Implicit` again
    /// (`OdrUses::is_implicit_site`).
    #[cold]
    pub(crate) fn note_odr_pattern(&mut self, d: DeclId, loc: Loc, kind: OdrUseKind) {
        let (holder, unit) = self.odr_pattern_context();
        self.note_odr_pattern_in(d, loc, kind, holder, unit);
    }

    fn note_odr_pattern_in(
        &mut self,
        d: DeclId,
        loc: Loc,
        kind: OdrUseKind,
        holder: Option<DeclId>,
        unit: Option<DeclId>,
    ) {
        let f = self.ast.first(d);
        if !odr_uses::is_entity(&self.ast, f) {
            return;
        }
        if kind == OdrUseKind::Implicit {
            self.ast.odr_uses.note_implicit_site(f, loc);
        }
        self.ast.odr_uses.note(f, loc, holder, unit, OdrUseKind::Pattern);
    }

    /// The kind of the mark of `d` at `loc` an instantiation makes again
    /// for a node it keeps from the template definition: `Implicit` when
    /// the definition's mark was ([`Sema::note_odr_pattern`]), else the
    /// kind of a name resolved now.
    pub(crate) fn odr_kept_kind(&self, d: DeclId, loc: Loc) -> OdrUseKind {
        if self.ast.odr_uses.is_on() && self.ast.odr_uses.is_implicit_site(self.ast.first(d), loc) {
            OdrUseKind::Implicit
        } else {
            self.odr_name_kind()
        }
    }

    /// A variable named by `e` at `loc` in a template definition: its
    /// pattern witness is decided at the end of the full-expression,
    /// where a constant that is only read leaves none ([basic.def.odr]/5,
    /// as for a full-expression outside a template). The witness is on
    /// the entity the variable declares, whatever its scope (D3); `kind`
    /// is as for [`Sema::note_odr_pattern`].
    #[cold]
    pub(crate) fn queue_odr_pattern_var(
        &mut self,
        e: ExprId,
        d: DeclId,
        loc: Loc,
        kind: OdrUseKind,
    ) {
        let (holder, unit) = self.odr_pattern_context();
        self.odr_pattern_vars.push(PatternVar { e, d, loc, holder, unit, kind });
    }

    /// Records the witness of a queued variable ([`Sema::queue_odr_pattern_var`]).
    fn note_odr_pattern_var(&mut self, q: PatternVar) {
        self.note_odr_pattern_in(q.d, q.loc, q.kind, q.holder, q.unit);
    }

    /// A value-dependent template argument can have a known standard
    /// lvalue-to-rvalue conversion before its converted node is built.
    /// Decide reads of local constexpr objects from a tracked templated
    /// body when substitution builds the converted full-expression.
    pub(crate) fn defer_nttp_pattern_reads(&mut self, operand: ExprId) {
        // A trial conversion can lose to a candidate that binds the
        // same argument by reference.
        if self.odr_pattern_vars.is_empty() || self.inst.stack.is_sfinae() {
            return;
        }
        let mut reads = Vec::new();
        self.l2r_potential_results(operand, &mut reads);
        let ast = &self.ast;
        self.odr_pattern_vars.retain(|q| {
            !(reads.contains(&q.e)
                && q.unit.is_some_and(|u| {
                    ast.decls.get(u).has(DeclFlags::DEPENDENT_CTX)
                        || ast.described_template(u).is_some()
                })
                && ast.is_function_local(q.d)
                && ast.decls.var(q.d).is_some_and(|v| v.spec.is_constexpr()))
        });
    }

    /// Decides the queued variable pattern witnesses at the end of
    /// full-expression `full`: a reference usable in constant
    /// expressions, or a constant usable in constant expressions that is
    /// a potential result of an lvalue-to-rvalue conversion in `full`,
    /// leaves no witness. Every other one, and one queued in an enclosing
    /// full-expression, is recorded (fail-closed).
    #[cold]
    pub(crate) fn decide_odr_pattern_vars(&mut self, full: ExprId) {
        let queued = std::mem::take(&mut self.odr_pattern_vars);
        let mut constant = Vec::new();
        let mut stack = vec![full];
        let mut seen = 0usize;
        while let Some(x) = stack.pop() {
            seen += 1;
            if seen > 1_000_000 {
                constant.clear();
                break;
            }
            let n = *self.ast.exprs.get(x);
            if n.kind() == ExprKind::ImplicitCastExpr
                && self.ast.exprs.cast_kind(x) == CastKind::LValueToRValue
            {
                self.l2r_potential_results(self.ast.exprs.operand(x), &mut constant);
            }
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
        for q in queued {
            let is_ref =
                self.ast.decls.get(q.d).ty().is_some_and(|t| self.ast.types.is_reference(t));
            if (is_ref || constant.contains(&q.e)) && self.usable_in_constant_expressions(q.d) {
                continue;
            }
            self.note_odr_pattern_var(q);
        }
    }

    /// Forgets the odr-use records of `vars`, local variables sema retires;
    /// [`Sema::end_odr_dmi`] forgets the marks in a default member
    /// initializer.
    /// None waits as a pattern witness ([`Sema::queue_odr_pattern_var`]): a
    /// template definition expands no statement and builds no such body.
    pub(crate) fn forget_odr_uses(&mut self, vars: &[DeclId]) {
        if self.ast.odr_uses.is_on() {
            for &v in vars {
                self.ast.odr_uses.forget(v);
            }
        }
    }

    /// Forgets the uses of `vars` queued for the end of the full-expression:
    /// an expression built to count an expansion statement's elements is no
    /// full-expression, so the uses in it are queued until the next one.
    pub(crate) fn forget_queued_odr_uses(&mut self, vars: &[DeclId]) {
        if self.pending_odr.is_empty() {
            return;
        }
        let vars: kiln_source::fx::FxHashSet<DeclId> = vars.iter().copied().collect();
        let exprs = &self.ast.exprs;
        let (implicit, at_build) = (&mut self.odr_implicit_refs, &mut self.ref_odr_at_build);
        self.pending_odr.retain(|&r| {
            let keep = !vars.contains(&exprs.decl(r));
            if !keep {
                implicit.remove(&r);
                at_build.remove(&r);
            }
            keep
        });
    }

    /// Records every variable pattern witness still queued (at the end
    /// of the unit): fail-closed.
    pub(crate) fn flush_odr_pattern_vars(&mut self) {
        for q in std::mem::take(&mut self.odr_pattern_vars) {
            self.note_odr_pattern_var(q);
        }
    }
}

/// Whether `u`, the outermost function enclosing a naming, is the call
/// operator of a lambda that is not generic: with no function around it,
/// the lambda is written outside a function body (a variable template's
/// initializer, a default member initializer, a default argument or
/// template argument), and its call operator's body is instantiated with
/// the expression that holds the lambda, not by a function definition
/// instantiation (spec/ast.md §29.6.5 D3).
fn odr_closure_outside_body(ast: &kiln_ast::Ast, u: DeclId) -> bool {
    ast.decls.get(u).ctx().is_some_and(|c| ast.closure_lambda(c).is_some())
        && ast.redecls_of(u).all(|r| ast.described_template(r).is_none())
}

/// A variable pattern witness waiting for the end of its full-expression
/// ([`Sema::queue_odr_pattern_var`]).
#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
pub(crate) struct PatternVar {
    e: ExprId,
    d: DeclId,
    loc: Loc,
    holder: Option<DeclId>,
    unit: Option<DeclId>,
    kind: OdrUseKind,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_ast::decl::{DeclKind, FnSpec};
    use kiln_ast::names::DeclName;
    use kiln_ast::templates::SkippedCheck;
    use kiln_ast::types::{ExcSpec, FuncInfo, TargetTypes, TypeContext};
    use kiln_ast::{Ast, DeclHead, QualType};
    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_source::SourceManager;
    use kiln_source::symbol::Interner;

    use super::*;

    #[test]
    fn a_mark_after_the_final_drain_requires_the_check() {
        let sm = SourceManager::new();
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let target = TargetTypes::default();
        let ast = Ast::new(Arc::new(Interner::new()), TypeContext::new(target.clone()));
        let mut sema = Sema::new(ast, &engine, target);
        let tu = sema.ast.tu;
        let ty = sema.ast.types.function(QualType::VOID, &[], FuncInfo::new(), ExcSpec::None);
        let [leaf, caller] = ["check", "caller"].map(|name| {
            let symbol = sema.ast.symbols().intern(name);
            sema.builder().function(
                DeclHead::new(tu, DeclName::ident(symbol), Loc::INVALID),
                DeclKind::Function,
                ty,
                FnSpec::new(),
                None,
            )
        });
        let check = SkippedCheck {
            at: Loc::INVALID,
            request: Loc::INVALID,
            ty: "'B'".into(),
            referrers: vec![caller],
        };
        sema.ast.templates.set_skipped_checks([(leaf, check)].into_iter().collect());
        sema.mark_used_as(caller, None, OdrUseKind::Implicit);
        let errors = sink.take();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].message, "invalid application of 'sizeof' to an incomplete type 'B'");
        assert!(sema.ast.decls.get(caller).has(DeclFlags::USED));
    }
}
