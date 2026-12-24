//! What a recording key scope skipped (spec/ast.md §18.14.15, WP-5745).
//!
//! The places that stop early note it on the scope as an event: an arm of a
//! constraint, the rest of a requires-expression, the elements of a pack
//! expansion after the one that failed. When the key commits, every entry of
//! its region that no row, no enclosing binding and no empty expansion
//! explains is classified here: skipped, or looked up without a row.

use std::collections::BTreeMap;

use kiln_ast::decl::{DeclKind, EnumData, ParamData};
use kiln_ast::expr::{ExprDeps, ExprKind};
use kiln_ast::ids::RawId;
use kiln_ast::templates::Requirement;
use kiln_ast::types::{ArgView, TemplateArg, TypeFlags, TypeView};
use kiln_ast::written_refs::{
    DeductionExtra, DeductionStep, ExemptReach, ExemptReason, FailReason, QualLink, REF_BUILTIN,
    REF_DEPENDENT, REF_UNRESOLVED, RefRole, RegionPart, RegionSpan, SPEC_BUILTIN, SUBST_NO_ACCOUNT,
    SkipReason, SkipStop, SkippedName, SubstDelegation, SubstFail, SubstKeyId, SubstKind,
    SubstOutcome, WrittenRef, WrittenRefId, WrittenRefs,
};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::DiagId;
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, Span};

use super::{KeyAccount, KeyScope, KeyScopeId, KeyScopeMark, ScopeEvent, is_qualifying_subst_row};
use crate::Sema;

/// The skipped places of a committing key (what [`super::SkipCommit`]
/// borrows).
#[derive(Default)]
pub(super) struct KeySkipAccount {
    pub(super) names: Vec<SkippedName>,
    pub(super) stops: Vec<SkipStop>,
    pub(super) unrecorded: u32,
    pub(super) charged: u16,
}

/// The misses of a key scope before a trait, a requirement or an atomic
/// constraint is evaluated ([`Sema::miss_watch`]).
#[derive(Clone, Copy)]
pub(crate) struct MissWatch {
    scope: KeyScopeId,
    serial: u32,
    misses: u16,
    events: usize,
}

/// What the events of a scope say about one entry.
#[derive(Clone, Copy, Default)]
struct Seen {
    reaches: u32,
    credits: u32,
    /// Carried on still dependent at least once: no lookup.
    carried: bool,
    /// An element of a pack expansion lacks it.
    short: bool,
    not_reached: bool,
}

/// Where the check of a requires-expression ended, when nothing behind that
/// place was substituted.
#[derive(Clone, Copy, Debug)]
struct Stop {
    /// The first token of the failed requirement.
    at: Loc,
    /// Its number, from 1.
    failed: u32,
    /// Where the part of it begins that may not have been substituted.
    from: Loc,
    /// The first token of the next requirement.
    later: Option<Loc>,
}

impl Stop {
    /// Whether `at` is in a later requirement.
    fn is_later(self, at: Loc) -> bool {
        self.later.is_some_and(|l| l <= at)
    }
}

impl Seen {
    /// Whether the scope looked the entry up each time it came to it.
    fn looked(self) -> bool {
        self.reaches != 0 && !self.carried && !self.short
    }

    /// Whether any evaluation of the scope came to the entry.
    fn came(self) -> bool {
        self.reaches != 0 || self.credits != 0 || self.carried || self.short
    }
}

impl Sema<'_, '_> {
    /// Notes on the recording key scope that operand `e` of its pattern was
    /// left out because of `reason`. `whole`: all of `e` was, so it counts
    /// even without a dependent name of its own; otherwise only a part
    /// behind the place that failed.
    pub(crate) fn note_skipped_operand(&mut self, e: ExprId, reason: SkipReason, whole: bool) {
        if self.key_scopes.scopes.is_empty() {
            return;
        }
        let Some(id) = self.written_key_scope() else { return };
        self.key_scopes.scopes[id.0 as usize].events.push(ScopeEvent::Skipped(e, reason, whole));
    }

    /// Notes on the recording key scope that requires-expression `e` failed
    /// at requirement `failed` (its number from 1, 0 for a parameter; none
    /// when every requirement passed and an access check failed), with
    /// whether everything behind it was left out for that failure alone.
    /// `left`: requirements stand behind it.
    pub(crate) fn note_skipped_requirements(
        &mut self,
        e: ExprId,
        failed: Option<(u32, bool)>,
        left: bool,
    ) {
        if self.key_scopes.scopes.is_empty() {
            return;
        }
        let Some(id) = self.written_key_scope() else { return };
        let from = failed.and_then(|(n, _)| self.requirement_begin(e, n, false));
        let events = &mut self.key_scopes.scopes[id.0 as usize].events;
        events.extend(from.map(ScopeEvent::SkipFrom));
        events.extend(failed.map(|(n, whole)| ScopeEvent::RequiresStop(n, whole)));
        events.push(ScopeEvent::Skipped(e, SkipReason::Unknown, left));
    }

    /// Notes on the recording key scope that requires-expression `e` was
    /// substituted and no requirement of it failed.
    pub(crate) fn note_requires_passed(&mut self, e: ExprId) {
        if self.key_scopes.scopes.is_empty() {
            return;
        }
        let Some(id) = self.written_key_scope() else { return };
        self.key_scopes.scopes[id.0 as usize].events.push(ScopeEvent::RequiresPassed(e));
    }

    /// Those of `stops` whose failed requirement is a concept-id over plain
    /// template parameters that was checked in full: every key of `s` for an
    /// unsatisfied check of that concept is a certificate. Nothing of such a
    /// requirement is left out. Only with a requirement behind it, which
    /// counts for the key.
    fn answered_requirements(
        &mut self,
        s: &KeyScope,
        stops: &FxHashMap<ExprId, Stop>,
    ) -> FxHashSet<ExprId> {
        let mut out = FxHashSet::default();
        for (&e, stop) in stops.iter().filter(|x| x.1.later.is_some()) {
            let Some(&Requirement::Nested(x)) = self.requirement(e, stop.failed) else { continue };
            let x = self.ignore_parens(x);
            let node = self.ast.exprs.get(x);
            if node.kind() != ExprKind::ConceptSpecializationExpr {
                continue;
            }
            let args = self.ast.exprs.concept_spec_args(x);
            if !args
                .is_some_and(|l| self.ast.types.args(l).iter().all(|a| self.is_plain_parameter(a)))
            {
                continue;
            }
            let Some(concept) = DeclId::from_raw(node.a()).map(|d| self.ast.first(d)) else {
                continue;
            };
            let refs = &self.ast.written_refs;
            let unsatisfied: Vec<SubstKeyId> = s
                .delegations
                .iter()
                .filter(|d| {
                    d.kind == SubstKind::Satisfaction && self.ast.first(d.template) == concept
                })
                .filter_map(|&d| refs.subst_delegation_key(d))
                .filter(|&k| refs.subst_key(k).outcome == SubstOutcome::Unsatisfied)
                .collect();
            if !unsatisfied.is_empty()
                && unsatisfied.iter().all(|&k| self.key_certified_settled(k) == (true, true))
            {
                out.insert(e);
            }
        }
        out
    }

    /// Where the first token of requirement `n` (from 1) of
    /// requires-expression `e` stands, behind its `requires` or `{`. Without
    /// `object`, one that begins with the object of a dependent member access
    /// begins at the member's name: a lookup there needed the object.
    fn requirement_begin(&self, e: ExprId, n: u32, object: bool) -> Option<Loc> {
        let e = match *self.requirement(e, n)? {
            Requirement::Simple(x) | Requirement::Nested(x) => x,
            Requirement::Compound { expr, .. } => expr,
            Requirement::Type(_, loc) => return Some(loc),
        };
        Some(if object { self.first_token(e) } else { self.begin_loc(e) })
    }

    /// Where the first token of `e` stands, the object of a dependent member
    /// access included.
    fn first_token(&self, mut e: ExprId) -> Loc {
        let mut lo = self.begin_loc(e);
        while let Some(first) = self.ast.exprs.first_child(e, &self.ast.lists) {
            e = first;
            let at = self.ast.exprs.get(e).loc();
            if self.is_written_before(at, lo) {
                lo = at;
            }
        }
        lo
    }

    /// Requirement `n` (from 1) of requires-expression `e`.
    fn requirement(&self, e: ExprId, n: u32) -> Option<&Requirement> {
        let rq = self.ast.requires_of(e)?;
        self.ast.templates.requirements(rq).get((n as usize).checked_sub(1)?)
    }

    /// The requires-expression that a requirement `requires requires { ... }`
    /// is: number `n` (from 1) of requires-expression `e`.
    fn requirement_is_requires(&self, e: ExprId, n: u32) -> Option<ExprId> {
        let Requirement::Nested(x) = *self.requirement(e, n)? else { return None };
        let x = self.ignore_parens(x);
        self.ast.requires_of(x).map(|_| x)
    }

    /// Whether `a` stands before `b` in the text after macro expansion.
    fn is_written_before(&self, a: Loc, b: Loc) -> bool {
        let sm = self.diags.sm();
        // The invocation in the file, then the place in the text of each
        // macro down to the token itself.
        let path = |mut at: Loc| {
            let mut out = vec![at];
            while at.is_macro()
                && let Some(x) = sm.expansion_info(at)
            {
                at = x.expansion.lo;
                out.push(at);
            }
            out.reverse();
            out
        };
        if !a.is_valid() || !b.is_valid() {
            return false;
        }
        if a.is_file() && b.is_file() || sm.expansion_loc(a) != sm.expansion_loc(b) {
            return kiln_ast::exact_map::is_before_in_tu(sm, a, b);
        }
        path(a) < path(b)
    }

