//! Token-less selections in the written-reference table (spec/ast.md §18.15,
//! WP-3706): compiler-initiated lookups and calls that have no written token
//! of their own (range-for iterator operations, structured bindings, implicit
//! conversions, `new`/`delete` allocators and destructors, coroutine awaiter
//! and promise hooks, and defaulted comparison bodies).
//!
//! Every entry point is guarded at the call site by `self.records_written_refs()`
//! (one branch when recording is off; zero allocations).

use std::sync::Arc;

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{BinaryOp, CastKind, ExprFlags, ExprKind, UnaryOp};
use kiln_ast::names::{DeclName, OverloadedOperator as OO};
use kiln_ast::oper_lookup::{OperCandidate, OperSetId};
use kiln_ast::written_refs::{
    AdlSetId, KnownDivergence, KnownDivergenceKind, REF_REVERSED, REF_REWRITTEN, ROUTES_COMPLETE,
    RefLookup, Route, RouteSetId, TOKEN_LESS_DEPENDENT, TokenLessCause, TokenLessRole,
    TokenLessSelection,
};
use kiln_ast::{DeclId, ExprId, StmtId};
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;
use crate::class::CmpOrdRoutes;
use crate::overload::oper::{OperForm, rewritten_of};
use crate::overload::{OvlOutcome, Rewrite};
use crate::written_candidates::CallLookup;

/// The operator whose lookups a token-less operator row of `role` records
/// (spec/ast.md §18.15, §18.16.7).
fn token_less_role_oper(role: TokenLessRole) -> Option<OO> {
    match role {
        TokenLessRole::RangeNe => Some(OO::ExclaimEqual),
        TokenLessRole::RangeInc => Some(OO::PlusPlus),
        TokenLessRole::RangeDeref => Some(OO::Star),
        TokenLessRole::OperatorCoAwait => Some(OO::Coawait),
        _ => None,
    }
}

/// True for implicit cast kinds that perform a value or type conversion
/// ([conv.prom], [conv.integral], [conv.fpprom], [conv.double], [conv.fpint],
/// [conv.bool], [conv.ptr], [conv.mem], derived-to-base, complex/vector/atomic
/// conversions), excluding lvalue-to-rvalue, no-op qualification, decays,
/// discard-to-void, and user-defined/constructor casts (which have their own
/// roles).
#[inline]
pub(crate) fn is_builtin_conversion_cast(ck: CastKind) -> bool {
    !matches!(
        ck,
        CastKind::Dependent
            | CastKind::NoOp
            | CastKind::LValueToRValue
            | CastKind::ArrayToPointerDecay
            | CastKind::FunctionToPointerDecay
            | CastKind::BuiltinFnToFnPtr
            | CastKind::ToVoid
            | CastKind::UserDefinedConversion
            | CastKind::ConstructorConversion
    )
}

/// Decision returned by `Sema::resolve_token_less_spec` before running any
/// ADL or provenance lookup.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenLessSpec {
    Skip,
    Pattern,
    Spec(DeclId),
}

impl TokenLessSpec {
    fn key(self) -> Option<DeclId> {
        match self {
            TokenLessSpec::Spec(s) => Some(s),
            TokenLessSpec::Pattern | TokenLessSpec::Skip => None,
        }
    }
}

impl Sema<'_, '_> {
    /// True while directly inside the compiler-synthesized body of an implicit
    /// special member, defaulted comparison, or inheriting constructor (not
    /// inside a deeper template instantiation such as `instantiate_nsdmi` or
    /// `instantiate_lazy_default`). Internal casts (`UncheckedDerivedToBase`,
    /// `BitCast` for `__builtin_memcpy`) and implicit subobject calls have no
    /// written tokens and must not inherit an unrelated caller's instantiation
    /// frame (spec/ast.md §18.15.2).
    fn in_implicit_special_def(&self) -> bool {
        let depth = self.inst.stack.len();
        self.synth.iter().any(|c| {
            c.inst_depth == depth
                && matches!(
                    c.kind,
                    crate::class::SynthKind::Special(_)
                        | crate::class::SynthKind::Comparison(_)
                        | crate::class::SynthKind::Inheriting
                )
        })
    }

    /// True if `(loc, role, index, entity)` was already recorded in the
    /// top-level pattern (`spec: None`) or in an enclosing specialization
    /// owning `spec` (for example, a generic lambda's body partially
    /// substituted during an outer function template instantiation, §18.15.3).
    fn has_enclosing_token_less(
        &self,
        spec: DeclId,
        loc: Loc,
        role: TokenLessRole,
        index: u32,
        entity: Option<DeclId>,
    ) -> bool {
        if self.ast.written_refs.has_token_less_key(None, loc, role, index, entity) {
            return true;
        }
        let mut cur = self
            .ast
            .decls
            .cold
            .closure_owner
            .get(spec)
            .copied()
            .or_else(|| self.ast.decls.get(spec).ctx());
        for _ in 0..16 {
            let Some(c) = cur else { break };
            let first = self.ast.first(c);
            if first != spec
                && self.ast.written_refs.has_token_less_key(Some(first), loc, role, index, entity)
            {
                return true;
            }
            cur = self
                .ast
                .decls
                .cold
                .closure_owner
                .get(c)
                .copied()
                .or_else(|| self.ast.decls.get(c).ctx());
        }
        false
    }

    /// Drops the per-specialization token-less rows recorded between raw
    /// marks `from` and `to` that a row recorded since shadows, as
    /// [`Self::has_enclosing_token_less`] would have skipped them had that
    /// row been there first. A declaration image's importer completes the
    /// unit's class specializations while it reads the records, before it
    /// appends the unit's own rows, the pattern's among them: a static
    /// data member of placeholder type has its section initializer
    /// instantiated then (`static constexpr auto k = sizeof(X) + 1;`,
    /// spec/modules.md §11.11, WP-5042, WP-5041); a replay records the
    /// pattern's rows first.
    pub(crate) fn drop_shadowed_token_less(&mut self, from: u32, to: u32) {
        let mut shadowed = Vec::new();
        for i in from as usize..to as usize {
            let Some((id, r)) = self.ast.written_refs.token_less_id_at(i) else { continue };
            if let Some(spec) = r.spec
                && self.has_enclosing_token_less(spec, r.loc, r.role, r.index, r.entity)
            {
                shadowed.push(id);
            }
        }
        for id in shadowed {
            self.ast.written_refs.drop_token_less_row(id);
        }
    }

    /// Drops the `defaulted-cmp-member` rows recorded since raw mark `from`
    /// that repeat one of the raw rows `units` in everything but the
    /// routes, which only that one has. A declaration image's importer
    /// completes the unit's class specializations, and checks their
    /// defaulted comparisons again: with the operators the `= default`
    /// found, but not the routes, which the image carries only on the
    /// unit's own rows, `units` (spec/modules.md §11.11, WP-5557). Most are
    /// completed before those are appended, one named before its template
    /// is defined can come after. The unit's row stands for both. It has no
    /// cause when the image does not carry the specialization's comparison
    /// (the unit did not use it) and takes the dropped row's.
    ///
    /// The filters by role and by cause are precautions, no program is known
    /// to need them; both only keep more rows.
    pub(crate) fn drop_repeated_cmp_rows(&mut self, from: u32, units: std::ops::Range<u32>) {
        use kiln_ast::written_refs::TokenLessId as Id;
        let refs = &self.ast.written_refs;
        let cmp_rows = |rows: std::ops::Range<u32>, complete: bool| {
            rows.filter_map(|i| refs.token_less_id_at(i as usize)).filter(move |(_, r)| {
                r.role == TokenLessRole::DefaultedCmpMember
                    && refs.token_less_routes_complete(r) == complete
            })
        };
        let imported: Vec<(Id, TokenLessSelection)> = cmp_rows(from..units.start, false)
            .chain(cmp_rows(units.end..refs.token_less_mark(), false))
            .map(|(id, r)| (id, *r))
            .collect();
        if imported.is_empty() {
            return;
        }
        let key = |r: &TokenLessSelection| TokenLessSelection {
            cause: TokenLessCause::None,
            routes: None,
            ..*r
        };
        let units: FxHashMap<TokenLessSelection, (Id, TokenLessCause)> =
            cmp_rows(units, true).map(|(id, r)| (key(r), (id, r.cause))).collect();
        for (id, r) in imported {
            let Some(&(unit, cause)) = units.get(&key(&r)) else { continue };
            if cause != r.cause && cause != TokenLessCause::None {
                continue;
            }
            self.ast.written_refs.drop_token_less_row(id);
            let unit = self.ast.written_refs.replace_token_less_cause_by_id(unit, r.cause);
            if let TokenLessCause::Decl(f) = r.cause {
                self.replace_cmp_member_row(f, id, unit);
            }
        }
    }

    /// The specialization key (`None` at pattern/top-level, `Some(s)` inside a
    /// live instantiation) that a token-less row built right now would get, or
    /// `None` if recording is off. Used to roll back rows from a discarded
    /// speculative capture (`Sema::capturing`) without dropping rows from
    /// nested template instantiations that succeeded and were cached.
    pub(crate) fn token_less_rollback_mark(&self) -> Option<(u32, Option<DeclId>)> {
        if !self.records_written_refs() {
            return None;
        }
        let non_transparent = self.inst.stack.frames.iter().any(|f| {
            !matches!(
                f.kind,
                crate::templ::stack::FrameKind::BindingInit
                    | crate::templ::stack::FrameKind::LambdaSubstitution
            )
        });
        let spec = if !non_transparent && self.ast.written_refs.spec_key().is_none() {
            None
        } else {
            self.written_spec_key()
        };
        Some((self.ast.written_refs.token_less_mark(), spec))
    }

    /// Drops token-less rows recorded at the caller's specialization level
    /// since `mark` (spec/ast.md §18.15.1, discarded speculative captures),
    /// except the trait rows a failed deduction kept: the trial's outcome
    /// decides what the program does next (a `return`'s implicit move
    /// falling back to a copy), and those lookups decided it (§18.16.7,
    /// WP-5437).
    pub(crate) fn rollback_token_less(&mut self, mark: Option<(u32, Option<DeclId>)>) {
        let Some((tl, spec)) = mark else { return };
        let refs = &self.ast.written_refs;
        kiln_ast::expr::note_search_steps(u64::from(refs.token_less_mark().saturating_sub(tl)));
        let drop: Vec<kiln_ast::written_refs::TokenLessId> = (tl as usize
            ..refs.token_less_len_raw())
            .filter_map(|i| refs.token_less_id_at(i))
            .filter(|(_, r)| r.spec == spec && r.kept_type_query_keyword().is_none())
            .map(|(id, _)| id)
            .collect();
        for id in drop {
            self.ast.written_refs.drop_token_less_row(id);
        }
    }

    /// Resolves whether to record a token-less row and its specialization key
    /// **before** any ADL set computation, ADL interning, or provenance lookup.
    fn resolve_token_less_spec(
        &self,
        loc: Loc,
        role: TokenLessRole,
        index: u32,
        entity: Option<DeclId>,
        override_spec: Option<DeclId>,
        allow_implicit_special: bool,
    ) -> TokenLessSpec {
        if !loc.is_valid() {
            return TokenLessSpec::Skip;
        }
        if !allow_implicit_special && self.in_implicit_special_def() {
            return TokenLessSpec::Skip;
        }
        if let Some(s) = override_spec {
            return TokenLessSpec::Spec(s);
        }
        let non_transparent = self.inst.stack.frames.iter().any(|f| {
            !matches!(
                f.kind,
                crate::templ::stack::FrameKind::BindingInit
                    | crate::templ::stack::FrameKind::LambdaSubstitution
            )
        });
        if !non_transparent && self.ast.written_refs.spec_key().is_none() {
            return TokenLessSpec::Pattern;
        }
        let Some(spec) = self.written_spec_key() else {
            return TokenLessSpec::Skip;
        };
        if self.has_enclosing_token_less(spec, loc, role, index, entity) {
            return TokenLessSpec::Skip;
        }
        TokenLessSpec::Spec(spec)
    }

    /// The lookups of operator `op` at `loc` applied to `args`, and their
    /// interned `AdlSet` (with bringers, WP-3885) with its candidates.
    fn token_less_adl_set(
        &mut self,
        op: OO,
        args: &[ExprId],
        loc: Loc,
    ) -> (AdlSetId, Arc<CallLookup>) {
        let l = self.oper_call_lookup(op, args, loc);
        let set = self.adl_set_of_lookup(&l);
        (self.ast.written_refs.intern_adl(set), l)
    }

    /// Records what the unqualified lookups of `l` found on the row `id`.
    fn note_token_less_lookup(
        &mut self,
        id: Option<kiln_ast::written_refs::TokenLessId>,
        l: Option<&CallLookup>,
    ) {
        if let (Some(id), Some(l)) = (id, l) {
            self.note_token_less_oper_ordinary(id, l);
        }
    }

    /// The lookup of the protocol function `dn` at `loc` applied to `args`,
    /// and its interned `AdlSet` with its candidates.
    fn token_less_named_adl_set(
        &mut self,
        dn: DeclName,
        args: &[ExprId],
        loc: Loc,
    ) -> (AdlSetId, Arc<CallLookup>) {
        let l = self
            .kept_call_lookup(dn, loc, args)
            .unwrap_or_else(|| self.made_call_lookup(dn, &[dn], args, loc));
        let set = self.adl_set_of_lookup(&l);
        (self.ast.written_refs.intern_adl(set), l)
    }

