//! What a recording key scope skipped (spec/ast.md §18.14.15, WP-5745).
//!
//! The places that stop early note it on the scope as an event: an arm of a
//! constraint, the rest of a requires-expression, the elements of a pack
//! expansion after the one that failed. When the key commits, every entry of
//! its region that no row, no enclosing binding and no empty expansion
//! explains is classified here: skipped, or looked up without a row.

use std::collections::BTreeMap;

use kiln_ast::decl::{DeclKind, ParamData};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::RawId;
use kiln_ast::types::{ArgView, TemplateArg, TypeFlags, TypeView};
use kiln_ast::written_refs::{
    DeductionExtra, DeductionStep, ExemptReach, ExemptReason, FailReason, QualLink, REF_BUILTIN,
    REF_DEPENDENT, REF_UNRESOLVED, RefRole, RegionPart, RegionSpan, SPEC_BUILTIN, SUBST_NO_ACCOUNT, SkipReason,
    SkippedName, SubstDelegation, SubstFail, SubstKeyId, SubstKind, SubstOutcome, WrittenRefId,
    WrittenRefs,
};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::DiagId;
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, Span};

use super::{KeyAccount, KeyScope, KeyScopeMark, ScopeEvent, is_qualifying_subst_row};
use crate::Sema;

/// The skipped places of a committing key (what [`super::SkipCommit`]
/// borrows).
#[derive(Default)]
pub(super) struct KeySkipAccount {
    pub(super) names: Vec<SkippedName>,
    pub(super) unrecorded: u32,
    pub(super) charged: u16,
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

impl Seen {
    /// Whether the scope looked the entry up each time it came to it.
    fn looked(self) -> bool {
        self.reaches != 0 && !self.carried && !self.short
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
    /// at the requirement that begins at `from` (none when that is not
    /// known). `left`: requirements stand behind it.
    pub(crate) fn note_skipped_requirements(&mut self, e: ExprId, from: Option<Loc>, left: bool) {
        if self.key_scopes.scopes.is_empty() {
            return;
        }
        let Some(id) = self.written_key_scope() else { return };
        let events = &mut self.key_scopes.scopes[id.0 as usize].events;
        events.extend(from.map(ScopeEvent::SkipFrom));
        events.push(ScopeEvent::Skipped(e, SkipReason::Unknown, left));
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
        let reason = if self.arm_is_skipped_whole(e, template, region) {
            if conjunct { SkipReason::Conjunct } else { SkipReason::Disjunct }
        } else {
            SkipReason::Unknown
        };
        self.key_scopes.scopes[id.0 as usize].events.push(ScopeEvent::Skipped(e, reason, true));
    }

    /// Whether no compiler substitutes any part of a short-circuited arm `e`
    /// of the constraints of `region`. Not so for a fold in it, or a
    /// concept-id with an argument other than a plain template parameter, at
    /// any depth of the named concepts (the argument is substituted with
    /// the parameter mapping); nor for a part that depends on no parameter
    /// (completed at the definition), nor under the arguments of an
    /// enclosing template (substituted before satisfaction is checked).
    fn arm_is_skipped_whole(&self, e: ExprId, template: DeclId, region: DeclId) -> bool {
        let plain = |a: &TemplateArg| match a.view() {
            ArgView::Type(t) => matches!(
                self.ast.types.view(t.ty()),
                TypeView::TemplateTypeParm(_) | TypeView::CanonTemplateTypeParm { .. }
            ),
            _ => false,
        };
        if kiln_ast::written_refs::mutant(11) {
            return true;
        }
        if self.in_enclosing_template(template)
            || !self.ast.exprs.get(self.ignore_parens(e)).is_instantiation_dependent()
            || !self.only_dependent_names(region, self.whole_range(e))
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
                    if !args.is_some_and(|l| self.ast.types.args(l).iter().all(plain)) {
                        return false;
                    }
                    let concept = DeclId::from_raw(node.a());
                    let body =
                        concept.and_then(|d| self.ast.template_info(d)).and_then(|i| i.constraint);
                    let (Some(d), Some(c)) = (concept, body) else { return false };
                    if !self.only_dependent_names(d, self.whole_range(c)) {
                        return false;
                    }
                    stack.push(c);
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

    /// Whether every name written in `range`, a
    /// part of the constraints of `region`, depends on a template parameter
    /// or cannot complete a class by itself. A template name counts as
    /// dependent only when a template parameter is written in its own
    /// argument list; an alias template never does (it can drop the
    /// parameter). Any other resolved name, a macro, or a range without
    /// names says no: a compiler completes such a part at the definition.
    fn only_dependent_names(&self, region: DeclId, range: Span) -> bool {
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
        let args_name_param = |at: Loc| {
            self.template_args_end(at).is_some_and(|end| {
                names.iter().any(|r| is_param(r.entity) && at < r.range.lo && r.range.lo < end)
            })
        };
        !names.is_empty()
            && names.iter().all(|r| {
                r.flags & (REF_DEPENDENT | REF_BUILTIN) != 0
                    || r.would_be_dependent()
                    || is_param(r.entity)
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
        let reason = if reason == SkipReason::PackElement && s.kind != SubstKind::Deduction && !kiln_ast::written_refs::mutant(16) {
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
    pub(super) fn pass_skips_to(&mut self, parent: super::KeyScopeId, s: &KeyScope) {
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
        if kiln_ast::written_refs::mutant(17) {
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
            self.lookups_around_failure(s, failure)
        } else {
            FxHashSet::default()
        };
        let needs_failed = |w: WrittenRefId| {
            let r = refs.get(w);
            matches!(r.role, RefRole::Operator | RefRole::Expr)
                && around.contains(&(r.range.lo, r.role == RefRole::Operator))
        };
        let mut left: FxHashSet<WrittenRefId> = FxHashSet::default();
        for (&w, slot) in names.iter_mut() {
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
                            let word =
                                if needs { SkipReason::NeedsFailedOperand } else { SkipReason::Unknown };
                            names.insert(w, (word, false));
                        }
                    }
                }
                for (&w, slot) in
                    names.iter_mut().filter(|(w, _)| within(**w) && !left.contains(w))
                {
                    any = true;
                    slot.0 = if assigned.insert(w) { reason } else { SkipReason::Unknown };
                }
            }
            if any {
                continue;
            }
            if whole {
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

        if std::env::var_os("KILN_W745K").is_some() {
            let refs = &self.ast.written_refs;
            let region = self.written_key_pattern_region(s.region_decl, s.kind).unwrap_or_else(|| WrittenRefs::subst_written_decl(&self.ast, s.region_decl));
            let mut roots = self.pattern_exprs(region);
            roots.extend(s.events.iter().filter_map(|e| if let ScopeEvent::Skipped(e, ..) = e { Some(*e) } else { None }));
            let at = failure.and_then(|f| match f.entry {
                Some(w) => Some(refs.get(w).range.lo),
                None => s.delegations.get(usize::from(f.child)).and_then(|d| self.child_site_end(s, *d)),
            });
            let mut put = |loc: Loc, reason: SkipReason, op: bool| {
                let k = match at {
                    _ if reason == SkipReason::PackElement => "pack-element",
                    None if failed => "fail-without-place",
                    None => "nofail",
                    Some(f) if loc < f && s.kind != SubstKind::Satisfaction => {
                        let k = self.w745_kind(&roots, loc, f, op);
                        if k == "other-part" { "front-other-part" } else if k == "sibling" { "front-sibling" } else { k }
                    }
                    Some(f) => self.w745_kind(&roots, loc, f, op),
                };
                kiln_ast::written_refs::W745_KINDS.lock().unwrap().entry(loc.to_raw()).or_default().insert(k);
            };
            for (w, (r, _)) in &names {
                put(refs.get(*w).range.lo, *r, refs.get(*w).role == RefRole::Operator);
            }
            for o in &operands { put(o.at, o.reason, false); }
        }
        if failed && std::env::var_os("KILN_W745").is_some() {
            let refs = &self.ast.written_refs;
            let places: Vec<Loc> = names.iter().map(|(&w, _)| refs.get(w).range.lo).chain(operands.iter().map(|o| o.at)).collect();
            let fail = failure.and_then(|f| match f.entry { Some(w) => Some(refs.get(w).range.lo), None => s.delegations.get(usize::from(f.child)).and_then(|d| self.child_site_end(s, *d)) });
            let (mut same, mut later, mut front) = (0, 0, 0);
            let mut form = false;
            if s.kind == SubstKind::Satisfaction {
                let mut from = None;
                let mut req = None;
                for &ev in &s.events {
                    match ev {
                        ScopeEvent::SkipFrom(l) => from = Some(l),
                        ScopeEvent::Skipped(e, ..) => {
                            form |= self.ast.exprs_reorder(vec![e]);
                            let mut range = self.whole_range(e);
                            if let Some(at) = from.take() {
                                range.lo = at;
                                if let Some(r) = self.ast.requires_of(e) {
                                    let next = self.ast.templates.requirements(r).iter().filter_map(|r| match *r {
                                        kiln_ast::templates::Requirement::Simple(x) | kiln_ast::templates::Requirement::Nested(x) => Some(self.begin_loc(x)),
                                        kiln_ast::templates::Requirement::Compound { expr, .. } => Some(self.begin_loc(expr)),
                                        kiln_ast::templates::Requirement::Type(_, loc) => Some(loc),
                                    }).filter(|&l| l > at).min();
                                    range.hi = next.unwrap_or(range.hi);
                                }
                            }
                            req = Some(range);
                        }
                        _ => {}
                    }
                }
                for p in places {
                    match (req, fail) {
                        (_, Some(f)) if p < f => front += 1,
                        (Some(r), _) if r.lo <= p && p < r.hi => same += 1,
                        _ => later += 1,
                    }
                }
            } else {
                let region = self.written_key_pattern_region(s.region_decl, s.kind).unwrap_or_else(|| WrittenRefs::subst_written_decl(&self.ast, s.region_decl));
                form = self.ast.pattern_reorders(region);
                let parts: Vec<(Loc, u8, u16)> = self.region_names(s, |_, _| true).map(|(w, p, i)| (refs.get(w).range.lo, p as u8, i)).collect();
                let part_of = |l: Loc| parts.iter().find(|x| x.0 == l).map(|x| (x.1, x.2));
                let fp = failure.and_then(|f| f.entry).and_then(|w| part_of(refs.get(w).range.lo)).or_else(|| failed_part(s).map(|(p, i)| (p as u8, i)));
                for p in places {
                    match fail {
                        Some(f) if fp.is_some() && part_of(p) == fp => if p < f { front += 1 } else { same += 1 },
                        _ => later += 1,
                    }
                }
            }
            eprintln!("W745 kind={:?} form={} fail={} same={same} later={later} front={front}", s.kind, u8::from(form), u8::from(fail.is_some()));
        }
        out.charged = u16::try_from(
            names.values().filter(|(r, counted)| !counted && r.counts()).count()
                + operands.iter().filter(|o| o.reason.counts()).count(),
        )
        .unwrap_or(u16::MAX);
        out.names = names.into_iter().map(|(w, (r, _))| SkippedName::entry(w, r)).collect();
        out.names.append(&mut operands);

        // The lookups without a row: the names above and the counted misses
        // of a place that had its result. Any other miss stays in the
        // account alone: it is no skip.
        let looked = (resolved + usize::from(s.uncovered_misses)).min(usize::from(s.misses));
        out.unrecorded = u32::try_from(gap.len() + looked).unwrap_or(u32::MAX);
        out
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
    /// not substituted. One place per part; `taken` are the names counted
    /// already.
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
            Some(w) if matches!(refs.get(w).role, RefRole::Type | RefRole::Template | RefRole::Nns) => {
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
            let from = if kiln_ast::written_refs::mutant(20) { None } else { from };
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
            {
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
        }
        out
    }

    /// Whether part `part` (of the parameter `index`) of function template
    /// `decl` is the declared type of a function parameter or the return
    /// type, and nothing but one of its template type parameters (or its expansion)
    /// with `const`, `volatile`, `*`, `&` and `&&` around it: substituting it
    /// looks up no name and instantiates nothing.
    fn is_parameter_only(&self, decl: DeclId, part: RegionPart, index: u16) -> bool {
        if kiln_ast::written_refs::mutant(6) {
            return true;
        }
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
                RefRole::Member | RefRole::Operator => {
                    self.expr_naming(roots, r.range.lo, r.role)
                }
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
            if kiln_ast::written_refs::mutant(18) {
                lo = range.map_or(lo, |x| x.lo);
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
                (
                    RefRole::Member,
                    ExprKind::MemberExpr | ExprKind::CXXDependentScopeMemberExpr,
                ) => {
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

    /// THROWAWAY: how the lookup at `at` lies to the failure at `fail`.
    fn w745_kind(&self, roots: &[ExprId], at: Loc, fail: Loc, op: bool) -> &'static str {
        let mut stack = roots.to_vec();
        let mut seen: FxHashSet<ExprId> = FxHashSet::default();
        let mut best: Option<(ExprId, Span)> = None;
        while let Some(e) = stack.pop() {
            if !seen.insert(e) { continue; }
            let r = self.whole_range(e);
            let has = |p: Loc| r.lo <= p && p <= r.hi;
            if has(at) && has(fail) && best.is_none_or(|(_, b)| b.lo <= r.lo && r.hi <= b.hi) {
                best = Some((e, r));
            }
            stack.extend(self.ast.exprs.children(e, &self.ast.lists));
            self.ast.expr_written_exprs(e, &mut stack);
        }
        let Some((e, _)) = best else { return "other-part" };
        let n = self.ast.exprs.get(e);
        if op && n.loc() == at {
            let sm = self.diags.sm();
            let comma = sm.offset_of(at).is_some_and(|(f, o)| sm.text(f).as_bytes().get(o as usize) == Some(&b','));
            return if comma { "comma" } else { "operator" };
        }
        let kids = self.ast.exprs.children(e, &self.ast.lists);
        let in_kid = |k: &ExprId, p: Loc| { let r = self.whole_range(*k); r.lo <= p && p <= r.hi };
        let kind = format!("{:?}", n.kind());
        if kind.contains("Requires") { return "later-requirement"; }
        if kind.contains("Call") && kids.first().is_some_and(|k| in_kid(k, at) && !in_kid(k, fail)) { return "call-around"; }
        if (kind.contains("Cast") || kind.contains("Construct")) && !kids.iter().any(|k| in_kid(k, at)) { return "cast-around"; }
        "sibling"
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
    /// template of child key `d`.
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
        if kiln_ast::written_refs::mutant(10) {
            return true;
        }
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
        if kiln_ast::written_refs::mutant(9) {
            return true;
        }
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

    /// The lookups that cannot take place without the operand that failed:
    /// the operator tokens (`true`) and the unqualified names called
    /// (`false`) of every expression with the failure of `s` inside one of
    /// its operands or arguments, at any depth. A closed list of
    /// expressions: a failure inside a lambda, a statement expression or a
    /// requires-expression does not end what is around it. Empty when the
    /// place of the failure is not known for certain.
    fn lookups_around_failure(
        &self,
        s: &KeyScope,
        failure: Option<SubstFail>,
    ) -> FxHashSet<(Loc, bool)> {
        let mut out = FxHashSet::default();
        let refs = &self.ast.written_refs;
        let at = failure.and_then(|f| match f.entry {
            Some(w) => Some(refs.get(w).range.lo),
            None => {
                s.delegations.get(usize::from(f.child)).and_then(|d| self.only_site_of(s, *d))
            }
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
        // An expression around the failure, with the lookups outside it. A
        // root can be part of another: the outer one comes first.
        roots.retain(|&e| holds(e));
        roots.sort_by_key(|&e| {
            let r = self.whole_range(e);
            (r.lo, std::cmp::Reverse(r.hi))
        });
        let mut work: Vec<(ExprId, Vec<(Loc, bool)>)> =
            roots.into_iter().rev().map(|e| (e, Vec::new())).collect();
        while let Some((e, mut around)) = work.pop() {
            if !seen.insert(e) {
                continue;
            }
            let n = exprs.get(e);
            let kids = exprs.children(e, lists);
            let mut inner: Vec<ExprId> = kids.clone();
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
                | ExprKind::CXXOperatorCallExpr => around.push((n.loc(), true)),
                ExprKind::CallExpr => {
                    if let Some(&f) = kids.first()
                        && !holds(f)
                        && exprs.get(f).kind() == ExprKind::UnresolvedLookupExpr
                    {
                        around.push((self.whole_range(f).lo, false));
                    }
                }
                ExprKind::ParenExpr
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
    /// when it is named there once.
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
        if assert && !kiln_ast::written_refs::mutant(13) {
            return Some((scope, ExemptReason::StaticAssert));
        }
        if kiln_ast::written_refs::mutant(14) {
            return None;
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
        if kiln_ast::written_refs::mutant(15) {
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