    /// The number of the first failed requirement of each requires-expression
    /// (by its place) that was checked under key `s`, 0 for a parameter: the
    /// least when several evaluations ended, each at its own. In the order
    /// in which the first of them ended, so an inner one stands first.
    fn requires_ends(&self, s: &KeyScope) -> Vec<(ExprId, u32)> {
        let mut out: Vec<(ExprId, u32)> = Vec::new();
        let mut by_place: FxHashMap<Loc, usize> = FxHashMap::default();
        let mut failed = None;
        for &ev in &s.events {
            match ev {
                ScopeEvent::RequiresStop(n, _) => failed = Some(n),
                ScopeEvent::Skipped(e, ..) => {
                    let Some(n) = failed.take() else { continue };
                    let i = *by_place.entry(self.ast.exprs.get(e).loc()).or_insert(out.len());
                    match out.get_mut(i) {
                        Some(x) => x.1 = x.1.min(n),
                        None => out.push((e, n)),
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The requires-expressions of satisfaction key `s` whose check ended at
    /// a failed requirement. Nothing of the later ones was substituted.
    ///
    /// None where that rests on more than one evaluation (the expression was
    /// substituted twice under the key), for a template inside another one
    /// (its outer arguments are substituted first), inside a lambda, and in
    /// a constraint with macro text, whose places cannot be compared.
    fn requirement_stops(&self, s: &KeyScope) -> FxHashMap<ExprId, Stop> {
        let mut out: FxHashMap<ExprId, Option<Stop>> = FxHashMap::default();
        let (mut from, mut failed) = (None, None);
        for &ev in &s.events {
            let (e, stop) = match ev {
                ScopeEvent::SkipFrom(at) => {
                    from = Some(at);
                    continue;
                }
                ScopeEvent::RequiresStop(n, whole) => {
                    failed = Some(n).filter(|_| whole);
                    continue;
                }
                ScopeEvent::RequiresPassed(e) => (e, None),
                ScopeEvent::Skipped(e, ..) => {
                    let stop = from.take().zip(failed.take()).and_then(|(from, n)| {
                        Some(Stop {
                            at: self.requirement_begin(e, n, true)?,
                            failed: n,
                            from,
                            later: self.requirement_begin(e, n + 1, true),
                        })
                    });
                    (e, stop)
                }
                _ => continue,
            };
            out.entry(e).and_modify(|x| *x = None).or_insert(stop);
        }
        let mut out: FxHashMap<ExprId, Stop> =
            out.into_iter().filter_map(|(e, x)| Some((e, x?))).collect();
        if out.is_empty() {
            return out;
        }
        let refs = &self.ast.written_refs;
        if s.kind != SubstKind::Satisfaction
            || self.in_enclosing_template(s.template)
            || self.in_enclosing_template(s.region_decl)
            || self.in_lambda(s.region_decl)
            || self.region_names(s, |_, _| true).any(|x| !refs.get(x.0).range.lo.is_file())
        {
            out.clear();
        }
        out.retain(|&e, stop| {
            let r = self.whole_range(e);
            let later = stop.later.unwrap_or(r.hi);
            [r.lo, r.hi, stop.at, stop.from, later].iter().all(|p| p.is_file())
                && r.lo <= stop.at
                && stop.at <= stop.from
                && stop.from < later
                && later <= r.hi
                && self.ast.requires_of(e).is_some_and(|q| !self.in_lambda(q.body))
        });
        out
    }

    /// Whether `d` is the call operator of a lambda or stands inside one.
    fn in_lambda(&self, d: DeclId) -> bool {
        std::iter::successors(Some(d), |&c| self.ast.decls.get(c).ctx())
            .any(|c| self.ast.closure_lambda(c).is_some())
    }

    /// Watches the recording key scope for a miss it takes until
    /// [`Self::end_miss_watch`].
    #[inline]
    pub(crate) fn miss_watch(&self) -> Option<MissWatch> {
        if self.key_scopes.scopes.is_empty() {
            return None;
        }
        self.miss_watch_of(self.written_key_scope()?)
    }

    /// [`Self::miss_watch`] for scope `scope`.
    pub(super) fn miss_watch_of(&self, scope: KeyScopeId) -> Option<MissWatch> {
        let s = self.key_scopes.scopes.get(scope.0 as usize)?;
        Some(MissWatch { scope, serial: s.serial, misses: s.misses, events: s.events.len() })
    }

    /// Notes `at` as the place of a miss the watched scope took since, unless
    /// a place inside it has it already.
    #[inline]
    pub(crate) fn end_miss_watch(
        &mut self,
        watch: Option<MissWatch>,
        reason: SkipReason,
        at: impl FnOnce(&Self) -> Loc,
    ) {
        let Some(w) = watch else { return };
        let Some(s) = self.key_scopes.scopes.get(w.scope.0 as usize) else { return };
        if s.serial != w.serial
            || s.misses <= w.misses
            || s.events
                .get(w.events..)
                .is_none_or(|evs| evs.iter().any(|e| matches!(e, ScopeEvent::MissAt(..))))
        {
            return;
        }
        let at = at(self);
        self.key_scopes.scopes[w.scope.0 as usize].events.push(ScopeEvent::MissAt(at, reason));
    }

    /// The places of the counted misses of `s` that every carrier of the key
    /// can print: written in the file of its template, in the order of the
    /// text.
    fn miss_places(&self, s: &KeyScope) -> Vec<SkippedName> {
        if s.misses == 0 {
            return Vec::new();
        }
        let sm = self.diags.sm();
        let file = |l: Loc| if l.is_file() { sm.offset_of(l).map(|(f, _)| f) } else { None };
        let home = file(self.ast.decls.get(s.template).loc());
        let mut places: Vec<SkippedName> = s
            .events
            .iter()
            .filter_map(|e| match *e {
                ScopeEvent::MissAt(at, reason) if home.is_some() && file(at) == home => {
                    Some(SkippedName::operand(at, reason))
                }
                _ => None,
            })
            .collect();
        // One word for a read, the more specific one; two reads can begin at
        // one token.
        places.sort_unstable_by_key(|p| (p.at, p.reason.is_miss_part(), *p));
        places.dedup_by(|b, a| a.at == b.at && (a.reason == b.reason || b.reason.is_miss_part()));
        places
    }

    /// Notes that `part` of the signature of the open deduction (parameter
    /// `index`) failed.
    #[cold]
    pub(crate) fn note_failed_part(&mut self, part: RegionPart, index: u16) {
        if self.key_scopes.scopes.is_empty() {
            return;
        }
        let Some(id) = self.written_key_scope() else { return };
        let s = &mut self.key_scopes.scopes[id.0 as usize];
        if s.kind == SubstKind::Deduction {
            s.events.push(ScopeEvent::FailedPart(part, index));
        }
    }

    /// Notes that arm `e` of the constraint of the open satisfaction key was
    /// decided without: `conjunct` for the right of an unsatisfied `&&`,
    /// else of a satisfied `||`.
    pub(crate) fn note_skipped_arm(&mut self, e: ExprId, conjunct: bool) {
        if self.key_scopes.scopes.is_empty() {
            return;
        }
        let Some(id) = self.written_key_scope() else { return };
        let s = &self.key_scopes.scopes[id.0 as usize];
        if s.kind != SubstKind::Satisfaction {
            return;
        }
        let (template, region) = (s.template, s.region_decl);
        let reason = if self.arm_is_skipped_whole(e, template, region, conjunct) {
            if conjunct { SkipReason::Conjunct } else { SkipReason::Disjunct }
        } else {
            SkipReason::Unknown
        };
        self.key_scopes.scopes[id.0 as usize].events.push(ScopeEvent::Skipped(e, reason, true));
    }

    /// Notes that operand `e` of the constraint of the open satisfaction key
    /// was skipped, and that `last`, number `n` as written, is the last one
    /// checked in front of it.
    pub(crate) fn note_operand_behind(&mut self, e: ExprId, last: ExprId, n: u32) {
        let Some(id) = self.written_key_scope() else { return };
        let s = &mut self.key_scopes.scopes[id.0 as usize];
        if s.kind == SubstKind::Satisfaction {
            s.events.push(ScopeEvent::OperandBehind(e, last, n));
        }
    }

    /// Whether argument `a` is a template type parameter and nothing more.
    fn is_plain_parameter(&self, a: &TemplateArg) -> bool {
        match a.view() {
            ArgView::Type(t) => matches!(
                self.ast.types.view(t.ty()),
                TypeView::TemplateTypeParm(_) | TypeView::CanonTemplateTypeParm { .. }
            ),
            _ => false,
        }
    }

    /// Whether no compiler substitutes any part of a short-circuited arm `e`
    /// of the constraints of `region`. Not so for a fold in it, nor for a
    /// part that depends on no parameter (completed at the definition), at
    /// any depth of the named concepts, nor under the arguments of an
    /// enclosing template (substituted before satisfaction is checked).
    ///
    /// Behind a true `||` (no `conjunct`) not for a concept-id with an
    /// argument other than a plain template parameter either. Behind a false
    /// `&&` no compiler forms the parameter mapping of the arm (WP-6254).
    fn arm_is_skipped_whole(
        &self,
        e: ExprId,
        template: DeclId,
        region: DeclId,
        conjunct: bool,
    ) -> bool {
        if self.in_enclosing_template(template)
            || !self.ast.exprs.get(self.ignore_parens(e)).is_instantiation_dependent()
            || !self.only_dependent_names(region, self.whole_range(e), conjunct)
        {
            return false;
        }
        let mut stack = vec![e];
        let mut seen = FxHashSet::default();
        while let Some(x) = stack.pop() {
            if !seen.insert(x) {
                continue;
            }
            let node = self.ast.exprs.get(x);
            if !node.is_instantiation_dependent()
                && !matches!(
                    node.kind(),
                    ExprKind::IntegerLiteral
                        | ExprKind::CharacterLiteral
                        | ExprKind::CXXBoolLiteralExpr
                        | ExprKind::ImplicitCastExpr
                        | ExprKind::ParenExpr
                        | ExprKind::ConstantExpr
                )
            {
                return false;
            }
            match node.kind() {
                ExprKind::CXXFoldExpr => return false,
                ExprKind::ConceptSpecializationExpr => {
                    let args = self.ast.exprs.concept_spec_args(x);
                    if !conjunct
                        && !args.is_some_and(|l| {
                            self.ast.types.args(l).iter().all(|a| self.is_plain_parameter(a))
                        })
                    {
                        return false;
                    }
                    let concept = DeclId::from_raw(node.a());
                    let body =
                        concept.and_then(|d| self.ast.template_info(d)).and_then(|i| i.constraint);
                    let (Some(d), Some(c)) = (concept, body) else { return false };
                    let literal = conjunct
                        && matches!(
                            self.ast.exprs.get(self.ignore_parens(c)).kind(),
                            ExprKind::CXXBoolLiteralExpr
                        );
                    if !literal && !self.only_dependent_names(d, self.whole_range(c), conjunct) {
                        return false;
                    }
                    stack.push(c);
                }
                ExprKind::RequiresExpr => {
                    // `{ x } -> C` checks `C` for the type of `x`.
                    let plain_type = |r: &Requirement| match *r {
                        Requirement::Compound { expr, constraint: Some(_), .. } => {
                            !self.ast.exprs.get(expr).deps().contains(ExprDeps::TYPE)
                        }
                        _ => false,
                    };
                    let rq = self.ast.requires_of(x);
                    if rq.is_none_or(|r| self.ast.templates.requirements(r).iter().any(plain_type))
                    {
                        return false;
                    }
                }
                _ => self.ast.exprs.children_into(x, &self.ast.lists, &mut stack),
            }
        }
        true
    }

    /// Whether the constraints of `d` can be substituted with the arguments
    /// of an enclosing template, outside a satisfaction check with its own:
    /// a friend, or a member of a templated class.
    fn in_enclosing_template(&self, d: DeclId) -> bool {
        let ast = &self.ast;
        if ast.decls.get(d).kind() == DeclKind::Concept {
            return false;
        }
        if ast.redecls_of(d).any(|r| kiln_ast::ns_lookup::is_friend_decl(ast, r)) {
            return true;
        }
        let mut cur = ast.decls.get(d).ctx();
        while let Some(c) = cur {
            if ast.spec_info(c).is_some()
                || ast.described_template(c).is_some()
                || ast.partial_spec_info(c).is_some()
            {
                return true;
            }
            cur = ast.decls.get(c).ctx();
        }
        false
    }

    /// Whether `e` is an enumeration with a definition, and no member of a
    /// class template or its specializations at any depth.
    fn is_enum_outside_templates(&self, e: DeclId) -> bool {
        let complete = |e| {
            let e = self.ast.decls.enumeration(e);
            e.is_some_and(|e| e.flags & EnumData::COMPLETE != 0)
        };
        !self.in_enclosing_template(e) && self.ast.redecls_of(e).any(complete)
    }

    /// Whether every name written in `range`, a
    /// part of the constraints of `region`, depends on a template parameter
    /// or cannot complete a class by itself. A template name counts as
    /// dependent only when a template parameter is written in its own
    /// argument list; an alias template never does (it can drop the
    /// parameter). Any other resolved name, a macro, or a range without
    /// names says no: a compiler completes such a part at the definition.
    ///
    /// Behind a false `&&` (`conjunct`) five more names are fine: a concept
    /// without an argument list (the constraint of a requirement's type), an
    /// alias template of a dependent type with a parameter in each of its
    /// arguments, a variable of a type that is no specialization, a function
    /// parameter (of a requires-expression) of a builtin type or a pointer
    /// to one, and a complete enumeration that no template surrounds, with
    /// its enumerators.
    fn only_dependent_names(&self, region: DeclId, range: Span, conjunct: bool) -> bool {
        use DeclKind as K;
        let sm = self.diags.sm();
        let refs = &self.ast.written_refs;
        let Some(region) = self.written_key_pattern_region(region, SubstKind::Satisfaction) else {
            return false;
        };
        if !range.lo.is_file() || !range.hi.is_file() || sm.span_text(range).is_none() {
            return false;
        }
        // A folded operand can end at its first token: nothing the expression
        // continues with may stand behind the range.
        let next = sm.offset_of(range.hi).and_then(|(f, o)| {
            sm.text(f).as_bytes()[o as usize..]
                .iter()
                .copied()
                .find(|c| !c.is_ascii_whitespace() && *c != b')')
        });
        if !next.is_some_and(|c| matches!(c, b'&' | b'|' | b';' | b',') || c.is_ascii_alphabetic())
        {
            return false;
        }
        let names: Vec<_> = refs
            .subst_region_spans(region)
            .iter()
            .filter(|p| p.part.belongs_to(SubstKind::Satisfaction))
            .flat_map(|p| refs.iter_from(p.lo as usize).take((p.hi - p.lo) as usize))
            .map(|(_, r)| r)
            .filter(|r| range.lo <= r.range.lo && r.range.hi <= range.hi)
            .collect();
        let kind = |d: Option<DeclId>| d.map(|d| self.ast.decls.get(d).kind());
        let dependent = |t: QualType| self.ast.types.qflags(t).contains(TypeFlags::DEPENDENT);
        let is_param = |d: Option<DeclId>| match kind(d) {
            Some(K::TemplateTypeParm | K::TemplateTemplateParm) => true,
            Some(K::NonTypeTemplateParm) => d.is_some_and(|d| {
                let t = self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
                dependent(t) || matches!(self.ast.types.view(t.ty()), TypeView::Builtin(_))
            }),
            Some(K::ParmVar) => {
                d.is_some_and(|d| self.ast.decls.get(d).ty().is_some_and(dependent))
            }
            _ => false,
        };
        let names_param = |lo: Loc, hi: Loc| {
            names.iter().any(|r| is_param(r.entity) && lo < r.range.lo && r.range.lo < hi)
        };
        let args_name_param =
            |at: Loc| self.template_args_end(at).is_some_and(|end| names_param(at, end));
        let builtin = |t: QualType| matches!(self.ast.types.view(t.ty()), TypeView::Builtin(_));
        let wide = |r: &WrittenRef| {
            let at = r.range.hi;
            match (kind(r.entity), r.entity) {
                (Some(K::Concept), _) => sm
                    .offset_of(at)
                    .and_then(|(f, o)| sm.text(f)[o as usize..].trim_start().chars().next())
                    .is_some_and(|c| c != '<'),
                (Some(K::TypeAliasTemplate), Some(d)) => {
                    self.ast
                        .template_info(d)
                        .and_then(|i| self.ast.decls.get(i.pattern?).ty())
                        .is_some_and(dependent)
                        && self
                            .template_args_split(at)
                            .is_some_and(|ends| ends.windows(2).all(|w| names_param(w[0], w[1])))
                }
                (Some(K::Var), Some(d)) => self.ast.decls.get(d).ty().is_some_and(|t| {
                    let of = self.ast.types.canonical(t);
                    match self.ast.types.view(of.ty()) {
                        TypeView::Record(c) => self.ast.spec_info(c).is_none(),
                        _ => builtin(of),
                    }
                }),
                (Some(K::ParmVar), Some(d)) => self.ast.decls.get(d).ty().is_some_and(|t| {
                    let of = self.ast.types.canonical(t);
                    match self.ast.types.view(of.ty()) {
                        TypeView::Pointer(p) => builtin(p),
                        _ => builtin(of),
                    }
                }),
                (Some(K::Enum), Some(d)) => self.is_enum_outside_templates(d),
                (Some(K::EnumConstant), Some(d)) => {
                    let of = self.ast.decls.get(d).ctx();
                    of.is_some_and(|e| self.is_enum_outside_templates(e))
                }
                _ => false,
            }
        };
        !names.is_empty()
            && names.iter().all(|r| {
                r.flags & (REF_DEPENDENT | REF_BUILTIN) != 0
                    || r.would_be_dependent()
                    || is_param(r.entity)
                    || conjunct && wide(r)
                    || match kind(r.entity) {
                        Some(K::Namespace | K::NamespaceAlias) => true,
                        Some(K::ClassTemplate | K::VarTemplate | K::Concept) => {
                            args_name_param(r.range.hi)
                        }
                        _ => false,
                    }
            })
    }

    /// Notes that a pack expansion failed at one element. `starts` are the
    /// event positions where the elements began, the failed one last;
    /// `more`: elements are left after it, of a pattern that stands there,
    /// cut for `reason`.
    pub(crate) fn note_pack_cut(
        &mut self,
        mark: Option<KeyScopeMark>,
        starts: &[usize],
        more: Option<Loc>,
        reason: SkipReason,
    ) {
        let Some(m) = mark else { return };
        let (Some(&first), Some(&last)) = (starts.first(), starts.last()) else { return };
        let Some(s) = self.key_scopes.scopes.get_mut(m.index as usize) else { return };
        if s.serial != m.serial || last > s.events.len() {
            return;
        }
        // The list word is a claim about a deduction's own scope.
        let reason = if reason == SkipReason::PackElement && s.kind != SubstKind::Deduction {
            SkipReason::Unknown
        } else {
            reason
        };
        let touched = |evs: &[ScopeEvent]| -> FxHashSet<WrittenRefId> {
            evs.iter()
                .filter_map(|&ev| match ev {
                    ScopeEvent::Reach(w)
                    | ScopeEvent::Credit(w)
                    | ScopeEvent::Defer(w)
                    | ScopeEvent::FailedLookup(w)
                    | ScopeEvent::FailedSite(w) => Some(w),
                    _ => None,
                })
                .collect()
        };
        let here = touched(&s.events[last..]);
        let before = touched(&s.events[first..last]);
        let mut cut: Vec<(WrittenRefId, SkipReason)> = Vec::new();
        // What an earlier element looked up and the failed one did not.
        cut.extend(before.difference(&here).map(|&w| (w, SkipReason::Unknown)));
        if let Some(at) = more {
            if here.is_empty() {
                s.events.push(ScopeEvent::SkippedAt(at, reason));
            }
            cut.extend(here.iter().map(|&w| (w, reason)));
        }
        cut.sort_unstable();
        s.events.extend(cut.into_iter().map(|(w, r)| ScopeEvent::Cut(w, r)));
    }

    /// Notes on `parent` the places a substitution left out whose key is not
    /// written and to which `parent` gets no edge: nothing else would show
    /// them.
    pub(super) fn pass_skips_to(&mut self, parent: KeyScopeId, s: &KeyScope) {
        let places: Vec<Loc> = s
            .events
            .iter()
            .filter_map(|&e| match e {
                ScopeEvent::Skipped(e, ..) => Some(self.whole_range(e).lo),
                ScopeEvent::SkippedAt(at, _) => Some(at),
                _ => None,
            })
            .collect();
        if places.is_empty() || !self.key_scope_records(parent) {
            return;
        }
        self.key_scopes.scopes[parent.0 as usize]
            .events
            .extend(places.into_iter().map(|at| ScopeEvent::SkippedAt(at, SkipReason::Unknown)));
    }

    /// Classifies what key `s` did not look up, or looked up without leaving
    /// a row, and says how much of it `account` does not count yet.
    #[expect(
        clippy::too_many_lines,
        reason = "the events and the entries of one key are matched in one pass"
    )]
    pub(super) fn compute_key_skips(
        &mut self,
        s: &KeyScope,
        outcome: SubstOutcome,
        account: &KeyAccount,
        failure: Option<SubstFail>,
    ) -> KeySkipAccount {
        let mut out = KeySkipAccount::default();
        if account.unaccounted == SUBST_NO_ACCOUNT {
            return out;
        }
        let failed = matches!(outcome, SubstOutcome::Failed | SubstOutcome::Rejected);
        let noted = |e: &ScopeEvent| {
            matches!(e, ScopeEvent::Skipped(..) | ScopeEvent::SkippedAt(..) | ScopeEvent::Cut(..))
        };
        if account.unaccounted == 0 && !failed && !s.events.iter().any(noted) {
            return out;
        }
        let mut open: Vec<(WrittenRefId, bool)> =
            account.after_failure.iter().map(|&w| (w, false)).collect();
        if s.kind == SubstKind::Deduction && failed {
            open.extend(self.open_deduction_entries(s, failure));
        }
        self.drop_looked_up_around(s, &mut open);
        let stops = self.requirement_stops(s);
        let answered = self.answered_requirements(s, &stops);
        let refs = &self.ast.written_refs;
        let mut seen: FxHashMap<WrittenRefId, Seen> = FxHashMap::default();
        let mut resolved = 0usize;
        for &ev in &s.events {
            match ev {
                ScopeEvent::Reach(w) => seen.entry(w).or_default().reaches += 1,
                ScopeEvent::Credit(w) => seen.entry(w).or_default().credits += 1,
                ScopeEvent::Carried(w) => seen.entry(w).or_default().carried = true,
                ScopeEvent::ReachShort(w) => seen.entry(w).or_default().short = true,
                ScopeEvent::NotReached(w) => seen.entry(w).or_default().not_reached = true,
                ScopeEvent::Unrecorded => resolved += 1,
                _ => {}
            }
        }
        let seen_of = |w: WrittenRefId| seen.get(&w).copied().unwrap_or_default();
        let failing = failure.and_then(|f| f.entry);

        // Entry -> its reason and whether the account counts it already.
        let mut names: BTreeMap<WrittenRefId, (SkipReason, bool)> = BTreeMap::new();
        // Whether the failure is on record: a row of the key binds the name
        // that failed, or the key it failed through is in the table.
        let recorded = failed
            && failure.is_some_and(|f| match f.entry {
                Some(w) => s.rows.iter().any(|r| r.entry == w),
                None => s
                    .delegations
                    .get(usize::from(f.child))
                    .and_then(|&d| refs.subst_delegation_key(d))
                    .is_some_and(|k| refs.subst_fail(k).is_some()),
            });
        let origin = if recorded { self.failure_origin(s, failure) } else { None };
        let origin = origin.and_then(|f| f.reason.diag());
        let ends_pack = origin.is_some_and(ends_a_pack);
        let mut gap: FxHashSet<WrittenRefId> = FxHashSet::default();
        let mut put = |w: WrittenRefId, counted: bool| {
            if seen_of(w).looked() {
                gap.insert(w);
            } else {
                names.entry(w).or_insert((SkipReason::Unknown, counted));
            }
        };
        account.reach_short.iter().for_each(|&w| put(w, true));
        account.silent_entries.iter().for_each(|&w| put(w, true));
        let mut later: FxHashSet<WrittenRefId> = FxHashSet::default();
        for (w, is_later) in open {
            put(w, false);
            if is_later {
                later.insert(w);
            }
        }
        for (w, slot) in names.iter_mut().filter(|(w, _)| later.contains(w)) {
            debug_assert!(!seen_of(*w).looked());
            slot.0 = SkipReason::RestOfDeclaration;
        }

        // What needs the operand that failed.
        let around = if origin.is_some_and(|d| ends_a_pack(d) || is_deleted_call(d))
            && (names.values().any(|(_, counted)| !counted)
                || s.events.iter().any(|e| matches!(e, ScopeEvent::Skipped(..))))
        {
            self.operators_around_failure(s, failure)
        } else {
            FxHashSet::default()
        };
        let needs_failed = |w: WrittenRefId| {
            let r = refs.get(w);
            r.role == RefRole::Operator && around.contains(&r.range.lo)
        };
        let mut left: FxHashSet<WrittenRefId> = FxHashSet::default();
        for (&w, slot) in &mut names {
            if !slot.1 && slot.0 == SkipReason::Unknown && needs_failed(w) {
                slot.0 = SkipReason::NeedsFailedOperand;
                left.insert(w);
            }
        }

        // Elements after the failed one of a pack expansion.
        let mut cuts: BTreeMap<WrittenRefId, SkipReason> = BTreeMap::new();
        for &ev in &s.events {
            if let ScopeEvent::Cut(w, r) = ev {
                cuts.entry(w)
                    .and_modify(|x| {
                        if *x != r {
                            *x = SkipReason::Unknown;
                        }
                    })
                    .or_insert(r);
            }
        }
        for (w, r) in cuts {
            if names.contains_key(&w) {
                continue;
            }
            // The one lookup without a row is the failure itself, which the
            // key names: the count the account has for it stands for the
            // elements behind it.
            let st = seen_of(w);
            let is_failure = failing == Some(w) && st.reaches <= st.credits + 1;
            if is_failure {
                gap.remove(&w);
            }
            let counted = is_failure && account.reach_short.contains(&w);
            let claimed = r != SkipReason::PackElement || (ends_pack && !counted);
            names.insert(w, (if claimed { r } else { SkipReason::Unknown }, counted));
        }

        // Operands left out.
        let mut operands: Vec<SkippedName> = Vec::new();
        let mut assigned: FxHashSet<WrittenRefId> = FxHashSet::default();
        let mut done: FxHashSet<ExprId> = FxHashSet::default();
        let mut from: Option<Loc> = None;
        // The requires-expressions whose places were settled by their own stop.
        let mut settled: Vec<Span> = Vec::new();
        for &ev in &s.events {
            let (e, reason, whole) = match ev {
                ScopeEvent::Skipped(e, reason, whole) => (e, reason, whole),
                ScopeEvent::SkippedAt(at, reason) => {
                    let claimed = reason != SkipReason::PackElement || ends_pack;
                    let reason = if claimed { reason } else { SkipReason::Unknown };
                    if !operands.iter().any(|o| o.at == at) {
                        operands.push(SkippedName::operand(at, reason));
                    }
                    continue;
                }
                ScopeEvent::SkipFrom(at) => {
                    from = Some(at);
                    continue;
                }
                _ => continue,
            };
            let from = from.take();
            if !done.insert(e) {
                continue;
            }
            let range = self.whole_range(e);
            let within = |w: WrittenRefId| {
                let r = refs.get(w).range;
                range.lo <= r.lo && r.lo <= r.hi && r.hi <= range.hi
            };
            let stop = stops.get(&e).copied();
            let mut any = false;
            if range.lo.is_file() && range.hi.is_file() {
                if s.kind == SubstKind::Deduction {
                    for w in self.unexplained_entries(s, within) {
                        if !seen_of(w).looked()
                            && !seen_of(w).not_reached
                            && !names.contains_key(&w)
                        {
                            let needs = needs_failed(w);
                            if needs {
                                left.insert(w);
                            }
                            let word = if needs {
                                SkipReason::NeedsFailedOperand
                            } else {
                                SkipReason::Unknown
                            };
                            names.insert(w, (word, false));
                        }
                    }
                }
                for (&w, slot) in names.iter_mut().filter(|(w, _)| within(**w) && !left.contains(w))
                {
                    any = true;
                    let at = refs.get(w).range.lo;
                    let is_later = stop.is_some_and(|x| x.is_later(at)) && !seen_of(w).came();
                    slot.0 = match (assigned.insert(w), is_later) {
                        (true, true) => SkipReason::LaterRequirement,
                        (true, false) => reason,
                        // Behind the stop of a requires-expression inside
                        // the requirement that failed here.
                        (false, false)
                            if stop.is_some() && slot.0 == SkipReason::LaterRequirement =>
                        {
                            continue;
                        }
                        (false, _) => SkipReason::Unknown,
                    };
                }
            }
            if let Some(stop) = stop {
                let outside = |at: Loc| !settled.iter().any(|x| x.lo <= at && at <= x.hi);
                let has = |names: &BTreeMap<WrittenRefId, (SkipReason, bool)>, later: bool| {
                    names.keys().any(|&w| {
                        let at = refs.get(w).range.lo;
                        within(w) && outside(at) && stop.from <= at && stop.is_later(at) == later
                    })
                };
                // A parameter without a name on record in what is left of
                // the failed requirement, and then behind it. The first is
                // no later requirement, so it is said by itself.
                let done = self.needed_by_lookups(s, &[e], Some(range), failure);
                for later in [false, true] {
                    if has(&names, later) || !later && answered.contains(&e) {
                        continue;
                    }
                    let open = |w: WrittenRefId| {
                        let at = refs.get(w).range.lo;
                        within(w)
                            && outside(at)
                            && stop.is_later(at) == later
                            && (later || !done.iter().any(|d| d.lo <= at && at < d.hi))
                    };
                    let names = self.region_names(s, |_, _| true).map(|x| x.0);
                    if let Some(at) =
                        self.parameter_behind(names.filter(|&w| open(w)), None, Some(stop.from))
                    {
                        any = true;
                        let word =
                            if later { SkipReason::LaterRequirement } else { SkipReason::Unknown };
                        operands.push(SkippedName::operand(at, word));
                    }
                }
                settled.push(range);
            }
            if any {
                continue;
            }
            if let Some(later) = stop.filter(|_| whole).and_then(|x| x.later) {
                // Later requirements without a parameter.
                operands.push(SkippedName::operand(later, SkipReason::LaterRequirement));
            } else if whole {
                operands.push(SkippedName::operand(range.lo, reason));
            } else {
                // What a lookup that took place needed was substituted
                // before it, whatever the order of the rest is.
                let done = self.needed_by_lookups(s, &[e], Some(range), failure);
                let open = |w: WrittenRefId| {
                    let at = refs.get(w).range.lo;
                    !done.iter().any(|d| d.lo <= at && at < d.hi)
                };
                if let Some(at) = self.parameter_behind(
                    self.region_names(s, |_, _| true)
                        .map(|x| x.0)
                        .filter(|&w| within(w) && open(w)),
                    None,
                    from.filter(|&p| range.lo <= p && p <= range.hi),
                ) {
                    operands.push(SkippedName::operand(at, reason));
                }
            }
        }
        if failed && s.kind != SubstKind::Satisfaction {
            // An operand beside one that failed has its own place.
            let taken: FxHashSet<WrittenRefId> =
                names.keys().copied().filter(|w| !left.contains(w)).collect();
            operands.extend(self.plain_parts_behind(s, failure, &taken));
        }

        out.charged = u16::try_from(
            names.values().filter(|(r, counted)| !counted && r.counts()).count()
                + operands.iter().filter(|o| o.reason.counts()).count(),
        )
        .unwrap_or(u16::MAX);
        out.names = names.into_iter().map(|(w, (r, _))| SkippedName::entry(w, r)).collect();
        out.names.append(&mut operands);
        self.attribute_to_stops(s, &mut out);
        self.attribute_to_operands(s, &mut out);
        out.names.append(&mut self.miss_places(s));

        // The lookups without a row: the names above and the counted misses
        // of a place that had its result. Any other miss stays in the
        // account alone: it is no skip.
        let looked = (resolved + usize::from(s.uncovered_misses)).min(usize::from(s.misses));
        out.unrecorded = u32::try_from(gap.len() + looked).unwrap_or(u32::MAX);
        out
    }

    /// Gives each skipped place of `out` in a requires-expression whose check
    /// ended the failed requirement it belongs to or stands behind: that of
    /// the innermost such expression around it. Keeps the requirements with
    /// such a place.
    fn attribute_to_stops(&self, s: &KeyScope, out: &mut KeySkipAccount) {
        if out.names.is_empty() {
            return;
        }
        let refs = &self.ast.written_refs;
        let ends = self.requires_ends(s);
        let mut numbers: FxHashMap<ExprId, u16> = FxHashMap::default();
        for &(e, failed) in &ends {
            // A requirement that is itself a requires-expression failed
            // because that one stopped, which says it more closely.
            let (mut inner, mut told) = (e, failed);
            while let Some(x) = self.requirement_is_requires(inner, told)
                && let Some(&(x, n)) = ends.iter().find(|y| y.0 == x)
            {
                (inner, told) = (x, n);
            }
            let start = self.ast.exprs.get(e).loc();
            let begin = |e: ExprId, n: u32| {
                self.requirement_begin(e, n, true).unwrap_or_else(|| self.ast.exprs.get(e).loc())
            };
            let (lo, at) = (begin(e, failed), begin(inner, told));
            let hi = self.ast.exprs.end_loc(e).unwrap_or_else(|| self.whole_range(e).hi);
            for n in out.names.iter_mut().filter(|n| n.stop == 0) {
                let place = n.entry.map_or(n.at, |w| refs.get(w).range.lo);
                // An operand at the start stands for all that is left.
                let whole = n.entry.is_none() && place == start;
                if !place.is_valid()
                    || !whole
                        && (self.is_written_before(place, lo) || self.is_written_before(hi, place))
                {
                    continue;
                }
                n.stop = *numbers.entry(inner).or_insert_with(|| {
                    out.stops.push(SkipStop { at, ordinal: told });
                    u16::try_from(out.stops.len()).unwrap_or(0)
                });
            }
        }
    }

    /// Gives each `conjunct-after-unsatisfied` place of `out` the operand of
    /// the constraint that made its conjunction false.
    fn attribute_to_operands(&self, s: &KeyScope, out: &mut KeySkipAccount) {
        let refs = &self.ast.written_refs;
        let mut numbers: FxHashMap<u32, u16> = FxHashMap::default();
        for ev in &s.events {
            let ScopeEvent::OperandBehind(e, last, ordinal) = *ev else { continue };
            let range = self.whole_range(e);
            for n in out.names.iter_mut() {
                let place = n.entry.map_or(n.at, |w| refs.get(w).range.lo);
                if n.stop != 0
                    || n.reason != SkipReason::Conjunct
                    || self.is_written_before(place, range.lo)
                    || self.is_written_before(range.hi, place)
                {
                    continue;
                }
                n.stop = *numbers.entry(ordinal).or_insert_with(|| {
                    out.stops.push(SkipStop { at: self.first_token(last), ordinal });
                    u16::try_from(out.stops.len()).unwrap_or(0)
                });
            }
        }
    }

    /// Drops the entries that the instantiation of a class around the
    /// template of `s` looked up: they depend on its arguments alone.
    fn drop_looked_up_around(&mut self, s: &KeyScope, open: &mut Vec<(WrittenRefId, bool)>) {
        if open.is_empty() {
            return;
        }
        let mut around: Vec<DeclId> = Vec::new();
        let mut cur = self.ast.decls.get(s.template).ctx();
        while let Some(c) = cur {
            if self.ast.spec_info(c).is_some() || self.ast.instantiated_from(c).is_some() {
                around.extend(self.ast.redecls_of(c));
            }
            cur = self.ast.decls.get(c).ctx();
        }
        let refs = &mut self.ast.written_refs;
        open.retain(|&(w, _)| {
            !around.iter().any(|&c| {
                refs.specs_at(w, c)
                    .any(|(_, row)| row.entity.is_some() || row.flags & SPEC_BUILTIN != 0)
            })
        });
    }

    /// The entries of the deduction region of `s` that satisfy `within` and
    /// that no row of the key binds.
    fn unexplained_entries(
        &self,
        s: &KeyScope,
        within: impl Fn(WrittenRefId) -> bool,
    ) -> Vec<WrittenRefId> {
        let decl = WrittenRefs::subst_written_decl(&self.ast, s.region_decl);
        let mut bound = FxHashSet::default();
        self.bound_in_deduction(s, &mut bound);
        self.ast
            .written_refs
            .subst_region_of(&self.ast, decl, SubstKind::Deduction)
            .map(|(w, _, _)| w)
            .filter(|w| !bound.contains(w) && within(*w))
            .collect()
    }

    /// The entries the rows of deduction `s` bind, with those of the keys of
    /// the same deduction it relies on (another explicit argument count, an
    /// earlier step).
    fn bound_in_deduction(&self, s: &KeyScope, out: &mut FxHashSet<WrittenRefId>) {
        let refs = &self.ast.written_refs;
        out.extend(s.rows.iter().filter(|r| is_bound_row(r)).map(|r| r.entry));
        let same = |d: &&SubstDelegation| {
            d.kind == SubstKind::Deduction && d.template == s.template && d.args == s.args
        };
        let mut work: Vec<SubstKeyId> = s
            .delegations
            .iter()
            .filter(same)
            .filter_map(|&d| refs.subst_delegation_key(d))
            .collect();
        let mut seen: FxHashSet<SubstKeyId> = FxHashSet::default();
        while let Some(k) = work.pop() {
            if !seen.insert(k) {
                continue;
            }
            out.extend(refs.subst_rows(k).iter().filter(|r| is_bound_row(r)).map(|r| r.entry));
            work.extend(
                refs.subst_delegations(k)
                    .iter()
                    .filter(same)
                    .filter_map(|&d| refs.subst_delegation_key(d)),
            );
        }
    }

    /// The entries of the parts of a function template that failed deduction
    /// `s` had not finished, without those it bound and the one that failed,
    /// and whether each stands in a part behind the one that failed.
    fn open_deduction_entries(
        &self,
        s: &KeyScope,
        failure: Option<SubstFail>,
    ) -> Vec<(WrittenRefId, bool)> {
        let Some(extra) = DeductionExtra::decode(s.extra) else { return Vec::new() };
        let decl = WrittenRefs::subst_written_decl(&self.ast, s.region_decl);
        let constraint = failure.is_some_and(|f| f.reason == FailReason::CONSTRAINT);
        let mut bound = FxHashSet::default();
        self.bound_in_deduction(s, &mut bound);
        bound.extend(failure.and_then(|f| f.entry));
        let explicit = u16::from(extra.explicit_count);
        let failed = failed_part(s);
        let stops = self.fails_everywhere(s, failure);
        self.ast
            .written_refs
            .subst_region_of(&self.ast, decl, SubstKind::Deduction)
            .filter(|&(w, part, index)| {
                !bound.contains(&w)
                    && self.deduction_part_open(part, index, extra, explicit, constraint)
            })
            .map(|(w, part, index)| {
                (w, stops && self.is_rest_of_declaration(decl, (part, index), extra, failed))
            })
            .collect()
    }

    /// The names written in the region of `s`, in parts `of`, with the part
    /// and its parameter.
    fn region_names<'a>(
        &'a self,
        s: &KeyScope,
        of: impl Fn(RegionPart, u16) -> bool + 'a,
    ) -> impl Iterator<Item = (WrittenRefId, RegionPart, u16)> + 'a {
        let refs = &self.ast.written_refs;
        let decl = self
            .written_key_pattern_region(s.region_decl, s.kind)
            .unwrap_or_else(|| WrittenRefs::subst_written_decl(&self.ast, s.region_decl));
        let kind = s.kind;
        let mut spans = refs.subst_spans_of(&self.ast, decl, kind);
        if kind == SubstKind::Deduction {
            // The type of a non-type parameter without a dependent name has
            // its span on the parameter alone, one of a template template
            // parameter's own list too.
            let params = |d: DeclId| {
                let own = self.ast.template_info(d).map(|i| i.params);
                own.or_else(|| self.ast.template_parm(d)?.params).map(|list| {
                    let list = self.ast.templates.param_list(list).params;
                    self.ast.lists.iter::<DeclId>(list)
                })
            };
            let mut work: Vec<(DeclId, Option<u16>)> =
                params(decl).into_iter().flatten().map(|p| (p, None)).collect();
            while let Some((p, of)) = work.pop() {
                for x in refs.subst_region_spans(p) {
                    if x.part != RegionPart::NttpType || spans.iter().any(|y| y.lo == x.lo) {
                        continue;
                    }
                    spans.push(match of {
                        Some(index) => RegionSpan { part: RegionPart::TtpParams, index, ..*x },
                        None => *x,
                    });
                }
                if self.ast.decls.get(p).kind() == DeclKind::TemplateTemplateParm {
                    let index = of.or_else(|| self.ast.template_parm(p).map(|i| i.index));
                    work.extend(params(p).into_iter().flatten().map(|q| (q, index)));
                }
            }
        }
        spans
            .into_iter()
            .filter(move |p| of(p.part, p.index))
            .flat_map(|p| (p.lo..p.hi).map(move |i| (p.part, p.index, i as usize)))
            .map(|(part, index, i)| (WrittenRefId::from_index(i), part, index))
    }

    /// The parts of the region of failed key `s` with text behind the place
    /// that failed that names a template parameter, but no dependent name
    /// (`B<T>`, `sizeof(T)`): no lookup was left out, and still the text was
    /// not substituted. One place per part; `taken` are the names listed
    /// already. A part with one of them gets no place, also when that name
    /// does not count (a known gap: spec/ast.md §18.14.15, "Known false certificates").
    fn plain_parts_behind(
        &self,
        s: &KeyScope,
        failure: Option<SubstFail>,
        taken: &FxHashSet<WrittenRefId>,
    ) -> Vec<SkippedName> {
        // The arguments of a partial specialization are substituted before
        // its constraints are checked.
        if s.kind == SubstKind::PartialMatch
            && failure.is_some_and(|f| f.reason == FailReason::CONSTRAINT)
        {
            return Vec::new();
        }
        let refs = &self.ast.written_refs;
        let end = failure.and_then(|f| match f.entry {
            // Only the arguments behind a type's name are substituted
            // before its lookup.
            Some(w)
                if matches!(refs.get(w).role, RefRole::Type | RefRole::Template | RefRole::Nns) =>
            {
                Some(self.name_end(refs.get(w).range))
            }
            Some(w) => Some(refs.get(w).range.hi),
            None => {
                s.delegations.get(usize::from(f.child)).and_then(|d| self.child_site_end(s, *d))
            }
        });
        let extra =
            (s.kind == SubstKind::Deduction).then(|| DeductionExtra::decode(s.extra)).flatten();
        let constraint = failure.is_some_and(|f| f.reason == FailReason::CONSTRAINT);
        let open = |part, index| match extra {
            Some(x) => {
                self.deduction_part_open(part, index, x, u16::from(x.explicit_count), constraint)
            }
            None => s.kind != SubstKind::Deduction,
        };
        let mut parts: BTreeMap<(u8, u16), Vec<WrittenRefId>> = BTreeMap::new();
        for (w, part, index) in self.region_names(s, open) {
            parts.entry((part as u8, index)).or_default().push(w);
        }
        let decl = WrittenRefs::subst_written_decl(&self.ast, s.template);
        let own = self.template_param_depth(decl);
        let failed = failed_part(s);
        let stops = self.fails_everywhere(s, failure);
        // The given arguments went into the signature and what came after it
        // failed: the call does not match, or the constraints do not hold.
        let in_signature = failure.is_none_or(|f| f.reason == FailReason::CONSTRAINT);
        let mut reorders: Option<bool> = None;
        let region = self
            .written_key_pattern_region(s.region_decl, s.kind)
            .unwrap_or_else(|| WrittenRefs::subst_written_decl(&self.ast, s.region_decl));
        let mut needed: Option<Vec<Span>> = None;
        let mut out = Vec::new();
        for ((part, index), names) in parts {
            if names.iter().any(|w| taken.contains(w)) {
                continue;
            }
            let later = extra
                .zip(RegionPart::from_u8(part))
                .is_some_and(|(x, p)| self.is_rest_of_declaration(decl, (p, index), x, failed));
            let from = if later {
                None
            } else {
                end.filter(|&at| {
                    let lo = names.iter().map(|&w| refs.get(w).range.lo).min();
                    let hi = names.iter().map(|&w| refs.get(w).range.hi).max();
                    lo.zip(hi).is_none_or(|(lo, hi)| {
                        at <= lo
                            || !(*reorders.get_or_insert_with(|| self.ast.pattern_reorders(region))
                                || self.order_is_reversed(lo, at.min(hi)))
                    })
                })
            };
            // The given arguments are in the signature already, unless that
            // substitution is what failed.
            let given = extra
                .filter(|x| {
                    x.step != DeductionStep::Explicit
                        && (x.step != DeductionStep::Deduce || in_signature)
                        && match RegionPart::from_u8(part) {
                            Some(RegionPart::ParamType) => true,
                            // A trailing one is left for the final step.
                            Some(RegionPart::ReturnType) => !self.returns_trailing(decl),
                            _ => false,
                        }
                })
                .map_or(0, |x| u16::from(x.explicit_count));
            let first = |names: &[WrittenRefId]| {
                self.parameter_behind(names.iter().copied(), Some((own, given)), from)
            };
            let Some(mut at) = first(&names) else { continue };
            // What a lookup needed is no open place, wherever it stands.
            let done = needed.get_or_insert_with(|| {
                self.needed_by_lookups(s, &self.pattern_exprs(region), None, failure)
            });
            if !done.is_empty() {
                let open = |w: &WrittenRefId| {
                    let at = refs.get(*w).range.lo;
                    !done.iter().any(|d| d.lo <= at && at < d.hi)
                };
                let left: Vec<WrittenRefId> = names.iter().copied().filter(open).collect();
                let Some(other) = first(&left) else { continue };
                at = other;
            }
            let reason = if RegionPart::from_u8(part)
                .is_some_and(|p| self.is_parameter_only(decl, p, index))
            {
                SkipReason::ParameterOnly
            } else if later && stops {
                SkipReason::RestOfDeclaration
            } else {
                SkipReason::Unknown
            };
            out.push(SkippedName::operand(at, reason));
        }
        out
    }

    /// Whether part `part` (of the parameter `index`) of function template
    /// `decl` is the declared type of a function parameter or the return
    /// type, and nothing but one of its template type parameters (or its expansion)
    /// with `const`, `volatile`, `*`, `&` and `&&` around it: substituting it
    /// looks up no name and instantiates nothing.
    fn is_parameter_only(&self, decl: DeclId, part: RegionPart, index: u16) -> bool {
        let ast = &self.ast;
        let own = self.template_param_depth(decl);
        let Some(pattern) = ast.template_info(decl).and_then(|i| i.pattern) else { return false };
        let ty = match part {
            RegionPart::ParamType => ast
                .decls
                .function(pattern)
                .and_then(|f| ast.lists.iter::<DeclId>(f.params).nth(usize::from(index)))
                .and_then(|p| ast.decls.get(p).ty()),
            RegionPart::ReturnType => {
                ast.decls.get(pattern).ty().and_then(|t| self.sugared_proto(t)).map(|p| p.ret())
            }
            _ => None,
        };
        let Some(mut q) = ty else { return false };
        if let TypeView::PackExpansion { pattern, .. } = ast.types.view(q.ty()) {
            q = pattern;
        }
        loop {
            if q.quals().is_restrict() {
                return false;
            }
            match ast.types.view(q.ty()) {
                TypeView::Pointer(x) | TypeView::LValueRef(x) | TypeView::RValueRef(x) => q = x,
                TypeView::TemplateTypeParm(p) => {
                    return ast.template_parm(p).is_some_and(|x| x.depth == own);
                }
                TypeView::CanonTemplateTypeParm { depth, .. } => return depth == u32::from(own),
                _ => return false,
            }
        }
    }

    /// Where the first of `names` stands that takes part in a use of a
    /// template parameter behind `from` (anywhere when that is not known):
    /// the template name in front of the parameter if there is one, else the
    /// parameter. `own`: only parameters of that template level, without
    /// that many given ones.
    fn parameter_behind(
        &self,
        names: impl Iterator<Item = WrittenRefId>,
        own: Option<(u16, u16)>,
        from: Option<Loc>,
    ) -> Option<Loc> {
        let refs = &self.ast.written_refs;
        let is_param = |d: DeclId| match self.ast.decls.get(d).kind() {
            DeclKind::TemplateTypeParm
            | DeclKind::TemplateTemplateParm
            | DeclKind::NonTypeTemplateParm => own.is_none_or(|(depth, given)| {
                self.ast
                    .template_parm(d)
                    .is_some_and(|x| x.depth == depth && (x.pack || x.index >= given))
            }),
            DeclKind::ParmVar => self.ast.decls.get(d).ty().is_some_and(|t| {
                self.ast.types.qflags(t).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
            }),
            _ => false,
        };
        let mut template: Option<Loc> = None;
        let mut behind: Vec<WrittenRefId> =
            names.filter(|&w| from.is_none_or(|f| f <= refs.get(w).range.lo)).collect();
        behind.sort_unstable_by_key(|&w| refs.get(w).range.lo);
        for w in behind {
            let r = refs.get(w);
            let Some(d) = r.entity else { continue };
            if is_param(d) {
                return Some(template.unwrap_or(r.range.lo));
            }
            if self.ast.template_info(d).is_some() {
                template.get_or_insert(r.range.lo);
            }
        }
        None
    }

    /// The expressions written in pattern `region`, outside its body.
    fn pattern_exprs(&self, region: DeclId) -> Vec<ExprId> {
        let mut out = Vec::new();
        let info = self.ast.template_info(region);
        self.ast.decl_written_exprs(info.and_then(|i| i.pattern).unwrap_or(region), &mut out);
        let mut params = vec![region];
        for info in self.ast.redecls_of(region).filter_map(|r| self.ast.template_info(r)) {
            let list = self.ast.templates.param_list(info.params).params;
            params.extend(self.ast.lists.iter::<DeclId>(list));
        }
        for p in params {
            if self.ast.decls.get(p).kind() == DeclKind::NonTypeTemplateParm
                && let Some(ty) = self.ast.decls.get(p).ty()
            {
                self.ast.types.written_exprs(ty, &mut out);
            }
            if let Some(&arg) = self.ast.templates.defaults.get(p) {
                self.ast.types.written_arg_expr(arg, &mut out);
            }
        }
        out
    }

    /// The text of the expressions `roots` (in `range`, when one is given)
    /// that the lookups of `s` needed: the qualifier of a name, the object
    /// expression of a member, the operands of an operator, the arguments of
    /// a call by an unqualified name that no declaration was chosen for and
    /// of the call whose overload resolution failed. No lookup can take
    /// place before they are substituted, so this does not rest on an order
    /// between other parts, which the language does not give (a conversion
    /// to a type, a trailing return type, the operand of a fold).
    fn needed_by_lookups(
        &self,
        s: &KeyScope,
        roots: &[ExprId],
        range: Option<Span>,
        failure: Option<SubstFail>,
    ) -> Vec<Span> {
        let refs = &self.ast.written_refs;
        let mut done = Vec::new();
        for row in &s.rows {
            let r = refs.get(row.entry);
            let missed = row.flags & REF_UNRESOLVED != 0;
            if (row.entity.is_none() && !missed)
                || range.is_some_and(|x| r.range.lo < x.lo || x.hi < r.range.hi)
            {
                continue;
            }
            let mut lo = r.range.lo;
            let mut link = r.qualifier.link();
            while let QualLink::Entry(q) = link {
                lo = refs.get(q).range.lo;
                link = refs.get(q).qualifier.link();
            }
            let rejected = failure.is_some_and(|f| {
                f.entry == Some(row.entry) && f.reason.diag().is_some_and(is_failed_call)
            });
            let unqualified = r.role == RefRole::Expr
                && missed
                && lo == r.range.lo
                && self.template_args_end(r.range.hi).is_none();
            let node = match r.role {
                RefRole::Expr | RefRole::Member if rejected || unqualified => {
                    self.expr_naming(roots, r.range.lo, RefRole::Expr)
                }
                RefRole::Member | RefRole::Operator => self.expr_naming(roots, r.range.lo, r.role),
                _ => None,
            };
            // The arguments written behind a name are not among it: only
            // those of a type are substituted before its lookup.
            let mut hi = match r.role {
                RefRole::Type | RefRole::Template | RefRole::Nns => self.name_end(r.range),
                _ => r.range.hi,
            };
            if let Some(x) = node.map(|x| self.whole_range(x)) {
                lo = lo.min(x.lo);
                if r.role != RefRole::Member || rejected {
                    hi = hi.max(x.hi);
                }
            }
            if lo.is_file() && hi.is_file() {
                done.push(Span::new(lo, hi));
            }
        }
        done
    }

    /// The expression in `roots` whose lookup is the entry at `at`: the
    /// member access with that name, the operator with that token, the
    /// innermost call with that name in its callee (`role` [`RefRole::Expr`]).
    fn expr_naming(&self, roots: &[ExprId], at: Loc, role: RefRole) -> Option<ExprId> {
        let (exprs, lists) = (&self.ast.exprs, &self.ast.lists);
        let mut stack = roots.to_vec();
        let mut seen: FxHashSet<ExprId> = FxHashSet::default();
        let mut call: Option<(ExprId, Span)> = None;
        while let Some(e) = stack.pop() {
            if !seen.insert(e) {
                continue;
            }
            let n = exprs.get(e);
            let kids = exprs.children(e, lists);
            match (role, n.kind()) {
                (RefRole::Member, ExprKind::MemberExpr | ExprKind::CXXDependentScopeMemberExpr) => {
                    let base = kids.first().map(|&b| self.whole_range(b).hi);
                    if base.is_some_and(|hi| hi <= at) && at <= self.whole_range(e).hi {
                        return Some(e);
                    }
                }
                (
                    RefRole::Operator,
                    ExprKind::BinaryOperator
                    | ExprKind::CompoundAssignOperator
                    | ExprKind::UnaryOperator
                    | ExprKind::CXXOperatorCallExpr,
                ) if n.loc() == at => return Some(e),
                (RefRole::Expr, ExprKind::CallExpr | ExprKind::CXXMemberCallExpr) => {
                    if let Some(f) = kids.first().map(|&f| self.whole_range(f))
                        && f.lo <= at
                        && at < f.hi
                        && call.is_none_or(|(_, x)| f.hi < x.hi)
                    {
                        call = Some((e, f));
                    }
                }
                _ => {}
            }
            stack.extend(kids);
            self.ast.expr_written_exprs(e, &mut stack);
        }
        call.map(|x| x.0)
    }

    /// The end of the name at `range`, with the template argument list
    /// written behind it.
    fn name_end(&self, range: Span) -> Loc {
        self.template_args_end(range.hi).unwrap_or(range.hi)
    }

    /// Whether function template `decl` has a trailing return type.
    fn returns_trailing(&self, decl: DeclId) -> bool {
        self.ast
            .template_info(decl)
            .and_then(|i| i.pattern)
            .and_then(|f| self.ast.decls.get(f).ty())
            .and_then(|t| self.ast.types.proto_of(t.ty()))
            .is_none_or(|p| p.info().trailing_return())
    }

    /// Whether the text between `lo` and `at`, two places in one part of a
    /// signature, shows one of the forms of
    /// [`kiln_ast::Ast::pattern_reorders`], which is asked first: a second
    /// look, by the text alone, for a form that no walk of the tree reaches.
    /// `f()->x` reads as one too, which only counts more.
    fn order_is_reversed(&self, lo: Loc, at: Loc) -> bool {
        let sm = self.diags.sm();
        let (Some((file, a)), Some((other, b))) = (sm.offset_of(lo), sm.offset_of(at)) else {
            return true;
        };
        if file != other || b < a {
            return true;
        }
        let text: Vec<u8> = sm.text(file).as_bytes()[a as usize..b as usize]
            .iter()
            .copied()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        [&b")->"[..], b"][", b"__builtin_convertvector", b",...,"]
            .iter()
            .any(|p| text.windows(p.len()).any(|w| w == *p))
    }

    /// The end of the first template-id in the region of `s` that names the
    /// template of child key `d`. It need not be the use that failed
    /// (spec/ast.md §18.14.15, "Known false certificates").
    fn child_site_end(&self, s: &KeyScope, d: SubstDelegation) -> Option<Loc> {
        let refs = &self.ast.written_refs;
        let of = |t: DeclId| self.ast.first(WrittenRefs::subst_written_decl(&self.ast, t));
        let want = of(d.template);
        self.region_names(s, |_, _| true)
            .map(|(w, _, _)| refs.get(w))
            .filter(|r| r.entity.is_some_and(|e| of(e) == want))
            .map(|r| r.range)
            .min_by_key(|r| r.lo)
            .map(|r| self.name_end(r))
    }

    /// The end of the template argument list that starts at `at`, by its
    /// text. `None` when there is none, or it cannot be read plainly.
    fn template_args_end(&self, at: Loc) -> Option<Loc> {
        let sm = self.diags.sm();
        let (file, off) = sm.offset_of(at)?;
        let text = sm.text(file).as_bytes();
        let mut i = off as usize;
        while text.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if text.get(i) != Some(&b'<') {
            return None;
        }
        let (mut depth, mut paren) = (0u32, 0u32);
        while let Some(&c) = text.get(i) {
            match c {
                b'(' | b'[' | b'{' => paren += 1,
                b')' | b']' | b'}' if paren == 0 => return None,
                b')' | b']' | b'}' => paren -= 1,
                b'<' if paren == 0 => depth += 1,
                b'>' if paren == 0 => {
                    depth -= 1;
                    if depth == 0 {
                        let by = u32::try_from(i + 1).ok()?.checked_sub(off)?;
                        return Some(at.with_offset(by));
                    }
                }
                b'"' | b'\'' | b'/' | b';' => return None,
                _ => {}
            }
            i += 1;
        }
        None
    }

    /// Where the arguments of the template argument list that starts at `at`
    /// begin and end, by its text; as [`Self::template_args_end`].
    fn template_args_split(&self, at: Loc) -> Option<Vec<Loc>> {
        let end = self.template_args_end(at)?;
        let sm = self.diags.sm();
        let (file, off) = sm.offset_of(at)?;
        let (_, stop) = sm.offset_of(end)?;
        let mut cuts = vec![at];
        let mut depth = 0u32;
        for (i, &c) in sm.text(file).as_bytes()[off as usize..stop as usize].iter().enumerate() {
            match c {
                b'(' | b'[' | b'{' | b'<' => depth += 1,
                b')' | b']' | b'}' | b'>' => depth = depth.checked_sub(1)?,
                b',' if depth == 1 => cuts.push(at.with_offset(u32::try_from(i).ok()?)),
                _ => {}
            }
        }
        cuts.push(end);
        Some(cuts)
    }

    /// Whether part `part` (of the parameter `index`) of function template
    /// `decl` stands behind the part that ended a deduction at `extra`, and
    /// is of a form every compiler leaves alone then. `failed` is the part
    /// of the signature that failed, when it is known. The rest of the part
    /// that failed is not told apart.
    fn is_rest_of_declaration(
        &self,
        decl: DeclId,
        (part, index): (RegionPart, u16),
        extra: DeductionExtra,
        failed: Option<(RegionPart, u16)>,
    ) -> bool {
        use LaterPart as L;
        // Explicit arguments are substituted into the signature before.
        if extra.explicit_count != 0 {
            return false;
        }
        let trailing = || {
            self.ast
                .template_info(decl)
                .and_then(|i| i.pattern)
                .and_then(|f| self.ast.decls.get(f).ty())
                .and_then(|t| self.sugared_proto(t))
                .is_none_or(|p| p.info().trailing_return())
        };
        let pack = || self.is_function_pack_param(decl, index);
        let form = match (extra.step, part) {
            (DeductionStep::Default, RegionPart::DefaultArg) if index > extra.index => L::Default,
            (DeductionStep::Default, RegionPart::NttpType) if index > extra.index => L::NttpType,
            (DeductionStep::Default, RegionPart::ParamType) if pack() => L::Pack,
            (DeductionStep::Default, RegionPart::ParamType) => L::Param,
            (DeductionStep::Default, RegionPart::ReturnType) if trailing() => L::TrailingReturn,
            (DeductionStep::Default, RegionPart::ReturnType) => L::LeadingReturn,
            (DeductionStep::Default, RegionPart::Constraint) => L::Constraint,
            (DeductionStep::Signature, _) => match (failed, part) {
                (Some(_), RegionPart::Constraint) => L::ConstraintAfterSignature,
                (Some((RegionPart::ReturnType, _)), RegionPart::ParamType) if !trailing() => {
                    if pack() { L::Pack } else { L::ParamAfterReturn }
                }
                (Some((RegionPart::ParamType, at)), RegionPart::ParamType) if index > at => {
                    if pack() { L::PackAfterParam } else { L::ParamAfterParam }
                }
                (Some((RegionPart::ParamType, _)), RegionPart::ReturnType) if trailing() => {
                    L::TrailingReturnAfterParam
                }
                _ => return false,
            },
            _ => return false,
        };
        form.every_compiler_stops()
    }

    /// Whether `failure` of `s`, followed down the keys it failed through, is
    /// of a kind at which every compiler stops: a missing nested type, the
    /// one of a disabled `enable_if` and one in a type that is no class
    /// included. An access failure, a deleted function or a narrowing
    /// argument is not: some compiler goes on into the text behind it. A
    /// failure whose origin is not in the table says no.
    fn fails_everywhere(&self, s: &KeyScope, failure: Option<SubstFail>) -> bool {
        let refs = &self.ast.written_refs;
        let missing_type = |f: SubstFail| match f.reason.diag() {
            Some(
                DiagId::sema_typename_nested_not_found
                | DiagId::sema_typename_nested_not_found_enable_if
                | DiagId::sema_typename_nested_not_found_requirement,
            ) => true,
            // `typename T::type` where `T` is no class; not `T::value`.
            Some(DiagId::sema_nested_name_spec_non_tag) => {
                f.entry.is_some_and(|w| refs.get(w).role == RefRole::Type)
            }
            _ => false,
        };
        self.failure_origin(s, failure).is_some_and(missing_type)
    }

    /// The origin of `failure` of `s`, followed down the keys it failed
    /// through; `None` when one of them is not in the table.
    fn failure_origin(&self, s: &KeyScope, failure: Option<SubstFail>) -> Option<SubstFail> {
        let refs = &self.ast.written_refs;
        let f = failure?;
        if f.child == SubstFail::NO_CHILD {
            return Some(f);
        }
        let mut next =
            s.delegations.get(usize::from(f.child)).and_then(|&d| refs.subst_delegation_key(d));
        for _ in 0..64 {
            let id = next?;
            let f = refs.subst_fail(id)?;
            if f.child == SubstFail::NO_CHILD {
                return Some(f);
            }
            next = refs.subst_fail_child_key(id);
        }
        None
    }

    /// [`Sema::expr_range`] of `e`, up to the end of its last operand: the
    /// `)` of `sizeof (x)` is not stored, and the range of the expression, or
    /// of one that ends with it, would stop at `sizeof`.
    fn whole_range(&self, e: ExprId) -> Span {
        let mut r = self.expr_range(e);
        let mut last = e;
        while self.ast.exprs.end_loc(last).is_none()
            && let Some(&kid) = self.ast.exprs.children(last, &self.ast.lists).last()
        {
            last = kid;
            let hi = self.expr_range(kid).hi;
            if r.hi.is_file() && hi.is_file() {
                r.hi = r.hi.max(hi);
            }
        }
        r
    }

    /// The operator tokens whose lookup cannot take place without the
    /// operand that failed: those of every expression with the failure of
    /// `s` inside one of its operands, at any depth. A closed list of
    /// expressions: a failure inside a lambda, a statement expression or a
    /// requires-expression does not end what is around it. Empty when there
    /// is no single place for the failure ([`Self::only_site_of`], which can
    /// name the wrong one). (The name of a call
    /// around the failure is not among them: it was looked up at the
    /// definition, and the account counts it.)
    fn operators_around_failure(&self, s: &KeyScope, failure: Option<SubstFail>) -> FxHashSet<Loc> {
        let mut out = FxHashSet::default();
        let refs = &self.ast.written_refs;
        let at = failure.and_then(|f| match f.entry {
            Some(w) => Some(refs.get(w).range.lo),
            None => s.delegations.get(usize::from(f.child)).and_then(|d| self.only_site_of(s, *d)),
        });
        let Some(at) = at.filter(|at| at.is_file()) else { return out };
        let region = self
            .written_key_pattern_region(s.region_decl, s.kind)
            .unwrap_or_else(|| WrittenRefs::subst_written_decl(&self.ast, s.region_decl));
        let mut roots = self.pattern_exprs(region);
        roots.extend(s.events.iter().filter_map(|&ev| match ev {
            ScopeEvent::Skipped(e, ..) => Some(e),
            _ => None,
        }));
        let (exprs, lists) = (&self.ast.exprs, &self.ast.lists);
        let holds = |e: ExprId| {
            let r = self.whole_range(e);
            r.lo <= at && at < r.hi.max(r.lo.with_offset(1))
        };
        let mut seen: FxHashSet<ExprId> = FxHashSet::default();
        // An expression around the failure, with the operators outside it. A
        // root can be part of another: the outer one comes first.
        roots.retain(|&e| holds(e));
        roots.sort_by_key(|&e| {
            let r = self.whole_range(e);
            (r.lo, std::cmp::Reverse(r.hi))
        });
        let mut work: Vec<(ExprId, Vec<Loc>)> =
            roots.into_iter().rev().map(|e| (e, Vec::new())).collect();
        while let Some((e, mut around)) = work.pop() {
            if !seen.insert(e) {
                continue;
            }
            let n = exprs.get(e);
            let mut inner: Vec<ExprId> = exprs.children(e, lists);
            self.ast.expr_written_exprs(e, &mut inner);
            inner.retain(|&k| holds(k));
            if inner.is_empty() {
                out.extend(around);
                continue;
            }
            match n.kind() {
                ExprKind::BinaryOperator
                | ExprKind::CompoundAssignOperator
                | ExprKind::UnaryOperator
                | ExprKind::CXXOperatorCallExpr => around.push(n.loc()),
                ExprKind::CallExpr
                | ExprKind::ParenExpr
                | ExprKind::ConditionalOperator
                | ExprKind::BinaryConditionalOperator
                | ExprKind::ArraySubscriptExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::MemberExpr
                | ExprKind::CXXDependentScopeMemberExpr
                | ExprKind::UnresolvedMemberExpr
                | ExprKind::DependentScopeDeclRefExpr
                | ExprKind::UnresolvedLookupExpr
                | ExprKind::DeclRefExpr
                | ExprKind::ParenListExpr
                | ExprKind::ImplicitCastExpr
                | ExprKind::CStyleCastExpr
                | ExprKind::CXXFunctionalCastExpr
                | ExprKind::CXXStaticCastExpr
                | ExprKind::CXXConstCastExpr
                | ExprKind::CXXReinterpretCastExpr
                | ExprKind::CXXDynamicCastExpr
                | ExprKind::CXXUnresolvedConstructExpr
                | ExprKind::CXXConstructExpr
                | ExprKind::CXXTemporaryObjectExpr
                | ExprKind::CXXScalarValueInitExpr
                | ExprKind::InitListExpr
                | ExprKind::CXXNewExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::TypeTraitExpr
                | ExprKind::ConceptSpecializationExpr => {}
                _ => around.clear(),
            }
            work.extend(inner.into_iter().map(|k| (k, around.clone())));
        }
        out
    }

    /// Where the template of child key `d` is named in the region of `s`,
    /// when it is named there once. The failed use can be another one, through
    /// a template template parameter (spec/ast.md §18.14.15, "Known false certificates").
    fn only_site_of(&self, s: &KeyScope, d: SubstDelegation) -> Option<Loc> {
        let refs = &self.ast.written_refs;
        let of = |t: DeclId| self.ast.first(WrittenRefs::subst_written_decl(&self.ast, t));
        let want = of(d.template);
        let mut sites = self
            .region_names(s, |_, _| true)
            .map(|(w, _, _)| refs.get(w))
            .filter(|r| r.entity.is_some_and(|e| of(e) == want))
            .map(|r| r.range.lo);
        let first = sites.next()?;
        sites.all(|x| x == first).then_some(first)
    }

    /// Whether parameter `index` of function template `decl` is a pack.
    fn is_function_pack_param(&self, decl: DeclId, index: u16) -> bool {
        self.ast
            .template_info(decl)
            .and_then(|i| i.pattern)
            .and_then(|f| self.ast.decls.function(f))
            .and_then(|f| self.ast.lists.iter::<DeclId>(f.params).nth(usize::from(index)))
            .is_none_or(|p| self.ast.decls.param(p).is_none_or(|d| d.flags & ParamData::PACK != 0))
    }

    /// Whether a deduction that ended at `extra`, after `explicit` given
    /// arguments, had not finished part `part` (of the parameter
    /// `part_index`).
    fn deduction_part_open(
        &self,
        part: RegionPart,
        part_index: u16,
        extra: DeductionExtra,
        explicit: u16,
        constraint_failed: bool,
    ) -> bool {
        use DeductionStep as S;
        let step = extra.step;
        let next_param = match step {
            S::Explicit | S::Default => Some(extra.index),
            S::Deduce => Some(explicit),
            S::Signature | S::Post => None,
        };
        match part {
            RegionPart::NttpType | RegionPart::TtpParams | RegionPart::DefaultArg => {
                next_param.is_some_and(|n| part_index >= n)
            }
            RegionPart::ParamType | RegionPart::ReturnType => step != S::Post,
            RegionPart::Constraint => {
                !constraint_failed
                    && match step {
                        S::Explicit | S::Deduce | S::Default => true,
                        // Clang 22 checks the constraints before it
                        // substitutes the signature.
                        S::Signature => self.clang_compat < 22,
                        S::Post => false,
                    }
            }
            RegionPart::Explicit => true,
            // Not substituted by deduction ([temp.deduct.general]/7).
            _ => false,
        }
    }
}

/// A part of a function template's declaration written behind the part that
/// failed, by what failed and what is left: the forms a claim about other
/// compilers is made for (spec/ast.md §18.14.15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LaterPart {
    /// After a failed template parameter: a later one's default argument.
    Default,
    /// After a failed template parameter: a later one's non-type type.
    NttpType,
    /// After a failed template parameter: a function parameter's type.
    Param,
    /// After a failed template parameter: the leading return type.
    LeadingReturn,
    /// After a failed template parameter: the trailing return type.
    TrailingReturn,
    /// After a failed template parameter: the constraints.
    Constraint,
    /// After a failed leading return type: a function parameter's type.
    ParamAfterReturn,
    /// After a failed function parameter: a later one's type.
    ParamAfterParam,
    /// After a failed function parameter: the trailing return type.
    TrailingReturnAfterParam,
    /// After a failed part of the signature: the constraints.
    ConstraintAfterSignature,
    /// After a failed function parameter: a function parameter pack's type.
    PackAfterParam,
    /// After another failure: a function parameter pack's type.
    Pack,
}