    /// The holder of a token-less row caused by `cause` for specialization
    /// `spec` (spec/ast.md §18.15.1, WP-3957), by the rule of an entry's
    /// `enclosing` (§18.3): a structured binding's protocol lookups are in
    /// its decomposition declaration (which holds its initializer's names),
    /// every other cause is held by the context a name written there would
    /// be (a later claim narrows it as it narrows the names). A
    /// per-specialization row is held by the pattern's holder, as its
    /// expression rows are held by their pattern entry's `enclosing`
    /// ([`Self::token_less_pattern_holder`]); `spec` names the
    /// specialization. A defaulted comparison's rows are built by
    /// [`Self::make_token_less_defaulted_cmp`].
    fn token_less_holder(&self, cause: TokenLessCause, spec: Option<DeclId>) -> DeclId {
        let h = match cause {
            TokenLessCause::Decl(d) => d,
            TokenLessCause::Expr(_) | TokenLessCause::Stmt(_) | TokenLessCause::None => {
                let h = self.written_holder_ctx();
                match self.written_tl_claimant {
                    Some((v, around)) if spec.is_some() && around == h => v,
                    _ => h,
                }
            }
        };
        match spec {
            // The claimant of an enumerator's value is the pattern's. The
            // walk only fixes the holder's identity, for a pattern that is
            // itself an instance (a member template's class): both ends have
            // the same name and position, so no dump shows the difference.
            Some(_) if self.kind_of(h) == DeclKind::EnumConstant => self.token_less_pattern_end(h),
            Some(s) => self.token_less_pattern_holder(h, s),
            None => h,
        }
    }

    /// Instantiated declaration `inst` was substituted from pattern
    /// declaration `pattern` (a local variable, a decomposition, a
    /// closure or its call operator; spec/ast.md §18.15.1).
    pub(crate) fn note_written_tl_pattern(&mut self, inst: DeclId, pattern: DeclId) {
        if self.records_written_refs() && inst != pattern {
            self.written_tl_patterns.insert(inst, pattern);
        }
    }

    /// The initializer of instantiated variable `v`, or the value of the
    /// pattern's enumerator `v`, is substituted next: a per-specialization
    /// row recorded in the context around it is held by `v`. Returns the
    /// claimant it replaces.
    pub(crate) fn enter_written_tl_claimant(&mut self, v: DeclId) -> Option<(DeclId, DeclId)> {
        let outer = self.written_tl_claimant;
        let next = self.records_written_refs().then(|| (v, self.written_holder_ctx()));
        self.written_tl_claimant = next.or(outer);
        outer
    }

    /// The declaration instantiated declaration `d` was substituted from
    /// (one step).
    fn token_less_pattern_step(&self, d: DeclId) -> Option<DeclId> {
        self.written_tl_patterns.get(&d).copied().or_else(|| self.ast.instantiated_from(d))
    }

    /// The declaration as written that pattern declaration `p` was
    /// substituted from, through every enclosing instantiation, or `p`.
    fn token_less_pattern_end(&self, mut p: DeclId) -> DeclId {
        for _ in 0..16 {
            match self.token_less_pattern_step(p) {
                Some(q) if q != p => p = q,
                _ => break,
            }
        }
        p
    }

    /// The pattern's holder of a row of specialization `s` whose holder in
    /// the instantiation is `h` (spec/ast.md §18.15.1): the declaration of
    /// the template definition as written that `h`, or the nearest
    /// declaration around it inside `s` that has one, was substituted from
    /// (through every enclosing instantiation: a local variable, a
    /// decomposition, a closure's call operator, a member, the
    /// specialization). Where `h` is outside `s` (a default template
    /// argument substituted while deducing at the call) the templated
    /// declaration holds it, as it holds its template-head's names (§18.3);
    /// so does a specialization not instantiated yet (its template's
    /// pattern). `s` itself when none is known.
    fn token_less_pattern_holder(&self, h: DeclId, s: DeclId) -> DeclId {
        let template_pattern = |f: DeclId| {
            if kiln_ast::templates::is_template_kind(self.kind_of(f)) {
                self.ast.template_info(f).and_then(|t| t.pattern)
            } else {
                Some(f)
            }
        };
        // While deducing, rows are keyed by the function template itself
        // (§18.9.3): its templated declaration holds them.
        if kiln_ast::templates::is_template_kind(self.kind_of(s)) {
            return template_pattern(s).unwrap_or(s);
        }
        let first_s = self.ast.first(s);
        let mut cur = if self.token_less_within(h, s) { Some(h) } else { Some(s) };
        for _ in 0..64 {
            let Some(d) = cur else { break };
            if let Some(p) = self.token_less_pattern_step(d) {
                return self.token_less_pattern_end(p);
            }
            if self.ast.first(d) == first_s {
                break;
            }
            cur = self
                .ast
                .decls
                .cold
                .closure_owner
                .get(d)
                .copied()
                .or_else(|| self.ast.decls.get(d).ctx());
        }
        self.ast.spec_info(s).map(|(_, i)| i.from).and_then(template_pattern).unwrap_or(s)
    }

    /// True when `d` is `s` or declared inside its definition (through
    /// semantic contexts and closure owners).
    fn token_less_within(&self, d: DeclId, s: DeclId) -> bool {
        let s = self.ast.first(s);
        let mut cur = Some(d);
        for _ in 0..64 {
            let Some(c) = cur else { return false };
            if self.ast.first(c) == s {
                return true;
            }
            cur = self
                .ast
                .decls
                .cold
                .closure_owner
                .get(c)
                .copied()
                .or_else(|| self.ast.decls.get(c).ctx());
        }
        false
    }

    /// Pushes a token-less selection row whose `spec` and normalized `entity`
    /// have already been resolved by [`Self::resolve_token_less_spec`].
    #[allow(clippy::too_many_arguments, reason = "fields of one TokenLessSelection row")]
    fn push_token_less_resolved(
        &mut self,
        cause: TokenLessCause,
        loc: Loc,
        spec: Option<DeclId>,
        role: TokenLessRole,
        index: u32,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        how: RefLookup,
        udir: Option<DeclId>,
        adl: Option<AdlSetId>,
        routes: Option<RouteSetId>,
        flags: u8,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        let found = found.map(|f| self.ast.first(f)).filter(|&f| Some(f) != entity);
        let holder = Some(self.token_less_holder(cause, spec));
        let id = self.ast.written_refs.push_token_less(TokenLessSelection {
            cause,
            loc,
            holder,
            spec,
            entity,
            found,
            udir,
            adl,
            routes,
            index,
            role,
            how,
            flags,
        })?;
        #[cfg(debug_assertions)]
        if let Some(d) = entity
            && flags & TOKEN_LESS_DEPENDENT == 0
        {
            self.audit_named_row_target(d, loc);
        }
        // A row held by a template-keyed substitution's template is a
        // made-by row (§18.14.12).
        if let Some(s) = spec
            && (entity.is_some() || how == RefLookup::Builtin)
            && let Some((owner, Some(kind))) = self.written_spec_row()
            && owner == s
        {
            self.note_key_scope_token_less(id, kind);
        }
        Some(id)
    }

    /// Pushes one token-less selection row after applying template/pattern
    /// deduplication rules (for sites without ADL/provenance work).
    #[allow(clippy::too_many_arguments, reason = "fields of one TokenLessSelection row")]
    pub(crate) fn push_token_less_row(
        &mut self,
        cause: TokenLessCause,
        loc: Loc,
        role: TokenLessRole,
        index: u32,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        how: RefLookup,
        udir: Option<DeclId>,
        adl: Option<AdlSetId>,
        flags: u8,
        override_spec: Option<DeclId>,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        let entity = entity.map(|d| self.ast.first(d));
        let decision = self.resolve_token_less_spec(loc, role, index, entity, override_spec, false);
        if decision == TokenLessSpec::Skip {
            return None;
        }
        self.push_token_less_resolved(
            cause,
            loc,
            decision.key(),
            role,
            index,
            entity,
            found,
            how,
            udir,
            adl,
            None,
            flags,
        )
    }

    /// Captures the definition-context ordinary operator lookups (`!=`, `==`,
    /// `++`, `*`) of a dependent `CXXForRangeStmt` `stmt` ([temp.dep.candidate]).
    /// When written-reference recording is enabled, also stores each candidate's
    /// definition-context ordinary lookup routes and using-directive on `stmt`,
    /// plus five [`TOKEN_LESS_DEPENDENT`] pattern rows (`begin`, `end`, `!=`,
    /// `++`, `*`) with complete route sets (§18.15.2, WP-4786).
    #[allow(clippy::too_many_lines, reason = "captures 4 operators and 5 dependent pattern rows")]
    pub(crate) fn note_dependent_range_for_opers(
        &mut self,
        stmt: StmtId,
        loc: Loc,
        inherited: Option<OperSetId>,
        pattern_stmt: Option<StmtId>,
    ) {
        if let Some(id) = inherited {
            let _ = self.ast.templates.oper_lookups.set_stmt(stmt, id);
            if let Some(root) = pattern_stmt {
                self.ast.written_refs.note_stmt_pattern_origin(stmt, root);
            }
            return;
        }
        let cxx20 = self.std >= kiln_lex::Std::Cxx20;
        let ops: &[OO] = if cxx20 {
            &[OO::ExclaimEqual, OO::EqualEqual, OO::PlusPlus, OO::Star]
        } else {
            &[OO::ExclaimEqual, OO::PlusPlus, OO::Star]
        };
        if !self.records_written_refs() {
            let mut fns: Vec<OperCandidate> = Vec::new();
            for &op in ops {
                let found = self.lookup_operator_name(DeclName::operator(op));
                for (&d, &f) in found.decls.iter().zip(found.found.iter()) {
                    let first = self.ast.first(d);
                    if !fns.iter().any(|o| self.ast.first(o.decl) == first) {
                        fns.push(OperCandidate { decl: d, found: f });
                    }
                }
            }
            let set = self.ast.templates.oper_lookups.intern(&fns);
            let _ = self.ast.templates.oper_lookups.set_stmt(stmt, set);
            return;
        }

        let mut fns: Vec<OperCandidate> = Vec::new();
        let mut ne_routes: Vec<Route> = Vec::new();
        let mut ne_ok = true;
        let mut inc_routes: Vec<Route> = Vec::new();
        let mut inc_ok = true;
        let mut deref_routes: Vec<Route> = Vec::new();
        let mut deref_ok = true;

        for &op in ops {
            let dn = DeclName::operator(op);
            let (found, prov) = self.lookup_operator_name_provenance(dn);
            if !found.decls.is_empty() {
                self.note_attempt_bound_lookup();
            }
            let mut seen_keys = FxHashSet::default();
            for (&d, &f) in found.decls.iter().zip(found.found.iter()) {
                let first = self.ast.first(d);
                if !fns.iter().any(|o| self.ast.first(o.decl) == first) {
                    fns.push(OperCandidate { decl: d, found: f });
                }
                let target = self.ast.strip_shadow(d);
                let key = self.ast.first(target);
                if !seen_keys.insert(key) {
                    continue;
                }
                let kind = self.kind_of(target);
                if !(kind.is_function() || kind == DeclKind::FunctionTemplate)
                    || self.is_member_or_builtin_fn(target)
                {
                    continue;
                }
                let (cand_routes, ok) = self.collect_ordinary_routes_from_walk(key, dn, &prov);
                let rflags = if ok && !cand_routes.is_empty() { ROUTES_COMPLETE } else { 0 };
                let rs = self.ast.written_refs.intern_routes(&[dn], &cand_routes, rflags);
                self.ast.written_refs.note_stmt_ord_routes(stmt, key, rs);
                if self.any_using_directive()
                    && self.in_namespace_scope(key)
                    && let Some(u) = self.written_udir_of(key, dn, &prov)
                {
                    self.ast.written_refs.note_stmt_udir(stmt, key, u);
                }
                let (dst, dst_ok) = match op {
                    OO::ExclaimEqual => (&mut ne_routes, &mut ne_ok),
                    OO::EqualEqual => {
                        if !cxx20 {
                            continue;
                        }
                        (&mut ne_routes, &mut ne_ok)
                    }
                    OO::PlusPlus => (&mut inc_routes, &mut inc_ok),
                    OO::Star => (&mut deref_routes, &mut deref_ok),
                    _ => continue,
                };
                if !ok || cand_routes.is_empty() {
                    *dst_ok = false;
                } else {
                    for rt in cand_routes {
                        if !dst.contains(&rt) {
                            dst.push(rt);
                        }
                    }
                }
            }
        }
        let set = self.ast.templates.oper_lookups.intern(&fns);
        let _ = self.ast.templates.oper_lookups.set_stmt(stmt, set);

        if !loc.is_valid() {
            return;
        }
        let cause = TokenLessCause::Stmt(stmt);
        let holder = Some(self.token_less_holder(cause, None));
        let begin_dn = [DeclName::ident(self.intern("begin"))];
        let end_dn = [DeclName::ident(self.intern("end"))];
        let ne_names = self.oper_lookup_names(OO::ExclaimEqual, true);
        let inc_names = self.oper_lookup_names(OO::PlusPlus, false);
        let deref_names = self.oper_lookup_names(OO::Star, false);

        let rows: [(TokenLessRole, RouteSetId); 5] = [
            (TokenLessRole::RangeBegin, self.intern_empty_complete_routes(&begin_dn)),
            (TokenLessRole::RangeEnd, self.intern_empty_complete_routes(&end_dn)),
            (
                TokenLessRole::RangeNe,
                self.ast.written_refs.intern_routes(
                    &ne_names,
                    if ne_ok { &ne_routes } else { &[] },
                    if ne_ok { ROUTES_COMPLETE } else { 0 },
                ),
            ),
            (
                TokenLessRole::RangeInc,
                self.ast.written_refs.intern_routes(
                    &inc_names,
                    if inc_ok { &inc_routes } else { &[] },
                    if inc_ok { ROUTES_COMPLETE } else { 0 },
                ),
            ),
            (
                TokenLessRole::RangeDeref,
                self.ast.written_refs.intern_routes(
                    &deref_names,
                    if deref_ok { &deref_routes } else { &[] },
                    if deref_ok { ROUTES_COMPLETE } else { 0 },
                ),
            ),
        ];
        for (role, rs) in rows {
            let _ = self.ast.written_refs.push_token_less(TokenLessSelection {
                cause,
                loc,
                holder,
                spec: None,
                entity: None,
                found: None,
                udir: None,
                adl: None,
                routes: Some(rs),
                index: 0,
                role,
                how: RefLookup::None,
                flags: TOKEN_LESS_DEPENDENT,
            });
        }
    }

