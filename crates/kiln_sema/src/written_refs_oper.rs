//! Stage 6 of the written-reference table (spec/ast.md §18.13, WP-2820):
//! the operator token of an operator expression whose overload resolution
//! selected a function, and the ud-suffix of a user-defined literal. The
//! parser calls these with the expression it just built at the token; the
//! facts are read from that expression (no sema side state), and no entry
//! is made during instantiation or when recording is off (one branch).
//!
//! Stage 6b (WP-2910): a dependent operator in a template pattern gets a
//! `DEPENDENT` entry with its definition-context found set, and each
//! instantiation that reaches the token a per-specialization row read off
//! the rebuilt expression (`note_written_spec_oper`, and per application
//! of a fold-expression's expansion, `note_written_spec_fold`).
//!
//! Stage 6c (WP-2911): the `new` and `delete` keywords of new- and
//! delete-expressions naming the allocation or deallocation function
//! selected, and the `co_await` keyword naming the `operator co_await`
//! applied (`note_written_new_delete`, `note_written_coawait`), with the
//! same dependent entries and rows.
//!
//! Operator name searches (WP-3849, spec/ast.md §18.13.10): each
//! `operator` row of an operator expression also records every operator
//! name overload resolution searched and how (`written_oper_search`, run
//! where the row's argument-dependent lookup already ran, sharing its
//! associated set).

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{BinaryOp, CastKind, ExprDeps, ExprFlags, ExprKind, UnaryOp};
use kiln_ast::ids::RawId;
use kiln_ast::names::{DeclName, OverloadedOperator as OO};
use kiln_ast::written_refs::{
    AdlReach, AdlSet, AdlSetId, FOUND_ADL, FoundDecl, FoundSetId, OperSearch, PatternNode,
    REF_BUILTIN, REF_DEPENDENT, REF_REVERSED, REF_REWRITTEN, REF_UNRESOLVED, ROUTES_COMPLETE,
    RefLookup, RefQualifier, RefRole, RouteSetId, SEARCH_ADL, SEARCH_CONVERSIONS, SEARCH_MEMBER,
    SEARCH_MEMBER_REVERSED, SEARCH_PER_INSTANTIATION, SEARCH_UNQUALIFIED, SPEC_BUILTIN, SpecRefId,
    WrittenRefId, search_names, search_reversible,
};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, Span};

use crate::Sema;
use crate::lookup::AppliedArrow;
use crate::overload::adl::AdlFacts;
use crate::written_keys::RowKeys;

/// What one dependent operator token selected in one specialization
/// (spec/ast.md §18.13.6): the rows it gets.
#[derive(Clone, Debug)]
enum OperSel {
    /// A function (`found` when it differs), with the row's flags
    /// (`REWRITTEN`, `REVERSED`), the `how` its lookup says, its
    /// lookup-context (naming) class for `Member`/`Qualified` class lookups,
    /// its associated set and argument-dependent lookup mark when ADL ran
    /// (spec/ast.md §18.17.1), its lookup routes (WP-3885), and the
    /// operator name searches (WP-3849).
    Fn(
        (DeclId, Option<DeclId>),
        u8,
        Option<RefLookup>,
        Option<DeclId>,
        Option<(AdlSet, usize)>,
        Option<RouteSetId>,
        Option<OperSearch>,
    ),
    /// A built-in candidate or no operator function at all, with its
    /// associated set when operator overload resolution ran ADL on a class
    /// or enumeration operand (WP-3701) and its argument-dependent lookup
    /// mark (spec/ast.md §18.17.1), its lookup routes (WP-3885), and the
    /// operator name searches when overload resolution ran (WP-3849).
    Builtin(Option<(AdlSet, usize)>, Option<RouteSetId>, Option<OperSearch>),
    /// Overload resolution failed (diagnosed or SFINAE), carrying its
    /// associated set (when ADL ran) and lookup routes (WP-4730).
    Unresolved(Option<(AdlSet, usize)>, Option<RouteSetId>),
    /// Still dependent (a generic lambda's body rebuilt by the enclosing
    /// template's instantiation): the rebuilt node stands for the entry.
    Dependent,
}

impl Sema<'_, '_> {
    /// Records the operator token `tok` of the operator expression `e`
    /// the parser just built (spec/ast.md §18.13): `at` is the location
    /// sema built the operator call at (the token's own, except for the
    /// comma of a C-style cast's parenthesized operand, built at the `(`
    /// as clang does), `close` the `]` or `)` of a subscript or call
    /// (`Loc::INVALID` otherwise), `operands` the operands as written (the
    /// callee object first for a call). An overloaded operator gets an
    /// `operator` entry naming the selected function (two for a
    /// comparison rewritten through `operator<=>` whose comparison with
    /// zero is overloaded); a built-in one none; a failed resolution with
    /// a class or enumeration operand an `UNRESOLVED` entry. A dependent
    /// operator in a template pattern that could select a function gets a
    /// `DEPENDENT` entry, its rows made by each instantiation (§18.13.6).
    /// Attaches stashed expression attempts to every `WrittenRefId` pushed since
    /// `before`, or propagates them if no entry was created (WP-4790).
    fn finish_written_oper_attempts(
        &mut self,
        before: usize,
        head: Loc,
        mut attempts: crate::written_keys::AttemptBuf,
        extra: ExprId,
    ) {
        let more = self.take_expr_attempts(extra);
        if !more.is_unused() {
            self.merge_attempts(&mut attempts, more);
        }
        if attempts.is_unused() {
            self.recycle_attempt_vec(attempts);
            return;
        }
        let after = self.ast.written_refs.len();
        if before < after {
            let performers: Vec<_> = (before..after)
                .filter_map(|i| {
                    self.ast
                        .written_refs
                        .entry_id_at(i)
                        .map(|(id, _)| crate::performer::Performer::written_expr(id, head))
                })
                .collect();
            self.attach_selection_attempts_to_places(&performers, attempts);
        } else {
            self.propagate_selection_attempts(attempts);
        }
    }

    /// Attaches stashed expression attempts to every live `SpecRefId` pushed
    /// per operator token slot `(before, after, head)` (pairing each slot's
    /// rows with that slot's own AST/token head location, e.g., both operator
    /// tokens of a binary fold), falling back to `fallback_entry`'s `SpecEntry`
    /// place when no spec row was created (for example a failed call inside a
    /// `requires`-expression), or propagates them otherwise (WP-4790, WP-5123).
    fn finish_spec_oper_attempts(
        &mut self,
        slots: &[(usize, usize, Loc)],
        mut attempts: crate::written_keys::AttemptBuf,
        extra: ExprId,
        fallback_entry: Option<WrittenRefId>,
    ) {
        let more = self.take_expr_attempts(extra);
        if !more.is_unused() {
            self.merge_attempts(&mut attempts, more);
        }
        if attempts.is_unused() {
            self.recycle_attempt_vec(attempts);
            return;
        }
        let mut performers = Vec::new();
        for &(before, after, head) in slots {
            for i in before..after {
                if let Some((sid, _)) = self.ast.written_refs.spec_id_at(i) {
                    performers.push(crate::performer::Performer::spec_expr(sid, head));
                }
            }
        }
        if performers.is_empty()
            && !self.has_local_attempt_sink()
            && let Some(&(_, _, head)) = slots.first()
            && let Some(p) = fallback_entry.and_then(|w| {
                self.performer_for_pattern_entry(w, head, crate::performer::SiteKind::ExprRow)
            })
        {
            self.attach_selection_attempts(p, attempts);
            return;
        }
        self.attach_selection_attempts_to_places(&performers, attempts);
    }

    /// The AST/token head location of dependent operator pattern `pattern` at
    /// `slot`: its carried `pattern_head`, else `member_op_loc` for a `->`
    /// member access, else `pattern`'s own AST location (WP-5123).
    fn oper_pattern_head(&self, pattern: ExprId, slot: u8) -> Option<Loc> {
        let node = PatternNode::Oper(pattern, slot);
        self.ast
            .written_refs
            .pattern_head(node)
            .or_else(|| {
                matches!(
                    self.ast.exprs.get(pattern).kind(),
                    ExprKind::CXXDependentScopeMemberExpr
                        | ExprKind::MemberExpr
                        | ExprKind::CXXPseudoDestructorExpr
                )
                .then(|| self.ast.templates.member_op_loc.get(pattern).copied())
                .flatten()
            })
            .or_else(|| {
                let l = self.ast.exprs.get(pattern).loc();
                l.is_valid().then_some(l)
            })
    }