impl LaterPart {
    /// Whether g++ 13, 14 and 16.1 and clang 19 and 22 all leave the part
    /// alone after a failure of a kind [`fails_everywhere`] names, shown by
    /// a program each.
    const fn every_compiler_stops(self) -> bool {
        match self {
            LaterPart::Default
            | LaterPart::NttpType
            | LaterPart::Param
            | LaterPart::LeadingReturn
            | LaterPart::ParamAfterReturn
            | LaterPart::ParamAfterParam
            | LaterPart::TrailingReturn
            | LaterPart::TrailingReturnAfterParam
            | LaterPart::PackAfterParam => true,
            LaterPart::Constraint | LaterPart::ConstraintAfterSignature | LaterPart::Pack => false,
        }
    }
}

/// The part of the signature that failed in deduction `s`.
fn failed_part(s: &KeyScope) -> Option<(RegionPart, u16)> {
    s.events.iter().rev().find_map(|&e| match e {
        ScopeEvent::FailedPart(part, index) => Some((part, index)),
        _ => None,
    })
}

/// Whether `diag` says that overload resolution chose no usable function
/// for a call: its arguments were substituted by then.
fn is_failed_call(diag: DiagId) -> bool {
    matches!(
        diag,
        DiagId::sema_ovl_no_viable_function_in_call
            | DiagId::sema_ovl_no_viable_member_function_in_call
            | DiagId::sema_ovl_ambiguous_call
            | DiagId::sema_ovl_ambiguous_member_call
            | DiagId::sema_call_deleted_function
            | DiagId::sema_use_deleted_function
            | DiagId::sema_ovl_deleted_member_call
    )
}