    /// Computes `(how, udir, adl, routes)` for a non-member operator `dn`
    /// selected as `(entity, found)` over unconverted operands `args` at `loc`,
    /// with `ord_override` the definition-context ordinary lookup candidates
    /// (or `None` to query `lookup_operator_name_provenance` from the current
    /// scopes) and `ord_routes` the routes that definition-context walk gave
    /// each of them (a defaulted comparison's, WP-3957; `None` when not
    /// stored, which fails closed). `l` is what the resolution's lookups
    /// found.
    #[allow(clippy::too_many_arguments, reason = "operator provenance inputs")]
    fn token_less_nonmember_oper_prov(
        &mut self,
        dn: DeclName,
        names: &[DeclName],
        entity: DeclId,
        found: Option<DeclId>,
        l: &CallLookup,
        adl_only: bool,
        ord_override: Option<&[(DeclId, DeclId)]>,
        ord_routes: Option<&[CmpOrdRoutes]>,
    ) -> (RefLookup, Option<DeclId>, Option<AdlSetId>, Option<RouteSetId>) {
        if self.is_c() {
            return (RefLookup::Unqualified, None, None, None);
        }
        let ord_routes = ord_routes.filter(|_| ord_override.is_some());
        let mut prov_walk = None;
        let fns: Vec<(DeclId, DeclId)> = if adl_only {
            Vec::new()
        } else if let Some(ov) = ord_override {
            if ord_routes.is_none() && !ov.is_empty() && self.any_using_directive() {
                prov_walk = Some(self.lookup_operator_name_provenance(dn));
            }
            ov.to_vec()
        } else {
            let (f, p) = self.lookup_operator_name_provenance(dn);
            let list: Vec<(DeclId, DeclId)> =
                f.decls.iter().copied().zip(f.found.iter().copied()).collect();
            prov_walk = Some((f, p));
            list
        };
        let facts = self.call_lookup_facts(l, Some((dn, &fns)));
        let Some((refined, set)) = self.written_call_lookup(Some(entity), found, &facts) else {
            let how = if adl_only { RefLookup::Adl } else { RefLookup::Unqualified };
            return (how, None, None, None);
        };
        let adl_id = Some(self.ast.written_refs.intern_adl(set));
        let how = if adl_only { RefLookup::Adl } else { refined.unwrap_or(RefLookup::Unqualified) };
        let winner_key = self.winner_lookup_key(entity);
        // The stored definition-context routes of the winner (`Some(None)`
        // when the walk did not find it: fail closed).
        let stored = ord_routes.map(|v| v.iter().find(|r| r.key == winner_key));
        let udir = if let Some(hit) = stored {
            hit.and_then(|r| r.udir)
                .filter(|_| matches!(how, RefLookup::Unqualified | RefLookup::Both))
        } else if matches!(how, RefLookup::Unqualified | RefLookup::Both)
            && self.any_using_directive()
        {
            if self.in_namespace_scope(winner_key) {
                prov_walk.as_ref().and_then(|(f, p)| {
                    if f.decls
                        .iter()
                        .any(|&d| self.ast.first(self.ast.strip_shadow(d)) == winner_key)
                    {
                        self.written_udir_of(winner_key, dn, p)
                    } else {
                        None
                    }
                })
            } else {
                None
            }
        } else {
            None
        };
        let (ord_routes, ord_ok) = if matches!(how, RefLookup::Unqualified | RefLookup::Both) {
            // When `ord_override` is `Some`, ordinary lookup ran in the
            // definition context: its routes are the ones stored with it (a
            // defaulted comparison's, captured at its `= default`); without
            // them (a dependent range-for's `OperSetId` keeps no walk
            // provenance) fail closed instead of substituting the current scope.
            if let Some(hit) = stored {
                match hit {
                    Some(r) => (r.routes.clone(), r.complete),
                    None => (Vec::new(), false),
                }
            } else if ord_override.is_some() {
                (Vec::new(), false)
            } else if let Some((_, p)) = prov_walk.as_ref() {
                self.collect_ordinary_routes_from_walk(winner_key, dn, p)
            } else {
                (Vec::new(), false)
            }
        } else {
            (Vec::new(), true)
        };
        let adl_routes = if matches!(how, RefLookup::Adl | RefLookup::Both) {
            self.collect_adl_routes(dn, winner_key, &facts.assoc)
        } else {
            Vec::new()
        };
        let routes = Some(self.intern_nonmember_routes(how, names, ord_routes, ord_ok, adl_routes));
        (how, udir, adl_id, routes)
    }