    pub fn note_written_operator(
        &mut self,
        e: ExprId,
        tok: Span,
        at: Loc,
        close: Loc,
        operands: &[ExprId],
    ) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let attempts = self.take_expr_attempts(e);
        let before = self.ast.written_refs.len();
        let x = self.written_oper_peel(e);
        let n = *self.ast.exprs.get(x);
        if n.is_type_dependent() && !self.is_err_expr(x) {
            if self.written_oper_may_select(x, close, operands) {
                self.push_written_dependent_oper(x, 0, tok, close, None);
            }
            self.finish_written_oper_attempts(before, tok.lo, attempts, x);
            return;
        }
        match n.kind() {
            ExprKind::CXXOperatorCallExpr if n.loc() == at => {
                let op = self.ast.exprs.operator_call_op(x);
                self.push_written_oper_call(x, tok, close, 0, op, operands);
            }
            ExprKind::CXXRewrittenBinaryOperator if n.loc() == at => {
                self.note_written_rewritten(x, tok);
            }
            ExprKind::CallExpr => {
                // A surrogate call function ([over.call.object]/2): the
                // callee is the object implicitly converted to a pointer
                // to function.
                if let Some((d, f, _)) = self.written_surrogate(self.ast.exprs.callee(x))
                    && let Some(id) = self.push_written_oper(tok, (d, f), close, 0)
                {
                    let rs = self.intern_empty_complete_routes(&[DeclName::operator(OO::Call)]);
                    self.ast.written_refs.set_routes(id, rs);
                    let search = self.written_surrogate_search(operands);
                    self.ast.written_refs.set_search(id, search);
                }
            }
            _ if self.is_err_expr(x) => self.note_written_oper_failure(tok, at, close, operands),
            _ => self.note_written_oper_builtin(x, tok, at, close, operands),
        }
        self.note_written_oper_udir_candidates(before, at);
        if self.in_template()
            && self.ast.written_refs.subst_keys_on()
            && before < self.ast.written_refs.len()
            && let Some((id, _)) = self.ast.written_refs.entry_id_at(before)
        {
            let perf = Some(crate::performer::Performer::written_expr(id, tok.lo));
            self.note_expr_row_place(e, perf);
            if x != e {
                self.note_expr_row_place(x, perf);
            }
        }
        self.finish_written_oper_attempts(before, tok.lo, attempts, x);
    }

    /// Gives the `operator` entries pushed since `before` the candidate
    /// routes through using-directives of the operator's unqualified
    /// lookups at `at` (spec/ast.md §18.16.7, WP-5417). The entries of a
    /// comparison rewritten through `operator<=>` share them: both
    /// lookups ran at the operator for the same names. Lookups of more
    /// than one operator at `at` record nothing.
    fn note_written_oper_udir_candidates(&mut self, before: usize, at: Loc) {
        let Some(found) = self.written_walk_prov.oper_udir_candidates.remove(&at) else { return };
        let [(_, rs)] = found[..] else { return };
        for i in before..self.ast.written_refs.len() {
            if let Some((id, r)) = self.ast.written_refs.entry_id_at(i)
                && r.role == RefRole::Operator
                && r.flags & REF_DEPENDENT == 0
            {
                self.ast.written_refs.set_udir_candidates(id, rs);
            }
        }
    }

    /// Records the `->` at `tok` of the class member access `e` whose
    /// object expression was `base`: one entry per `operator->` the
    /// chain applied, in application order ([over.ref]/1, spec/ast.md
    /// §18.13); `UNRESOLVED` when `base` has class type and no
    /// `operator->` was applied (diagnosed); nothing for a built-in `->`.
    /// A `base` of a dependent type that could be a class gets a
    /// `DEPENDENT` entry, with no found set ([over.ref]: member
    /// candidates only) and a row per `operator->` each instantiation
    /// applies (§18.13.6).
    pub fn note_written_arrow(&mut self, e: ExprId, base: ExprId, tok: Span) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        if self.ast.exprs.get(base).is_type_dependent() {
            let x = self.written_oper_peel(e);
            if !self.contains_errors(base)
                && !self.is_err_expr(x)
                && self.is_dependent_overloadable(self.ety(base))
            {
                self.push_written_dependent_oper(x, 0, tok, Loc::INVALID, Some(OO::Arrow));
            }
            return;
        }
        if self.ast.types.as_record(self.ety(base)).is_none() || self.contains_errors(base) {
            return;
        }
        // The outermost `operator->` call at the token: the member
        // access's object, or within a failed access's recovery.
        let mut chain = Vec::new();
        let mut cur = self.written_arrow_outermost(e, tok.lo);
        while let Some(c) = cur.map(|c| self.written_oper_peel(c))
            && self.ast.exprs.get(c).kind() == ExprKind::CXXOperatorCallExpr
            && self.ast.exprs.operator_call_op(c) == OO::Arrow
            && self.ast.exprs.get(c).loc() == tok.lo
        {
            chain.push(c);
            cur = self.ast.lists.iter::<ExprId>(self.ast.exprs.call_args(c)).next();
        }
        if chain.is_empty() {
            let before = self.ast.written_refs.len();
            if let Some(id) = self.push_written_oper_unresolved(tok, Loc::INVALID) {
                let rs = self.intern_empty_complete_routes(&[DeclName::operator(OO::Arrow)]);
                self.ast.written_refs.set_routes(id, rs);
            }
            let attempts = self.take_expr_attempts(base);
            self.finish_written_oper_attempts(before, tok.lo, attempts, e);
            return;
        }
        // The outermost call is the last applied.
        for &c in chain.iter().rev() {
            let before = self.ast.written_refs.len();
            self.push_written_oper_call(c, tok, Loc::INVALID, 0, OO::Arrow, &[]);
            let attempts = self.take_expr_attempts(c);
            self.finish_written_oper_attempts(before, tok.lo, attempts, base);
        }
    }

    /// The first `operator->` call at `at` in a breadth-first walk of
    /// `e` (bounded: a member access's object is its first child).
    fn written_arrow_outermost(&self, e: ExprId, at: Loc) -> Option<ExprId> {
        let ex = &self.ast.exprs;
        let mut queue = std::collections::VecDeque::from([e]);
        let mut kids = Vec::new();
        for _ in 0..64 {
            let c = queue.pop_front()?;
            let n = ex.get(c);
            if n.kind() == ExprKind::CXXOperatorCallExpr
                && n.loc() == at
                && ex.operator_call_op(c) == OO::Arrow
            {
                return Some(c);
            }
            kids.clear();
            ex.children_into(c, &self.ast.lists, &mut kids);
            queue.extend(kids.iter().copied());
        }
        None
    }

    /// Records the ud-suffixes `suffixes` (each the suffix within its
    /// literal token, one per suffixed piece of a string concatenation)
    /// of the user-defined literal `e` the parser just built: role
    /// `ud-suffix`, the literal operator (a literal operator template's
    /// specialization, `found` the template) or `UNRESOLVED` when none
    /// matched (spec/ast.md §18.13.4).
    pub fn note_written_udl(&mut self, e: ExprId, suffixes: &[Span]) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let x = self.written_oper_peel(e);
        let target = if self.ast.is_udl_call(x) {
            self.written_callee(self.ast.exprs.callee(x))
        } else {
            None
        };
        let (entity, found, flags) = match target {
            Some((d, f)) => (Some(d), f, 0),
            None => (None, None, REF_UNRESOLVED),
        };
        let last_udl = self.written_walk_prov.last_udl.take().filter(|(ex, ..)| *ex == e);
        let routes = if let Some((d, found)) = target {
            let winner_key = self.winner_lookup_key(d);
            let name = self.ast.decls.get(winner_key).name();
            if name == DeclName::EMPTY {
                None
            } else {
                let (ord_routes, ord_ok) = match last_udl.as_ref() {
                    Some((_, _, _, p)) => {
                        self.collect_ordinary_routes_from_walk(winner_key, name, p)
                    }
                    None => (Vec::new(), false),
                };
                let routes = self.intern_nonmember_routes(
                    RefLookup::Unqualified,
                    &[name],
                    ord_routes,
                    ord_ok,
                    Vec::new(),
                );
                let udir = last_udl.as_ref().map(|(_, _, _, p)| {
                    self.written_udir_from_walk(winner_key, found.unwrap_or(d), name, p)
                });
                Some((routes, udir))
            }
        } else {
            let rs = if let Some((_, name, decls, p)) = last_udl.as_ref() {
                let (ord_routes, ord_ok) = self.collect_walk_failed_ord_routes(*name, decls, p);
                if ord_ok {
                    self.ast.written_refs.intern_routes(&[*name], &ord_routes, ROUTES_COMPLETE)
                } else {
                    self.ast.written_refs.intern_routes(&[*name], &[], 0)
                }
            } else {
                self.ast.written_refs.intern_routes(&[], &[], 0)
            };
            Some((rs, None))
        };
        let cands = last_udl
            .as_ref()
            .map(|(_, name, decls, p)| self.udir_candidate_routes(&[*name], &[(p, decls)]));
        let mut performers = Vec::new();
        for &range in suffixes {
            let r = self.push_written_ref(
                range,
                entity,
                found,
                RefRole::UdSuffix,
                RefQualifier::NONE,
                flags,
            );
            if let Some(id) = r {
                performers.push(crate::performer::Performer::written_expr(id, range.lo));
                if let Some(cands) = cands {
                    self.ast.written_refs.set_udir_candidates(id, cands);
                }
                if let Some((rs, udir)) = routes {
                    self.ast.written_refs.set_routes(id, rs);
                    if let Some(udir) = udir {
                        self.set_written_udir(id, udir);
                    }
                }
            }
            debug_assert!(r.is_some(), "recording is on");
        }
        let mut attempts = self.take_expr_attempts(e);
        let more = self.take_expr_attempts(x);
        if !more.is_unused() {
            self.merge_attempts(&mut attempts, more);
        }
        self.attach_selection_attempts_to_places(&performers, attempts);
    }

    /// Records the keyword of the new- or delete-expression `e` the parser
    /// just built (spec/ast.md §18.13.6, stage 6c): `tok` the `new`
    /// keyword, or `delete` (`delete[]` as one range over its three
    /// tokens, measured before the operand, [`Sema::measure_written_name`]),
    /// `colon` the `::` of `::new` / `::delete` (the entry's
    /// qualifier is then `GLOBAL`, the `::` its lead). The entry names the
    /// allocation function ([expr.new]/12) or deallocation function
    /// ([expr.delete]/9-11) the expression selected, `how=qualified`
    /// (looked up in the class's scope, then the global scope); the
    /// deallocation function a new-expression calls when the
    /// initialization throws and the destructor a `delete` calls have no
    /// token and no entry. A dependent one (its type or an operand
    /// dependent, so nothing was selected) gets a `DEPENDENT` entry with no
    /// found set and a row per specialization; a failed one whose operands
    /// are not erroneous an `UNRESOLVED` entry.
    pub fn note_written_new_delete(
        &mut self,
        e: ExprId,
        tok: crate::MeasuredName,
        colon: Option<Loc>,
    ) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let attempts = self.take_expr_attempts(e);
        let before = self.ast.written_refs.len();
        let x = self.written_oper_peel(e);
        let mut kids = Vec::new();
        self.ast.exprs.children_into(x, &self.ast.lists, &mut kids);
        if kids.iter().any(|&k| self.contains_errors(k)) {
            self.finish_written_oper_attempts(before, tok.written.lo, attempts, x);
            return;
        }
        let q = match colon {
            Some(c) => self.ast.written_refs.global_link(c),
            None => RefQualifier::NONE,
        };
        if self.is_err_expr(x) {
            self.push_written_ref_at(tok, None, None, RefRole::Operator, q, REF_UNRESOLVED);
            self.finish_written_oper_attempts(before, tok.written.lo, attempts, x);
            return;
        }
        match self.written_alloc_fn(x) {
            Some(f) => {
                let target = self.written_fn_found(f);
                let id = self.push_written_ref_at(
                    tok,
                    Some(target.0),
                    target.1,
                    RefRole::Operator,
                    q,
                    0,
                );
                if let Some(id) = id {
                    self.ast.written_refs.set_how(id, RefLookup::Qualified);
                    self.ast.written_refs.set_using_directive(id, None);
                    let perf = Some(crate::performer::Performer::written_expr(id, tok.written.lo));
                    self.note_expr_row_place(e, perf);
                    if x != e {
                        self.note_expr_row_place(x, perf);
                    }
                }
            }
            None if self.written_alloc_dependent(x) => {
                if let Some(id) =
                    self.push_written_ref_at(tok, None, None, RefRole::Operator, q, REF_DEPENDENT)
                {
                    let node = PatternNode::Oper(x, 0);
                    self.ast.written_refs.note_pattern_node(node, id);
                    self.ast.written_refs.note_pattern_head(node, tok.written.lo);
                }
            }
            _ => {}
        }
        self.finish_written_oper_attempts(before, tok.written.lo, attempts, x);
    }

    /// Records the `co_await` keyword `tok` of the await-expression `e`
    /// the parser just built ([expr.await]/3.3, spec/ast.md §18.13.6): an
    /// entry naming the `operator co_await` applied (member or not) to the
    /// operand, or to the result of the promise's `await_transform`; a
    /// `REF_BUILTIN` entry (`how=builtin`) carrying the awaitable's ADL set
    /// when no `operator co_await` applies (the awaitable is its own
    /// awaiter; WP-3790). The `await_transform`, `await_ready`,
    /// `await_suspend` and `await_resume` calls, `co_yield` and the initial
    /// and final suspend points have no token of their own: no entry (their
    /// selections live in the token-less table, §18.15). In a coroutine
    /// template (a `DependentCoawaitExpr`, its promise known only per
    /// specialization) a `DEPENDENT` entry with the definition's
    /// unqualified lookup of `operator co_await` as its found set (open to
    /// argument-dependent lookup) and a row per specialization; a failed
    /// one whose operand is not erroneous an `UNRESOLVED` entry.
    pub fn note_written_coawait(&mut self, e: ExprId, tok: Span) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let attempts = self.take_expr_attempts(e);
        let before = self.ast.written_refs.len();
        let x = self.written_oper_peel(e);
        let mut kids = Vec::new();
        self.ast.exprs.children_into(x, &self.ast.lists, &mut kids);
        match self.ast.exprs.get(x).kind() {
            ExprKind::DependentCoawaitExpr => {
                let o = self.ast.exprs.coawait_operand(x, &self.ast.lists);
                if self.contains_errors(o) {
                    self.finish_written_oper_attempts(before, tok.lo, attempts, x);
                    return;
                }
                let Some(id) = self.push_written_ref(
                    tok,
                    None,
                    None,
                    RefRole::Operator,
                    RefQualifier::NONE,
                    REF_DEPENDENT,
                ) else {
                    self.finish_written_oper_attempts(before, tok.lo, attempts, x);
                    return;
                };
                let node = PatternNode::Oper(x, 0);
                self.ast.written_refs.note_pattern_node(node, id);
                self.ast.written_refs.note_pattern_head(node, tok.lo);
                self.note_written_oper_found(id, x);
                self.note_written_dependent_search(id, x, Some(OO::Coawait));
            }
            ExprKind::CoawaitExpr => {
                if let Some(c) = self.written_coawait_call(x) {
                    let adl_args = self.written_call_unconverted_args(c);
                    self.push_written_oper_call(c, tok, Loc::INVALID, 0, OO::Coawait, &adl_args);
                } else if let Some(id) = self.push_written_ref(
                    tok,
                    None,
                    None,
                    RefRole::Operator,
                    RefQualifier::NONE,
                    REF_BUILTIN,
                ) {
                    self.ast.written_refs.set_how(id, RefLookup::Builtin);
                    if let Some((adl, search)) = self.written_coawait_builtin_adl(x) {
                        if let Some(p) = self.ast.exprs.coawait_parts(x, &self.ast.lists) {
                            self.note_oper_ordinary_of(id, OO::Coawait, &[p.common], tok.lo);
                        }
                        self.ast.written_refs.set_adl(id, adl.0);
                        self.ast.written_refs.set_search(id, search);
                    }
                    let rs = self.intern_empty_complete_routes(&[DeclName::operator(OO::Coawait)]);
                    self.ast.written_refs.set_routes(id, rs);
                }
                self.note_written_oper_udir_candidates(before, tok.lo);
            }
            _ if self.is_err_expr(x) && !kids.iter().any(|&k| self.contains_errors(k)) => {
                if let Some(id) = self.push_written_oper_unresolved(tok, Loc::INVALID) {
                    let dn = DeclName::operator(OO::Coawait);
                    let (found, prov) = self.lookup_operator_name_provenance(dn);
                    let (mut routes, ord_ok) =
                        self.collect_walk_failed_ord_routes(dn, &found.decls, &prov);
                    if !self.is_c()
                        && let Some(&op) = kids.first()
                        && self.overloadable_operand(op)
                    {
                        let l = self.oper_call_lookup(OO::Coawait, &[op], tok.lo);
                        let set = self.adl_set_of_lookup(&l);
                        self.ast.written_refs.set_adl(id, set);
                        self.note_oper_ordinary(id, &l);
                        for rt in self.collect_all_adl_routes(dn, &l.assoc) {
                            if !routes.contains(&rt) {
                                routes.push(rt);
                            }
                        }
                    }
                    let rs = if ord_ok {
                        self.ast.written_refs.intern_routes(&[dn], &routes, ROUTES_COMPLETE)
                    } else {
                        self.ast.written_refs.intern_routes(&[dn], &[], 0)
                    };
                    self.ast.written_refs.set_routes(id, rs);
                }
            }
            _ => {}
        }
        self.finish_written_oper_attempts(before, tok.lo, attempts, x);
    }

    /// The `operator co_await` call of the resolved await-expression `x`
    /// (a `CoawaitExpr`): its awaiter when that is an `operator co_await`
    /// call sema built at the keyword ([expr.await]/3.3), else `None`.
    fn written_coawait_call(&self, x: ExprId) -> Option<ExprId> {
        let ex = &self.ast.exprs;
        let parts = ex.coawait_parts(x, &self.ast.lists)?;
        let c = self.written_oper_peel(parts.common);
        (ex.get(c).kind() == ExprKind::CXXOperatorCallExpr
            && ex.operator_call_op(c) == OO::Coawait
            && ex.get(c).loc() == ex.get(x).loc())
        .then_some(c)
    }

    /// The associated ADL set of a resolved `CoawaitExpr` `x` when no
    /// `operator co_await` applied ([expr.await]/3.3, [over.match.oper]/1,
    /// WP-3790): computed on the awaitable (after `await_transform` when
    /// the promise had one — `parts.common` before temporary
    /// materialization).
    fn written_coawait_builtin_adl(&mut self, x: ExprId) -> Option<((AdlSet, usize), OperSearch)> {
        if self.is_c() {
            return None;
        }
        let parts = self.ast.exprs.coawait_parts(x, &self.ast.lists)?;
        let a = self.written_oper_unconverted(parts.common);
        if !self.overloadable_operand(a) {
            return None;
        }
        let loc = self.ast.exprs.get(x).loc();
        let (search, facts) = self.written_oper_search(OO::Coawait, &[a], loc, None, None);
        let f = facts?;
        Some(((self.adl_set_of_facts(&f), f.decls), search))
    }

    /// The allocation or deallocation function of the new- or
    /// delete-expression `x`: `None` when it selected none (dependent;
    /// see `written_alloc_dependent`) or `x` is neither.
    fn written_alloc_fn(&self, x: ExprId) -> Option<DeclId> {
        let ex = &self.ast.exprs;
        match ex.get(x).kind() {
            ExprKind::CXXNewExpr => ex.new_extra(x).operator_new,
            ExprKind::CXXDeleteExpr => ex.operator_delete(x),
            _ => None,
        }
    }

    /// Whether the new- or delete-expression `x`, which selected no
    /// function, is dependent: a new-expression whose type or operands
    /// are dependent, a delete-expression whose operand is type-dependent
    /// ([temp.dep.expr]/3).
    fn written_alloc_dependent(&self, x: ExprId) -> bool {
        // A dependent initializer can leave the allocation function fixed
        // at definition time, including after class template argument deduction.
        if self.written_alloc_fn(x).is_some() {
            return false;
        }
        let ex = &self.ast.exprs;
        match ex.get(x).kind() {
            ExprKind::CXXNewExpr => {
                ex.get(x).deps().intersects(ExprDeps::TYPE_VALUE_INST | ExprDeps::UNEXPANDED_PACK)
            }
            ExprKind::CXXDeleteExpr => ex.get(ex.delete_operand(x)).is_type_dependent(),
            _ => false,
        }
    }

    /// `f` with what lookup found when it differs: the template of an
    /// allocation function template's specialization.
    pub(crate) fn written_fn_found(&self, f: DeclId) -> (DeclId, Option<DeclId>) {
        (f, self.ast.spec_info(f).map(|(_, i)| i.template).filter(|&t| t != f))
    }

    /// Records the operator tokens `toks` (one for a unary fold, two for a
    /// binary one) of the fold-expression `e` the parser just built
    /// ([expr.prim.fold]): each a `DEPENDENT` entry with the fold's
    /// definition-context found set, the rows made per application of
    /// each expansion (spec/ast.md §18.13.6). Nothing when no operand
    /// could have class or enumeration type (a fold over a pack of
    /// `int` template parameters is built-in in every expansion), except
    /// for a binary `->*` fold, where an intermediate built-in `p ->* m`
    /// can produce a class or enumeration lvalue (WP-3842).
    pub fn note_written_fold(&mut self, e: ExprId, toks: &[Span]) {
        if !self.records_written_refs() || !self.inst.stack.is_empty() {
            return;
        }
        let n = *self.ast.exprs.get(e);
        if n.kind() != ExprKind::CXXFoldExpr {
            return;
        }
        let ops = [ExprId::from_raw(n.a()), ExprId::from_raw(n.b())];
        let binary_arrow_star = BinaryOp::from_u8(n.aux()) == Some(BinaryOp::PtrMemI)
            && ops[0].is_some()
            && ops[1].is_some();
        if ops.iter().flatten().any(|&o| self.contains_errors(o))
            || (!binary_arrow_star
                && !ops.iter().flatten().any(|&o| self.written_could_overload(o)))
        {
            return;
        }
        // The fold's lookup noted its mark at the `(` (the expression's
        // location; spec/ast.md §18.17.1): each operator token's entry
        // takes it.
        let w = self.take_own_lookup_mark(n.loc(), Loc::INVALID);
        for (slot, &tok) in (0u8..).zip(toks.iter().take(2)) {
            self.note_own_lookup_mark(tok.lo, w);
            self.push_written_dependent_oper(e, slot, tok, Loc::INVALID, None);
        }
    }

    /// True when operand `o` has a class or enumeration type, or a
    /// dependent type that may be one (not a pointer, array, function or
    /// pointer to member): overload resolution may run on it
    /// ([over.match.oper]/1).
    fn written_could_overload(&self, o: ExprId) -> bool {
        self.could_overload_operand(o)
    }

    /// Whether the type-dependent operator expression `x` built from
    /// `operands` (the callee or object first for `()` and `[]`, which
    /// have a `close`) may select a function in some specialization
    /// (spec/ast.md §18.13.6): an operand that may have class or
    /// enumeration type; for `[]`, `()` and `=`, whose candidates are
    /// members only ([over.sub], [over.call], [over.ass]), the object; a
    /// call only when its callee is not a function name (D12: the name
    /// has its own entry) and may be an object of class type.
    fn written_oper_may_select(&self, x: ExprId, close: Loc, operands: &[ExprId]) -> bool {
        if operands.iter().any(|&o| self.contains_errors(o)) {
            return false;
        }
        let ex = &self.ast.exprs;
        let n = ex.get(x);
        let assign = n.kind() == ExprKind::BinaryOperator && ex.binary_op(x) == BinaryOp::Assign;
        match operands {
            [] => false,
            [callee, ..] if close.is_valid() && n.kind() == ExprKind::CallExpr => {
                !self.written_names_function(*callee) && self.written_could_overload(*callee)
            }
            [obj, ..] if close.is_valid() || assign => self.written_could_overload(*obj),
            ops => ops.iter().any(|&o| self.written_could_overload(o)),
        }
    }

    /// True when the callee `c` of a call is a function name (D12 of
    /// spec/ast.md §18.13.6): an unresolved or dependent name, or a name
    /// or member access naming a function or an overload set.
    fn written_names_function(&self, c: ExprId) -> bool {
        let c = self.written_oper_peel(self.ignore_parens(c));
        let ex = &self.ast.exprs;
        match ex.get(c).kind() {
            ExprKind::UnresolvedLookupExpr
            | ExprKind::DependentScopeDeclRefExpr
            | ExprKind::CXXDependentScopeMemberExpr => true,
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                let d = ex.decl(c);
                self.member_overload(c).is_some()
                    || self.ast.decls.function(d).is_some()
                    || self.kind_of(d) == DeclKind::FunctionTemplate
            }
            _ => false,
        }
    }

    /// A `DEPENDENT` `operator` entry at `tok` for token `slot` of the
    /// dependent expression `x`: its pattern node, its `close`, its found
    /// set and the using-directives its elements were found through.
    fn push_written_dependent_oper(
        &mut self,
        x: ExprId,
        slot: u8,
        tok: Span,
        close: Loc,
        hint: Option<OO>,
    ) {
        let Some(id) = self.push_written_ref(
            tok,
            None,
            None,
            RefRole::Operator,
            RefQualifier::NONE,
            REF_DEPENDENT,
        ) else {
            return;
        };
        if close.is_valid() {
            self.ast.written_refs.set_close(id, close);
        }
        let node = PatternNode::Oper(x, slot);
        self.ast.written_refs.note_pattern_node(node, id);
        self.ast.written_refs.note_pattern_head(node, tok.lo);
        self.note_written_oper_found(id, x);
        self.note_written_dependent_search(id, x, hint);
    }

    /// The found set of the dependent operator entry `id` made from `x`
    /// (spec/ast.md §18.12.2): the non-member operator functions the
    /// unqualified lookup at the definition found
    /// (`Ast::dependent_oper_candidates`, §8.5, with the rewritten forms'
    /// names), open to argument-dependent lookup (`ADL`); none for an
    /// operator with member candidates only (`=`, `[]`, `()`, `->`).
    fn note_written_oper_found(&mut self, id: WrittenRefId, x: ExprId) {
        let cands = self.ast.dependent_oper_candidates(x).map(<[_]>::to_vec);
        self.ast
            .written_refs
            .note_adl_reach(id, if cands.is_some() { AdlReach::Dependent } else { AdlReach::None });
        let Some(cands) = cands else { return };
        let elems: Vec<FoundDecl> = cands
            .iter()
            .map(|c| {
                let target = self.ast.strip_shadow(c.decl);
                let decl = self.ast.first(target);
                FoundDecl { decl, found: c.found }
            })
            .collect();
        let s = self.ast.written_refs.intern_found(&elems, RefLookup::Unqualified, FOUND_ADL);
        self.ast.written_refs.set_found(id, s);
        // The using-directive and definition-time ordinary routes each
        // candidate was found through, for the rows that select it
        // (§18.9.1, §18.16, WP-3885): reuses the walk provenance already
        // captured by `note_dependent_oper` (no re-walk).
        if cands.is_empty() {
            return;
        }
        let Some(provs) = self
            .written_walk_prov
            .last_dep_oper
            .as_ref()
            .filter(|(ex, _)| *ex == x)
            .map(|(_, v)| v.clone())
        else {
            return;
        };
        let mut walks = FxHashMap::default();
        let mut seen_keys = FxHashSet::default();
        for c in &cands {
            let target = self.ast.strip_shadow(c.decl);
            let key = self.ast.first(target);
            if !seen_keys.insert(key) {
                continue;
            }
            let name = self.ast.decls.get(target).name();
            if name == DeclName::EMPTY {
                continue;
            }
            let Some((_, p)) = provs.iter().find(|(n, _)| *n == name) else {
                continue;
            };
            let (raws, index) = walks.entry(name).or_insert_with(|| {
                let raws = (!p.in_block)
                    .then(|| p.scope.map(|scope| self.namespace_scope_raws(scope, name)))
                    .flatten();
                (raws, self.index_written_udirs(name, p))
            });
            self.note_pattern_udir_from_index(id, key, c.found, index);
            if !self.is_member_or_builtin_fn(target) {
                let (ord_routes, ord_ok) = self.collect_ordinary_routes_with_raws(
                    key,
                    p,
                    raws.as_deref().unwrap_or(&p.block_raws),
                );
                if ord_ok && !ord_routes.is_empty() {
                    let rs =
                        self.ast.written_refs.intern_routes(&[name], &ord_routes, ROUTES_COMPLETE);
                    self.ast.written_refs.note_pattern_ord_routes(id, key, rs);
                }
            }
        }
    }

    /// Takes the selection attempts stashed on the `operator->` calls of the
    /// chain that forms the object of member access `x` (`overloaded_arrow`
    /// stashes each link's attempts on its call for the `->` token's row,
    /// spec/ast.md §18.17.1), outermost link first. Empty when `x` is not a
    /// member access through such a chain; nothing else is taken.
    pub(crate) fn take_arrow_chain_attempts(
        &mut self,
        x: ExprId,
    ) -> crate::written_keys::AttemptBuf {
        let out = crate::written_keys::AttemptBuf::new();
        if self.key_scopes.expr_attempts.is_empty() {
            return out;
        }
        let x = self.written_oper_peel(x);
        if !matches!(
            self.ast.exprs.get(x).kind(),
            ExprKind::MemberExpr
                | ExprKind::CXXDependentScopeMemberExpr
                | ExprKind::CXXPseudoDestructorExpr
        ) {
            return out;
        }
        let mut kids = Vec::new();
        self.ast.exprs.children_into(x, &self.ast.lists, &mut kids);
        let Some(&first) = kids.first() else { return out };
        self.take_arrow_attempts_from(first)
    }

    /// [`Self::take_arrow_chain_attempts`] of the chain whose outermost
    /// link is `cur`.
    fn take_arrow_attempts_from(&mut self, mut cur: ExprId) -> crate::written_keys::AttemptBuf {
        let mut out = crate::written_keys::AttemptBuf::new();
        for _ in 0..64 {
            let mut c = cur;
            while matches!(
                self.ast.exprs.get(c).kind(),
                ExprKind::ImplicitCastExpr
                    | ExprKind::MaterializeTemporaryExpr
                    | ExprKind::CXXBindTemporaryExpr
            ) {
                c = self.ast.exprs.operand(c);
            }
            if self.ast.exprs.get(c).kind() != ExprKind::CXXOperatorCallExpr
                || self.ast.exprs.operator_call_op(c) != OO::Arrow
            {
                break;
            }
            for link in [cur, c] {
                let more = self.take_expr_attempts(link);
                if !more.is_unused() {
                    self.merge_attempts(&mut out, more);
                }
            }
            let Some(o) = self.ast.lists.iter::<ExprId>(self.ast.exprs.call_args(c)).next() else {
                break;
            };
            cur = o;
        }
        out
    }

    /// The dependent operator entries made from the pattern node `p`
    /// (a binary fold has two).
    fn written_oper_entries(&self, p: ExprId) -> [Option<WrittenRefId>; 2] {
        let t = &self.ast.written_refs;
        let first = t.pattern_entry(PatternNode::Oper(p, 0));
        [first, first.and_then(|_| t.pattern_entry(PatternNode::Oper(p, 1)))]
    }

    /// The substituter rebuilt the pattern expression `pattern` as
    /// `rebuilt` from the unconverted substituted `operands`: when
    /// `pattern` is a dependent operator's node, what its token selected in
    /// the current specialization is that entry's row (spec/ast.md
    /// §18.13.6, §18.13.7, WP-3789). A fold-expression's rows are made per
    /// application ([`Self::note_written_spec_fold`]). `applied` is what
    /// the `->` of a member access was applied to. Callers test
    /// `WrittenRefs::has_pattern_nodes` first.
    pub(crate) fn note_written_spec_oper(
        &mut self,
        pattern: ExprId,
        rebuilt: ExprId,
        operands: Option<&[ExprId]>,
        applied: AppliedArrow,
        carry_mark: crate::written_specs::CarryLookupMark,
    ) -> bool {
        if rebuilt == pattern {
            return false;
        }
        let kind = self.ast.exprs.get(pattern).kind();
        let arrow = match kind {
            ExprKind::BinaryOperator
            | ExprKind::CompoundAssignOperator
            | ExprKind::UnaryOperator
            | ExprKind::ArraySubscriptExpr
            | ExprKind::CallExpr
            | ExprKind::CXXOperatorCallExpr
            | ExprKind::CXXRewrittenBinaryOperator
            | ExprKind::CXXNewExpr
            | ExprKind::CXXDeleteExpr
            | ExprKind::DependentCoawaitExpr
            | ExprKind::CoawaitExpr => false,
            ExprKind::CXXDependentScopeMemberExpr
            | ExprKind::MemberExpr
            | ExprKind::CXXPseudoDestructorExpr => true,
            _ => return false,
        };
        let ws = self.written_oper_entries(pattern);
        let Some(w) = ws[0] else {
            self.maybe_note_oper_spec_miss(pattern, Some(rebuilt));
            return false;
        };
        let picks = if arrow {
            let at = self.ast.written_refs.get(w).range.lo;
            self.written_arrow_sels(w, rebuilt, at, applied)
        } else {
            self.written_oper_sels(w, pattern, rebuilt, operands)
        };
        let node = Some(PatternNode::Oper(pattern, 0));
        let all_dependent =
            !picks.is_empty() && picks.iter().all(|p| matches!(p, OperSel::Dependent));
        let keys = if all_dependent {
            self.written_row_keys_still_dependent(w, node)
        } else {
            self.written_row_keys(w, node)
        };
        let mut slot_ranges = [(0usize, 0usize, Loc::INVALID); 2];
        let mut n_slots = 0usize;
        for (slot, w) in (0u8..).zip(ws) {
            if let Some(w) = w {
                let slot_before = self.ast.written_refs.spec_len_raw();
                self.push_written_oper_rows(w, slot, keys, pattern, rebuilt, &picks);
                let slot_after = self.ast.written_refs.spec_len_raw();
                let head = self.oper_pattern_head(pattern, slot).unwrap_or(Loc::INVALID);
                slot_ranges[n_slots] = (slot_before, slot_after, head);
                n_slots += 1;
            }
        }
        let mut attempts = self.take_expr_attempts(rebuilt);
        if arrow {
            // The rebuilt `->` chain's `operator->` selections are stashed on
            // its calls (`overloaded_arrow`), as at the parse.
            let chain = self.take_arrow_chain_attempts(rebuilt);
            self.merge_attempts(&mut attempts, chain);
        }
        let extra = self.written_oper_peel(rebuilt);
        self.finish_spec_oper_attempts(&slot_ranges[..n_slots], attempts, extra, Some(w));
        if all_dependent { self.finish_still_dependent_carry(w, carry_mark) } else { false }
    }

    /// One application `r` of the expansion of the fold-expression
    /// `pattern` (or the fold it was rebuilt as, still over a pack), built
    /// from the unconverted `operands`: a row of each of the fold's
    /// operator entries, one per distinct resolution (rows are kept once,
    /// §18.9.1).
    pub(crate) fn note_written_spec_fold(
        &mut self,
        pattern: ExprId,
        r: ExprId,
        operands: Option<&[ExprId]>,
        carry_mark: crate::written_specs::CarryLookupMark,
    ) -> bool {
        let ws = self.written_oper_entries(pattern);
        let Some(w0) = ws[0] else {
            self.maybe_note_oper_spec_miss(pattern, Some(r));
            return false;
        };
        let picks = if self.ast.exprs.get(r).kind() == ExprKind::CXXFoldExpr {
            vec![OperSel::Dependent]
        } else {
            self.written_oper_sels(w0, pattern, r, operands)
        };
        let node = Some(PatternNode::Oper(pattern, 0));
        let all_dependent =
            !picks.is_empty() && picks.iter().all(|p| matches!(p, OperSel::Dependent));
        let keys = if all_dependent {
            self.written_row_keys_still_dependent(w0, node)
        } else {
            self.written_row_keys(w0, node)
        };
        let mut slot_ranges = [(0usize, 0usize, Loc::INVALID); 2];
        let mut n_slots = 0usize;
        for (slot, w) in (0u8..).zip(ws) {
            if let Some(w) = w {
                let slot_before = self.ast.written_refs.spec_len_raw();
                self.push_written_oper_rows(w, slot, keys, pattern, r, &picks);
                let slot_after = self.ast.written_refs.spec_len_raw();
                let head = self.oper_pattern_head(pattern, slot).unwrap_or(Loc::INVALID);
                slot_ranges[n_slots] = (slot_before, slot_after, head);
                n_slots += 1;
            }
        }
        let attempts = self.take_expr_attempts(r);
        let extra = self.written_oper_peel(r);
        self.finish_spec_oper_attempts(&slot_ranges[..n_slots], attempts, extra, Some(w0));
        if all_dependent { self.finish_still_dependent_carry(w0, carry_mark) } else { false }
    }

    /// The expansion of the fold-expression `pattern` applied no operator
    /// ([temp.variadic]/13: an empty pack's `&&`, `||`, `,`, a single
    /// element, an init alone): the token was reached and selected
    /// nothing, a `SPEC_BUILTIN` row.
    pub(crate) fn note_written_spec_fold_none(&mut self, pattern: ExprId) {
        let ws = self.written_oper_entries(pattern);
        let Some(w0) = ws[0] else {
            self.maybe_note_oper_spec_miss(pattern, None);
            return;
        };
        let keys = self.written_row_keys(w0, Some(PatternNode::Oper(pattern, 0)));
        for (slot, w) in (0u8..).zip(ws) {
            if let Some(w) = w {
                self.push_written_oper_rows(
                    w,
                    slot,
                    keys,
                    pattern,
                    pattern,
                    &[OperSel::Builtin(None, None, None)],
                );
            }
        }
    }

    /// Fail-closed backstop for dependent operator recording sites
    /// (spec/ast.md §18.9.4 "Misses", WP-3933): when a substituted dependent
    /// operator expression that should carry a `PatternNode::Oper` has none,
    /// notes a `SpecMiss` instead of silently dropping the row.
    fn maybe_note_oper_spec_miss(&mut self, pattern: ExprId, rebuilt: Option<ExprId>) {
        if !self.ast.written_refs.records_pattern_nodes() {
            return;
        }
        if self.inst.stack.is_sfinae() && rebuilt.is_some_and(|r| self.is_err_expr(r)) {
            return;
        }
        let ex = &self.ast.exprs;
        let n = *ex.get(pattern);
        let should_have_oper = self.ast.dependent_oper_candidates(pattern).is_some()
            || match n.kind() {
                ExprKind::CXXDependentScopeMemberExpr => {
                    n.aux() & 1 != 0
                        && <ExprId as RawId>::from_raw(n.a())
                            .is_some_and(|b| self.could_overload_operand(b))
                }
                ExprKind::CXXPseudoDestructorExpr => {
                    let (b, arrow, _) = ex.pseudo_destructor(pattern);
                    arrow && self.could_overload_operand(b)
                }
                ExprKind::CXXNewExpr | ExprKind::CXXDeleteExpr => {
                    self.written_alloc_dependent(pattern)
                }
                ExprKind::ArraySubscriptExpr => {
                    n.is_type_dependent() && self.could_overload_operand(ex.operands(pattern)[0])
                }
                ExprKind::BinaryOperator if ex.binary_op(pattern) == BinaryOp::Assign => {
                    n.is_type_dependent() && self.could_overload_operand(ex.operands(pattern)[0])
                }
                ExprKind::CallExpr => {
                    let callee = ex.callee(pattern);
                    n.is_type_dependent()
                        && !self.written_names_function(callee)
                        && self.could_overload_operand(callee)
                }
                _ => false,
            };
        if should_have_oper && !self.contains_errors(pattern) {
            let resolved = rebuilt.is_some_and(|r| {
                let n = self.ast.exprs.get(r);
                !self.is_err_expr(r) && !n.deps().contains(ExprDeps::INSTANTIATION)
            });
            self.note_written_spec_miss(n.loc(), resolved);
        }
    }

    /// A per-specialization operator row `sid` just pushed: its
    /// argument-dependent lookup mark (spec/ast.md §18.17.1 case (b)) and
    /// operator name searches.
    fn finish_written_oper_row(
        &mut self,
        sid: Option<SpecRefId>,
        adl: Option<&(AdlSet, usize)>,
        search: Option<&OperSearch>,
    ) {
        let Some(sid) = sid else { return };
        self.set_written_adl_mark(sid, adl.map(|a| a.1));
        if let Some(s) = search {
            self.ast.written_refs.set_spec_search(sid, *s);
        }
    }

    /// The rows of entry `w` (token `slot` of `pattern`'s node) for
    /// `picks` under `keys`; a still-dependent `rebuilt` becomes a further
    /// pattern node of the entry (§18.9.4), and a failure inside a SFINAE
    /// context records nothing (§18.9.3) and fails a key scope's
    /// substitution (§18.14.3).
    fn push_written_oper_rows(
        &mut self,
        w: WrittenRefId,
        slot: u8,
        keys: RowKeys,
        pattern: ExprId,
        rebuilt: ExprId,
        picks: &[OperSel],
    ) {
        let node = PatternNode::Oper(pattern, slot);
        let keys = if slot == 0 {
            keys
        } else {
            let k = self.rekey(keys, w, node);
            if let Some(sr) = k.key {
                self.key_scope_note_reach(sr, w);
            } else {
                self.key_scope_mark_empty_sweep(w);
            }
            k
        };
        let mut credited = false;
        for sel in picks {
            match sel {
                OperSel::Fn((d, f), flags, how, naming, adl, routes, search) => {
                    let p = self.push_written_spec_with_credit(
                        w,
                        keys,
                        Some(*d),
                        *f,
                        *flags,
                        *how,
                        *naming,
                        adl.as_ref().map(|a| a.0.clone()),
                        *routes,
                        !credited,
                    );
                    credited = true;
                    self.finish_written_oper_row(p.spec, adl.as_ref(), search.as_ref());
                }
                OperSel::Builtin(adl, routes, search) => {
                    let p = self.push_written_spec_with_credit(
                        w,
                        keys,
                        None,
                        None,
                        SPEC_BUILTIN,
                        None,
                        None,
                        adl.as_ref().map(|a| a.0.clone()),
                        *routes,
                        !credited,
                    );
                    credited = true;
                    self.finish_written_oper_row(p.spec, adl.as_ref(), search.as_ref());
                }
                OperSel::Unresolved(adl, routes) if self.inst.stack.is_sfinae() => {
                    if let Some(k) = keys.key {
                        if let Some(i) = self.key_scope_unresolved_lookup(w, k, None, None) {
                            let adl_id =
                                adl.as_ref().map(|a| self.ast.written_refs.intern_adl(a.0.clone()));
                            let _ = self.key_scope_update(k, i, |row| {
                                if let Some(a) = adl_id {
                                    row.adl = Some(a);
                                }
                                if let Some(rs) = *routes {
                                    row.routes = Some(rs);
                                }
                            });
                        }
                    } else {
                        self.note_skip_failed_lookup(w);
                    }
                }
                OperSel::Unresolved(adl, routes) => {
                    let p = self.push_written_spec_with(
                        w,
                        keys,
                        None,
                        None,
                        0,
                        None,
                        None,
                        adl.as_ref().map(|a| a.0.clone()),
                        *routes,
                    );
                    self.finish_written_oper_row(p.spec, adl.as_ref(), None);
                }
                OperSel::Dependent => {
                    let new = PatternNode::Oper(rebuilt, slot);
                    self.ast.written_refs.note_pattern_node(new, w);
                    if let Some(head) = self.oper_pattern_head(pattern, slot) {
                        self.ast.written_refs.note_pattern_head(new, head);
                    }
                    self.note_keyed_still_dependent(w, keys.key, node, new);
                    credited = true;
                }
            }
        }
    }

    /// What the rebuilt operator expression `r` selected
    /// (spec/ast.md §18.13.6): the function of its operator call, the
    /// candidates of a rewritten comparison (§18.13.3), a surrogate call's
    /// conversion function; a built-in operator, or a call of a function
    /// pointer, selects nothing (carrying the associated ADL set when
    /// overload resolution ran ADL on a class or enumeration operand,
    /// WP-3701). `operands`, when supplied by the substituter, are the
    /// substituted operands before any conversion (WP-3789).
    fn written_oper_sels(
        &mut self,
        w: WrittenRefId,
        pattern: ExprId,
        r: ExprId,
        operands: Option<&[ExprId]>,
    ) -> Vec<OperSel> {
        let x = self.written_oper_peel(r);
        let n = *self.ast.exprs.get(x);
        if self.is_err_expr(x) {
            return vec![self.written_failed_oper_sel(w, pattern, x, operands)];
        }
        if n.is_type_dependent() {
            return vec![OperSel::Dependent];
        }
        match n.kind() {
            ExprKind::CXXOperatorCallExpr => {
                let op = self.ast.exprs.operator_call_op(x);
                vec![self.written_call_sel(w, x, 0, op, operands)]
            }
            ExprKind::CXXRewrittenBinaryOperator => {
                let written_op =
                    crate::overload::oper::binary_oper(self.ast.exprs.rewritten_written(x).0);
                if let Some((first, second, reversed, written)) =
                    self.written_rewritten_calls(x, n.loc())
                {
                    let flags = REF_REWRITTEN | if reversed { REF_REVERSED } else { 0 };
                    let first_ops = operands.unwrap_or(&written);
                    let op = written_op.unwrap_or_else(|| self.ast.exprs.operator_call_op(first));
                    let mut v = vec![self.written_call_sel(w, first, flags, op, Some(first_ops))];
                    if let Some(c) = second {
                        let op = self.ast.exprs.operator_call_op(c);
                        v.push(self.written_call_sel(w, c, REF_REWRITTEN, op, None));
                    }
                    v
                } else {
                    let rs = written_op.map(|op| {
                        let names = self.oper_lookup_names(op, true);
                        self.intern_empty_complete_routes(&names)
                    });
                    vec![OperSel::Builtin(None, rs, None)]
                }
            }
            ExprKind::CallExpr => {
                let rs = Some(self.intern_empty_complete_routes(&[DeclName::operator(OO::Call)]));
                match self.written_surrogate(self.ast.exprs.callee(x)) {
                    Some((d, f, naming)) => {
                        let obj = self.written_oper_unconverted(self.ast.exprs.callee(x));
                        let search = self.written_surrogate_search(operands.unwrap_or(&[obj]));
                        vec![OperSel::Fn(
                            (d, f),
                            0,
                            Some(RefLookup::Member),
                            naming,
                            None,
                            rs,
                            Some(search),
                        )]
                    }
                    None => vec![OperSel::Builtin(None, rs, None)],
                }
            }
            // Stage 6c: the allocation or deallocation function (the
            // global replaceable ones count as functions); a still
            // dependent one stands for the entry.
            ExprKind::CXXNewExpr | ExprKind::CXXDeleteExpr => match self.written_alloc_fn(x) {
                Some(f) => {
                    let naming = if self.kind_of(f) == DeclKind::CXXMethod {
                        self.written_alloc_class(x)
                    } else {
                        None
                    };
                    vec![OperSel::Fn(
                        self.written_fn_found(f),
                        0,
                        Some(RefLookup::Qualified),
                        naming,
                        None,
                        None,
                        None,
                    )]
                }
                _ if self.written_alloc_dependent(x) => vec![OperSel::Dependent],
                _ => vec![OperSel::Builtin(None, None, None)],
            },
            ExprKind::DependentCoawaitExpr => vec![OperSel::Dependent],
            ExprKind::CoawaitExpr => {
                if let Some(c) = self.written_coawait_call(x) {
                    vec![self.written_call_sel(w, c, 0, OO::Coawait, None)]
                } else {
                    let rs =
                        Some(self.intern_empty_complete_routes(&[DeclName::operator(OO::Coawait)]));
                    match self.written_coawait_builtin_adl(x) {
                        Some((adl, search)) => vec![OperSel::Builtin(Some(adl), rs, Some(search))],
                        None => vec![OperSel::Builtin(None, rs, None)],
                    }
                }
            }
            _ => {
                let (adl, rs, search) = self.written_builtin_spec_adl(w, x, operands);
                vec![OperSel::Builtin(adl, rs, search)]
            }
        }
    }

    /// Computes the ADL set and lookup route set for a failed dependent
    /// operator expression `pattern` rebuilt as error expression `x`
    /// (spec/ast.md §18.16.1, WP-4730).
    fn written_failed_oper_sel(
        &mut self,
        w: WrittenRefId,
        pattern: ExprId,
        x: ExprId,
        operands: Option<&[ExprId]>,
    ) -> OperSel {
        let ex = &self.ast.exprs;
        let pn = *ex.get(pattern);
        let (op, is_binary, member_only): (Option<OO>, bool, bool) = match pn.kind() {
            ExprKind::CXXNewExpr | ExprKind::CXXDeleteExpr => {
                return OperSel::Unresolved(None, None);
            }
            ExprKind::BinaryOperator => {
                let bop = ex.binary_op(pattern);
                (
                    crate::overload::oper::binary_oper(bop),
                    true,
                    matches!(bop, BinaryOp::Assign | BinaryOp::PtrMemD),
                )
            }
            ExprKind::CompoundAssignOperator => {
                (crate::overload::oper::binary_oper(ex.binary_op(pattern)), true, false)
            }
            ExprKind::UnaryOperator => {
                (crate::overload::oper::unary_oper(ex.unary_op(pattern)), false, false)
            }
            ExprKind::ArraySubscriptExpr => (Some(OO::Subscript), true, true),
            ExprKind::CallExpr => (Some(OO::Call), true, true),
            ExprKind::CXXOperatorCallExpr => {
                let op = ex.operator_call_op(pattern);
                let nargs = self.ast.lists.len(ex.call_args(pattern));
                let is_bin = nargs == 2 && !matches!(op, OO::PlusPlus | OO::MinusMinus);
                let mem = matches!(op, OO::Equal | OO::Subscript | OO::Call | OO::Arrow);
                (Some(op), is_bin, mem)
            }
            ExprKind::CXXRewrittenBinaryOperator => {
                let bop = ex.rewritten_written(pattern).0;
                (crate::overload::oper::binary_oper(bop), true, false)
            }
            ExprKind::CXXFoldExpr => {
                let bop = BinaryOp::from_u8(pn.aux());
                (
                    bop.and_then(crate::overload::oper::binary_oper),
                    true,
                    matches!(bop, Some(BinaryOp::Assign | BinaryOp::PtrMemD)),
                )
            }
            ExprKind::DependentCoawaitExpr | ExprKind::CoawaitExpr => {
                (Some(OO::Coawait), false, false)
            }
            _ => (None, false, false),
        };
        let Some(op) = op else {
            return OperSel::Unresolved(
                None,
                Some(self.ast.written_refs.intern_routes(&[], &[], 0)),
            );
        };
        let names = self.oper_lookup_names(op, is_binary);
        if member_only {
            return OperSel::Unresolved(None, Some(self.intern_empty_complete_routes(&names)));
        }
        let (mut routes, ord_ok) = self.pattern_failed_ord_routes(w, &names);
        let mut adl = None;
        let mut adl_ok = true;
        if !self.is_c() {
            if let Some(ops) = operands {
                if ops.iter().any(|&o| self.overloadable_operand(o)) {
                    let loc = self.ast.exprs.get(x).loc();
                    let l = self.oper_call_lookup(op, ops, loc);
                    for &dn in &names {
                        for rt in self.collect_all_adl_routes(dn, &l.assoc) {
                            if !routes.contains(&rt) {
                                routes.push(rt);
                            }
                        }
                    }
                    adl = Some((self.adl_set_of_lookup(&l), l.decls));
                }
            } else {
                adl_ok = false;
            }
        }
        let rs = if ord_ok && adl_ok {
            self.ast.written_refs.intern_routes(&names, &routes, ROUTES_COMPLETE)
        } else {
            self.ast.written_refs.intern_routes(&names, &[], 0)
        };
        OperSel::Unresolved(adl, Some(rs))
    }

    /// The associated set, route set, and search record for a dependent operator
    /// specialization that selected a built-in candidate (`[over.match.oper]/1-2`,
    /// WP-3701, WP-3789, WP-3849, WP-3885); `adl` is `None` when no overloadable
    /// operand is present or the operator has no non-member lookup.
    fn written_builtin_spec_adl(
        &mut self,
        w: WrittenRefId,
        x: ExprId,
        operands: Option<&[ExprId]>,
    ) -> (Option<(AdlSet, usize)>, Option<RouteSetId>, Option<OperSearch>) {
        if self.is_c() {
            return (None, None, None);
        }
        let n = *self.ast.exprs.get(x);
        let owned: Vec<ExprId>;
        let (op, ops, is_binary, member_only): (Option<OO>, &[ExprId], bool, bool) = match n.kind()
        {
            ExprKind::BinaryOperator => {
                let bop = self.ast.exprs.binary_op(x);
                let op = crate::overload::oper::binary_oper(bop);
                if matches!(bop, BinaryOp::PtrMemD | BinaryOp::Assign) {
                    let rs = op.map(|op| {
                        let names = self.oper_lookup_names(op, true);
                        self.intern_empty_complete_routes(&names)
                    });
                    return (None, rs, None);
                }
                if let Some(ops) = operands {
                    (op, ops, true, false)
                } else {
                    let (l, r) = (ExprId::new(n.a()), ExprId::new(n.b()));
                    owned =
                        vec![self.written_oper_unconverted(l), self.written_oper_unconverted(r)];
                    (op, &owned, true, false)
                }
            }
            ExprKind::CompoundAssignOperator => {
                let op = crate::overload::oper::binary_oper(self.ast.exprs.binary_op(x));
                if let Some(ops) = operands {
                    (op, ops, true, false)
                } else {
                    let (l, r) = (ExprId::new(n.a()), self.ast.exprs.compound_assign(x).rhs);
                    owned =
                        vec![self.written_oper_unconverted(l), self.written_oper_unconverted(r)];
                    (op, &owned, true, false)
                }
            }
            ExprKind::UnaryOperator => {
                let uop = self.ast.exprs.unary_op(x);
                let op = crate::overload::oper::unary_oper(uop);
                if op.is_none()
                    || (uop == UnaryOp::AddrOf
                        && self.ast.types.canonical_kind(self.ety(x))
                            == kiln_ast::types::TypeKind::MemberPointer)
                {
                    return (None, None, None);
                }
                if let Some(ops) = operands {
                    (op, ops, false, false)
                } else {
                    owned = vec![self.written_oper_unconverted(self.ast.exprs.operand(x))];
                    (op, &owned, false, false)
                }
            }
            ExprKind::ArraySubscriptExpr => (Some(OO::Subscript), &[], true, true),
            _ => return (None, None, None),
        };
        let rs = op.map(|op| {
            let names = self.oper_lookup_names(op, is_binary);
            self.intern_empty_complete_routes(&names)
        });
        if member_only || !ops.iter().any(|&o| self.overloadable_operand(o)) {
            return (None, rs, None);
        }
        let ops = ops.to_vec();
        let (search, facts) = match op {
            Some(op) => {
                let (search, facts) = self.written_oper_search(op, &ops, n.loc(), None, Some(w));
                (Some(search), facts)
            }
            None => (None, None),
        };
        let adl = if let Some(f) = facts {
            (self.adl_set_of_facts(&f), f.decls)
        } else {
            let decls = self.inst_oper_mark(n.loc()).unwrap_or(self.ast.decls.len());
            let a = self.adl_associated_set_with_bringers(&ops, n.loc());
            (AdlSet::from_assoc(&a), decls)
        };
        (Some(adl), rs, search)
    }

    /// The selection of the resolved operator call `c`, with `flags`,
    /// re-running ADL against entry `w`'s definition-context found set for
    /// non-member calls (WP-2920), recording looked-up names & routes
    /// (WP-3885), and the operator name searches of the operator `op` as
    /// written (WP-3849).
    fn written_call_sel(
        &mut self,
        w: WrittenRefId,
        c: ExprId,
        flags: u8,
        op: OO,
        adl_override: Option<&[ExprId]>,
    ) -> OperSel {
        let n = *self.ast.exprs.get(c);
        let Some(t) = self.written_callee(self.ast.exprs.callee(c)) else {
            return OperSel::Unresolved(
                None,
                Some(self.ast.written_refs.intern_routes(&[], &[], 0)),
            );
        };
        let fop = self.ast.exprs.operator_call_op(c);
        let is_binary = self.ast.lists.iter::<ExprId>(self.ast.exprs.call_args(c)).count() == 2;
        let names = self.oper_lookup_names(op, is_binary);
        let owned;
        let args: &[ExprId] = if let Some(a) = adl_override {
            a
        } else {
            owned = self.written_call_unconverted_args(c);
            &owned
        };
        let args = args.to_vec();
        if matches!(self.kind_of(t.0), DeclKind::CXXMethod | DeclKind::CXXConversion) {
            let naming = self
                .ast
                .lists
                .iter::<ExprId>(self.ast.exprs.call_args(c))
                .next()
                .and_then(|a| self.written_oper_object_class(a));
            let (search, facts) = self.written_oper_search(op, &args, n.loc(), None, Some(w));
            let adl_set = facts.map(|f| (self.adl_set_of_facts(&f), f.decls));
            let rs = Some(self.intern_empty_complete_routes(&names));
            return OperSel::Fn(
                t,
                flags,
                Some(RefLookup::Member),
                naming,
                adl_set,
                rs,
                Some(search),
            );
        }
        let is_adl = n.has(ExprFlags::ADL);
        let mut how = is_adl.then_some(RefLookup::Adl);
        let mut adl_set = None;
        let dn = DeclName::operator(fop);
        let inst_pat = self.block_inst_pattern(t.0);
        let sel = if self.is_c() {
            None
        } else {
            let fns: Vec<(DeclId, DeclId)> = if is_adl {
                Vec::new()
            } else {
                self.ast
                    .written_refs
                    .found_at_definition(w)
                    .map(|set| {
                        set.decls
                            .iter()
                            .filter(|e| self.ast.decls.get(e.decl).name() == dn)
                            .map(|e| {
                                // A pattern block-scope operator declaration in the
                                // definition set was instantiated as `t.0` (WP-3927):
                                // project it to `t.0` so ADL facts recognize `Both`
                                // when `t.0` chained onto a namespace-scope operator.
                                if inst_pat == Some(e.decl) {
                                    (t.0, t.0)
                                } else {
                                    (e.decl, e.found)
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            };
            Some((fop, fns))
        };
        let (search, facts) = self.written_oper_search(op, &args, n.loc(), sel.as_ref(), Some(w));
        if let Some(f) = facts.as_ref()
            && let Some((refined, set)) = self.written_call_lookup(Some(t.0), t.1, f)
        {
            if !is_adl || refined == Some(RefLookup::Adl) {
                how = refined.or(how);
            }
            adl_set = Some((set, f.decls));
        }
        let eff_how = how.unwrap_or(RefLookup::Unqualified);
        let winner_key = self.winner_lookup_key(t.0);
        let ord_key = inst_pat.unwrap_or(winner_key);
        let (ord_routes, ord_ok) = if matches!(eff_how, RefLookup::Unqualified | RefLookup::Both) {
            match self.ast.written_refs.pattern_ord_routes(w, ord_key) {
                Some(routes) => (routes.to_vec(), true),
                None => (Vec::new(), false),
            }
        } else {
            (Vec::new(), true)
        };
        let adl_routes = if matches!(eff_how, RefLookup::Adl | RefLookup::Both) {
            facts
                .as_ref()
                .map(|f| self.collect_adl_routes(dn, winner_key, &f.assoc))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let rs =
            Some(self.intern_nonmember_routes(eff_how, &names, ord_routes, ord_ok, adl_routes));
        OperSel::Fn(t, flags, how, None, adl_set, rs, Some(search))
    }

    /// The canonical pattern declaration of an instantiated block-scope
    /// function declaration (`Substituter::local_decl` records
    /// `instantiated_from` to a pattern whose semantic context is a function;
    /// excludes function template specializations whose `instantiated_from` is
    /// the template's namespace-scope pattern; WP-3927).
    fn block_inst_pattern(&self, d: DeclId) -> Option<DeclId> {
        self.ast
            .instantiated_from(d)
            .filter(|&p| self.ast.decls.get(p).ctx().is_some_and(|c| self.kind_of(c).is_function()))
            .map(|p| self.ast.first(p))
    }

    /// The pre-derived-to-base object class of a member operator's object
    /// operand `e` ([class.access.base]/5).
    fn written_oper_object_class(&self, mut e: ExprId) -> Option<DeclId> {
        let ex = &self.ast.exprs;
        for _ in 0..32 {
            match ex.get(e).kind() {
                ExprKind::ImplicitCastExpr
                    if matches!(
                        ex.cast_kind(e),
                        CastKind::DerivedToBase
                            | CastKind::UncheckedDerivedToBase
                            | CastKind::NoOp
                            | CastKind::LValueToRValue
                    ) =>
                {
                    e = ex.operand(e);
                }
                ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ParenExpr
                | ExprKind::ConstantExpr
                | ExprKind::ExprWithCleanups => e = ex.operand(e),
                _ => break,
            }
        }
        self.ast.types.as_record(self.ety(e))
    }

    /// The class scope in which a class-member `operator new` or
    /// `operator delete` of `x` was looked up ([expr.new]/12, [expr.delete]/9).
    fn written_alloc_class(&self, x: ExprId) -> Option<DeclId> {
        let ty = match self.ast.exprs.get(x).kind() {
            ExprKind::CXXNewExpr => self.ast.exprs.new_extra(x).allocated_ty,
            ExprKind::CXXDeleteExpr => {
                self.ast.types.pointee(self.ety(self.ast.exprs.delete_operand(x)))?
            }
            _ => return None,
        };
        self.ast.types.as_record(self.base_element(ty))
    }

    /// Notes, for the member access being rebuilt, that its `->` is applied
    /// to `object`, which did not fail itself ([expr.ref]/2). The first call
    /// counts: a builder can hand the converted object, or the recovered
    /// call of a function named without one, to another builder. One object
    /// has the error type here: a function named without a call whose
    /// deduced return type failed (`bad<T>->m`, a rejected program). Its row
    /// is `(unresolved)`, as that of the `*` in `(*bad<T>).m`, and the name
    /// `bad` stays charged, so the key is not certified.
    ///
    /// Two of the conditions are guards that change no row today. Without
    /// `arrow` there is no written `->` whose row would read the note. After
    /// the note a dependent object leaves a dependent node, not an error:
    /// `try_dependent_member_q_in` and the destructor builders return the
    /// node, and the one error of the former (a directly ambiguous member of
    /// the current instantiation) is diagnosed at the definition.
    pub(crate) fn note_applied_arrow(&mut self, object: ExprId, arrow: bool) {
        let t = self.ety(object);
        if arrow
            && matches!(self.written_walk_prov.applied_arrow, AppliedArrow::Unapplied)
            && !self.ast.types.is_dependent(t)
        {
            self.written_walk_prov.applied_arrow = AppliedArrow::To { object: t, chain: None };
        }
    }

    /// The `->` noted by [`Self::note_applied_arrow`] called `operator->` up
    /// to the call `end`, which gave a non-class object ([over.ref]/1).
    pub(crate) fn note_applied_arrow_chain(&mut self, end: ExprId) {
        if let AppliedArrow::To { chain, .. } = &mut self.written_walk_prov.applied_arrow {
            *chain = Some(end);
        }
    }

    /// What the `->` at `at` of the rebuilt member access `r` applied:
    /// each `operator->` in application order ([over.ref]/1); a built-in
    /// `->` (a pointer) nothing; a class object with no `operator->`
    /// (diagnosed) a failure. For a member access that failed, `applied`
    /// says it, not the operands of the error expression; with nothing
    /// applied there is no row (WP-5603). Neither is there one for an access
    /// that succeeded only on the recovered call of a function named without
    /// one (`T::sf->size`, always an error): the rebuilt access shows the
    /// `->` of that call, not the written one, so the entry stays charged
    /// (WP-5897).
    fn written_arrow_sels(
        &mut self,
        w: WrittenRefId,
        r: ExprId,
        at: Loc,
        applied: AppliedArrow,
    ) -> Vec<OperSel> {
        let x = self.written_oper_peel(r);
        let (failed_object, cur) = if !self.is_err_expr(x) {
            if let AppliedArrow::To { object, .. } = applied
                && (object == QualType::BOUND_MEMBER || self.ast.types.is_function(object))
            {
                return Vec::new();
            }
            (None, self.written_arrow_outermost(x, at))
        } else if let AppliedArrow::To { object, chain } = applied {
            (Some(object), chain)
        } else {
            return Vec::new();
        };
        let chain = self.written_arrow_chain_sels(w, cur, at);
        if !chain.is_empty() {
            return chain;
        }
        if let Some(object) = failed_object {
            return vec![self.written_arrow_object_sel(object)];
        }
        if self.ast.exprs.get(x).is_type_dependent()
            && match self.ast.exprs.get(x).kind() {
                ExprKind::CXXDependentScopeMemberExpr => true,
                ExprKind::CXXPseudoDestructorExpr => {
                    let (b, _, _) = self.ast.exprs.pseudo_destructor(x);
                    self.ast.exprs.get(b).is_type_dependent()
                }
                _ => false,
            }
        {
            return vec![OperSel::Dependent];
        }
        let mut kids = Vec::new();
        self.ast.exprs.children_into(x, &self.ast.lists, &mut kids);
        match kids.first() {
            Some(&b) if self.ast.types.as_record(self.ety(b)).is_some() => {
                let rs = Some(self.intern_empty_complete_routes(&[DeclName::operator(OO::Arrow)]));
                vec![OperSel::Unresolved(None, rs)]
            }
            _ => {
                let rs = Some(self.intern_empty_complete_routes(&[DeclName::operator(OO::Arrow)]));
                vec![OperSel::Builtin(None, rs, None)]
            }
        }
    }

    /// The `operator->` calls of the `->` at `at` that end with the call
    /// `cur`, in application order ([over.ref]/1).
    fn written_arrow_chain_sels(
        &mut self,
        w: WrittenRefId,
        mut cur: Option<ExprId>,
        at: Loc,
    ) -> Vec<OperSel> {
        let mut chain = Vec::new();
        while let Some(c) = cur.map(|c| self.written_oper_peel(c))
            && self.ast.exprs.get(c).kind() == ExprKind::CXXOperatorCallExpr
            && self.ast.exprs.operator_call_op(c) == OO::Arrow
            && self.ast.exprs.get(c).loc() == at
        {
            chain.push(c);
            cur = self.ast.lists.iter::<ExprId>(self.ast.exprs.call_args(c)).next();
        }
        chain.iter().rev().map(|&c| self.written_call_sel(w, c, 0, OO::Arrow, None)).collect()
    }

    /// What a `->` applied to `object` selected when it called no
    /// `operator->` and the access failed: the built-in one of a pointer
    /// or an array, else nothing.
    fn written_arrow_object_sel(&mut self, object: QualType) -> OperSel {
        let rs = Some(self.intern_empty_complete_routes(&[DeclName::operator(OO::Arrow)]));
        if self.ast.types.is_pointer(object) || self.ast.types.is_array(object) {
            OperSel::Builtin(None, rs, None)
        } else {
            OperSel::Unresolved(None, rs)
        }
    }

    /// The rows of the `->` of member access `pattern` whose rebuild ended
    /// without an expression after the `->` was applied, as `applied` says:
    /// the qualifier, the member name or a template argument written after
    /// it failed (spec/ast.md §18.14.12). Callers test
    /// `WrittenRefs::has_pattern_nodes` first.
    pub(crate) fn note_written_spec_arrow_failed(
        &mut self,
        pattern: ExprId,
        applied: AppliedArrow,
    ) {
        let AppliedArrow::To { object, chain } = applied else { return };
        let [Some(w), _] = self.written_oper_entries(pattern) else {
            self.maybe_note_oper_spec_miss(pattern, None);
            return;
        };
        let at = self.ast.written_refs.get(w).range.lo;
        let mut picks = self.written_arrow_chain_sels(w, chain, at);
        if picks.is_empty() {
            picks.push(self.written_arrow_object_sel(object));
        }
        let keys = self.written_row_keys(w, Some(PatternNode::Oper(pattern, 0)));
        let before = self.ast.written_refs.spec_len_raw();
        self.push_written_oper_rows(w, 0, keys, pattern, pattern, &picks);
        let after = self.ast.written_refs.spec_len_raw();
        let Some(end) = chain else { return };
        let head = self.oper_pattern_head(pattern, 0).unwrap_or(Loc::INVALID);
        let attempts = self.take_arrow_attempts_from(end);
        self.finish_spec_oper_attempts(&[(before, after, head)], attempts, end, Some(w));
    }

    /// Peels implicit conversions (including a user-defined conversion
    /// call `c.operator T()` and an implicit copy/move/converting
    /// `CXXConstructExpr`, leaving explicit `CXXTemporaryObjectExpr` /
    /// `CXXFunctionalCastExpr` and list-initializations intact) off an
    /// operator operand so ADL sees the pre-conversion class or
    /// enumeration expression (WP-3789).
    pub(crate) fn written_oper_unconverted(&self, mut e: ExprId) -> ExprId {
        let ex = &self.ast.exprs;
        for _ in 0..32 {
            match ex.get(e).kind() {
                ExprKind::ImplicitCastExpr
                    if ex.cast_kind(e) == CastKind::UserDefinedConversion =>
                {
                    let call = self.written_oper_peel(ex.operand(e));
                    if ex.get(call).kind() == ExprKind::CXXMemberCallExpr {
                        let m = self.written_oper_peel(ex.callee(call));
                        if ex.get(m).kind() == ExprKind::MemberExpr {
                            e = ex.operand(m);
                            continue;
                        }
                    }
                    e = ex.operand(e);
                }
                ExprKind::CXXConstructExpr => {
                    let info = ex.construct_info(e);
                    if !info.list
                        && !info.std_init_list
                        && let Some(arg0) =
                            self.ast.lists.iter::<ExprId>(ex.construct_args(e)).next()
                        && ex.get(arg0).kind() != ExprKind::CXXDefaultArgExpr
                    {
                        e = arg0;
                        continue;
                    }
                    return e;
                }
                ExprKind::ImplicitCastExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ConstantExpr
                | ExprKind::ExprWithCleanups => e = ex.operand(e),
                _ => return e,
            }
        }
        e
    }

    /// The arguments of `CXXOperatorCallExpr` `c` with implicit conversions
    /// peeled, for re-running ADL at the recording site.
    pub(crate) fn written_call_unconverted_args(&self, c: ExprId) -> Vec<ExprId> {
        self.ast
            .lists
            .iter::<ExprId>(self.ast.exprs.call_args(c))
            .map(|a| self.written_oper_unconverted(a))
            .collect()
    }

    /// `e` without the implicit nodes sema puts around an operator call
    /// or a user-defined literal's call (a temporary's binding and
    /// materialization, an immediate invocation's `ConstantExpr`,
    /// conversions, cleanups).
    pub(crate) fn written_oper_peel(&self, mut e: ExprId) -> ExprId {
        let ex = &self.ast.exprs;
        for _ in 0..64 {
            match ex.get(e).kind() {
                ExprKind::ImplicitCastExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ConstantExpr
                | ExprKind::ExprWithCleanups => e = ex.operand(e),
                _ => return e,
            }
        }
        e
    }

    /// The function a resolved callee `callee` names and what lookup
    /// found when it differs (the using-shadow, or the template of a
    /// specialization); `None` for an unresolved or dependent callee.
    pub(crate) fn written_callee(&self, callee: ExprId) -> Option<(DeclId, Option<DeclId>)> {
        let c = self.written_oper_peel(callee);
        if !matches!(self.ast.exprs.get(c).kind(), ExprKind::DeclRefExpr | ExprKind::MemberExpr) {
            return None;
        }
        let d = self.ast.exprs.decl(c);
        let found = self
            .ast
            .exprs
            .decl_ref_extra(c)
            .and_then(|x| x.found_decl)
            .or_else(|| self.ast.spec_info(d).map(|(_, i)| i.template))
            .filter(|&f| f != d);
        Some((d, found))
    }

    /// The conversion function of a surrogate call whose callee is
    /// `callee`: the object under a user-defined conversion (an implicit
    /// cast, so not a written `c.operator FP()(x)`) by its `operator FP()`,
    /// together with the object's pre-conversion class; `None` for any
    /// other call.
    fn written_surrogate(
        &self,
        callee: ExprId,
    ) -> Option<(DeclId, Option<DeclId>, Option<DeclId>)> {
        let ex = &self.ast.exprs;
        let mut c = callee;
        while ex.get(c).kind() == ExprKind::ImplicitCastExpr
            && ex.cast_kind(c) != CastKind::UserDefinedConversion
        {
            c = ex.operand(c);
        }
        if ex.get(c).kind() != ExprKind::ImplicitCastExpr {
            return None;
        }
        let call = self.written_oper_peel(ex.operand(c));
        if ex.get(call).kind() != ExprKind::CXXMemberCallExpr {
            return None;
        }
        let m = self.written_oper_peel(ex.callee(call));
        if ex.get(m).kind() != ExprKind::MemberExpr {
            return None;
        }
        let d = ex.decl(m);
        if self.kind_of(d) != DeclKind::CXXConversion {
            return None;
        }
        let (decl, found) = self.written_callee(m)?;
        let naming = self.written_oper_object_class(ex.operand(m));
        Some((decl, found, naming))
    }

    /// The entry of the resolved operator call `call` at `tok`, with
    /// full lookup provenance (`how=adl` / `how=both` / `unqualified`, and
    /// the associated ADL set for non-member candidates; WP-2920), looked-up
    /// names & routes (WP-3885), and the operator name searches of the
    /// operator `op` as written (WP-3849).
    /// `adl_args`: the operands before conversion (the call's own
    /// arguments, unconverted, when empty).
    #[allow(clippy::too_many_arguments, reason = "the entry's parts")]
    fn push_written_oper_call(
        &mut self,
        call: ExprId,
        tok: Span,
        close: Loc,
        flags: u8,
        op: OO,
        adl_args: &[ExprId],
    ) {
        let n = *self.ast.exprs.get(call);
        // A dependent operator (an unresolved callee) is stage 6b's.
        if n.is_type_dependent() {
            return;
        }
        let Some(target) = self.written_callee(self.ast.exprs.callee(call)) else { return };
        let adl = n.has(ExprFlags::ADL);
        let Some(id) = self.push_written_oper(tok, target, close, flags) else { return };
        let fop = self.ast.exprs.operator_call_op(call);
        let is_binary = self.ast.lists.iter::<ExprId>(self.ast.exprs.call_args(call)).count() == 2;
        let names = self.oper_lookup_names(op, is_binary);
        let owned;
        let ops: &[ExprId] = if adl_args.is_empty() {
            owned = self.written_call_unconverted_args(call);
            &owned
        } else {
            adl_args
        };
        let member =
            matches!(self.kind_of(target.0), DeclKind::CXXMethod | DeclKind::CXXConversion);
        let cached_oper = self.written_walk_prov.opers.remove(&call);
        let dn = DeclName::operator(fop);
        let mut prov_walk = None;
        let sel = if member || self.is_c() {
            None
        } else {
            let fns: Vec<(DeclId, DeclId)> = if adl {
                Vec::new()
            } else if let Some((_, list, p)) =
                cached_oper.and_then(|v| v.into_iter().find(|(n, _, _)| *n == dn))
            {
                prov_walk = Some(p);
                list
            } else {
                // Fail closed: no re-walk on cache miss (spec/ast.md §18.16.1).
                Vec::new()
            };
            Some((fop, fns))
        };
        let (search, facts) = self.written_oper_search(op, ops, n.loc(), sel.as_ref(), None);
        self.ast.written_refs.set_search(id, search);
        if facts.is_some() {
            self.note_oper_ordinary_of(id, op, ops, n.loc());
        }
        if member {
            if let Some(f) = facts {
                let set = self.adl_set_of_facts(&f);
                self.ast.written_refs.set_adl(id, set);
            }
            let rs = self.intern_empty_complete_routes(&names);
            self.ast.written_refs.set_routes(id, rs);
            return;
        }
        if !self.is_c()
            && let Some(f) = facts.as_ref()
            && let Some((how, set)) = self.written_call_lookup(Some(target.0), target.1, f)
        {
            if let Some(how) = how {
                self.ast.written_refs.set_how(id, how);
                if how == RefLookup::Adl {
                    self.ast.written_refs.set_using_directive(id, None);
                }
            }
            self.ast.written_refs.set_adl(id, set);
        }
        if adl && self.ast.written_refs.get(id).how != RefLookup::Adl {
            // Found only by argument-dependent lookup (clang's
            // `IsADLCandidate`): no using-directive applies.
            self.ast.written_refs.set_how(id, RefLookup::Adl);
            self.ast.written_refs.set_using_directive(id, None);
        }
        let eff_how = self.ast.written_refs.get(id).how;
        let winner_key = self.winner_lookup_key(target.0);
        let (ord_routes, ord_ok) = if matches!(eff_how, RefLookup::Unqualified | RefLookup::Both) {
            if let Some(p) = prov_walk.as_ref() {
                let udir =
                    self.written_udir_from_walk(winner_key, target.1.unwrap_or(target.0), dn, p);
                self.set_written_udir(id, udir);
                self.collect_ordinary_routes_from_walk(winner_key, dn, p)
            } else {
                (Vec::new(), false)
            }
        } else {
            (Vec::new(), true)
        };
        let adl_routes = if matches!(eff_how, RefLookup::Adl | RefLookup::Both) {
            facts
                .as_ref()
                .map(|f| self.collect_adl_routes(dn, winner_key, &f.assoc))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let rs = self.intern_nonmember_routes(eff_how, &names, ord_routes, ord_ok, adl_routes);
        self.ast.written_refs.set_routes(id, rs);
    }

    /// An `operator` entry for a built-in candidate selected by operator
    /// overload resolution on a class or enumeration operand
    /// ([over.match.oper]/1-2, [over.built]; spec/ast.md §18.13, WP-3701):
    /// no entity, flag `REF_BUILTIN`, `how=builtin`, the associated ADL
    /// set when non-member ADL ran, and empty complete routes (WP-3885).
    /// Operators with no class/enum operand, non-overloadable operators
    /// (`?:`, `.*`), `&C::m`, and normal function calls get no entry.
    fn note_written_oper_builtin(
        &mut self,
        x: ExprId,
        tok: Span,
        at: Loc,
        close: Loc,
        operands: &[ExprId],
    ) {
        if self.is_c()
            || operands
                .iter()
                .any(|&o| self.ast.exprs.get(o).is_type_dependent() || self.contains_errors(o))
        {
            return;
        }
        let n = *self.ast.exprs.get(x);
        let (member_only, op, is_binary) = match n.kind() {
            ExprKind::BinaryOperator if n.loc() == at => {
                let bop = self.ast.exprs.binary_op(x);
                if matches!(bop, BinaryOp::PtrMemD | BinaryOp::Assign)
                    || !operands.iter().any(|&o| self.overloadable_operand(o))
                {
                    return;
                }
                (false, crate::overload::oper::binary_oper(bop), true)
            }
            ExprKind::CompoundAssignOperator if n.loc() == at => {
                if !operands.iter().any(|&o| self.overloadable_operand(o)) {
                    return;
                }
                let op = crate::overload::oper::binary_oper(self.ast.exprs.binary_op(x));
                (false, op, true)
            }
            ExprKind::UnaryOperator if n.loc() == at => {
                let uop = self.ast.exprs.unary_op(x);
                let op = crate::overload::oper::unary_oper(uop);
                if op.is_none()
                    || (uop == UnaryOp::AddrOf
                        && self.ast.types.canonical_kind(self.ety(x))
                            == kiln_ast::types::TypeKind::MemberPointer)
                    || !operands.iter().any(|&o| self.overloadable_operand(o))
                {
                    return;
                }
                (false, op, false)
            }
            ExprKind::ArraySubscriptExpr => {
                let has_cls = operands
                    .first()
                    .is_some_and(|&a0| self.ast.types.as_record(self.ety(a0)).is_some())
                    || (operands.len() == 2
                        && self.ast.types.as_record(self.ety(operands[1])).is_some());
                if !has_cls {
                    return;
                }
                (true, Some(OO::Subscript), true)
            }
            _ => return,
        };
        let Some(id) = self.push_written_ref(
            tok,
            None,
            None,
            RefRole::Operator,
            RefQualifier::NONE,
            REF_BUILTIN,
        ) else {
            return;
        };
        self.ast.written_refs.set_how(id, RefLookup::Builtin);
        if close.is_valid() {
            self.ast.written_refs.set_close(id, close);
        }
        let facts = match op {
            Some(op) => {
                let (search, facts) = self.written_oper_search(op, operands, at, None, None);
                self.ast.written_refs.set_search(id, search);
                facts
            }
            None => None,
        };
        if !member_only {
            let set = match facts {
                Some(f) => {
                    if let Some(op) = op {
                        self.note_oper_ordinary_of(id, op, operands, at);
                    }
                    self.adl_set_of_facts(&f)
                }
                None => AdlSet::from_assoc(&self.adl_associated_set_with_bringers(operands, at)),
            };
            self.ast.written_refs.set_adl(id, set);
        }
        if let Some(op) = op {
            let names = self.oper_lookup_names(op, is_binary);
            let rs = self.intern_empty_complete_routes(&names);
            self.ast.written_refs.set_routes(id, rs);
        }
    }

    /// The search record of a call through a surrogate call function
    /// ([over.call.object]/2) on `operands` (the object first): the
    /// member `operator()` lookup in the object's class ([over.call]/1)
    /// and the search of its conversion functions (`SEARCH_CONVERSIONS`,
    /// spec/ast.md §18.13.10).
    fn written_surrogate_search(&self, operands: &[ExprId]) -> OperSearch {
        let member = operands.first().is_some_and(|&o| self.written_member_searched(o));
        if member {
            OperSearch { flags: SEARCH_CONVERSIONS, ..OperSearch::new(OO::Call, SEARCH_MEMBER) }
        } else {
            OperSearch::new(OO::Call, 0)
        }
    }

    /// An `operator` entry at `tok` naming `entity` (found as `found`):
    /// `how` is `member` for a member function (a member candidate,
    /// [over.match.oper]/3.1, a call operator, `operator->`, a surrogate's
    /// conversion function), else as the scope walk says (§18.7).
    fn push_written_oper(
        &mut self,
        tok: Span,
        (entity, found): (DeclId, Option<DeclId>),
        close: Loc,
        flags: u8,
    ) -> Option<WrittenRefId> {
        let id = self.push_written_ref(
            tok,
            Some(entity),
            found,
            RefRole::Operator,
            RefQualifier::NONE,
            flags,
        )?;
        if matches!(self.kind_of(entity), DeclKind::CXXMethod | DeclKind::CXXConversion) {
            self.ast.written_refs.set_how(id, RefLookup::Member);
            self.ast.written_refs.set_using_directive(id, None);
        }
        if close.is_valid() {
            self.ast.written_refs.set_close(id, close);
        }
        Some(id)
    }

    /// An `UNRESOLVED` `operator` entry at `tok`.
    fn push_written_oper_unresolved(&mut self, tok: Span, close: Loc) -> Option<WrittenRefId> {
        let id = self.push_written_ref(
            tok,
            None,
            None,
            RefRole::Operator,
            RefQualifier::NONE,
            REF_UNRESOLVED,
        )?;
        if close.is_valid() {
            self.ast.written_refs.set_close(id, close);
        }
        Some(id)
    }

    /// An operator expression that failed: `UNRESOLVED` when overload
    /// resolution ran on it, i.e. an operand of class or enumeration type
    /// ([over.match.oper]/1; for `[]` and `()`, the object), none of
    /// them erroneous or dependent.
    fn note_written_oper_failure(&mut self, tok: Span, at: Loc, close: Loc, operands: &[ExprId]) {
        let failed = self.written_walk_prov.last_failed_oper.take().filter(|f| f.loc == at);
        let mut overloadable = false;
        for (i, &o) in operands.iter().enumerate() {
            if self.ast.exprs.get(o).is_type_dependent() || self.contains_errors(o) {
                return;
            }
            // `[]` and `()` resolve only on a class object ([over.sub],
            // [over.call]): their arguments do not decide.
            if i == 0 || !close.is_valid() {
                overloadable |= self.overloadable_operand(o);
            }
        }
        if !overloadable {
            return;
        }
        let Some(id) = self.push_written_oper_unresolved(tok, close) else { return };
        let rs = if let Some(f) = failed {
            let names = self.oper_lookup_names(f.op, f.is_binary);
            if f.member_only {
                self.intern_empty_complete_routes(&names)
            } else {
                let mut routes = Vec::new();
                let mut ord_ok = true;
                for &dn in &names {
                    let Some((_, decls, prov)) = f.provs.iter().find(|(n, _, _)| *n == dn) else {
                        ord_ok = false;
                        break;
                    };
                    let cand_decls: Vec<DeclId> = decls.iter().map(|&(d, _)| d).collect();
                    let (cand_routes, ok) =
                        self.collect_walk_failed_ord_routes(dn, &cand_decls, prov);
                    if !ok {
                        ord_ok = false;
                        break;
                    }
                    for rt in cand_routes {
                        if !routes.contains(&rt) {
                            routes.push(rt);
                        }
                    }
                }
                if !self.is_c() {
                    let l = self.oper_call_lookup(f.op, operands, at);
                    let set = self.adl_set_of_lookup(&l);
                    self.ast.written_refs.set_adl(id, set);
                    self.note_oper_ordinary(id, &l);
                    for &dn in &names {
                        for rt in self.collect_all_adl_routes(dn, &l.assoc) {
                            if !routes.contains(&rt) {
                                routes.push(rt);
                            }
                        }
                    }
                }
                if ord_ok {
                    self.ast.written_refs.intern_routes(&names, &routes, ROUTES_COMPLETE)
                } else {
                    self.ast.written_refs.intern_routes(&names, &[], 0)
                }
            }
        } else if close.is_valid() {
            match self.diags.sm().span_text(tok) {
                Some("[") => {
                    self.intern_empty_complete_routes(&[DeclName::operator(OO::Subscript)])
                }
                Some("(") => self.intern_empty_complete_routes(&[DeclName::operator(OO::Call)]),
                _ => self.ast.written_refs.intern_routes(&[], &[], 0),
            }
        } else if self.diags.sm().span_text(tok) == Some("=") {
            self.intern_empty_complete_routes(&[DeclName::operator(OO::Equal)])
        } else {
            self.ast.written_refs.intern_routes(&[], &[], 0)
        };
        self.ast.written_refs.set_routes(id, rs);
    }

    /// The entries of the rewritten comparison `x` at `tok`
    /// ([over.match.oper]/3.4, /8, /9): the selected `operator==` or
    /// `operator<=>` (`rewritten`, and `reversed` for the reversed
    /// synthesized candidate), then, when the comparison of a `<=>`
    /// result with zero is itself an overloaded operator, that function
    /// (`rewritten`), in application order (spec/ast.md §18.13.3).
    fn note_written_rewritten(&mut self, x: ExprId, tok: Span) {
        let Some((first, second, reversed, written)) = self.written_rewritten_calls(x, tok.lo)
        else {
            return;
        };
        let flags = REF_REWRITTEN | if reversed { REF_REVERSED } else { 0 };
        let op = crate::overload::oper::binary_oper(self.ast.exprs.rewritten_written(x).0)
            .unwrap_or_else(|| self.ast.exprs.operator_call_op(first));
        self.push_written_oper_call(first, tok, Loc::INVALID, flags, op, &written);
        if let Some(c) = second {
            let adl_args = self.written_call_unconverted_args(c);
            let op = self.ast.exprs.operator_call_op(c);
            self.push_written_oper_call(c, tok, Loc::INVALID, REF_REWRITTEN, op, &adl_args);
        }
    }

    /// The operator calls of the rewritten comparison `x` whose operator
    /// is at `at`: the selected `operator==` or `operator<=>`, the
    /// overloaded comparison of a `<=>` result with zero if any, whether
    /// the first is the reversed synthesized candidate, and the written
    /// operands of `x` (unconverted, for ADL).
    pub(crate) fn written_rewritten_calls(
        &self,
        x: ExprId,
        at: Loc,
    ) -> Option<(ExprId, Option<ExprId>, bool, Vec<ExprId>)> {
        let ex = &self.ast.exprs;
        let (_, list) = ex.rewritten_written(x);
        let written: Vec<ExprId> = self.ast.lists.iter::<ExprId>(list).collect();
        let mut s = self.written_oper_peel(ex.rewritten_semantic(x));
        // `x != y` is `!(x == y)`, its `!` built-in (the `==` returns
        // `bool`, [over.match.oper]/9).
        if ex.get(s).kind() == ExprKind::UnaryOperator && ex.unary_op(s) == UnaryOp::LNot {
            s = self.written_oper_peel(ex.operand(s));
        }
        // The `<=>` call at the token among the operands of `s` (the
        // comparison with zero), else `s` itself.
        let mut kids = Vec::new();
        ex.children_into(s, &self.ast.lists, &mut kids);
        let inner = kids.into_iter().map(|k| self.written_oper_unconverted(k)).find(|&k| {
            let n = ex.get(k);
            n.kind() == ExprKind::CXXOperatorCallExpr
                && n.loc() == at
                && ex.operator_call_op(k) == OO::Spaceship
        });
        let (first, second) = match inner {
            Some(i) if ex.get(s).kind() == ExprKind::CXXOperatorCallExpr => (i, Some(s)),
            Some(i) => (i, None),
            None if ex.get(s).kind() == ExprKind::CXXOperatorCallExpr => (s, None),
            None => return None,
        };
        // Reversed: the selected function's first argument is the written
        // right operand.
        let arg0 = self.ast.lists.iter::<ExprId>(ex.call_args(first)).next();
        let reversed = match (arg0, written.as_slice()) {
            (Some(a), [l, r]) => {
                let (a, l, r) = (self.begin_loc(a), self.begin_loc(*l), self.begin_loc(*r));
                a == r && a != l
            }
            _ => false,
        };
        Some((first, second, reversed, written))
    }

    /// What overload resolution of the operator `op` as written, applied to
    /// the operands `ops` before conversion (the object first for `[]`,
    /// `()` and `->`), searched (spec/ast.md §18.13.10, [over.match.oper]/3):
    /// each name of `search_names` (the operator, and from C++20 the rewrite
    /// target of `!=` and the relational operators), with member candidates
    /// when the first operand is a complete class (/3.1), the reversed
    /// form's member candidates when a name has reversed candidates and the
    /// second operand is a complete class (/3.4.2, /3.4.4), and unqualified
    /// and argument-dependent non-member lookup for every operator but `=`,
    /// `[]`, `()` and `->` (/3.2). What argument-dependent lookup found per
    /// name is the resolution's own ([`Sema::oper_call_lookup`]); for
    /// `sel`, the selected non-member function's name and ordinary lookup's
    /// candidates of that name, its facts tell `how` (§18.7.4). The facts are
    /// returned whenever ADL ran (their `also` and `only` empty without
    /// `sel`). A call on a class object also searched its conversion
    /// functions ([over.call.object]/2); a `!=` or `==` from C++20 records
    /// the [over.match.oper]/4 searches for `operator!=`
    /// ([`Sema::written_ne_searches`]; `def` is the dependent entry whose
    /// definition-context found set holds the unqualified candidates in an
    /// instantiation, `None` for a main entry, looked up here).
    pub(crate) fn written_oper_search(
        &mut self,
        op: OO,
        ops: &[ExprId],
        loc: Loc,
        sel: Option<&(OO, Vec<(DeclId, DeclId)>)>,
        def: Option<WrittenRefId>,
    ) -> (OperSearch, Option<AdlFacts>) {
        let binary = ops.len() == 2;
        let rewrites = binary && self.std >= kiln_lex::Std::Cxx20;
        let names = search_names(op, rewrites);
        let nonmember = !self.is_c() && crate::overload::oper::has_nonmember_candidates(op);
        let member = ops.first().is_some_and(|&o| self.written_member_searched(o));
        let member_rev = rewrites && self.written_member_searched(ops[1]);
        let mut search = OperSearch::new(op, 0);
        if op == OO::Call && member {
            search.flags |= SEARCH_CONVERSIONS;
        }
        for (i, name) in names.iter().enumerate() {
            let Some(name) = *name else { continue };
            let mut bits = 0;
            if member {
                bits |= SEARCH_MEMBER;
            }
            if member_rev && search_reversible(name) {
                bits |= SEARCH_MEMBER_REVERSED;
            }
            if nonmember {
                bits |= SEARCH_UNQUALIFIED | SEARCH_ADL;
            }
            search.mask |= bits << (4 * i);
        }
        if !nonmember {
            return (search, None);
        }
        // The resolution's own lookups, by name (§18.13.11).
        let l = self.oper_call_lookup(op, ops, loc);
        for (i, name) in names.iter().enumerate() {
            let Some(name) = *name else { continue };
            let found = l.adl_named(DeclName::operator(name));
            search.adl[i] = Some(self.intern_cands(found, RefLookup::Adl, l.flags));
        }
        let seed = sel.map(|(n, seed)| (DeclName::operator(*n), seed.as_slice()));
        let facts = self.call_lookup_facts(&l, seed);
        let eq = DeclName::operator(OO::EqualEqual);
        let adl_eq: Vec<DeclId> = l.adl_named(eq).iter().map(|&(d, _)| d).collect();
        if rewrites {
            (search.ne_scopes, search.ne_found) = self.written_ne_searches(op, ops, def, &adl_eq);
        }
        (search, Some(facts))
    }

    /// [over.match.oper]/4 (P2468): the searches for `operator!=` that
    /// decide whether each `operator==` candidate of the rewritten form
    /// `x == y` of `x != y` (first operand `x`) and of the reversed form
    /// `y == x` of `x != y` and `x == y` (first operand `y`) is a rewrite
    /// target: in the first operand's class when that class has member
    /// `operator==` candidates, and in the innermost namespace of every
    /// non-member `operator==` unqualified lookup (`def`'s
    /// definition-context set in an instantiation) or argument-dependent
    /// lookup (`adl_eq`) found. Returns the scopes (an interned scope set)
    /// and the `operator!=` declarations found in them (as
    /// `should_add_reversed_eqeq` searches: class member lookup, the
    /// namespace's own declarations), or `None`s for another operator or
    /// when no `operator==` candidate exists (spec/ast.md §18.13.10).
    fn written_ne_searches(
        &mut self,
        op: OO,
        ops: &[ExprId],
        def: Option<WrittenRefId>,
        adl_eq: &[DeclId],
    ) -> (Option<AdlSetId>, Option<FoundSetId>) {
        let firsts: &[ExprId] = match (op, ops) {
            (OO::ExclaimEqual, [_, _]) => ops,
            (OO::EqualEqual, [_, y]) => std::slice::from_ref(y),
            _ => return (None, None),
        };
        let eq = DeclName::operator(OO::EqualEqual);
        let ne = DeclName::operator(OO::ExclaimEqual);
        let mut found: Vec<FoundDecl> = Vec::new();
        let push = |found: &mut Vec<FoundDecl>, decl: DeclId, raw: DeclId| {
            if !found.iter().any(|e| e.decl == decl) {
                found.push(FoundDecl { decl, found: raw });
            }
        };
        let mut classes: Vec<DeclId> = Vec::new();
        for &o in firsts {
            if !self.written_member_searched(o) {
                continue;
            }
            let Some(c) = self.ast.types.as_record(self.ety(o)) else { continue };
            let c1 = self.ast.first(c);
            self.suspend_attempt_lookup_count(true);
            let eq_empty = self
                .lookup_in_class_dn(c, eq, crate::lookup::LookupKind::Ordinary)
                .decls
                .is_empty();
            if classes.contains(&c1) || eq_empty {
                self.suspend_attempt_lookup_count(false);
                continue;
            }
            classes.push(c1);
            let r = self.lookup_in_class_dn(c, ne, crate::lookup::LookupKind::Ordinary);
            self.suspend_attempt_lookup_count(false);
            for (&d, &raw) in r.decls.iter().zip(&r.found) {
                push(&mut found, self.ast.first(d), raw);
            }
        }
        let unq: Vec<DeclId> = match def {
            Some(w) => self
                .ast
                .written_refs
                .found_at_definition(w)
                .map(|set| {
                    set.decls
                        .iter()
                        .filter(|e| self.ast.decls.get(e.decl).name() == eq)
                        .map(|e| e.decl)
                        .collect()
                })
                .unwrap_or_default(),
            None => self.lookup_operator_name(eq).decls,
        };
        let mut namespaces: Vec<DeclId> = Vec::new();
        for &f in unq.iter().chain(adl_eq) {
            if self.kind_of(f) == DeclKind::CXXMethod {
                continue;
            }
            if let Some(ns) = self.ast.innermost_namespace(f)
                && !namespaces.contains(&ns)
            {
                namespaces.push(ns);
            }
        }
        for &ns in &namespaces {
            let ns1 = self.ast.first(ns);
            let raws: Vec<DeclId> = self.ast.lookup_local(ns, ne).iter().collect();
            for raw in raws {
                let x = self.ast.strip_shadow(raw);
                let lex = self.ast.decls.lexical_ctx(raw).or_else(|| self.ast.decls.get(raw).ctx());
                if lex.is_some_and(|l| self.ast.first(self.ast.primary_context(l)) == ns1) {
                    push(&mut found, self.ast.first(x), raw);
                }
            }
        }
        if classes.is_empty() && namespaces.is_empty() {
            return (None, None);
        }
        let refs = &mut self.ast.written_refs;
        let scopes = refs.intern_adl(AdlSet::new(&namespaces, &classes, &[]));
        (Some(scopes), Some(refs.intern_found(&found, RefLookup::Qualified, 0)))
    }

    /// Whether member candidates of an operator were looked up in the
    /// class of operand `o` ([over.match.oper]/3.1: a complete class type
    /// or one being defined).
    fn written_member_searched(&self, o: ExprId) -> bool {
        self.ast.types.as_record(self.ety(o)).is_some_and(|c| self.ast.definition(c).is_some())
    }

    /// The operator of the dependent operator expression `x` (an entry's
    /// pattern node, spec/ast.md §18.13.6): `None` for a form whose
    /// candidates are members only or that names no operator function.
    fn written_dependent_op(&self, x: ExprId) -> Option<OO> {
        let ex = &self.ast.exprs;
        let n = ex.get(x);
        match n.kind() {
            ExprKind::BinaryOperator | ExprKind::CompoundAssignOperator => {
                crate::overload::oper::binary_oper(ex.binary_op(x))
            }
            ExprKind::UnaryOperator => crate::overload::oper::unary_oper(ex.unary_op(x)),
            ExprKind::CXXFoldExpr => {
                BinaryOp::from_u8(n.aux()).and_then(crate::overload::oper::binary_oper)
            }
            ExprKind::CXXOperatorCallExpr => Some(ex.operator_call_op(x)),
            ExprKind::DependentCoawaitExpr | ExprKind::CoawaitExpr => Some(OO::Coawait),
            _ => None,
        }
    }

    /// The search record of the dependent operator entry `id` made from
    /// `x` (spec/ast.md §18.13.10), operator `hint` when `x`'s kind does
    /// not say (`->`): a per-instantiation record (`SEARCH_PER_INSTANTIATION`)
    /// with, per name, `unqualified` when lookup ran at the definition
    /// ([temp.dep.candidate]/1, [over.match.oper]/3.2; the found set holds
    /// what it found) and the searches each instantiation runs with its own
    /// types: `member` (/3.1), `member-rev` for a reversible name from C++20
    /// (/3.4.2, /3.4.4), `adl` for an operator with non-member candidates,
    /// the conversion functions of a call's object ([over.call.object]/2)
    /// and, for `operator==`, the [over.match.oper]/4 `operator!=` searches.
    /// An instantiation that fails or is substituted out (SFINAE, a
    /// constraint check) leaves no row, so the entry's record is the one
    /// that covers it.
    fn note_written_dependent_search(&mut self, id: WrittenRefId, x: ExprId, hint: Option<OO>) {
        if self.is_c() {
            return;
        }
        let kind = self.ast.exprs.get(x).kind();
        let Some(op) = hint.or_else(|| self.written_dependent_op(x)).or(match kind {
            ExprKind::ArraySubscriptExpr => Some(OO::Subscript),
            ExprKind::CallExpr => Some(OO::Call),
            _ => None,
        }) else {
            return;
        };
        let binary = match kind {
            ExprKind::BinaryOperator | ExprKind::CompoundAssignOperator | ExprKind::CXXFoldExpr => {
                true
            }
            ExprKind::CXXOperatorCallExpr => {
                self.ast.lists.iter::<ExprId>(self.ast.exprs.call_args(x)).count() == 2
            }
            _ => false,
        };
        let rewrites = binary && self.std >= kiln_lex::Std::Cxx20;
        let nonmember = crate::overload::oper::has_nonmember_candidates(op);
        let unqualified = nonmember && self.ast.dependent_oper_candidates(x).is_some();
        let names = search_names(op, rewrites);
        let mut search = OperSearch::new(op, 0);
        search.flags = SEARCH_PER_INSTANTIATION;
        if op == OO::Call {
            search.flags |= SEARCH_CONVERSIONS;
        }
        for (i, name) in names.iter().enumerate() {
            let Some(name) = *name else { continue };
            let mut bits = SEARCH_MEMBER;
            if rewrites && search_reversible(name) {
                bits |= SEARCH_MEMBER_REVERSED;
            }
            if unqualified {
                bits |= SEARCH_UNQUALIFIED;
            }
            if nonmember {
                bits |= SEARCH_ADL;
            }
            search.mask |= bits << (4 * i);
        }
        self.ast.written_refs.set_search(id, search);
    }
}