/// Whether a failure with `diag` ends the expression or the pack expansion
/// it stands in for every supported compiler, a deleted function apart (clang
/// goes on behind one). A closed list, each kind shown by a program for each
/// compiler (spec/ast.md §18.14.15): a type, a name or an operator that is
/// not there and a call that no function, or no single one, takes. Not on it:
/// a name that is not accessible, a narrowing conversion, an array of size
/// zero.
fn ends_a_pack(diag: DiagId) -> bool {
    matches!(
        diag,
        DiagId::sema_typename_nested_not_found
            | DiagId::sema_typename_nested_not_found_enable_if
            | DiagId::sema_typename_nested_not_found_requirement
            | DiagId::sema_nested_name_spec_non_tag
            | DiagId::sema_no_member
            | DiagId::sema_undeclared_var_use
            | DiagId::sema_ovl_no_viable_function_in_call
            | DiagId::sema_ovl_ambiguous_call
            | DiagId::sema_ovl_ambiguous_member_call
            | DiagId::sema_call_too_few_args
            | DiagId::sema_indirection_requires_pointer
            | DiagId::sema_invalid_operands
            | DiagId::sema_no_subscript_operator
            | DiagId::sema_no_call_operator
    )
}

/// Whether `diag` says that a call chose a deleted function.
fn is_deleted_call(diag: DiagId) -> bool {
    matches!(
        diag,
        DiagId::sema_call_deleted_function
            | DiagId::sema_use_deleted_function
            | DiagId::sema_ovl_deleted_member_call
    )
}