    /// Compares Kiln's definition-context dependent range-for operator selection
    /// (`kiln_winner`, canonical `first(decl)` or `None` for built-in) against
    /// Clang 19/22's instantiation-scope model (`CurScope` at the point of
    /// instantiation, `inst_outer_scopes`, plus member, ADL, and built-in
    /// candidates). Records [`KnownDivergenceKind::RangeForDefinitionLookup`] at
    /// `stmt_loc` with `div_entity` if and only if Clang's resolution yields a
    /// different outcome (a different canonical declaration, ambiguity, deleted
    /// candidate, or no viable candidate).
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "range-for op shape, operands, def-context set, and Kiln winner; one probe save/restore sequence"
    )]
    fn check_range_for_clang_divergence(
        &mut self,
        stmt_loc: Loc,
        op_loc: Loc,
        role: TokenLessRole,
        args: &[ExprId],
        ord_set: Option<OperSetId>,
        kiln_winner: Option<DeclId>,
        div_entity: Option<DeclId>,
    ) {
        let (form, op, rewrites) = match role {
            TokenLessRole::RangeNe => {
                (OperForm::Binary(BinaryOp::NE), OO::ExclaimEqual, self.std >= kiln_lex::Std::Cxx20)
            }
            TokenLessRole::RangeInc => (OperForm::Unary(UnaryOp::PreInc), OO::PlusPlus, false),
            TokenLessRole::RangeDeref => (OperForm::Unary(UnaryOp::Deref), OO::Star, false),
            _ => return,
        };
        if self.is_c() || args.is_empty() || !args.iter().any(|&a| self.overloadable_operand(a)) {
            return;
        }
        let Some(mut outer) = self.inst_outer_scopes.take() else {
            return;
        };
        let extra = rewrites.then(|| rewritten_of(op)).flatten();
        let mut kiln_ord: FxHashSet<DeclId> = FxHashSet::default();
        if let Some(id) = ord_set {
            for c in self.ast.templates.oper_lookups.candidates(id) {
                let target = self.ast.strip_shadow(c.decl);
                let name = self.ast.decls.get(target).name();
                if name == DeclName::operator(op)
                    || extra.is_some_and(|x| name == DeclName::operator(x))
                {
                    kiln_ord.insert(self.ast.first(target));
                }
            }
        }
        std::mem::swap(&mut self.scopes, &mut outer);
        self.suspend_attempt_lookup_count(true);
        let mut clang_ord: FxHashSet<DeclId> = FxHashSet::default();
        for name in [Some(op), extra].into_iter().flatten() {
            let found = self.lookup_operator_name(DeclName::operator(name));
            for &cand in &found.decls {
                clang_ord.insert(self.ast.first(self.ast.strip_shadow(cand)));
            }
        }
        self.suspend_attempt_lookup_count(false);
        // Fast path: when ordinary non-member candidates are identical between
        // definition scope and Clang's instantiation scope, member/ADL/built-in
        // candidates are also identical so overload resolution must agree.
        let diverges = if clang_ord == kiln_ord {
            false
        } else {
            let prev_override = self.oper_override.take();
            let saved_uses = self.take_pending_uses();
            let capture = self.open_capture(true);
            let failures = self.failures.get();
            let emitted_failures = self.emitted_failures.get();
            let access_checks = self.access_checks;
            // Defensive: unreachable today under access.rs's delay condition inside function-body instantiations.
            let delayed_access = self.delayed_access.len();
            let delayed_deprecations = self.delayed_deprecations.len();
            let delayed_typos = self.delayed_typos.len();
            let numbering = self.lambda_mangle.begin_probe();
            self.key_scope_suspend();
            // A quiet window (spec/ast.md §18.19): a probe of what clang's
            // lookup would select.
            let quiet = self.ast.written_refs.enter_quiet();
            self.lmarks.suspend(true);

            let brs = [None, None];
            let (set, out, _, _) = self.oper_set(
                form,
                op,
                args,
                &brs[..args.len()],
                args.len(),
                op_loc,
                rewrites,
                true,
            );
            let diff = match (kiln_winner, out) {
                (Some(kw), OvlOutcome::Success(b)) => {
                    set.cand(b).decl.map(|d| self.ast.first(d)) != Some(kw)
                }
                (None, OvlOutcome::Success(b)) => set.cand(b).decl.is_some(),
                (None, OvlOutcome::NoViable) => false,
                (_, OvlOutcome::Ambiguous | OvlOutcome::Deleted(_))
                | (Some(_), OvlOutcome::NoViable) => true,
            };
            self.end_set(set);

            self.lmarks.suspend(false);
            self.ast.written_refs.leave_quiet(quiet);
            self.key_scope_resume();
            self.lambda_mangle.end_probe(numbering, true);
            self.delayed_typos.truncate(delayed_typos);
            self.delayed_deprecations.truncate(delayed_deprecations);
            self.delayed_access.truncate(delayed_access);
            self.access_checks = access_checks;
            self.failures.set(failures);
            self.emitted_failures.set(emitted_failures);
            let held = self.close_capture(capture);
            self.refile_stash(held.serial, true);
            self.restore_pending_uses_discarding(saved_uses);
            self.oper_override = prev_override;
            diff
        };
        std::mem::swap(&mut self.scopes, &mut outer);
        self.inst_outer_scopes = Some(outer);
        if diverges {
            self.ast.written_refs.push_known_divergence(KnownDivergence {
                kind: KnownDivergenceKind::RangeForDefinitionLookup,
                loc: stmt_loc,
                entity: div_entity,
            });
        }
    }

    /// Records a resolved `CXXOperatorCallExpr` `call` for `cause`/`role`.
    #[allow(
        clippy::too_many_arguments,
        reason = "token-less row fields plus call expr, ADL override, and def-context lookup"
    )]
    fn record_token_less_oper_call(
        &mut self,
        cause: TokenLessCause,
        loc: Loc,
        role: TokenLessRole,
        index: u32,
        call: ExprId,
        flags: u8,
        adl_override: Option<&[ExprId]>,
        ord_set: Option<OperSetId>,
        pattern_stmt: Option<StmtId>,
        written_op: Option<OO>,
        check_clang_div: bool,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        let n = *self.ast.exprs.get(call);
        if n.is_type_dependent() {
            return None;
        }
        let Some((d, found)) = self.written_callee(self.ast.exprs.callee(call)) else {
            return if pattern_stmt.is_some() {
                self.push_token_less_incomplete_oper(cause, loc, role)
            } else {
                None
            };
        };
        let entity = Some(self.ast.first(d));
        let decision = self.resolve_token_less_spec(loc, role, index, entity, None, false);
        if decision == TokenLessSpec::Skip {
            return None;
        }
        let spec = decision.key();
        let op = self.ast.exprs.operator_call_op(call);
        let is_binary = self.ast.lists.iter::<ExprId>(self.ast.exprs.call_args(call)).count() == 2;
        let names = self.oper_lookup_names(written_op.unwrap_or(op), is_binary);
        let owned;
        let args: &[ExprId] = if let Some(a) = adl_override {
            a
        } else {
            owned = self.written_call_unconverted_args(call);
            &owned
        };
        let winner_key = self.winner_lookup_key(d);
        if pattern_stmt.is_some() && check_clang_div {
            self.check_range_for_clang_divergence(
                loc,
                n.loc(),
                role,
                args,
                ord_set,
                entity,
                Some(winner_key),
            );
        }
        let args = args.to_vec();
        let searched = written_op.unwrap_or(op);
        if matches!(self.kind_of(d), DeclKind::CXXMethod | DeclKind::CXXConversion) {
            let adl = (!self.is_c() && crate::overload::oper::has_nonmember_candidates(op))
                .then(|| self.token_less_adl_set(searched, &args, n.loc()));
            let (adl, l) = adl.unzip();
            let routes = Some(self.intern_empty_complete_routes(&names));
            let id = self.push_token_less_resolved(
                cause,
                loc,
                spec,
                role,
                index,
                entity,
                found,
                RefLookup::Member,
                None,
                adl,
                routes,
                flags,
            );
            self.note_token_less_lookup(id, l.as_deref());
            return id;
        }
        let dn = DeclName::operator(op);
        let ord: Option<Vec<(DeclId, DeclId)>> = ord_set.map(|id| {
            self.ast
                .templates
                .oper_lookups
                .candidates(id)
                .iter()
                .filter(|c| self.ast.decls.get(self.ast.strip_shadow(c.decl)).name() == dn)
                .map(|c| (c.decl, c.found))
                .collect()
        });
        let stmt_ord_buf =
            pattern_stmt.and_then(|ps| self.stmt_ord_routes_for_winner(ps, winner_key));
        let adl_only = n.has(ExprFlags::ADL);
        let l = self.oper_call_lookup(searched, &args, n.loc());
        let (how, udir, adl, routes) = self.token_less_nonmember_oper_prov(
            dn,
            &names,
            d,
            found,
            &l,
            adl_only,
            ord.as_deref(),
            stmt_ord_buf.as_ref().map(AsRef::as_ref),
        );
        let id = self.push_token_less_resolved(
            cause, loc, spec, role, index, entity, found, how, udir, adl, routes, flags,
        );
        self.note_token_less_lookup(id, Some(&l));
        id
    }

    /// Looks up stored definition-context ordinary lookup routes for `winner_key`
    /// (or its template pattern) on root dependent range-for statement `ps`.
    fn stmt_ord_routes_for_winner(
        &self,
        ps: StmtId,
        winner_key: DeclId,
    ) -> Option<[CmpOrdRoutes; 1]> {
        let root = self.ast.written_refs.stmt_pattern_origin(ps).unwrap_or(ps);
        let (cand_key, rs) = self
            .ast
            .written_refs
            .stmt_ord_routes(root, winner_key)
            .map(|rs| (winner_key, rs))
            .or_else(|| {
                let pat = self.ast.first(self.ast.instantiated_from(winner_key)?);
                self.ast.written_refs.stmt_ord_routes(root, pat).map(|rs| (pat, rs))
            })?;
        let complete = self.ast.written_refs.route_flags_of(rs) & ROUTES_COMPLETE != 0;
        let routes = self.ast.written_refs.routes_of(rs).to_vec();
        let udir = self.ast.written_refs.stmt_udir(root, cand_key);
        Some([CmpOrdRoutes { key: winner_key, routes, udir, complete }])
    }

    /// Emits a fail-closed (`routes=incomplete`) row for a dependent range-for
    /// iterator operator whose resolved expression could not be classified.
    fn push_token_less_incomplete_oper(
        &mut self,
        cause: TokenLessCause,
        loc: Loc,
        role: TokenLessRole,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        let decision = self.resolve_token_less_spec(loc, role, 0, None, None, false);
        if decision == TokenLessSpec::Skip {
            return None;
        }
        let names = match role {
            TokenLessRole::RangeNe => self.oper_lookup_names(OO::ExclaimEqual, true),
            TokenLessRole::RangeInc => self.oper_lookup_names(OO::PlusPlus, false),
            TokenLessRole::RangeDeref => self.oper_lookup_names(OO::Star, false),
            _ => Vec::new(),
        };
        let routes = Some(self.ast.written_refs.intern_routes(&names, &[], 0));
        self.push_token_less_resolved(
            cause,
            loc,
            decision.key(),
            role,
            0,
            None,
            None,
            RefLookup::None,
            None,
            None,
            routes,
            0,
        )
    }

    /// Records an operator expression `e` (overloaded call, rewritten
    /// comparison, or built-in on a class/enum operand — or any built-in when
    /// instantiating a dependent range-for) for `cause`/`role`.
    #[allow(clippy::too_many_lines, reason = "one arm per operator expression kind")]
    fn record_token_less_oper_expr(
        &mut self,
        cause: TokenLessCause,
        loc: Loc,
        role: TokenLessRole,
        e: ExprId,
        ord_set: Option<OperSetId>,
        pattern_stmt: Option<StmtId>,
    ) {
        let mut attempts = self.take_expr_attempts(e);
        let x = self.written_oper_peel(e);
        let more = self.take_expr_attempts(x);
        if !more.is_unused() {
            self.merge_attempts(&mut attempts, more);
        }
        let n = *self.ast.exprs.get(x);
        if n.is_type_dependent() || self.is_err_expr(x) {
            self.propagate_selection_attempts(attempts);
            return;
        }
        let pushed_id = match n.kind() {
            ExprKind::CXXOperatorCallExpr => self.record_token_less_oper_call(
                cause,
                loc,
                role,
                0,
                x,
                0,
                None,
                ord_set,
                pattern_stmt,
                None,
                true,
            ),
            ExprKind::CXXRewrittenBinaryOperator => {
                let written_op =
                    crate::overload::oper::binary_oper(self.ast.exprs.rewritten_written(x).0);
                if let Some((first, second, reversed, written)) =
                    self.written_rewritten_calls(x, n.loc())
                {
                    let flags = REF_REWRITTEN | if reversed { REF_REVERSED } else { 0 };
                    let id1 = self.record_token_less_oper_call(
                        cause,
                        loc,
                        role,
                        0,
                        first,
                        flags,
                        Some(&written),
                        ord_set,
                        pattern_stmt,
                        written_op,
                        true,
                    );
                    // Both calls of the rewritten comparison share the
                    // operator's lookups.
                    let op = token_less_role_oper(role);
                    let rs = self.written_walk_prov.oper_udir_candidates.get(&n.loc()).and_then(
                        |found| found.iter().find(|&&(o, _)| Some(o) == op).map(|&(_, rs)| rs),
                    );
                    if let (Some(id), Some(rs)) = (id1, rs) {
                        self.ast.written_refs.set_token_less_udir_candidates(id, rs);
                    }
                    let id2 = second.and_then(|c| {
                        self.record_token_less_oper_call(
                            cause,
                            loc,
                            role,
                            0,
                            c,
                            REF_REWRITTEN,
                            None,
                            ord_set,
                            pattern_stmt,
                            None,
                            false,
                        )
                    });
                    id2.or(id1)
                } else if pattern_stmt.is_some() {
                    self.push_token_less_incomplete_oper(cause, loc, role)
                } else {
                    None
                }
            }
            ExprKind::BinaryOperator => {
                let bop = self.ast.exprs.binary_op(x);
                if matches!(bop, BinaryOp::PtrMemD | BinaryOp::Assign) {
                    self.propagate_selection_attempts(attempts);
                    return;
                }
                let l = self.written_oper_unconverted(ExprId::new(n.a()));
                let r = self.written_oper_unconverted(ExprId::new(n.b()));
                let overloadable = self.overloadable_operand(l) || self.overloadable_operand(r);
                if overloadable || pattern_stmt.is_some() {
                    let decision = self.resolve_token_less_spec(loc, role, 0, None, None, false);
                    if decision == TokenLessSpec::Skip {
                        None
                    } else {
                        let spec = decision.key();
                        if pattern_stmt.is_some() && overloadable {
                            self.check_range_for_clang_divergence(
                                loc,
                                n.loc(),
                                role,
                                &[l, r],
                                ord_set,
                                None,
                                None,
                            );
                        }
                        let op = crate::overload::oper::binary_oper(bop);
                        let (adl, looked) = op
                            .filter(|_| !self.is_c() && overloadable)
                            .map(|op| self.token_less_adl_set(op, &[l, r], n.loc()))
                            .unzip();
                        let routes = op.map(|op| {
                            let names = self.oper_lookup_names(op, true);
                            self.intern_empty_complete_routes(&names)
                        });
                        let id = self.push_token_less_resolved(
                            cause,
                            loc,
                            spec,
                            role,
                            0,
                            None,
                            None,
                            RefLookup::Builtin,
                            None,
                            adl,
                            routes,
                            0,
                        );
                        self.note_token_less_lookup(id, looked.as_deref());
                        id
                    }
                } else {
                    None
                }
            }
            ExprKind::UnaryOperator => {
                let uop = self.ast.exprs.unary_op(x);
                if let Some(op) = crate::overload::oper::unary_oper(uop) {
                    let o = self.written_oper_unconverted(self.ast.exprs.operand(x));
                    let overloadable = self.overloadable_operand(o);
                    if overloadable || pattern_stmt.is_some() {
                        let decision =
                            self.resolve_token_less_spec(loc, role, 0, None, None, false);
                        if decision == TokenLessSpec::Skip {
                            None
                        } else {
                            let spec = decision.key();
                            if pattern_stmt.is_some() && overloadable {
                                self.check_range_for_clang_divergence(
                                    loc,
                                    n.loc(),
                                    role,
                                    &[o],
                                    ord_set,
                                    None,
                                    None,
                                );
                            }
                            let (adl, looked) = (!self.is_c() && overloadable)
                                .then(|| self.token_less_adl_set(op, &[o], n.loc()))
                                .unzip();
                            let names = self.oper_lookup_names(op, false);
                            let routes = Some(self.intern_empty_complete_routes(&names));
                            let id = self.push_token_less_resolved(
                                cause,
                                loc,
                                spec,
                                role,
                                0,
                                None,
                                None,
                                RefLookup::Builtin,
                                None,
                                adl,
                                routes,
                                0,
                            );
                            self.note_token_less_lookup(id, looked.as_deref());
                            id
                        }
                    } else {
                        None
                    }
                } else if pattern_stmt.is_some() {
                    self.push_token_less_incomplete_oper(cause, loc, role)
                } else {
                    None
                }
            }
            _ => {
                if pattern_stmt.is_some() {
                    self.push_token_less_incomplete_oper(cause, loc, role)
                } else {
                    None
                }
            }
        };
        self.note_token_less_udir_candidates(pushed_id, n.loc(), role, true);
        if !attempts.is_unused() {
            if let Some(perf) = pushed_id
                .map(|id| crate::performer::Performer::hook(id, loc))
                .or_else(|| self.existing_token_less_performer(loc, role))
            {
                self.attach_selection_attempts(perf, attempts);
            } else {
                self.retain_unlinked_for_enclosing_token_less(loc, role, &mut attempts);
                if attempts.is_unused() {
                    self.recycle_attempt_vec(attempts);
                } else {
                    self.propagate_selection_attempts(attempts);
                }
            }
        }
    }

    /// Gives token-less operator row `id` the candidate routes through
    /// using-directives of its operator's unqualified lookups at `at`, and
    /// consumes them unless a written entry follows (the `co_await`
    /// keyword, whose entry `note_written_coawait` records after this
    /// row) (spec/ast.md §18.16.7, WP-5417).
    fn note_token_less_udir_candidates(
        &mut self,
        id: Option<kiln_ast::written_refs::TokenLessId>,
        at: Loc,
        role: TokenLessRole,
        consume: bool,
    ) {
        let Some(op) = token_less_role_oper(role) else { return };
        let stash = &mut self.written_walk_prov.oper_udir_candidates;
        let Some(found) = stash.get_mut(&at) else { return };
        let Some(i) = found.iter().position(|&(o, _)| o == op) else { return };
        let rs = found[i].1;
        if consume {
            found.swap_remove(i);
            if found.is_empty() {
                stash.remove(&at);
            }
        }
        if let Some(id) = id {
            self.ast.written_refs.set_token_less_udir_candidates(id, rs);
        }
    }

    /// True if `candidate` is an enclosing specialization of `spec` (matching
    /// [`Self::has_enclosing_token_less`]).
    fn is_enclosing_token_less_spec(&self, spec: DeclId, candidate: DeclId) -> bool {
        let mut cur = self
            .ast
            .decls
            .cold
            .closure_owner
            .get(spec)
            .copied()
            .or_else(|| self.ast.decls.get(spec).ctx());
        for _ in 0..16 {
            let Some(c) = cur else { break };
            let first = self.ast.first(c);
            if first != spec && first == candidate {
                return true;
            }
            cur = self
                .ast
                .decls
                .cold
                .closure_owner
                .get(c)
                .copied()
                .or_else(|| self.ast.decls.get(c).ctx());
        }
        false
    }

    /// Drops attempt keys that are already linked to an existing pattern-level
    /// or enclosing `TokenLess` row at `(loc, role)` when
    /// `resolve_token_less_spec` skipped emitting a duplicate per-spec row for
    /// a non-dependent construct inside a template body.
    pub(crate) fn retain_unlinked_for_enclosing_token_less(
        &self,
        loc: Loc,
        role: TokenLessRole,
        attempts: &mut crate::written_keys::AttemptBuf,
    ) {
        self.retain_unlinked_for_enclosing_token_less_matching(loc, role, None, None, attempts);
    }

    /// Indexed twin of [`Self::retain_unlinked_for_enclosing_token_less`] for
    /// roles that carry a 0-based ordinal (`index`).
    pub(crate) fn retain_unlinked_for_enclosing_token_less_indexed(
        &self,
        loc: Loc,
        role: TokenLessRole,
        index: u32,
        attempts: &mut crate::written_keys::AttemptBuf,
    ) {
        self.retain_unlinked_for_enclosing_token_less_matching(
            loc,
            role,
            Some(index),
            None,
            attempts,
        );
    }

    /// Entity-matched twin of [`Self::retain_unlinked_for_enclosing_token_less`]
    /// for roles whose rows distinguish selected entities at one `loc`.
    pub(crate) fn retain_unlinked_for_enclosing_token_less_with_entity(
        &self,
        loc: Loc,
        role: TokenLessRole,
        entity: DeclId,
        attempts: &mut crate::written_keys::AttemptBuf,
    ) {
        let canon = self.ast.first(entity);
        self.retain_unlinked_for_enclosing_token_less_matching(
            loc,
            role,
            None,
            Some(canon),
            attempts,
        );
    }

    fn retain_unlinked_for_enclosing_token_less_matching(
        &self,
        loc: Loc,
        role: TokenLessRole,
        index: Option<u32>,
        want_entity: Option<DeclId>,
        attempts: &mut crate::written_keys::AttemptBuf,
    ) {
        if attempts.is_empty() || !loc.is_valid() || !self.ast.written_refs.subst_keys_on() {
            return;
        }
        let Some(spec) = self.written_spec_key() else {
            return;
        };
        let len = self.ast.written_refs.token_less_len_raw();
        let mut enclosing_places = Vec::new();
        for i in (0..len).rev() {
            let Some((id, tl)) = self.ast.written_refs.token_less_id_at(i) else { continue };
            if tl.loc != loc
                || tl.role != role
                || index.is_some_and(|idx| tl.index != idx)
                || want_entity.is_some_and(|want| tl.entity != Some(want))
            {
                continue;
            }
            let is_enclosing = tl.spec.is_none()
                || self.is_enclosing_token_less_spec(spec, self.ast.first(tl.spec.unwrap()));
            if is_enclosing && let Some(p) = crate::performer::Performer::hook(id, loc).place() {
                enclosing_places.push(p);
            }
        }
        if enclosing_places.is_empty() {
            return;
        }
        attempts.retain(|&a| {
            let places = self.ast.written_refs.subst_attempt_places(a.key());
            !enclosing_places.iter().any(|p| places.contains(p))
        });
    }

    // -- 1. Range-for (§18.15.2) ---------------------------------------------

    /// Records the token-less selections of the range-for statement `stmt`:
    /// `RangeBegin` / `RangeEnd` (member, ADL with associated set, or array
    /// built-in) and iterator operations (`RangeNe`, `RangeInc`, `RangeDeref`).
    /// When `pattern_stmt` is `Some`, rows attach to the root pattern
    /// `CXXForRangeStmt` and built-in pointer/array iterator operations emit
    /// per-specialization rows as well (§18.15.2, WP-4786).
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "the parts of one range-for head"
    )]
    pub(crate) fn note_token_less_range_for(
        &mut self,
        stmt: StmtId,
        pattern_stmt: Option<StmtId>,
        loc: Loc,
        colon: Loc,
        is_array: bool,
        member_begin_end: bool,
        begin_call: Option<ExprId>,
        end_call: Option<ExprId>,
        cond: Option<ExprId>,
        inc: Option<ExprId>,
        deref: Option<ExprId>,
        ord_set: Option<OperSetId>,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        let cause = TokenLessCause::Stmt(pattern_stmt.unwrap_or(stmt));
        let mut begin_id = None;
        if is_array {
            for (role, label) in
                [(TokenLessRole::RangeBegin, "begin"), (TokenLessRole::RangeEnd, "end")]
            {
                let decision = self.resolve_token_less_spec(loc, role, 0, None, None, false);
                if decision == TokenLessSpec::Skip {
                    continue;
                }
                let dn = DeclName::ident(self.intern(label));
                let routes = Some(self.intern_empty_complete_routes(&[dn]));
                let id = self.push_token_less_resolved(
                    cause,
                    loc,
                    decision.key(),
                    role,
                    0,
                    None,
                    None,
                    RefLookup::Builtin,
                    None,
                    None,
                    routes,
                    0,
                );
                if role == TokenLessRole::RangeBegin {
                    begin_id = id;
                }
            }
        } else {
            for (role, label, call) in [
                (TokenLessRole::RangeBegin, "begin", begin_call),
                (TokenLessRole::RangeEnd, "end", end_call),
            ] {
                let dn = DeclName::ident(self.intern(label));
                let mut attempts = match call {
                    Some(e) => self.take_expr_attempts(e),
                    None => crate::written_keys::AttemptBuf::new(),
                };
                let peeled = call.map(|e| self.written_oper_peel(e));
                if let Some(c) = peeled {
                    let more = self.take_expr_attempts(c);
                    if !more.is_empty() {
                        self.merge_attempts(&mut attempts, more);
                    }
                }
                let ck = peeled.map(|c| self.ast.exprs.get(c).kind());
                let tl_id = if member_begin_end {
                    let plain_method = peeled.and_then(|c| {
                        let k = self.ast.exprs.get(c).kind();
                        if !matches!(k, ExprKind::CallExpr | ExprKind::CXXMemberCallExpr) {
                            return None;
                        }
                        let (d, found) = self.written_callee(self.ast.exprs.callee(c))?;
                        (k == ExprKind::CXXMemberCallExpr
                            || matches!(self.kind_of(d), DeclKind::CXXMethod))
                        .then_some((d, found))
                    });
                    if let Some((d, found)) = plain_method {
                        let entity = Some(self.ast.first(d));
                        let decision =
                            self.resolve_token_less_spec(loc, role, 0, entity, None, false);
                        if decision == TokenLessSpec::Skip {
                            self.propagate_selection_attempts(attempts);
                            continue;
                        }
                        let routes = Some(self.intern_empty_complete_routes(&[dn]));
                        self.push_token_less_resolved(
                            cause,
                            loc,
                            decision.key(),
                            role,
                            0,
                            entity,
                            found,
                            RefLookup::Member,
                            None,
                            None,
                            routes,
                            0,
                        )
                    } else {
                        // Non-plain member `begin`/`end` (callable data member
                        // via `operator()`, pointer-to-function data member,
                        // surrogate conversion): record fail-closed `Member`
                        // row (`routes=incomplete`) rather than skipping or
                        // misclassifying as ADL.
                        let member_decl = peeled.and_then(|c| match self.ast.exprs.get(c).kind() {
                            ExprKind::CallExpr => self.written_callee(self.ast.exprs.callee(c)),
                            ExprKind::CXXOperatorCallExpr => self
                                .ast
                                .lists
                                .iter::<ExprId>(self.ast.exprs.call_args(c))
                                .next()
                                .and_then(|a| self.written_callee(a)),
                            _ => None,
                        });
                        let (entity, found) = match member_decl {
                            Some((d, f)) => (Some(self.ast.first(d)), f),
                            None => (None, None),
                        };
                        let decision =
                            self.resolve_token_less_spec(loc, role, 0, entity, None, false);
                        if decision == TokenLessSpec::Skip {
                            self.propagate_selection_attempts(attempts);
                            continue;
                        }
                        let routes = Some(self.ast.written_refs.intern_routes(&[dn], &[], 0));
                        self.push_token_less_resolved(
                            cause,
                            loc,
                            decision.key(),
                            role,
                            0,
                            entity,
                            found,
                            RefLookup::Member,
                            None,
                            None,
                            routes,
                            0,
                        )
                    }
                } else if let Some(c) = peeled
                    && ck == Some(ExprKind::CallExpr)
                    && let Some((d, found)) = self.written_callee(self.ast.exprs.callee(c))
                {
                    let entity = Some(self.ast.first(d));
                    let decision = self.resolve_token_less_spec(loc, role, 0, entity, None, false);
                    if decision == TokenLessSpec::Skip {
                        self.propagate_selection_attempts(attempts);
                        continue;
                    }
                    let spec = decision.key();
                    let args: Vec<ExprId> = self
                        .ast
                        .lists
                        .iter::<ExprId>(self.ast.exprs.call_args(c))
                        .map(|a| self.written_oper_unconverted(a))
                        .collect();
                    let (adl, routes) = if self.is_c() {
                        (None, None)
                    } else {
                        let (adl_id, l) = self.token_less_named_adl_set(dn, &args, colon);
                        let key = self.winner_lookup_key(d);
                        let adl_routes = self.collect_adl_routes(dn, key, &l.assoc);
                        let rs = self.intern_nonmember_routes(
                            RefLookup::Adl,
                            &[dn],
                            Vec::new(),
                            true,
                            adl_routes,
                        );
                        (Some(adl_id), Some(rs))
                    };
                    self.push_token_less_resolved(
                        cause,
                        loc,
                        spec,
                        role,
                        0,
                        entity,
                        found,
                        RefLookup::Adl,
                        None,
                        adl,
                        routes,
                        0,
                    )
                } else {
                    let decision = self.resolve_token_less_spec(loc, role, 0, None, None, false);
                    if decision == TokenLessSpec::Skip {
                        self.propagate_selection_attempts(attempts);
                        continue;
                    }
                    let routes = Some(self.ast.written_refs.intern_routes(&[dn], &[], 0));
                    self.push_token_less_resolved(
                        cause,
                        loc,
                        decision.key(),
                        role,
                        0,
                        None,
                        None,
                        RefLookup::Adl,
                        None,
                        None,
                        routes,
                        0,
                    )
                };
                if role == TokenLessRole::RangeBegin {
                    begin_id = tl_id;
                }
                if !attempts.is_empty() {
                    if let Some(id) = tl_id {
                        self.attach_selection_attempts(
                            crate::performer::Performer::hook(id, loc),
                            attempts,
                        );
                    } else {
                        self.propagate_selection_attempts(attempts);
                    }
                }
            }
        }
        if let Some(cond) = cond {
            self.record_token_less_oper_expr(
                cause,
                loc,
                TokenLessRole::RangeNe,
                cond,
                ord_set,
                pattern_stmt,
            );
        }
        if let Some(inc) = inc {
            self.record_token_less_oper_expr(
                cause,
                loc,
                TokenLessRole::RangeInc,
                inc,
                ord_set,
                pattern_stmt,
            );
        }
        if let Some(deref) = deref {
            self.record_token_less_oper_expr(
                cause,
                loc,
                TokenLessRole::RangeDeref,
                deref,
                ord_set,
                pattern_stmt,
            );
        }
        begin_id
    }

    // -- 2. Structured bindings (§18.15.2) -----------------------------------

    /// Records `std::tuple_size<E>` for structured binding `v`.
    pub(crate) fn note_token_less_tuple_size(
        &mut self,
        v: DeclId,
        spec_class: DeclId,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        let loc = self.ast.decls.get(v).loc();
        let entity = self.ast.first(spec_class);
        let found = self
            .ast
            .spec_info(spec_class)
            .map(|(_, i)| self.ast.first(i.template))
            .filter(|&t| t != entity);
        self.push_token_less_row(
            TokenLessCause::Decl(v),
            loc,
            TokenLessRole::TupleSize,
            0,
            Some(entity),
            found,
            RefLookup::Qualified,
            None,
            None,
            0,
            None,
        )
    }

    /// Records `std::tuple_element<I, E>` for structured binding `v` at index `i`.
    pub(crate) fn note_token_less_tuple_element(
        &mut self,
        v: DeclId,
        i: u32,
        spec_class: DeclId,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        let loc = self.ast.decls.get(v).loc();
        let entity = self.ast.first(spec_class);
        let found = self
            .ast
            .spec_info(spec_class)
            .map(|(_, info)| self.ast.first(info.template))
            .filter(|&t| t != entity);
        self.push_token_less_row(
            TokenLessCause::Decl(v),
            loc,
            TokenLessRole::TupleElement,
            i,
            Some(entity),
            found,
            RefLookup::Qualified,
            None,
            None,
            0,
            None,
        )
    }

    /// Records `get<I>` (member or ADL) for structured binding `v` at index `i`.
    pub(crate) fn note_token_less_struct_bind_get(
        &mut self,
        v: DeclId,
        i: u32,
        call: ExprId,
        member_get: bool,
        arg: ExprId,
        arg_loc: Loc,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        let loc = self.ast.decls.get(v).loc();
        let c = self.written_oper_peel(call);
        if !matches!(self.ast.exprs.get(c).kind(), ExprKind::CallExpr | ExprKind::CXXMemberCallExpr)
        {
            return None;
        }
        let (d, found) = self.written_callee(self.ast.exprs.callee(c))?;
        let entity = Some(self.ast.first(d));
        let decision =
            self.resolve_token_less_spec(loc, TokenLessRole::Get, i, entity, None, false);
        if decision == TokenLessSpec::Skip {
            return None;
        }
        let spec = decision.key();
        let dn = DeclName::ident(self.intern("get"));
        let (how, adl, routes) = if member_get {
            (RefLookup::Member, None, Some(self.intern_empty_complete_routes(&[dn])))
        } else if self.is_c() {
            (RefLookup::Adl, None, None)
        } else {
            let a = self.written_oper_unconverted(arg);
            let (adl_id, l) = self.token_less_named_adl_set(dn, &[a], arg_loc);
            let adl_routes = self.collect_adl_routes(dn, self.winner_lookup_key(d), &l.assoc);
            let rs =
                self.intern_nonmember_routes(RefLookup::Adl, &[dn], Vec::new(), true, adl_routes);
            (RefLookup::Adl, Some(adl_id), Some(rs))
        };
        self.push_token_less_resolved(
            TokenLessCause::Decl(v),
            loc,
            spec,
            TokenLessRole::Get,
            i,
            entity,
            found,
            how,
            None,
            adl,
            routes,
            0,
        )
    }

    /// Records built-in structured binding (array, vector, complex, aggregate)
    /// for `v` with `count` bindings (0 bindings emits no rows).
    pub(crate) fn note_token_less_struct_bind_builtin(&mut self, v: DeclId, count: usize) {
        let loc = self.ast.decls.get(v).loc();
        let dn = DeclName::ident(self.intern("get"));
        let routes = Some(self.intern_empty_complete_routes(&[dn]));
        for i in 0..count {
            let decision =
                self.resolve_token_less_spec(loc, TokenLessRole::Get, i as u32, None, None, false);
            if decision == TokenLessSpec::Skip {
                continue;
            }
            self.push_token_less_resolved(
                TokenLessCause::Decl(v),
                loc,
                decision.key(),
                TokenLessRole::Get,
                i as u32,
                None,
                None,
                RefLookup::Builtin,
                None,
                None,
                routes,
                0,
            );
        }
    }

    // -- 3. Implicit conversions (§18.15.2) ----------------------------------

    /// Records an implicit conversion function call (`operator T`) wrapped in
    /// `UserDefinedConversion` cast `cast`.
    pub(crate) fn note_token_less_conv_fn(
        &mut self,
        cast: ExprId,
        f: DeclId,
        found: DeclId,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        let loc = self.ast.exprs.get(cast).loc();
        let entity = self.ast.first(f);
        let found = if found != f && self.kind_of(found) == DeclKind::UsingShadow {
            Some(found)
        } else {
            self.ast.spec_info(f).map(|(_, i)| self.ast.first(i.template)).filter(|&t| t != entity)
        };
        let id = self.push_token_less_row(
            TokenLessCause::Expr(cast),
            loc,
            TokenLessRole::ConversionFunction,
            0,
            Some(entity),
            found,
            RefLookup::Member,
            None,
            None,
            0,
            None,
        );
        if let Some(tl) = id {
            self.note_expr_token_less(cast, tl, true);
        }
        id
    }

    /// Records an implicit converting constructor call (`cause` is either the
    /// wrapping `ImplicitCastExpr(ConstructorConversion)` or the
    /// `CXXConstructExpr` `ctor_expr`).
    pub(crate) fn note_token_less_converting_ctor(
        &mut self,
        cause_expr: ExprId,
        ctor_expr: ExprId,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        if self.ast.exprs.get(ctor_expr).kind() != ExprKind::CXXConstructExpr {
            return None;
        }
        let ctor = self.ast.exprs.constructor(ctor_expr);
        let loc = self.ast.exprs.get(cause_expr).loc();
        let (entity, found) = self.written_fn_found(ctor);
        let id = self.push_token_less_row(
            TokenLessCause::Expr(cause_expr),
            loc,
            TokenLessRole::ConvertingCtor,
            0,
            Some(entity),
            found,
            RefLookup::Member,
            None,
            None,
            0,
            None,
        );
        if let Some(tl) = id {
            self.note_expr_token_less(cause_expr, tl, true);
        }
        id
    }

    /// Records a built-in implicit standard conversion `cast` at `loc`.
    pub(crate) fn note_token_less_builtin_conv(
        &mut self,
        cast: ExprId,
        loc: Loc,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        let id = self.push_token_less_row(
            TokenLessCause::Expr(cast),
            loc,
            TokenLessRole::BuiltinConversion,
            0,
            None,
            None,
            RefLookup::Builtin,
            None,
            None,
            0,
            None,
        );
        if let Some(tl) = id {
            self.note_expr_token_less(cast, tl, false);
        }
        id
    }

    /// Records a conditional-operator arm copy/unification conversion
    /// (`[expr.cond]/4`, `[expr.cond]/6`, `[expr.cond]/7`) at the `?`
    /// operator's `loc` for arm `arm_index` (`0` = true operand, `1` = false
    /// operand). Emitted only when `-fkiln-written-ref-keys` is enabled and an
    /// attempt links to this arm (never in keys-off mode).
    pub(crate) fn note_token_less_conditional_arm(
        &mut self,
        conv_expr: ExprId,
        loc: Loc,
        arm_index: u32,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        if !self.ast.written_refs.subst_keys_on() {
            return None;
        }
        let mut inner = conv_expr;
        while self.ast.exprs.get(inner).kind() == ExprKind::CXXBindTemporaryExpr {
            inner = self.ast.exprs.operand(inner);
        }
        let (entity, found, how) = if self.ast.exprs.get(inner).kind() == ExprKind::CXXConstructExpr
        {
            let ctor = self.ast.exprs.constructor(inner);
            let (e, f) = self.written_fn_found(ctor);
            (Some(e), f, RefLookup::Member)
        } else {
            (None, None, RefLookup::Builtin)
        };
        self.push_token_less_row(
            TokenLessCause::Expr(conv_expr),
            loc,
            TokenLessRole::ConditionalArm,
            arm_index,
            entity,
            found,
            how,
            None,
            None,
            0,
            None,
        )
    }

    /// If `expr` (peeling `CXXBindTemporaryExpr` and `ConstantExpr`) is a
    /// non-error `CXXConstructExpr` or `CXXTemporaryObjectExpr` whose target is
    /// a `CXXConstructor`, returns `(ctor_expr, ctor)`.
    pub(crate) fn selected_ctor_of_expr(&self, expr: ExprId) -> Option<(ExprId, DeclId)> {
        if self.is_err_expr(expr) {
            return None;
        }
        let mut cur = expr;
        for _ in 0..8 {
            match self.ast.exprs.get(cur).kind() {
                ExprKind::CXXBindTemporaryExpr | ExprKind::ConstantExpr => {
                    cur = self.ast.exprs.operand(cur);
                }
                ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                    if self.is_err_expr(cur) {
                        return None;
                    }
                    let ctor = self.ast.exprs.constructor(cur);
                    return (self.kind_of(ctor) == DeclKind::CXXConstructor).then_some((cur, ctor));
                }
                _ => return None,
            }
        }
        None
    }

    /// Emits (or reuses) a `SelectedCtor` row at `head` for `(ctor_expr, ctor)`
    /// and attaches `attempts` to it. Returns `true` when all attempts were
    /// handled; returns `false` (leaving `attempts` intact for fail-closed
    /// fallback) if no row could be emitted or reused in the current home.
    pub(crate) fn try_attach_selected_ctor_attempts(
        &mut self,
        ctor_expr: ExprId,
        ctor: DeclId,
        head: Loc,
        attempts: &mut crate::written_keys::AttemptBuf,
    ) -> bool {
        use crate::performer::Performer;

        debug_assert!(matches!(
            self.ast.exprs.get(ctor_expr).kind(),
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr
        ));

        if !self.records_written_refs()
            || !self.ast.written_refs.subst_keys_on()
            || !head.is_valid()
            || self.in_key_or_exempt_home()
            || !attempts.iter().any(|a| self.is_attempt_key(a.key()))
        {
            return false;
        }
        let (entity, found) = self.written_fn_found(ctor);
        let canon_entity = self.ast.first(entity);
        let emit = |s: &mut Self, override_spec: Option<DeclId>| {
            s.push_token_less_row(
                TokenLessCause::Expr(ctor_expr),
                head,
                TokenLessRole::SelectedCtor,
                0,
                Some(entity),
                found,
                RefLookup::Member,
                None,
                None,
                0,
                override_spec,
            )
            .map(|id| Performer::hook(id, head))
        };
        let tl_perf = emit(self, None).or_else(|| {
            self.existing_token_less_performer_with_entity(
                head,
                TokenLessRole::SelectedCtor,
                canon_entity,
            )
        });
        if tl_perf.is_none() {
            self.retain_unlinked_for_enclosing_token_less_with_entity(
                head,
                TokenLessRole::SelectedCtor,
                canon_entity,
                attempts,
            );
        }
        if attempts.is_empty() {
            return true;
        }
        let tl_perf = tl_perf.or_else(|| {
            let spec = self.written_spec_key()?;
            emit(self, Some(spec))
        });
        if let Some(perf) = tl_perf {
            let taken = std::mem::take(attempts);
            self.attach_selection_attempts_held(perf, taken);
            true
        } else {
            false
        }
    }

    /// Records an on-demand `SelectedCtor` token-less row for the constructor
    /// selected by `sel` / `built` and links `attempts` to it when
    /// `-fkiln-written-ref-keys` is enabled and no outer local attempt sink
    /// (such as a `KeyScope`, `ConvertingCtor`, `ConditionalArm`, or on-demand
    /// site collector) owns the attempts (spec/ast.md §18.14.12, §18.15.2,
    /// WP-5013).
    ///
    /// Fails closed whenever no valid constructor was selected (`Missing`,
    /// `Ambiguous`, `Deleted`, error expression, or non-constructor) or no
    /// unrecorded declared performer head is open (e.g. unswept site or
    /// implicit special-member synthesis): emits no row and propagates
    /// `attempts` to the enclosing performer/sink.
    ///
    /// Peels `built` through [`Self::selected_ctor_of_expr`] (e.g. `ConstantExpr`
    /// wrapping a `consteval` constructor call, `[expr.const]`) so the recorded
    /// `TokenLessCause::Expr` always points at the underlying `CXXConstructExpr`
    /// or `CXXTemporaryObjectExpr`.
    pub(crate) fn finish_selected_ctor_attempts(
        &mut self,
        sel: crate::class::Selected,
        built: Option<ExprId>,
        mut attempts: crate::written_keys::AttemptBuf,
    ) {
        use crate::class::Selected;

        if attempts.is_unused() {
            self.recycle_attempt_vec(attempts);
            return;
        }
        if !self.records_written_refs()
            || !self.ast.written_refs.subst_keys_on()
            || self.has_local_attempt_sink()
        {
            self.propagate_selection_attempts(attempts);
            return;
        }
        let Selected::Found(_) = sel else {
            self.propagate_selection_attempts(attempts);
            return;
        };
        let Some((ctor_expr, ctor)) = built.and_then(|e| self.selected_ctor_of_expr(e)) else {
            self.propagate_selection_attempts(attempts);
            return;
        };
        let Some(head) = self.current_unrecorded_ctor_head() else {
            self.propagate_selection_attempts(attempts);
            return;
        };
        if self.try_attach_selected_ctor_attempts(ctor_expr, ctor, head, &mut attempts) {
            self.recycle_attempt_vec(attempts);
        } else {
            self.propagate_selection_attempts(attempts);
        }
    }

    /// Records a `DeclInit` token-less row at `loc` (declarator-id, `[` of a
    /// structured binding, or `:` of a range-for/expansion head) when
    /// `-fkiln-written-ref-keys` is enabled.
    pub(crate) fn note_token_less_decl_init_in(
        &mut self,
        decl: Option<DeclId>,
        loc: Loc,
        override_spec: Option<DeclId>,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        if !self.records_written_refs() || !self.ast.written_refs.subst_keys_on() || !loc.is_valid()
        {
            return None;
        }
        let cause = match decl {
            Some(d) => TokenLessCause::Decl(self.ast.first(d)),
            None => TokenLessCause::None,
        };
        self.push_token_less_row(
            cause,
            loc,
            TokenLessRole::DeclInit,
            0,
            None,
            None,
            RefLookup::None,
            None,
            None,
            0,
            override_spec,
        )
    }

    /// Attaches `attempts` raised during initialization, deduction, or
    /// completion of a declaration without a written type specifier to its
    /// `DeclInit` token-less row at `loc` (creating the row on demand when
    /// `-fkiln-written-ref-keys` is enabled).
    pub fn finish_decl_init_attempts(
        &mut self,
        decl: Option<DeclId>,
        loc: Loc,
        mut attempts: crate::written_keys::AttemptBuf,
    ) {
        use crate::performer::Performer;
        if attempts.is_empty() || self.shed_non_attempt_keys(&mut attempts) {
            self.recycle_attempt_vec(attempts);
            return;
        }
        let tl_perf = self
            .note_token_less_decl_init_in(decl, loc, None)
            .map(|id| Performer::hook(id, loc))
            .or_else(|| self.existing_token_less_performer(loc, TokenLessRole::DeclInit));
        if tl_perf.is_none() {
            self.retain_unlinked_for_enclosing_token_less(
                loc,
                TokenLessRole::DeclInit,
                &mut attempts,
            );
        }
        if attempts.is_empty() {
            self.recycle_attempt_vec(attempts);
            return;
        }
        let tl_perf = tl_perf.or_else(|| {
            let spec = self.written_spec_key()?;
            self.note_token_less_decl_init_in(decl, loc, Some(spec))
                .map(|id| Performer::hook(id, loc))
        });
        if let Some(perf) = tl_perf {
            self.attach_selection_attempts(perf, attempts);
        } else {
            self.propagate_selection_attempts(attempts);
        }
    }

    /// Records a `LambdaCapture` token-less row for capture `index` at `loc`
    /// (the capture name for explicit captures, or the capture-default for
    /// implicit captures) when `-fkiln-written-ref-keys` is enabled.
    pub(crate) fn note_token_less_lambda_capture(
        &mut self,
        cause: TokenLessCause,
        loc: Loc,
        index: u32,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        self.note_token_less_lambda_capture_with_spec(cause, loc, index, None, false)
    }

    /// Like [`Self::note_token_less_lambda_capture`], used lazily when a
    /// closure's implicit special member raises an attempt on a capture field
    /// that had no attempts during capture initialization.
    pub(crate) fn note_token_less_lambda_capture_in_special(
        &mut self,
        cause: TokenLessCause,
        loc: Loc,
        index: u32,
        enclosing_spec: Option<DeclId>,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        self.note_token_less_lambda_capture_with_spec(cause, loc, index, enclosing_spec, true)
    }

    fn note_token_less_lambda_capture_with_spec(
        &mut self,
        cause: TokenLessCause,
        loc: Loc,
        index: u32,
        enclosing_spec: Option<DeclId>,
        in_special: bool,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        if !self.records_written_refs()
            || !self.ast.written_refs.subst_keys_on()
            || !loc.is_valid()
            || (!in_special && self.in_implicit_special_def())
        {
            return None;
        }
        let spec = if in_special {
            enclosing_spec
        } else {
            let non_transparent = self.inst.stack.frames.iter().any(|f| {
                !matches!(
                    f.kind,
                    crate::templ::stack::FrameKind::BindingInit
                        | crate::templ::stack::FrameKind::LambdaSubstitution
                )
            });
            if !non_transparent && self.ast.written_refs.spec_key().is_none() {
                None
            } else {
                Some(self.written_spec_key()?)
            }
        };
        let mark = self.ast.written_refs.token_less_mark();
        let id = self.push_token_less_resolved(
            cause,
            loc,
            spec,
            TokenLessRole::LambdaCapture,
            index,
            None,
            None,
            RefLookup::None,
            None,
            None,
            None,
            0,
        );
        if in_special
            && spec.is_none()
            && id.is_some()
            && let TokenLessCause::Decl(field) = cause
        {
            self.ast.written_refs.pin_token_less_since(mark, field);
        }
        id
    }

    /// Attaches `attempts` to an on-demand `role` token-less row at `loc`
    /// (creating the row only when `-fkiln-written-ref-keys` is enabled and
    /// `attempts` is non-empty). Used for `DecltypeScope`, `ReturnInit`,
    /// `TypeQuery`, `ThrowInit`, and `NewInit` (spec/ast.md §18.14.12, §18.15.2).
    pub fn finish_token_less_site_attempts(
        &mut self,
        loc: Loc,
        role: TokenLessRole,
        mut attempts: crate::written_keys::AttemptBuf,
    ) {
        use crate::performer::Performer;
        if attempts.is_empty() || self.shed_non_attempt_keys(&mut attempts) {
            self.recycle_attempt_vec(attempts);
            return;
        }
        let emit = |s: &mut Self, override_spec: Option<DeclId>| {
            if !s.records_written_refs() || !s.ast.written_refs.subst_keys_on() || !loc.is_valid() {
                return None;
            }
            s.push_token_less_row(
                TokenLessCause::None,
                loc,
                role,
                0,
                None,
                None,
                RefLookup::None,
                None,
                None,
                0,
                override_spec,
            )
            .map(|id| Performer::hook(id, loc))
        };
        let tl_perf = emit(self, None).or_else(|| self.existing_token_less_performer(loc, role));
        if tl_perf.is_none() {
            self.retain_unlinked_for_enclosing_token_less(loc, role, &mut attempts);
        }
        if attempts.is_empty() {
            self.recycle_attempt_vec(attempts);
            return;
        }
        let tl_perf = tl_perf.or_else(|| {
            let spec = self.written_spec_key()?;
            emit(self, Some(spec))
        });
        if let Some(perf) = tl_perf {
            // In a constraint that opened no key scope the row is the
            // template's and the attempts are not (WP-5819).
            self.attach_selection_attempts_held(perf, attempts);
        } else {
            self.propagate_selection_attempts(attempts);
        }
    }

    /// Attaches `attempts` raised while completing a `decltype(e)::` or
    /// `template [: r :]<args>::` nested-name-specifier to a `DecltypeScope`
    /// token-less row at `loc` (the `decltype` or `template` keyword).
    pub fn finish_decltype_scope_attempts(
        &mut self,
        loc: Loc,
        attempts: crate::written_keys::AttemptBuf,
    ) {
        self.finish_token_less_site_attempts(loc, TokenLessRole::DecltypeScope, attempts);
    }

    /// The `type-query` row at trait keyword `loc` whose evaluation looked
    /// up non-member operators, which no row of their own records: `==`
    /// for `__is_trivially_equality_comparable`, the relational operator
    /// and `<=>` for a `__builtin_*_synthesizes_from_spaceship` trait, and
    /// `*` on the object of a pointer to member for `__is_invocable` and
    /// `__builtin_invoke` (whose `loc` is its name). The witness query reads
    /// the row as those lookups (spec/ast.md §18.16.7, WP-5437), so it is
    /// made whether or not keys are recorded. Where the row would have no
    /// key (partial specialization matching, or an enclosing row with the
    /// same key), it is keyed by the innermost instantiation frame's entity
    /// instead, so it has no position. `kept` is the index of the row a
    /// failed deduction keeps for these lookups
    /// ([`TokenLessSelection::kept_type_query_index`]); a row that cannot
    /// be made at `loc` is made as a kept one ([`Self::push_kept_trait_row`]),
    /// so that the lookups always have a row.
    pub(crate) fn note_token_less_trait_lookups(&mut self, loc: Loc, kept: u32) {
        let id = self.push_type_query_row(loc, 0).or_else(|| self.push_kept_trait_row(None, kept));
        debug_assert!(
            id.is_some() || !self.records_written_refs(),
            "a trait's operator lookups always have a row"
        );
        if self.trait_oper_watch > 0 {
            self.trait_oper_sites.push((id, kept));
        }
    }

    /// Pushes a `type-query` row at `loc` with `index`, keyed by the
    /// innermost instantiation frame's entity where it would have no key,
    /// and at the pattern where every frame is the translation unit's and
    /// no specialization is being written (a trial outside any template,
    /// such as `__is_convertible`'s, where the row is what it would be
    /// without the trial). `None` when no row can be made there: `loc` is
    /// invalid, or the row is inside an implicit special member's
    /// definition.
    fn push_type_query_row(
        &mut self,
        loc: Loc,
        index: u32,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        let row = |s: &mut Self, spec: Option<DeclId>| {
            s.push_token_less_row(
                TokenLessCause::None,
                loc,
                TokenLessRole::TypeQuery,
                index,
                None,
                None,
                RefLookup::None,
                None,
                None,
                0,
                spec,
            )
        };
        if let Some(id) = row(self, None) {
            return Some(id);
        }
        if let Some(owner) = self.token_less_frame_owner() {
            return row(self, Some(owner));
        }
        if !loc.is_valid()
            || self.in_implicit_special_def()
            || self.ast.written_refs.spec_key().is_some()
        {
            return None;
        }
        self.push_token_less_resolved(
            TokenLessCause::None,
            loc,
            None,
            TokenLessRole::TypeQuery,
            index,
            None,
            None,
            RefLookup::None,
            None,
            None,
            None,
            0,
        )
    }

    /// Pushes the `type-query` row that keeps trait lookups, named by
    /// `kept` ([`TokenLessSelection::kept_type_query_index`]), at the first
    /// place where a row can be made: `call`, then each place of
    /// [`Sema::trait_oper_places`] from the innermost out (an enclosing
    /// deduction's call, the expression a conversion converts). Where none
    /// can hold it, the row has no position
    /// ([`Self::push_unplaced_type_query_row`]): the witness query then
    /// reads it as lookups that may have run after any directive. Never
    /// `None` while the table records (spec/ast.md §18.16.7, WP-5437).
    fn push_kept_trait_row(
        &mut self,
        call: Option<Loc>,
        kept: u32,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        if let Some(at) = call
            && let Some(id) = self.push_type_query_row(at, kept)
        {
            return Some(id);
        }
        for i in (0..self.trait_oper_places.len()).rev() {
            let at = self.trait_oper_places[i];
            if let Some(id) = self.push_type_query_row(at, kept) {
                return Some(id);
            }
        }
        self.push_unplaced_type_query_row(kept)
    }

    /// Pushes a `type-query` row named by `kept` without a position, keyed
    /// as a row made here would be, else by the innermost instantiation
    /// frame's entity, else at the pattern ([`Self::push_kept_trait_row`]).
    fn push_unplaced_type_query_row(
        &mut self,
        kept: u32,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        let spec = self.unplaced_token_less_key();
        self.push_token_less_resolved(
            TokenLessCause::None,
            Loc::INVALID,
            spec,
            TokenLessRole::TypeQuery,
            kept,
            None,
            None,
            RefLookup::None,
            None,
            None,
            None,
            0,
        )
    }

    /// The key of a token-less row that has no position: the current
    /// specialization's ([`Self::written_spec_key`]) inside an
    /// instantiation, else the innermost instantiation frame's entity,
    /// else none (the pattern).
    fn unplaced_token_less_key(&self) -> Option<DeclId> {
        if self.inst.stack.is_empty() && self.ast.written_refs.spec_key().is_none() {
            return None;
        }
        self.written_spec_key().or_else(|| self.token_less_frame_owner())
    }

    /// Runs `f` with `at` as the innermost place a kept trait row can go
    /// ([`Sema::trait_oper_places`]) while the table records.
    pub(crate) fn with_trait_oper_place<R>(
        &mut self,
        at: Loc,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if !at.is_valid() || !self.records_written_refs() {
            return f(self);
        }
        let depth = self.trait_oper_places.len();
        self.trait_oper_places.push(at);
        let r = f(self);
        self.trait_oper_places.truncate(depth);
        r
    }

    /// A function template deduction begins at `call`: the trait rows made
    /// until it ends are watched ([`Self::end_trait_oper_watch`]). A
    /// deduction without a call (one a conversion runs) keeps its rows at
    /// the expression it converts, its first argument `converted`, else at
    /// no place of its own. Returns the mark.
    pub(crate) fn begin_trait_oper_watch(&mut self, call: Loc, converted: Option<ExprId>) -> usize {
        let place = match converted {
            Some(e) if !call.is_valid() && self.records_written_refs() => self.begin_loc(e),
            _ => call,
        };
        self.trait_oper_watch += 1;
        self.trait_oper_places.push(place);
        self.trait_oper_sites.len()
    }

    /// The deduction that began at `mark` ended, and `failed`. A failed
    /// deduction drops the rows it made, the trait rows with them, but the
    /// directive the trait's lookups saw may be what made it fail: an
    /// operator it brings makes `x == x` or `*p` ambiguous, the trait
    /// false, and SFINAE removes the template, so overload resolution picks
    /// another function. Each trait row made since `mark` that is gone is
    /// replaced by a `type-query` row at the call, which names the trait by
    /// its index and has the call's position. A deduction without a call (a
    /// conversion function template, or a constructor template deduced
    /// while an implicit conversion sequence is formed) puts it at the
    /// expression the conversion converts, else at the nearest enclosing
    /// place, else without a position ([`Self::push_kept_trait_row`]), and
    /// never drops it (spec/ast.md §18.16.7, WP-5437). The sites stay for
    /// an enclosing deduction, whose own failure can drop the new row.
    pub(crate) fn end_trait_oper_watch(&mut self, mark: usize, failed: bool) {
        self.trait_oper_watch -= 1;
        let call = self.trait_oper_places.pop();
        if failed && self.records_written_refs() {
            for i in mark..self.trait_oper_sites.len() {
                let (id, kept) = self.trait_oper_sites[i];
                let live = id
                    .is_some_and(|id| self.ast.written_refs.token_less_id_at(id.index()).is_some());
                if !live {
                    let id = self.push_kept_trait_row(call, kept);
                    debug_assert!(id.is_some(), "a failed deduction's kept trait row was dropped");
                    self.trait_oper_sites[i].0 = id;
                }
            }
        }
        if self.trait_oper_watch == 0 {
            self.trait_oper_sites.clear();
        }
    }

    /// The innermost instantiation frame's entity (or template) other than
    /// the translation unit: the key of a row that must be recorded where
    /// no specialization key applies.
    fn token_less_frame_owner(&self) -> Option<DeclId> {
        let tu = self.ast.tu;
        self.inst.stack.frames.iter().rev().flat_map(|f| [f.entity, f.template]).find(|&d| d != tu)
    }

    // -- 4. new / delete (§18.15.2) ------------------------------------------

    /// Records `OperatorNew` (and the matching usual or placement
    /// `OperatorDelete` selected for constructor-exception cleanup,
    /// `[expr.new]/25`) on `CXXNewExpr` `expr`.
    pub(crate) fn note_token_less_new(
        &mut self,
        expr: ExprId,
        loc: Loc,
        op_new: DeclId,
        op_delete: Option<DeclId>,
    ) {
        let (d, found) = self.written_fn_found(op_new);
        let how = if self.kind_of(d) == DeclKind::CXXMethod {
            RefLookup::Member
        } else {
            RefLookup::Qualified
        };
        self.push_token_less_row(
            TokenLessCause::Expr(expr),
            loc,
            TokenLessRole::OperatorNew,
            0,
            Some(d),
            found,
            how,
            None,
            None,
            0,
            None,
        );
        if let Some(del) = op_delete {
            let (dd, dfound) = self.written_fn_found(del);
            let dhow = if self.kind_of(dd) == DeclKind::CXXMethod {
                RefLookup::Member
            } else {
                RefLookup::Qualified
            };
            self.push_token_less_row(
                TokenLessCause::Expr(expr),
                loc,
                TokenLessRole::OperatorDelete,
                0,
                Some(dd),
                dfound,
                dhow,
                None,
                None,
                0,
                None,
            );
        }
    }

    /// Records `OperatorDelete` and `Destructor` on `CXXDeleteExpr` `expr`.
    pub(crate) fn note_token_less_delete(
        &mut self,
        expr: ExprId,
        loc: Loc,
        op_delete: Option<DeclId>,
        dtor: Option<DeclId>,
    ) {
        if let Some(del) = op_delete {
            let (dd, dfound) = self.written_fn_found(del);
            let dhow = if self.kind_of(dd) == DeclKind::CXXMethod {
                RefLookup::Member
            } else {
                RefLookup::Qualified
            };
            self.push_token_less_row(
                TokenLessCause::Expr(expr),
                loc,
                TokenLessRole::OperatorDelete,
                0,
                Some(dd),
                dfound,
                dhow,
                None,
                None,
                0,
                None,
            );
        }
        match dtor {
            Some(d) => {
                self.push_token_less_row(
                    TokenLessCause::Expr(expr),
                    loc,
                    TokenLessRole::Destructor,
                    0,
                    Some(d),
                    None,
                    RefLookup::Member,
                    None,
                    None,
                    0,
                    None,
                );
            }
            None => {
                self.push_token_less_row(
                    TokenLessCause::Expr(expr),
                    loc,
                    TokenLessRole::Destructor,
                    0,
                    None,
                    None,
                    RefLookup::Builtin,
                    None,
                    None,
                    0,
                    None,
                );
            }
        }
    }

    // -- 5. Coroutines (§18.15.2) --------------------------------------------

    /// Extracts `(entity, found)` from a coroutine helper call expression.
    fn coro_call_target(&self, call: ExprId) -> Option<(DeclId, Option<DeclId>)> {
        let mut x = call;
        for _ in 0..32 {
            match self.ast.exprs.get(x).kind() {
                ExprKind::ExprWithCleanups
                | ExprKind::ImplicitCastExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::ConstantExpr => {
                    x = self.ast.exprs.operand(x);
                }
                ExprKind::CallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr => {
                    return self.written_callee(self.ast.exprs.callee(x));
                }
                _ => return None,
            }
        }
        None
    }

    /// Records a promise/awaiter member call for `cause`/`role`, attaching any
    /// stashed selection attempts from `call` to the recorded row.
    pub(crate) fn note_token_less_coro_member(
        &mut self,
        cause: TokenLessCause,
        loc: Loc,
        role: TokenLessRole,
        call: ExprId,
    ) -> Option<kiln_ast::written_refs::TokenLessId> {
        let mut attempts = self.take_expr_attempts(call);
        let peeled = self.written_oper_peel(call);
        if peeled != call {
            let more = self.take_expr_attempts(peeled);
            if !more.is_unused() {
                self.merge_attempts(&mut attempts, more);
            }
        }
        let id = if let Some((d, found)) = self.coro_call_target(call) {
            self.push_token_less_row(
                cause,
                loc,
                role,
                0,
                Some(d),
                found,
                RefLookup::Member,
                None,
                None,
                0,
                None,
            )
        } else {
            None
        };
        if !attempts.is_unused() {
            let perf = id
                .map(|tl| crate::performer::Performer::hook(tl, loc))
                .or_else(|| self.existing_token_less_performer(loc, role));
            if let Some(perf) = perf {
                self.attach_selection_attempts(perf, attempts);
            } else {
                self.propagate_selection_attempts(attempts);
            }
        }
        id
    }

    /// Records `OperatorCoAwait` (or built-in when none applies) plus
    /// `AwaitReady`, `AwaitSuspend`, and `AwaitResume` on `coawait_expr`.
    #[allow(clippy::too_many_arguments, reason = "the parts of one await/yield expression")]
    pub(crate) fn note_token_less_coawait_parts(
        &mut self,
        coawait_expr: ExprId,
        loc: Loc,
        awaitable: ExprId,
        awaiter: ExprId,
        ready: ExprId,
        suspend: ExprId,
        resume: ExprId,
        ord_set: Option<OperSetId>,
    ) {
        let cause = TokenLessCause::Expr(coawait_expr);
        let aw = self.written_oper_peel(awaiter);
        let id = if self.ast.exprs.get(aw).kind() == ExprKind::CXXOperatorCallExpr
            && self.ast.exprs.operator_call_op(aw) == OO::Coawait
            && self.ast.exprs.get(aw).loc() == loc
        {
            self.record_token_less_oper_call(
                cause,
                loc,
                TokenLessRole::OperatorCoAwait,
                0,
                aw,
                0,
                None,
                ord_set,
                None,
                None,
                false,
            )
        } else {
            let decision = self.resolve_token_less_spec(
                loc,
                TokenLessRole::OperatorCoAwait,
                0,
                None,
                None,
                false,
            );
            if decision == TokenLessSpec::Skip {
                None
            } else {
                let spec = decision.key();
                let a = self.written_oper_unconverted(awaitable);
                let (adl, looked) = (!self.is_c() && self.overloadable_operand(a))
                    .then(|| self.token_less_adl_set(OO::Coawait, &[a], loc))
                    .unzip();
                let routes =
                    Some(self.intern_empty_complete_routes(&[DeclName::operator(OO::Coawait)]));
                let id = self.push_token_less_resolved(
                    cause,
                    loc,
                    spec,
                    TokenLessRole::OperatorCoAwait,
                    0,
                    None,
                    None,
                    RefLookup::Builtin,
                    None,
                    adl,
                    routes,
                    0,
                );
                self.note_token_less_lookup(id, looked.as_deref());
                id
            }
        };
        self.note_token_less_udir_candidates(id, loc, TokenLessRole::OperatorCoAwait, false);
        self.note_token_less_coro_member(cause, loc, TokenLessRole::AwaitReady, ready);
        // `suspend` may wrap `await_suspend(h).address()` for symmetric transfer;
        // unwrap `.address()` to reach `await_suspend`.
        let mut susp = self.written_oper_peel(suspend);
        if self.ast.exprs.get(susp).kind() == ExprKind::CXXMemberCallExpr {
            let callee = self.written_oper_peel(self.ast.exprs.callee(susp));
            if self.ast.exprs.get(callee).kind() == ExprKind::MemberExpr {
                let name = self.ast.decls.get(self.ast.exprs.decl(callee)).name();
                if name.as_ident().is_some_and(|s| s == self.intern("address")) {
                    susp = self.ast.exprs.operand(callee);
                }
            }
        }
        self.note_token_less_coro_member(cause, loc, TokenLessRole::AwaitSuspend, susp);
        self.note_token_less_coro_member(cause, loc, TokenLessRole::AwaitResume, resume);
    }

    /// The `OperatorCoAwait` row at `loc` holds what the lookup of `operator
    /// co_await` completed. The choices are on `operand`: with no such
    /// operator the operand itself is the awaiter (WP-5819).
    pub(crate) fn attach_coawait_operand_attempts(&mut self, operand: ExprId, loc: Loc) {
        let attempts = self.take_expr_attempts(operand);
        if attempts.is_unused() {
            return;
        }
        match self.existing_token_less_performer(loc, TokenLessRole::OperatorCoAwait) {
            Some(perf) => self.attach_selection_attempts(perf, attempts),
            None => self.propagate_selection_attempts(attempts),
        }
    }

    /// Records the promise lifecycle hooks and frame allocation/deallocation
    /// on `CoroutineBodyStmt` `body_stmt`.
    #[allow(clippy::too_many_arguments, reason = "fields of CoroutineBodyData")]
    pub(crate) fn note_token_less_coro_body(
        &mut self,
        body_stmt: StmtId,
        floc: Loc,
        gro: ExprId,
        init_suspend: ExprId,
        final_suspend: ExprId,
        on_exception: Option<StmtId>,
        on_fallthrough: Option<StmtId>,
        alloc_fail: Option<DeclId>,
        allocate: ExprId,
        deallocate: ExprId,
    ) {
        let cause = TokenLessCause::Stmt(body_stmt);
        self.note_token_less_coro_member(cause, floc, TokenLessRole::PromiseGetReturnObject, gro);
        let init_aw = self.written_oper_peel(init_suspend);
        if let Some(parts) = self.ast.exprs.coawait_parts(init_aw, &self.ast.lists) {
            self.note_token_less_coro_member(
                cause,
                floc,
                TokenLessRole::PromiseInitialSuspend,
                parts.operand,
            );
        }
        let fin_aw = self.written_oper_peel(final_suspend);
        if let Some(parts) = self.ast.exprs.coawait_parts(fin_aw, &self.ast.lists) {
            self.note_token_less_coro_member(
                cause,
                floc,
                TokenLessRole::PromiseFinalSuspend,
                parts.operand,
            );
        }
        if let Some(exc) = on_exception
            && self.ast.stmts.get(exc).kind() == kiln_ast::stmt::StmtKind::ExprStmt
        {
            let e = self.ast.stmts.expr_stmt_expr(exc);
            self.note_token_less_coro_member(
                cause,
                floc,
                TokenLessRole::PromiseUnhandledException,
                e,
            );
        }
        if let Some(ft) = on_fallthrough
            && self.ast.stmts.get(ft).kind() == kiln_ast::stmt::StmtKind::CoreturnStmt
            && let Some(c) = self.ast.stmts.coreturn_promise_call(ft)
        {
            self.note_token_less_coro_member(cause, floc, TokenLessRole::PromiseReturnVoid, c);
        }
        if let Some(m) = alloc_fail {
            let (d, found) = self.written_fn_found(m);
            self.push_token_less_row(
                cause,
                floc,
                TokenLessRole::PromiseGetReturnObjectOnAllocFailure,
                0,
                Some(d),
                found,
                RefLookup::Member,
                None,
                None,
                0,
                None,
            );
        }
        for (role, call) in
            [(TokenLessRole::OperatorNew, allocate), (TokenLessRole::OperatorDelete, deallocate)]
        {
            if let Some((d, found)) = self.coro_call_target(call) {
                let how = if self.kind_of(d) == DeclKind::CXXMethod {
                    RefLookup::Member
                } else {
                    RefLookup::Qualified
                };
                self.push_token_less_row(
                    cause,
                    floc,
                    role,
                    0,
                    Some(d),
                    found,
                    how,
                    None,
                    None,
                    0,
                    None,
                );
            }
        }
    }

    // -- 6. Defaulted comparisons (§18.15.2) ---------------------------------

    /// The `decl-init` row at the declarator-id of defaulted comparison `f`,
    /// found deleted after its subobject comparisons looked up non-member
    /// operators: the deletion drops their `defaulted-cmp-member` rows, so
    /// this row stands for those lookups in the witness query (spec/ast.md
    /// §18.15.2, §18.16.7, WP-5437). It is made whether or not keys are
    /// recorded, and keyed as a subobject row would be, else by the
    /// innermost instantiation frame's entity.
    pub(crate) fn note_token_less_cmp_lookups(&mut self, f: DeclId) {
        let loc = self.ast.decls.get(self.ast.definition(f).unwrap_or(f)).loc();
        if !loc.is_valid() {
            return;
        }
        let override_spec = if self.inst.stack.is_empty() && self.ast.instantiated_from(f).is_some()
        {
            self.ast.decls.get(f).ctx().map(|c| self.ast.first(c))
        } else {
            None
        };
        let spec = match self.resolve_token_less_spec(
            loc,
            TokenLessRole::DeclInit,
            0,
            None,
            override_spec,
            true,
        ) {
            TokenLessSpec::Skip => match self.token_less_frame_owner() {
                Some(owner) => Some(owner),
                None => return,
            },
            decision => decision.key(),
        };
        let _ = self.push_token_less_resolved(
            TokenLessCause::Decl(self.ast.first(f)),
            loc,
            spec,
            TokenLessRole::DeclInit,
            0,
            None,
            None,
            RefLookup::None,
            None,
            None,
            None,
            0,
        );
    }

    /// Builds one `TokenLessSelection` row for a subobject comparison in
    /// defaulted comparison `f` at `index` (buffered in `analyze_cmp` and
    /// committed only if `f` is not deleted).
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "candidate facts from analyze_cmp"
    )]
    pub(crate) fn make_token_less_defaulted_cmp(
        &mut self,
        f: DeclId,
        index: u32,
        op: OO,
        xi: ExprId,
        overloadable: bool,
        decl: Option<DeclId>,
        found: DeclId,
        rewrite: Rewrite,
        adl_only: bool,
    ) -> Option<(TokenLessSelection, Option<Arc<CallLookup>>)> {
        let first_f = self.ast.first(f);
        let loc = self.ast.decls.get(f).loc();
        if !loc.is_valid() {
            return None;
        }
        let override_spec = if self.inst.stack.is_empty() && self.ast.instantiated_from(f).is_some()
        {
            self.ast.decls.get(f).ctx().map(|c| self.ast.first(c))
        } else {
            None
        };
        let norm_entity = decl.map(|fd| self.ast.first(fd));
        let decision = self.resolve_token_less_spec(
            loc,
            TokenLessRole::DefaultedCmpMember,
            index,
            norm_entity,
            override_spec,
            true,
        );
        if decision == TokenLessSpec::Skip {
            return None;
        }
        let spec = decision.key();
        let flags = match rewrite {
            Rewrite::None => 0,
            Rewrite::Different => REF_REWRITTEN,
            Rewrite::Reversed | Rewrite::DifferentReversed => REF_REWRITTEN | REF_REVERSED,
        };
        let names = self.oper_lookup_names(op, true);
        let looked = (!self.is_c() && (overloadable || decl.is_some()))
            .then(|| self.token_less_adl_set(op, &[xi, xi], loc));
        let (adl_id, looked) = looked.unzip();
        let (entity, found, how, udir, adl, routes) = if let Some(fd) = decl {
            let entity = norm_entity.expect("decl is Some");
            let found_decl = if found != fd && self.kind_of(found) == DeclKind::UsingShadow {
                Some(found)
            } else {
                self.ast
                    .spec_info(fd)
                    .map(|(_, i)| self.ast.first(i.template))
                    .filter(|&t| t != entity)
            };
            let found_decl = found_decl.map(|x| self.ast.first(x)).filter(|&x| x != entity);
            if matches!(self.kind_of(fd), DeclKind::CXXMethod | DeclKind::CXXConversion) {
                let routes = Some(self.intern_empty_complete_routes(&names));
                (Some(entity), found_decl, RefLookup::Member, None, adl_id, routes)
            } else {
                let looked_op = if rewrite == Rewrite::None {
                    op
                } else {
                    match op {
                        OO::ExclaimEqual => OO::EqualEqual,
                        OO::Less | OO::LessEqual | OO::Greater | OO::GreaterEqual => OO::Spaceship,
                        _ => op,
                    }
                };
                let dn = DeclName::operator(looked_op);
                let ord: Option<Vec<(DeclId, DeclId)>> = self.cmp_lookups_of(first_f).map(|v| {
                    v.iter()
                        .copied()
                        .filter(|&(d, _)| self.ast.decls.get(self.ast.strip_shadow(d)).name() == dn)
                        .collect()
                });
                let stored = self.cmp_ord_routes_of(first_f);
                let how = if adl_only { RefLookup::Adl } else { RefLookup::Unqualified };
                let (how, udir, adl, routes) = match looked.as_deref() {
                    Some(l) => self.token_less_nonmember_oper_prov(
                        dn,
                        &names,
                        entity,
                        found_decl,
                        l,
                        adl_only,
                        ord.as_deref(),
                        stored.as_deref(),
                    ),
                    None => (how, None, None, None),
                };
                (Some(entity), found_decl, how, udir, adl, routes)
            }
        } else {
            let routes = Some(self.intern_empty_complete_routes(&names));
            (None, None, RefLookup::Builtin, None, adl_id, routes)
        };
        let row = TokenLessSelection {
            cause: TokenLessCause::Decl(first_f),
            loc,
            holder: Some(spec.map_or(f, |s| self.token_less_pattern_holder(f, s))),
            spec,
            entity,
            found,
            udir,
            adl,
            routes,
            index,
            role: TokenLessRole::DefaultedCmpMember,
            how,
            flags,
        };
        Some((row, looked))
    }
}