/// Whether `r` binds its entry for concrete arguments.
fn is_bound_row(r: &kiln_ast::written_refs::SubstRef) -> bool {
    use kiln_ast::written_refs::{SUBST_DEPENDENT, SUBST_EXPANDED};
    r.flags & (SUBST_EXPANDED | SUBST_DEPENDENT) == 0 && is_qualifying_subst_row(r)
}

/// The substitutions a certificate leaves out: those made by the completion
/// of a class, for the condition of a `static_assert` of it or for the type
/// of a member alias (spec/ast.md §18.14.11).
impl Sema<'_, '_> {
    /// Marks that the type of a member alias (template) of a class being
    /// completed is substituted; ended with [`Self::end_member_alias`].
    pub(crate) fn begin_member_alias(&mut self) -> bool {
        let active = self.records_written_refs() && self.ast.written_refs.subst_keys_on();
        if active {
            self.key_scopes.member_aliases.push(self.inst.stack.len() as u32);
        }
        active
    }

    /// Ends what [`Self::begin_member_alias`] began.
    pub(crate) fn end_member_alias(&mut self, active: bool) {
        if active {
            let _ = self.key_scopes.member_aliases.pop();
        }
    }

    /// The innermost open key scope and why a substitution made now is
    /// exempt from its certificate. `None` when it is not exempt: no class
    /// member of either kind began since that scope opened.
    fn exempt_place(&self) -> Option<(usize, ExemptReason)> {
        let ks = &self.key_scopes;
        if ks.no_value_extents.is_empty() && ks.member_aliases.is_empty() {
            return None;
        }
        let (frame, scope) =
            self.inst.stack.frames.iter().enumerate().rev().find_map(|(i, f)| {
                let scope = f.key_scope.checked_sub(1)? as usize;
                (scope < ks.scopes.len()).then_some((i as u32, scope))
            })?;
        let assert = ks.no_value_extents.iter().any(|&len| {
            len.checked_sub(1)
                .and_then(|i| ks.extents.get(i as usize))
                .is_some_and(|e| e.depth > frame)
        });
        if assert {
            return Some((scope, ExemptReason::StaticAssert));
        }
        let alias = ks.member_aliases.iter().any(|&depth| depth > frame);
        alias.then_some((scope, ExemptReason::UnreadMember))
    }

    /// The substitution `target` was committed or used: it is noted when it
    /// happens at an exempt place. Around a scope that began at one, it is
    /// kept in case that scope closes without a key ([`Self::pass_exempt`]).
    pub(super) fn note_exempt_reach(&mut self, target: SubstDelegation) {
        let ks = &self.key_scopes;
        if ks.no_value_extents.is_empty() && ks.member_aliases.is_empty() {
            return;
        }
        if let Some((scope, reason)) = self.exempt_place() {
            self.key_scopes.scopes[scope].add_exempt(ExemptReach { target, reason });
        } else if let Some(s) = self.key_scopes.scopes.last_mut()
            && !s.keyless.contains(&target)
        {
            s.keyless.push(target);
        }
    }

    /// Scope `s` closed without a key: what it noted belongs to the scope
    /// around it, and at an exempt place everything `s` relied on does,
    /// itself or through further scopes without a key.
    pub(super) fn pass_exempt(&mut self, s: &KeyScope) {
        if s.exempt.is_empty()
            && self.key_scopes.no_value_extents.is_empty()
            && self.key_scopes.member_aliases.is_empty()
        {
            return;
        }
        let place = self.exempt_place();
        for &target in s.delegations.iter().chain(&s.keyless) {
            if let Some((scope, reason)) = place {
                self.key_scopes.scopes[scope].add_exempt(ExemptReach { target, reason });
            } else if let Some(around) = self.key_scopes.scopes.last_mut()
                && !around.keyless.contains(&target)
            {
                around.keyless.push(target);
            }
        }
        if let Some(around) = self.key_scopes.scopes.last_mut() {
            for &reach in &s.exempt {
                around.add_exempt(reach);
            }
        }
    }
}

impl KeyScope {
    fn add_exempt(&mut self, reach: ExemptReach) {
        if !self.exempt.contains(&reach) {
            self.exempt.push(reach);
        }
    }
}
