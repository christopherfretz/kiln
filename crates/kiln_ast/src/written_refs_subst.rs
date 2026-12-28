//! Substitution keys (spec/ast.md §18.14, WP-3540): the keyed table of
//! [`WrittenRefs`], what each dependent entry of a template pattern bound
//! to under one completed substitution of that pattern (a partial
//! specialization match, a satisfaction check, a default template
//! argument, an alias template), keyed by the substitution itself.
//!
//! Opt-in under the table (`-fkiln-written-ref-keys`): off, nothing here
//! allocates and the recording sites test one bool. Keys are committed
//! whole, once per identity, by the substituter's key scopes
//! (`kiln_sema::written_keys`); this module is the storage, the read API,
//! the dump and the memory row.

#[path = "written_refs_subst_trivial.rs"]
mod trivial;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{FileId, Loc, SourceManager};

use super::attempts::AttemptClosures;
use super::{
    AdlSet, AttemptOwner, CallCandidates, CallerEvent, DeduceRegion, DeduceRegions, DeductionExtra,
    DeductionInput, DeductionInputId, DeductionParamInput, DeductionParamKind, DeductionStep,
    DelegationRole, DiscardMarks, DiscardTrial, DiscardTrialId, InstReach, OuterBoundEntry,
    PatternNode, PlaceIncomplete, QualLink, REF_BUILTIN, REF_DEPENDENT, REF_MEMBER, REF_UNRESOLVED,
    ROUTES_COMPLETE, RefLookup, RefMark, RefRole, RegionPart, RegionSpan, RootSlot, RootTag, Route,
    RouteState, SPEC_BUILTIN, SPEC_DEAD, SUBST_DEPENDENT, SUBST_EXPANDED, SUBST_UNACCOUNTED_MAX,
    SelectionPlace, SmallIds, SpecRef, SpecUnkeyedKind, SubstAccountCommit, SubstDelegation,
    SubstFail, SubstIdentity, SubstKey, SubstKeyId, SubstKind, SubstOutcome, SubstRef,
    TOKEN_LESS_DEAD, TokenLessRole, Unrecorded, WrittenRef, WrittenRefId, WrittenRefs, dump_adl,
    dump_names, dump_position, dump_rewrite_flags, dump_udir,
};
use crate::decl::{DeclFlags, DeclKind};
use crate::ids::{ArgListId, DeclId, ExprId};
use crate::mem::MemRow;
use crate::names::DeclName;
use crate::types::{TypeFlags, TypeNames};

/// Whether a written entry needs evidence in the account of its region.
/// A constraint can read a resolved member whose instantiation-dependent
/// value indirectly depends on a lookup (e.g. `requires (ok)`).
fn region_entry_needs_account(part: RegionPart, entry: &WrittenRef) -> bool {
    entry.flags & REF_DEPENDENT != 0
        || (part == RegionPart::Constraint && entry.would_be_dependent())
}

/// Whether `e` is a variable whose value an instantiation makes: a variable
/// template (named as its pattern or as an implicit specialization), or a
/// static data member of a class specialization. A constraint that names one
/// without a template parameter (`requires v<long>`) is satisfied by that
/// variable's initializer, so its key has to lead there (WP-5599).
pub fn instantiated_variable(ast: &crate::Ast, e: DeclId) -> bool {
    ast.decls.get(e).kind() == DeclKind::Var
        && (ast.described_template(e).is_some()
            || ast.spec_info(e).map_or_else(
                || ast.instantiated_from(e).is_some(),
                |(_, i)| i.kind != crate::templates::SpecKind::ExplicitSpecialization,
            ))
}

/// Whether `e` is an explicit specialization of a variable template that has
/// a default template argument. Its initializer is written, but a name that
/// leaves the argument out (`requires v<long>`) reaches it by that default's
/// value, so the key of the constraint has to lead there (WP-5599).
pub fn variable_chosen_by_default(ast: &crate::Ast, e: DeclId) -> bool {
    ast.decls.get(e).kind() == DeclKind::Var
        && ast.spec_info(e).is_some_and(|(_, i)| {
            i.kind == crate::templates::SpecKind::ExplicitSpecialization
                && ast.template_info(i.template).is_some_and(|t| {
                    let params = ast.templates.param_list(t.params).params;
                    ast.lists.iter::<DeclId>(params).any(|p| {
                        ast.templates.defaults.contains(p)
                            || ast.templates.inherited_defaults.contains(p)
                    })
                })
        })
}

/// `d` with the first attempt's entities. A key scope settles its delegations
/// when it closes; the calls here are for one that was added later or that no
/// scope held, which no test has.
fn settled_delegation(attempts: &AttemptClosures, d: SubstDelegation) -> SubstDelegation {
    let (template, args, extra) = attempts.settle(d.kind, d.template, d.args, d.extra);
    SubstDelegation { template, args, extra, ..d }
}

fn add_unaccounted(key: &mut SubstKey, extra: u16) {
    if let Some(count) = key.unaccounted() {
        key.unaccounted = count.saturating_add(extra).min(SUBST_UNACCOUNTED_MAX);
    }
}

fn sub_unaccounted(key: &mut SubstKey, min: u16, delta: u16) {
    if let Some(count) = key.unaccounted() {
        key.unaccounted = count.saturating_sub(delta).max(min);
    }
}

impl super::SubstTable {
    /// Whether key `id` has a bare missing place, which its account holds a
    /// charge for (§18.14.12, WP-5838).
    pub(super) fn place_charged(&self, id: SubstKeyId) -> bool {
        self.key_place_incomplete.get(&id).is_some_and(|r| !r.is_exempt())
    }

    /// The part of key `id`'s account that no later commit takes back: its
    /// divergence, its bare missing place (WP-5838) and its skipped places
    /// (WP-5745).
    fn account_floor(&self, id: SubstKeyId) -> u16 {
        let skipped = self.key_skips.get(&id).map_or(0, |r| r.charged);
        let marks = u16::from(self.key_diverged.contains(&id)) + u16::from(self.place_charged(id));
        skipped.saturating_add(marks)
    }

    /// Keeps the strongest of `reason` and key `key`'s present mark.
    fn note_place_incomplete(&mut self, key: SubstKeyId, reason: PlaceIncomplete) {
        self.key_place_incomplete
            .entry(key)
            .and_modify(|cur| *cur = (*cur).min(reason))
            .or_insert(reason);
    }
}

impl WrittenRefs {
    /// True when substitution keys are recorded: the sub-switch is on and
    /// so is the table.
    #[inline]
    pub fn subst_keys_on(&self) -> bool {
        self.on && self.subst.on
    }

    /// Turns the sub-switch on or off (effective only while the table is
    /// on; keys already committed stay).
    pub fn set_keys_on(&mut self, on: bool) {
        self.subst.on = on;
    }

    /// Commits the key (`kind`, `template`, canonical `args`, `extra`)
    /// with `outcome`, `rows` as one contiguous run (possibly empty: a
    /// substitution that completed and bound nothing still has its key)
    /// and its root `root` as another (§18.14.10). `None` when keys are
    /// off or the identity is already committed (the first completed
    /// run's rows and root are the key's). The caller decides that the
    /// substitution is eligible for a key (§18.14.3).
    #[allow(clippy::too_many_arguments, reason = "a key's fields, its rows and its root")]
    pub fn commit_subst(
        &mut self,
        kind: SubstKind,
        outcome: SubstOutcome,
        template: DeclId,
        args: ArgListId,
        extra: u32,
        rows: &[SubstRef],
        root: &[RootSlot],
    ) -> Option<SubstKeyId> {
        self.commit_subst_with_account(
            kind,
            outcome,
            template,
            args,
            extra,
            rows,
            root,
            SubstAccountCommit::default(),
        )
    }

    /// Commits a substitution key with its rows, root and completeness account
    /// (spec/ast.md §18.14, WP-4245).
    #[allow(clippy::too_many_arguments, reason = "a key's fields, rows, root and account")]
    pub fn commit_subst_with_account(
        &mut self,
        kind: SubstKind,
        outcome: SubstOutcome,
        template: DeclId,
        args: ArgListId,
        extra: u32,
        rows: &[SubstRef],
        root: &[RootSlot],
        account: SubstAccountCommit<'_>,
    ) -> Option<SubstKeyId> {
        if !self.subst_keys_on() {
            return None;
        }
        debug_assert!(outcome.allows(kind));
        debug_assert_eq!(outcome == SubstOutcome::Failed, account.failure.is_some());
        debug_assert!(account.after_failure.is_empty() || account.failure.is_some());
        debug_assert!(
            kind != SubstKind::Deduction
                || (DeductionExtra::decode(extra).is_some()
                    && root.is_empty()
                    && account.unaccounted != super::SUBST_NO_ACCOUNT)
        );
        // A repeated failed attempt commits under the first one's identity
        // (§18.14.3, WP-5613).
        let (template, args, extra) = self.subst.attempts.settle(kind, template, args, extra);
        let identity = SubstIdentity::new(kind, template, args, extra);
        if self.subst.index.contains_key(&identity) {
            return None;
        }
        let is_attempt = matches!(outcome, SubstOutcome::Failed | SubstOutcome::Rejected);
        if is_attempt && self.subst_attempt_limit_reached() {
            self.note_subst_attempt_limit();
            return None;
        }
        let start = u32::try_from(self.subst.rows.len()).expect("keyed row table exhausted");
        let len = u32::try_from(rows.len()).expect("keyed row table exhausted");
        self.subst.rows.extend_from_slice(rows);
        let slot = u32::try_from(self.subst.root_slots.len()).expect("root table exhausted");
        let slots = u32::try_from(root.len()).expect("root table exhausted");
        self.subst.root_slots.extend_from_slice(root);
        self.subst.root_spans.push((slot, slots));
        self.push_subst_delegations(account.delegations, account.delegation_roles);
        let id = SubstKeyId::from_index(self.subst.keys.len());
        self.subst.keys.push(SubstKey {
            kind,
            outcome,
            unaccounted: account.unaccounted,
            template,
            args,
            extra,
            rows: (start, len),
        });
        if let Some(decl) = account.region_decl
            && decl != template
        {
            self.subst.key_region_decl.insert(id, decl);
        }
        if account.foreign != 0 {
            self.subst.key_foreign.insert(id, account.foreign);
        }
        if account.misses != 0 {
            self.subst.key_misses.insert(id, account.misses);
        }
        if let Some(failure) = account.failure {
            self.subst.key_failures.insert(id, failure);
        }
        if account.diverged {
            debug_assert_ne!(account.unaccounted, 0);
            self.subst.key_diverged.insert(id);
        }
        if !account.not_reached.is_empty() || !account.after_failure.is_empty() {
            let lo = u32::try_from(self.subst.key_not_reached.len())
                .expect("not-reached table exhausted");
            let n = u32::try_from(account.not_reached.len() + account.after_failure.len())
                .expect("not-reached table exhausted");
            self.subst.key_not_reached.extend_from_slice(account.not_reached);
            self.subst.key_not_reached.extend_from_slice(account.after_failure);
            self.subst.key_not_reached_spans.insert(id, (lo, n));
            if !account.after_failure.is_empty() {
                self.subst.key_after_failure.insert(id, account.after_failure.len() as u32);
            }
        }
        if !account.reach_short.is_empty() {
            let lo = u32::try_from(self.subst.key_reach_short.len())
                .expect("reach-short table exhausted");
            let n = u32::try_from(account.reach_short.len()).expect("reach-short table exhausted");
            self.subst.key_reach_short.extend_from_slice(account.reach_short);
            self.subst.key_reach_short_spans.insert(id, (lo, n));
        }
        if account.unaccounted != super::SUBST_NO_ACCOUNT {
            debug_assert!(account.unaccounted >= account.skips.charged);
            self.set_subst_skips(id, account.skips);
        }
        self.subst.index.insert(identity, id);
        if is_attempt {
            self.subst.attempt_keys = self.subst.attempt_keys.saturating_add(1);
        }
        if account.unaccounted != super::SUBST_NO_ACCOUNT
            && let Some(waiters) = self.subst.unlinked_waiters.remove(&identity)
        {
            for caller in waiters {
                let min = self.subst.account_floor(caller);
                sub_unaccounted(&mut self.subst.keys[caller.index()], min, 1);
            }
            self.subst.account_epoch = self.subst.account_epoch.wrapping_add(1);
        }
        // An earlier attempt passed the step this one failed or was
        // rejected at (§18.14.12, WP-5001).
        if kind == SubstKind::Deduction && self.deduction_pass_contradicts(id) {
            self.mark_subst_diverged(id);
        }
        Some(id)
    }

    fn push_subst_delegations(
        &mut self,
        delegations: &[SubstDelegation],
        roles: &[DelegationRole],
    ) {
        let dstart =
            u32::try_from(self.subst.delegations.len()).expect("delegation table exhausted");
        let dlen = u32::try_from(delegations.len()).expect("delegation table exhausted");
        debug_assert!(
            roles.is_empty() || roles.len() == delegations.len(),
            "delegation_roles must be empty or parallel to delegations"
        );
        self.subst
            .delegations
            .extend(delegations.iter().map(|d| settled_delegation(&self.subst.attempts, *d)));
        if roles.is_empty() {
            self.subst
                .delegation_roles
                .resize(self.subst.delegations.len(), DelegationRole::Produced);
        } else {
            self.subst.delegation_roles.extend_from_slice(roles);
        }
        self.subst.delegation_spans.push((dstart, dlen));
    }

    /// Whether a recorded passed step contradicts `Deduction` key `id`
    /// (§18.14.12, WP-5001): a `Failed` key at the `Deduce` step by a pass
    /// whose [`DeduceRegions`] contain a [`DeduceRegion`] it failed in
    /// (none while no region is recorded), any other `Failed` key, and a
    /// `Rejected` key at the `Default` step (its parameter was not deduced
    /// in either run, so only its default decides), by the pass with its
    /// identity. Any other `Rejected` key depends on the call or the
    /// target type, which the identity does not name.
    fn deduction_pass_contradicts(&self, id: SubstKeyId) -> bool {
        let key = &self.subst.keys[id.index()];
        let Some(d) = key.deduction() else { return false };
        let rec = |extra| SubstDelegation {
            kind: SubstKind::Deduction,
            template: key.template,
            args: key.args,
            extra,
        };
        let passed =
            |set: DeduceRegions| self.subst.deduction_passed.contains(&rec(set.tag(key.extra)));
        match key.outcome {
            SubstOutcome::Failed if d.step == DeductionStep::Deduce => {
                DeduceRegion::ALL.into_iter().any(|r| {
                    self.subst.deduction_failed_regions.contains(&rec(r.tag(key.extra)))
                        && DeduceRegions::PASSES
                            .into_iter()
                            .any(|set| set.contains(r) && passed(set))
                })
            }
            SubstOutcome::Failed => passed(DeduceRegions::NONE),
            SubstOutcome::Rejected => {
                d.step == DeductionStep::Default && passed(DeduceRegions::NONE)
            }
            _ => false,
        }
    }

    /// Records that a function template deduction substituted the step
    /// with this `Deduction` identity (`template`'s first declaration,
    /// canonical `args`, [`DeductionExtra`] `extra` tagged with the
    /// [`DeduceRegions`] it substituted) without failure, and marks a
    /// committed attempt key it contradicts `diverged` (§18.14.12,
    /// WP-5001). A key committed later is marked when it is committed, or
    /// when its failing region is recorded
    /// ([`Self::note_deduction_failed_region`]). Nothing when keys are off.
    pub fn note_deduction_passed(&mut self, template: DeclId, args: ArgListId, extra: u32) {
        if !self.subst_keys_on() {
            return;
        }
        // As the committed keys that the pass is compared with. No test has a
        // pass of a repeat that contradicts one.
        let (template, args, _) =
            self.subst.attempts.settle(SubstKind::Deduction, template, args, extra);
        let pass = SubstDelegation { kind: SubstKind::Deduction, template, args, extra };
        if !self.subst.deduction_passed.insert(pass) {
            return;
        }
        self.mark_if_pass_contradicts(template, args, DeduceRegions::split(extra).0);
    }

    /// Records that committed `Deduction` key `template`, `args`, `extra`
    /// (untagged) failed at the `Deduce` step in `region` (§18.14.12,
    /// WP-5001), and marks it `diverged` when a recorded pass contradicts
    /// it now. Nothing when keys are off.
    pub fn note_deduction_failed_region(
        &mut self,
        template: DeclId,
        args: ArgListId,
        extra: u32,
        region: DeduceRegion,
    ) {
        if !self.subst_keys_on() {
            return;
        }
        // As in `note_deduction_passed`.
        let (template, args, _) =
            self.subst.attempts.settle(SubstKind::Deduction, template, args, extra);
        let rec = SubstDelegation {
            kind: SubstKind::Deduction,
            template,
            args,
            extra: region.tag(extra),
        };
        if self.subst.deduction_failed_regions.insert(rec) {
            self.mark_if_pass_contradicts(template, args, extra);
        }
    }

    /// [`Self::note_deduction_failed_region`] for committed key `id`, when
    /// it is a `Failed` `Deduction` key at the `Deduce` step.
    pub fn note_deduction_key_region(&mut self, id: SubstKeyId, region: DeduceRegion) {
        let key = &self.subst.keys[id.index()];
        if key.outcome == SubstOutcome::Failed
            && key.deduction().is_some_and(|d| d.step == DeductionStep::Deduce)
        {
            let (template, args, extra) = (key.template, key.args, key.extra);
            self.note_deduction_failed_region(template, args, extra, region);
        }
    }

    fn mark_if_pass_contradicts(&mut self, template: DeclId, args: ArgListId, extra: u32) {
        let identity = SubstIdentity::new(SubstKind::Deduction, template, args, extra);
        if let Some(&id) = self.subst.index.get(&identity)
            && self.deduction_pass_contradicts(id)
        {
            self.mark_subst_diverged(id);
        }
    }

    /// The regions committed `Deduce`-step keys failed in
    /// ([`Self::note_deduction_failed_region`]), as tagged identities,
    /// sorted (for snapshots and declaration images).
    pub fn deduction_failed_regions_sorted(&self) -> Vec<SubstDelegation> {
        let mut v: Vec<SubstDelegation> =
            self.subst.deduction_failed_regions.iter().copied().collect();
        v.sort_unstable();
        v
    }

    /// The passed `Deduction` step identities ([`Self::note_deduction_passed`]),
    /// sorted (for snapshots and declaration images).
    pub fn deduction_passed_sorted(&self) -> Vec<SubstDelegation> {
        let mut v: Vec<SubstDelegation> = self.subst.deduction_passed.iter().copied().collect();
        v.sort_unstable();
        v
    }

    /// Whether a function template deduction passed the step with this
    /// `Deduction` identity ([`Self::note_deduction_passed`]).
    pub fn deduction_passed(&self, template: DeclId, args: ArgListId, extra: u32) -> bool {
        self.subst.deduction_passed.contains(&SubstDelegation {
            kind: SubstKind::Deduction,
            template,
            args,
            extra,
        })
    }

    /// Records the parse-time entry-id region spans of written template
    /// pattern `decl` (nothing when keys are off). Presence of `decl` in the
    /// region map marks its region as known even when `spans` holds zero
    /// dependent entries. Withholds the region cleanly (removing any prior
    /// entry for `decl`, leaving keys without an account) if `spans.len()`
    /// exceeds `u16::MAX` or the region-span table would overflow `u32`.
    pub fn set_subst_region(&mut self, decl: DeclId, spans: &[RegionSpan]) {
        if !self.subst_keys_on() {
            return;
        }
        let Ok(len) = u16::try_from(spans.len()) else {
            self.subst.regions.remove(&decl);
            return;
        };
        let Ok(start) = u32::try_from(self.subst.region_spans.len()) else {
            self.subst.regions.remove(&decl);
            return;
        };
        if u32::try_from(self.subst.region_spans.len().saturating_add(spans.len())).is_err() {
            self.subst.regions.remove(&decl);
            return;
        }
        self.subst.region_spans.extend_from_slice(spans);
        self.subst.regions.insert(decl, (start, len));
    }

    /// Appends `span` to `decl`'s recorded region spans without overwriting
    /// existing spans (e.g. `BaseClause` on a partial specialization that
    /// already carries `Args` and `Constraint` spans; WP-4986).
    pub fn append_subst_region(&mut self, decl: DeclId, span: RegionSpan) {
        if !self.subst_keys_on() {
            return;
        }
        let mut spans = self.subst_region_spans(decl).to_vec();
        spans.push(span);
        self.set_subst_region(decl, &spans);
    }

    /// Removes any recorded region spans for `decl`, withholding its region
    /// (no account).
    pub fn clear_subst_region(&mut self, decl: DeclId) {
        self.subst.regions.remove(&decl);
    }

    /// Whether `[lo, hi)` contains at least one `REF_DEPENDENT` entry.
    pub fn span_has_dependent(&self, lo: u32, hi: u32) -> bool {
        let lo = (lo as usize).min(self.entries.len());
        let hi = (hi as usize).min(self.entries.len());
        self.entries[lo..hi].iter().any(|r| r.flags & REF_DEPENDENT != 0)
    }

    /// Raw slice of entries in `[lo, hi)` (clamped to table length).
    pub fn entries_in_span(&self, lo: u32, hi: u32) -> &[WrittenRef] {
        let lo = (lo as usize).min(self.entries.len());
        let hi = (hi as usize).min(self.entries.len());
        &self.entries[lo..hi]
    }

    /// Whether `decl` has a recorded region table (even if empty). A table
    /// that holds only the class heads it repeats (§18.19) is none: it says
    /// nothing about the declaration's own parts.
    #[inline]
    pub fn has_subst_region(&self, decl: DeclId) -> bool {
        self.subst.regions.contains_key(&decl) && {
            let spans = self.subst_region_spans(decl);
            spans.is_empty() || spans.iter().any(|s| !s.part.is_enclosing())
        }
    }

    /// Whether `decl` has at least one recorded region span belonging to
    /// `kind`. `Constraint` spans alone are no region of a deduction: an
    /// implicit declaration repeats only those (WP-5685), and a written
    /// function template always has its `ReturnType` span.
    #[inline]
    pub fn has_subst_region_for(&self, decl: DeclId, kind: SubstKind) -> bool {
        self.subst_region_spans(decl).iter().any(|s| {
            s.part.belongs_to(kind)
                && (kind != SubstKind::Deduction || s.part != RegionPart::Constraint)
        })
    }

    /// The parse-time region spans of written declaration `decl` (empty when
    /// none were recorded).
    pub fn subst_region_spans(&self, decl: DeclId) -> &[RegionSpan] {
        match self.subst.regions.get(&decl) {
            Some(&(lo, len)) => &self.subst.region_spans[lo as usize..lo as usize + len as usize],
            None => &[],
        }
    }

    /// Walks `instantiated_from` from `decl` to its written pattern declaration
    /// (for member partial specializations, member aliases, etc.).
    pub fn subst_written_decl(ast: &crate::Ast, mut decl: DeclId) -> DeclId {
        for _ in 0..64 {
            let Some(src) = ast.instantiated_from(decl) else { break };
            if src == decl {
                break;
            }
            decl = src;
        }
        decl
    }

    /// The declaration whose region spans govern key `id` (its recorded
    /// `region_decl` when a redeclaration matched, else `key.template`, walked
    /// to the written pattern for member partials and member templates).
    pub fn subst_region_decl(&self, ast: &crate::Ast, id: SubstKeyId) -> DeclId {
        let kind = self.subst_key(id).kind;
        let base =
            self.subst.key_region_decl.get(&id).copied().unwrap_or(self.subst_key(id).template);
        let written = Self::subst_written_decl(ast, base);
        if self.has_subst_region_for(written, kind) {
            written
        } else {
            let first = ast.first(written);
            if self.has_subst_region_for(first, kind) { first } else { written }
        }
    }

    /// The region entries of written declaration `decl` that need to be
    /// accounted for by keys of `kind`, lazily yielded from its spans.
    pub fn subst_region_for(
        &self,
        decl: DeclId,
        kind: SubstKind,
    ) -> impl Iterator<Item = (WrittenRefId, RegionPart, u16)> + '_ {
        self.subst_region_spans(decl).iter().filter(move |s| s.part.belongs_to(kind)).flat_map(
            move |s| {
                let lo = (s.lo as usize).min(self.entries.len());
                let hi = (s.hi as usize).min(self.entries.len());
                (lo..hi).filter_map(move |i| {
                    region_entry_needs_account(s.part, &self.entries[i]).then_some((
                        WrittenRefId::from_index(i),
                        s.part,
                        s.index,
                    ))
                })
            },
        )
    }

    /// The dependent occurrences in the written type of `param`. Absence of
    /// the type span means that its coverage cannot be checked.
    pub fn nttp_type_region(
        &self,
        param: DeclId,
    ) -> Option<impl Iterator<Item = WrittenRefId> + '_> {
        let span =
            self.subst_region_spans(param).iter().find(|s| s.part == RegionPart::NttpType)?;
        let lo = (span.lo as usize).min(self.entries.len());
        let hi = (span.hi as usize).min(self.entries.len());
        Some((lo..hi).filter_map(|i| {
            (self.entries[i].flags & REF_DEPENDENT != 0).then_some(WrittenRefId::from_index(i))
        }))
    }

    /// The region entries of committed key `id`, resolving instantiated
    /// declarations to their written pattern (§18.14, WP-4245, WP-4742).
    /// For `Deduction` keys, also yields default template argument spans
    /// added on redeclarations of the function template.
    pub fn subst_region(
        &self,
        ast: &crate::Ast,
        id: SubstKeyId,
    ) -> impl Iterator<Item = (WrittenRefId, RegionPart, u16)> + '_ {
        self.subst_region_of(ast, self.subst_region_decl(ast, id), self.subst_key(id).kind)
    }

    /// The entries of the `kind` region of written pattern `decl`, as
    /// [`Self::subst_region`].
    pub fn subst_region_of(
        &self,
        ast: &crate::Ast,
        decl: DeclId,
        kind: SubstKind,
    ) -> impl Iterator<Item = (WrittenRefId, RegionPart, u16)> + '_ {
        let entries = &self.entries;
        self.subst_spans_of(ast, decl, kind).into_iter().flat_map(move |s| {
            let lo = (s.lo as usize).min(entries.len());
            let hi = (s.hi as usize).min(entries.len());
            (lo..hi).filter_map(move |i| {
                region_entry_needs_account(s.part, &entries[i]).then_some((
                    WrittenRefId::from_index(i),
                    s.part,
                    s.index,
                ))
            })
        })
    }

    /// The spans of the `kind` region of written pattern `decl`, with those
    /// [`Self::subst_region`] adds.
    pub fn subst_spans_of(
        &self,
        ast: &crate::Ast,
        decl: DeclId,
        kind: SubstKind,
    ) -> Vec<RegionSpan> {
        let mut extra_defaults: Vec<RegionSpan> = Vec::new();
        if kind == SubstKind::Deduction && ast.latest(decl) != decl {
            let own = self.subst_region_spans(decl);
            let mut seen_idx: Vec<u16> =
                own.iter().filter(|s| s.part == RegionPart::DefaultArg).map(|s| s.index).collect();
            let mut redecls: Vec<DeclId> = ast.redecls_of(decl).collect();
            redecls.reverse();
            for r in redecls {
                if r == decl {
                    continue;
                }
                for &sp in self.subst_region_spans(r) {
                    if sp.part == RegionPart::DefaultArg
                        && sp.lo < sp.hi
                        && !seen_idx.contains(&sp.index)
                    {
                        seen_idx.push(sp.index);
                        extra_defaults.push(sp);
                    }
                }
            }
            extra_defaults.sort_unstable_by_key(|s| (s.index, s.lo, s.hi));
        }
        self.subst_region_spans(decl)
            .iter()
            .copied()
            .filter(|s| s.part.belongs_to(kind))
            .chain(extra_defaults)
            .collect()
    }

    /// The spans of the region of committed key `id`, those that
    /// redeclarations add included.
    fn subst_key_spans(&self, ast: &crate::Ast, id: SubstKeyId) -> Vec<RegionSpan> {
        self.subst_spans_of(ast, self.subst_region_decl(ast, id), self.subst_key(id).kind)
    }

    /// Whether `entry` is written in the region of committed key `id`,
    /// dependent or not. [`Self::subst_region`] yields only the entries that
    /// need an account (WP-6088).
    pub fn subst_region_contains(
        &self,
        ast: &crate::Ast,
        id: SubstKeyId,
        entry: WrittenRefId,
    ) -> bool {
        self.subst_key_spans(ast, id).iter().any(|s| s.contains(entry))
    }

    /// Whether key `id` can have `row` on a name that the definition
    /// resolved, or its failure point at `entry` (`row` is `None`). Such an
    /// entry is not dependent, needs no account, and is not in
    /// [`Self::subst_region`], but a substitution that looks the name up again
    /// in the object's class of a member access has a row for it (spec/ast.md
    /// §18.9.1, §18.14.11; WP-6088). The verifier and the reader of a carried
    /// table both ask this, so that a table one accepts is not refused by the
    /// other.
    ///
    /// The entry is `A` of `t.A::m`, or `N` or a `B` of `t.N::B::~B()`, and
    /// the member is written in the same part of the key's region. A row that
    /// was reached through an alias template-id ([`SUBST_EXPANDED`]) stands in
    /// the alias's pattern, and a key with foreign rows or without a recorded
    /// region has nothing to compare the place with: there the form decides.
    /// The row names what a lookup of the same name can find
    /// ([`Self::is_relooked_binding`]).
    pub fn subst_resolved_entry_ok(
        &self,
        ast: &crate::Ast,
        id: SubstKeyId,
        entry: WrittenRefId,
        row: Option<&SubstRef>,
    ) -> bool {
        if self.get(entry).flags & REF_DEPENDENT != 0 {
            return false;
        }
        let expanded = |r: &SubstRef| r.flags & SUBST_EXPANDED != 0;
        let elsewhere = match row {
            Some(r) => expanded(r),
            None => self.subst_rows(id).iter().any(|r| r.entry == entry && expanded(r)),
        };
        let placed = if elsewhere
            || self.subst_foreign(id) != 0
            || !self.has_subst_region_for(self.subst_region_decl(ast, id), self.subst_key(id).kind)
        {
            self.is_member_scope_name(entry, 0..self.entries.len())
        } else {
            self.subst_key_spans(ast, id).iter().any(|s| {
                s.contains(entry) && self.is_member_scope_name(entry, s.lo as usize..s.hi as usize)
            })
        };
        placed
            && row.is_none_or(|r| {
                self.is_relooked_binding(ast, r.entry, (r.entity, r.found), r.how, r.naming_class)
            })
    }

    /// [`Self::subst_resolved_entry_ok`] for a row of a specialization, which
    /// has no key and so no region: the form and what the row names decide.
    pub fn spec_resolved_entry_ok(&self, ast: &crate::Ast, row: &SpecRef) -> bool {
        self.get(row.entry).flags & REF_DEPENDENT == 0
            && self.is_member_scope_name(row.entry, 0..self.entries.len())
            && self.is_relooked_binding(
                ast,
                row.entry,
                (row.entity, row.found),
                row.how,
                row.naming_class,
            )
    }

    /// Whether `entry` is a component of the qualifier of a member access, or
    /// belongs to a member's destructor name, of a member that is one of the
    /// entries `within`.
    pub(super) fn is_member_scope_name(
        &self,
        entry: WrittenRefId,
        within: std::ops::Range<usize>,
    ) -> bool {
        let own_qualifier = self.get(entry).qualifier;
        let of_member = |i: usize| {
            let (m, member) = (WrittenRefId::from_index(i), &self.entries[i]);
            let dtor = self.tilde(m).is_some();
            if !dtor && member.flags & REF_MEMBER == 0 {
                return false;
            }
            // The type-name before the `~` follows the same component as the
            // one after it.
            let after_component = matches!(member.qualifier.link(), QualLink::Entry(_));
            if dtor && (m == entry || after_component && member.qualifier == own_qualifier) {
                return true;
            }
            let mut link = member.qualifier;
            // As deep as the recorder follows a qualifier.
            (0..64).any(|_| match link.link() {
                QualLink::Entry(q) => {
                    link = self.get(q).qualifier;
                    q == entry
                }
                _ => false,
            })
        };
        let hi = within.end.min(self.entries.len());
        let lo = within.start.min(hi);
        // A name is written before the member it belongs to, close to it.
        let at = entry.index().clamp(lo, hi);
        (at..hi).chain(lo..at).any(of_member)
    }

    /// Whether a lookup of the name of `entry`, which the definition resolved,
    /// can have found what a row says, `entity` through `found`: a declaration
    /// of that name, and what the definition found only when the lookup was in
    /// a class, because a name found again where the definition found it has no
    /// row. The object's class is not in the row, so that the declaration is a
    /// member of it is not checked.
    fn is_relooked_binding(
        &self,
        ast: &crate::Ast,
        entry: WrittenRefId,
        (entity, found): (Option<DeclId>, Option<DeclId>),
        how: RefLookup,
        naming_class: Option<DeclId>,
    ) -> bool {
        let Some(entity) = entity else { return true };
        let written = self.get(entry);
        if written.entity == Some(entity) {
            return how == RefLookup::Member || naming_class.is_some();
        }
        let name = |d: DeclId| ast.decls.get(d).name();
        let same_name = |d: DeclId| {
            [written.entity, written.found].into_iter().flatten().any(|w| name(w) == name(d))
        };
        same_name(entity) || found.is_some_and(same_name)
    }

    /// Whether every row and failure point of a key on an entry that the
    /// definition resolved is on a name of a member access: what a table read
    /// back can check by itself, before [`Self::check_resolved_rows`].
    pub(super) fn resolved_rows_have_member_form(&self) -> bool {
        let rows = self.subst.rows.iter().map(|r| r.entry);
        let failures = self.subst.key_failures.values().filter_map(|f| f.entry);
        rows.chain(failures).all(|e| {
            self.get(e).flags & REF_DEPENDENT != 0
                || self.is_member_scope_name(e, 0..self.entries.len())
        })
    }

    /// Checks the rows and failure points on entries that the definition
    /// resolved in a table read back beside `ast`, by the condition the
    /// verifier uses ([`Self::subst_resolved_entry_ok`]).
    pub(super) fn check_resolved_rows(&self, ast: &crate::Ast) -> Result<(), &'static str> {
        let resolved = |e: WrittenRefId| self.get(e).flags & REF_DEPENDENT == 0;
        for (id, _) in self.subst_keys() {
            let mut rows = self.subst_rows(id).iter().filter(|r| resolved(r.entry));
            if !rows.all(|r| self.subst_resolved_entry_ok(ast, id, r.entry, Some(r))) {
                return Err("a keyed row of a resolved entry that its key cannot look up again");
            }
            if let Some(e) = self.subst_fail(id).and_then(|f| f.entry)
                && resolved(e)
                && !self.subst_resolved_entry_ok(ast, id, e, None)
            {
                return Err(
                    "a failure point at a resolved entry that its key cannot look up again",
                );
            }
        }
        Ok(())
    }

    /// Records the `outer_bound` entries (with their enclosing class
    /// specialization `DeclId`s) for instantiated member partial `decl`
    /// (nothing when keys are off or `entries` is empty; WP-4245 D7).
    pub fn set_outer_bound(&mut self, decl: DeclId, entries: &[OuterBoundEntry]) {
        if !self.subst_keys_on() || entries.is_empty() {
            return;
        }
        let start = u32::try_from(self.subst.outer_bound_entries.len())
            .expect("outer_bound table exhausted");
        let len = u32::try_from(entries.len()).expect("outer_bound table exhausted");
        self.subst.outer_bound_entries.extend_from_slice(entries);
        self.subst.outer_bound.insert(decl, (start, len));
    }

    /// The explicit `(entry, enclosing_spec)` outer-bound records of member
    /// partial `decl`.
    pub fn subst_outer_bound_of(&self, decl: DeclId) -> &[OuterBoundEntry] {
        match self.subst.outer_bound.get(&decl) {
            Some(&(lo, len)) => {
                &self.subst.outer_bound_entries[lo as usize..lo as usize + len as usize]
            }
            None => &[],
        }
    }

    /// The explicit `(entry, enclosing_spec)` outer-bound records governing
    /// key `id` (WP-4245 D7).
    pub fn subst_outer_bound(&self, id: SubstKeyId) -> &[OuterBoundEntry] {
        let decl =
            self.subst.key_region_decl.get(&id).copied().unwrap_or(self.subst_key(id).template);
        self.subst_outer_bound_of(decl)
    }

    /// All recorded regions (`(decl, spans)`), for carriage.
    pub fn subst_regions(&self) -> impl Iterator<Item = (DeclId, &[RegionSpan])> + '_ {
        self.subst.regions.iter().map(|(&d, &(lo, len))| {
            (d, &self.subst.region_spans[lo as usize..lo as usize + len as usize])
        })
    }

    /// All recorded `outer_bound` maps (`(decl, entries)`), for carriage.
    pub fn subst_outer_bounds(&self) -> impl Iterator<Item = (DeclId, &[OuterBoundEntry])> + '_ {
        self.subst.outer_bound.iter().map(|(&d, &(lo, len))| {
            (d, &self.subst.outer_bound_entries[lo as usize..lo as usize + len as usize])
        })
    }

    /// The explicit delegation records persisted on key `id` (WP-4245 D1a).
    /// Live records keep the first encounter of each identity in the
    /// substitution's traversal order. BMI remapping can make distinct
    /// records identify the same target (§18.14.11).
    pub fn subst_delegations(&self, id: SubstKeyId) -> &[SubstDelegation] {
        let (start, len) = self.subst.delegation_spans[id.index()];
        let lo = start as usize;
        &self.subst.delegations[lo..lo + len as usize]
    }

    /// The per-delegation role tags parallel to [`Self::subst_delegations`]
    /// (spec/ast.md §18.14.12, WP-5479).
    pub fn subst_delegation_roles(&self, id: SubstKeyId) -> &[DelegationRole] {
        let (start, len) = self.subst.delegation_spans[id.index()];
        let lo = start as usize;
        &self.subst.delegation_roles[lo..lo + len as usize]
    }

    /// Key `id`'s delegations paired with their [`DelegationRole`]
    /// (spec/ast.md §18.14.12, WP-5479).
    pub fn subst_delegations_with_roles(
        &self,
        id: SubstKeyId,
    ) -> impl Iterator<Item = (SubstDelegation, DelegationRole)> + '_ {
        self.subst_delegations(id)
            .iter()
            .copied()
            .zip(self.subst_delegation_roles(id).iter().copied())
    }

    /// Key `id`'s [`DelegationRole::Produced`] delegations (spec/ast.md
    /// §18.14.12, WP-5479).
    pub fn subst_produced_delegations(
        &self,
        id: SubstKeyId,
    ) -> impl Iterator<Item = SubstDelegation> + '_ {
        self.subst_delegations_with_roles(id)
            .filter_map(|(d, role)| (role == DelegationRole::Produced).then_some(d))
    }

    /// Key `id`'s [`DelegationRole::Attempt`] delegations (spec/ast.md
    /// §18.14.12, WP-5479).
    pub fn subst_attempt_delegations(
        &self,
        id: SubstKeyId,
    ) -> impl Iterator<Item = SubstDelegation> + '_ {
        self.subst_delegations_with_roles(id)
            .filter_map(|(d, role)| (role == DelegationRole::Attempt).then_some(d))
    }

    /// The failed child delegation of `Failed` key `id` by identity rather than
    /// raw index into [`Self::subst_delegations`] (spec/ast.md §18.14.12,
    /// WP-5479).
    pub fn subst_fail_child(&self, id: SubstKeyId) -> Option<SubstDelegation> {
        let f = self.subst_fail(id)?;
        if f.child == SubstFail::NO_CHILD {
            return None;
        }
        self.subst_delegations(id).get(usize::from(f.child)).copied()
    }

    /// The committed key of [`Self::subst_fail_child`], when committed
    /// (spec/ast.md §18.14.12, WP-5479).
    pub fn subst_fail_child_key(&self, id: SubstKeyId) -> Option<SubstKeyId> {
        self.subst_fail_child(id).and_then(|d| self.subst_delegation_key(d))
    }

    /// The recorded `region_decl` override for key `id`, if different from
    /// `key.template`.
    pub fn subst_region_decl_raw(&self, id: SubstKeyId) -> Option<DeclId> {
        self.subst.key_region_decl.get(&id).copied()
    }

    /// The foreign-row count of key `id` (0 when none).
    pub fn subst_foreign(&self, id: SubstKeyId) -> u16 {
        self.subst.key_foreign.get(&id).copied().unwrap_or(0)
    }

    /// The key-scoped miss count of key `id` (0 when none).
    pub fn subst_misses(&self, id: SubstKeyId) -> u16 {
        self.subst.key_misses.get(&id).copied().unwrap_or(0)
    }

    /// The region entries positively marked not-reached on key `id`.
    pub fn subst_not_reached(&self, id: SubstKeyId) -> &[WrittenRefId] {
        match self.subst.key_not_reached_spans.get(&id) {
            Some(&(lo, len)) => {
                &self.subst.key_not_reached[lo as usize..lo as usize + len as usize]
            }
            None => &[],
        }
    }

    /// The failure point on a failed substitution. Rejected deductions
    /// and completed substitutions have no failure point.
    pub fn subst_fail(&self, id: SubstKeyId) -> Option<SubstFail> {
        self.subst.key_failures.get(&id).copied()
    }

    /// Whether attempts at this identity disagreed.
    pub fn subst_diverged(&self, id: SubstKeyId) -> bool {
        self.subst.key_diverged.contains(&id)
    }

    /// Mark this identity divergent, charging its account once. A key some
    /// extent already conserved as certified counts as a late charge
    /// ([`Self::subst_late_charges`]).
    pub fn mark_subst_diverged(&mut self, id: SubstKeyId) {
        if self.subst.key_diverged.insert(id) {
            self.charge_committed_key(id);
        }
    }

    /// Charges the account of committed key `id` by one for a mark it just
    /// got (`diverged`, or a bare missing place). A key some extent already
    /// conserved as certified counts as a late charge.
    fn charge_committed_key(&mut self, id: SubstKeyId) {
        add_unaccounted(&mut self.subst.keys[id.index()], 1);
        self.subst.account_epoch = self.subst.account_epoch.wrapping_add(1);
        if !self.subst.conserved_certified.is_empty()
            && self.subst.conserved_certified.contains(&self.subst.keys[id.index()].identity())
        {
            self.subst.late_charges = self.subst.late_charges.saturating_add(1);
        }
    }

    /// Whether key `id`'s account holds the charge of a bare missing place
    /// (`place=unplaced` without a reason, §18.14.12, WP-5838).
    pub fn subst_place_charged(&self, id: SubstKeyId) -> bool {
        self.subst.place_charged(id)
    }

    /// Whether key `id`'s account is zero apart from the charge of a bare
    /// missing place: every name of its region, every delegation and every
    /// repeat is accounted for, though the key does not say where it was
    /// substituted. For the checks that ask about the key's rows alone.
    pub fn subst_rows_accounted(&self, id: SubstKeyId) -> bool {
        self.subst.keys[id.index()].unaccounted() == Some(u16::from(self.subst.place_charged(id)))
    }

    /// Like [`Self::subst_rows_accounted`], with the charges of the skipped
    /// places set aside too ([`Self::subst_lookup_account`]): the key accounts
    /// for everything its substitution reached. For the checks that compare
    /// what a run reached with the key's rows.
    pub fn subst_reached_accounted(&self, id: SubstKeyId) -> bool {
        self.subst_lookup_account(id) == Some(u16::from(self.subst.place_charged(id)))
    }

    /// Records that an extent conserved committed key `id` as certified
    /// (rule K, spec/ast.md §18.14.11): the extent's bit stays clear for
    /// it, so a later charge of the key does not reach the bit's readers
    /// (parse-local, WP-5107).
    pub fn note_subst_conserved_certified(&mut self, id: SubstKeyId) {
        if self.subst_keys_on() {
            let identity = self.subst.keys[id.index()].identity();
            let _ = self.subst.conserved_certified.insert(identity);
        }
    }

    /// Charges committed key `id` one miss at the end of the unit: it
    /// waits on a pending extent bit whose key a late charge reached
    /// (spec/ast.md §18.14.11, WP-5121). Returns whether its account
    /// changed (a key with no account, or a saturated one, is already
    /// uncertified).
    pub fn charge_subst_late(&mut self, id: SubstKeyId) -> bool {
        let key = &mut self.subst.keys[id.index()];
        if key.unaccounted().is_none() {
            return false;
        }
        let before = key.unaccounted;
        add_unaccounted(key, 1);
        // One miss, as an eager read of a set bit takes.
        let misses = self.subst.key_misses.entry(id).or_insert(0);
        *misses = misses.saturating_add(1);
        let changed = self.subst.keys[id.index()].unaccounted != before;
        if changed {
            self.subst.account_epoch = self.subst.account_epoch.wrapping_add(1);
        }
        changed
    }

    /// The keys marked `diverged` after an extent conserved them as
    /// certified (`census-late-charges`, parse-local, WP-5107).
    pub fn subst_late_charges(&self) -> u64 {
        self.subst.late_charges
    }

    /// Counts `n` units of late-charge graph work: edges recorded, and
    /// steps of the end-of-unit settlement (WP-5121). Parse-local and not
    /// in the census: a test's linear work bound.
    #[inline]
    pub fn note_subst_late_work(&mut self, n: usize) {
        self.subst.late_work = self.subst.late_work.saturating_add(n as u64);
    }

    /// The late-charge graph work this parse did
    /// ([`Self::note_subst_late_work`]).
    pub fn subst_late_work(&self) -> u64 {
        self.subst.late_work
    }

    /// Changes whenever a committed key's account changes, a key gains an
    /// attempt edge after its commit, or a rollback renumbers the keys: a
    /// certification verdict memoized at another epoch must be computed
    /// again.
    pub fn subst_account_epoch(&self) -> u32 {
        self.subst.account_epoch
    }

    /// Adjusts key `id`'s numeric unaccounted count by `delta`, clamped to
    /// `[min, SUBST_UNACCOUNTED_MAX]` where `min` counts the charges that no
    /// later commit takes back: one for a diverged key, one for a bare missing
    /// place, and those of the skipped places. No-op when `id` has no numeric
    /// account.
    #[doc(hidden)]
    pub fn adjust_subst_unaccounted(&mut self, id: SubstKeyId, delta: i32) {
        let min = i32::from(self.subst.account_floor(id));
        let key = &mut self.subst.keys[id.index()];
        if let Some(count) = key.unaccounted() {
            let next = (i32::from(count) + delta).clamp(min, i32::from(SUBST_UNACCOUNTED_MAX));
            key.unaccounted = next as u16;
            self.subst.account_epoch = self.subst.account_epoch.wrapping_add(1);
        }
    }

    /// Records that key `id` (with a numeric account) currently carries a `+1`
    /// unaccounted charge for unlinked delegation `d`, so that a subsequent
    /// commit of `d`'s identity with a numeric account reverses that charge.
    pub fn note_subst_unlinked_delegation(&mut self, id: SubstKeyId, d: SubstDelegation) {
        if self.subst.keys[id.index()].unaccounted().is_some() {
            let d = settled_delegation(&self.subst.attempts, d);
            self.subst.unlinked_waiters.entry(d.identity()).or_default().push(id);
        }
    }

    /// The delegation `d` as the table keeps it: one made by a repeat of a
    /// failed deduction names the first attempt's entities (§18.14.3,
    /// WP-5613).
    pub fn settled_delegation(&self, d: SubstDelegation) -> SubstDelegation {
        settled_delegation(&self.subst.attempts, d)
    }

    /// The canonical arguments `args` as the table keeps them
    /// ([`Self::settled_delegation`]).
    pub fn settled_args(&self, args: ArgListId) -> ArgListId {
        self.subst.attempts.settle(SubstKind::Deduction, DeclId::new(1), args, 0).1
    }

    /// Whether a failed deduction that made closures was repeated.
    #[inline]
    pub fn has_repeated_attempts(&self) -> bool {
        self.subst.attempts.any()
    }

    /// Rebuilds the transient unlinked-delegation waiter map after restoring a
    /// snapshot (`Ast::get_written_refs`).
    pub(super) fn rebuild_unlinked_waiters(&mut self, ast: &crate::Ast) {
        self.subst.unlinked_waiters.clear();
        if !self.subst.on || self.subst.keys.is_empty() {
            return;
        }
        for i in 0..self.subst.keys.len() {
            if self.subst.keys[i].unaccounted().is_none() {
                continue;
            }
            let id = SubstKeyId::from_index(i);
            let (dlo, dlen) = self.subst.delegation_spans[i];
            let lo = dlo as usize;
            let hi = lo + dlen as usize;
            for j in lo..hi {
                let d = self.subst.delegations[j];
                if !self.is_delegation_linked(ast, d) {
                    self.subst.unlinked_waiters.entry(d.identity()).or_default().push(id);
                }
            }
        }
    }

    /// The suffix of [`Self::subst_not_reached`] skipped after a failure.
    pub fn subst_after_failure(&self, id: SubstKeyId) -> &[WrittenRefId] {
        let skipped = self.subst_not_reached(id);
        let count = self.subst.key_after_failure.get(&id).copied().unwrap_or(0) as usize;
        &skipped[skipped.len() - count..]
    }

    /// The multi-reach region entries whose qualifying rows fell short of
    /// reaches on key `id` (WP-4245 D8).
    pub fn subst_reach_short(&self, id: SubstKeyId) -> &[WrittenRefId] {
        match self.subst.key_reach_short_spans.get(&id) {
            Some(&(lo, len)) => {
                &self.subst.key_reach_short[lo as usize..lo as usize + len as usize]
            }
            None => &[],
        }
    }

    /// The parameter whose region holds the default template argument that
    /// `DefaultArg` delegation `d` names: its own, or the one of an earlier
    /// redeclaration it inherits the default from. `None` without a region.
    fn default_arg_region(&self, ast: &crate::Ast, d: SubstDelegation) -> Option<DeclId> {
        let p = d.parameter()?;
        let written = Self::subst_written_decl(ast, p);
        if self.has_subst_region_for(written, SubstKind::DefaultArg) {
            return Some(written);
        }
        let template = Self::subst_written_decl(ast, d.template);
        let pat = ast.template_info(template).and_then(|i| i.pattern)?;
        let pos = ast.template_parm(p).map(|i| i.index as usize)?;
        ast.redecls_of(pat).into_iter().find_map(|r| {
            let ti = ast.template_info(ast.described_template(r)?)?;
            let pl = ast.templates.param_list(ti.params);
            let op = ast.lists.iter::<DeclId>(pl.params).nth(pos)?;
            self.has_subst_region_for(op, SubstKind::DefaultArg).then_some(op)
        })
    }

    /// Whether the default template argument that `DefaultArg` delegation `d`
    /// names was written without a name (`= true`, `= void *`). Fail-closed:
    /// `false` when it has no recorded region (WP-5599).
    pub fn default_arg_names_nothing(&self, ast: &crate::Ast, d: SubstDelegation) -> bool {
        self.default_arg_region(ast, d).is_some_and(|p| {
            self.subst_region_spans(p)
                .iter()
                .filter(|s| s.part.belongs_to(SubstKind::DefaultArg))
                .all(|s| s.lo == s.hi)
        })
    }

    /// True when delegation `d`'s target has a recorded region whose spans
    /// cannot bind any dependent name or trigger any nested delegation
    /// (`void_t`, `type_identity_t`, `__void_t`, `concept = true`, trivial
    /// default arguments; spec/ast.md §18.14, WP-4245 §4, D9).
    ///
    /// A constraint that names an instantiated variable is never trivial, for
    /// its `Satisfaction` key and for the `Alias` key of the alias template it
    /// belongs to ([`instantiated_variable`], [`variable_chosen_by_default`]).
    ///
    /// Fail-closed: if the target has no recorded region (e.g. imported from a
    /// keys-off prefix) or a relevant span contains an entry that needs an
    /// account or a template/concept reference that could itself delegate,
    /// returns `false`. So does a constraint that can make a selection with
    /// no token (a range-based `for`, a conversion to `bool`, an
    /// initialisation; [`trivial::constraints_can_select`]): it leaves no
    /// region entry. The check of an implicit deduction guide is never
    /// trivial ([`Self::checks_implicit_guide`]).
    ///
    /// What a constraint can select depends on what its types are at that
    /// time. A completed check has its answer from when it was made
    /// ([`Self::note_judged_check`]).
    pub fn is_delegation_trivial(&self, ast: &crate::Ast, d: SubstDelegation) -> bool {
        if Self::checks_implicit_guide(ast, d) {
            return false;
        }
        self.region_without_lookup(ast, d).is_some_and(|target| {
            d.kind != SubstKind::Satisfaction
                || self.is_judged_check(d)
                || !trivial::constraints_can_select(ast, target, d, trivial::Named::Selects)
        })
    }

    /// The specializations that trait `t` reads inside of the classes among
    /// `operands` that are written outside templates, by their bases and
    /// members: `struct B : Q<X> {}` is another class with another
    /// specialization of `Q`, and its name does not tell (spec/ast.md
    /// §18.14.11). `None` when a template has a say in an operand in another
    /// way. Read from the definition as it is written, so that it is the same
    /// whoever asks first.
    pub fn trait_reads_inside(
        ast: &crate::Ast,
        t: crate::expr::TypeTrait,
        operands: &[crate::ids::QualType],
    ) -> Option<Vec<DeclId>> {
        trivial::trait_reads_inside(ast, t, operands)
    }

    /// Records that the constraint check of `template` (a first
    /// declaration) with the canonical `args` was completed, satisfied or
    /// not, and can select nothing without a token
    /// ([`Self::selects_without_token`]). It keeps that answer for every
    /// later reader: a declaration that follows it (a default argument, a
    /// reflection) had no part in it (§18.14.4, WP-6214). Noted for a check
    /// that gave no key because it was provably trivial
    /// ([`Self::is_delegation_trivial`]), and for one whose key a
    /// declaration image could not carry, which the importer makes again:
    /// an entry alone does not say that its check is trivial. Nothing when
    /// keys are off.
    pub fn note_judged_check(&mut self, template: DeclId, args: ArgListId) {
        if self.subst_keys_on() {
            let at = self.subst.judged_checks.len() as u32;
            self.subst.judged_checks.entry((template, args)).or_insert(at);
        }
    }

    /// Whether check `d` is one of [`Self::note_judged_check`].
    pub fn is_judged_check(&self, d: SubstDelegation) -> bool {
        d.kind == SubstKind::Satisfaction
            && self.subst.judged_checks.contains_key(&(d.template, d.args))
    }

    /// Whether an entry of check `d`'s region needs an account or could
    /// itself delegate, or no region is recorded: the check is not trivial
    /// ([`Self::is_delegation_trivial`]), judged before or not.
    pub fn check_names_something(&self, ast: &crate::Ast, d: SubstDelegation) -> bool {
        self.region_without_lookup(ast, d).is_none()
    }

    /// The checks of [`Self::note_judged_check`], sorted (for snapshots
    /// and declaration images).
    pub fn judged_checks_sorted(&self) -> Vec<(DeclId, ArgListId)> {
        let mut v: Vec<_> = self.subst.judged_checks.keys().copied().collect();
        v.sort_unstable();
        v
    }

    /// Whether check `d` can make a selection with no token that nothing
    /// else can charge its key for (spec/ast.md §18.14.11): no region entry
    /// stands for it, and one that fails leaves no row. For a constraint
    /// that names nothing that needs an account; for one that also has such
    /// a name, only a trait that completes a class made from a template
    /// (`__is_empty(X<T>)`). Always for an abbreviated function template and
    /// a generic lambda, whose clause is not judged.
    pub fn selects_without_token(&self, ast: &crate::Ast, d: SubstDelegation) -> bool {
        // A check judged before, here or in an imported module, keeps its answer.
        if d.kind != SubstKind::Satisfaction || self.is_judged_check(d) {
            return false;
        }
        if let Some(target) = self.region_without_lookup(ast, d) {
            return trivial::constraints_can_select(ast, target, d, trivial::Named::Selects);
        }
        let target = Self::subst_written_decl(ast, d.template);
        trivial::constraints_can_select(ast, target, d, trivial::Named::Read)
    }

    /// Whether `d` is the constraint check of an implicit deduction guide
    /// ([over.match.class.deduct]/1). Such a check is never left out as
    /// trivial, and its key always has a miss of its own (spec/ast.md
    /// §18.14.11, WP-5685): its clauses belong to the class template and the
    /// constructor, and what forming the guide read of them is in no
    /// account. A guide whose deduction fails before the check, for example
    /// in a default template argument, has no key (WP-6094).
    pub fn checks_implicit_guide(ast: &crate::Ast, d: SubstDelegation) -> bool {
        d.kind == SubstKind::Satisfaction
            && ast.template_info(d.template).and_then(|i| i.pattern).is_some_and(|p| {
                let p = ast.decls.get(p);
                p.kind() == DeclKind::CXXDeductionGuide && p.flags().contains(DeclFlags::IMPLICIT)
            })
    }

    /// The written declaration whose region answers for `d`, when no entry
    /// of that region needs an account or could itself delegate. `None`
    /// also when there is no recorded region.
    fn region_without_lookup(&self, ast: &crate::Ast, d: SubstDelegation) -> Option<DeclId> {
        let target = match d.kind {
            SubstKind::DefaultArg => self.default_arg_region(ast, d)?,
            SubstKind::NttpType => {
                let p = d.parameter()?;
                let written = Self::subst_written_decl(ast, p);
                if self.has_subst_region(written) { written } else { return None }
            }
            SubstKind::Alias | SubstKind::Satisfaction => {
                let written = Self::subst_written_decl(ast, d.template);
                if self.has_subst_region_for(written, d.kind) {
                    written
                } else {
                    let first = ast.first(written);
                    if self.has_subst_region_for(first, d.kind) { first } else { return None }
                }
            }
            SubstKind::PartialMatch
            | SubstKind::Deduction
            | SubstKind::BaseClause
            | SubstKind::VarInit
            | SubstKind::ConstexprBody => return None,
        };
        let spans = self.subst_region_spans(target);
        // Must have at least one span belonging to `d.kind` (or for Alias,
        // `AliasType` recorded even when empty).
        let mut saw_part = false;
        for s in spans {
            let relevant = match d.kind {
                SubstKind::Alias => {
                    s.part.belongs_to(SubstKind::Alias) || s.part == RegionPart::Constraint
                }
                _ => s.part.belongs_to(d.kind),
            };
            if !relevant {
                continue;
            }
            if s.part.belongs_to(d.kind) {
                saw_part = true;
            }
            let lo = (s.lo as usize).min(self.entries.len());
            let hi = (s.hi as usize).min(self.entries.len());
            for r in &self.entries[lo..hi] {
                if region_entry_needs_account(s.part, r) {
                    return None;
                }
                if s.part == RegionPart::Constraint
                    && r.entity.is_some_and(|e| {
                        instantiated_variable(ast, e) || variable_chosen_by_default(ast, e)
                    })
                {
                    return None;
                }
                if let Some(e) = r.entity
                    && matches!(
                        ast.decls.get(e).kind(),
                        DeclKind::TypeAliasTemplate
                            | DeclKind::Concept
                            | DeclKind::ClassTemplate
                            | DeclKind::VarTemplate
                            | DeclKind::FunctionTemplate
                            | DeclKind::TemplateTemplateParm
                    )
                {
                    return None;
                }
            }
        }
        saw_part.then_some(target)
    }

    /// Whether key `id`'s account is not zero, or can still become so in
    /// another order: a passed step recorded later marks a failed
    /// `Deduction` key (or one rejected at the `Default` step) `diverged`
    /// (§18.14.12, [`Self::deduction_pass_contradicts`]), so such a key
    /// counts as charged for the closures that decide a delegation.
    fn subst_key_charged_any_order(&self, id: SubstKeyId) -> bool {
        let key = self.subst_key(id);
        key.unaccounted() != Some(0)
            || key.deduction().is_some_and(|d| match key.outcome {
                SubstOutcome::Failed => true,
                SubstOutcome::Rejected => d.step == DeductionStep::Default,
                _ => false,
            })
    }

    /// For each key of `starts`, whether a consumer following its delegation
    /// records recursively (spec/ast.md §18.14.11) reaches a key, itself
    /// included, whose account is not zero (or can become so in another
    /// order, [`Self::subst_key_charged_any_order`]). A delegation with no committed
    /// target needs no visit: an unlinked one that is not provably trivial
    /// charges its caller's own account. One walk collects the keys the
    /// starts reach (each once, cycles included); one pass back from the
    /// charged ones over the reversed edges marks every key that reaches
    /// one. Past `limit` keys the walk stops and every start reports
    /// charged: over-reporting is allowed.
    pub fn subst_closures_charged(&self, starts: &[SubstKeyId], limit: usize) -> Vec<bool> {
        let mut slot: FxHashMap<SubstKeyId, usize> = FxHashMap::default();
        let mut nodes: Vec<SubstKeyId> = Vec::new();
        for &k in starts {
            if let std::collections::hash_map::Entry::Vacant(e) = slot.entry(k) {
                e.insert(nodes.len());
                nodes.push(k);
            }
        }
        let mut edges: Vec<(usize, usize)> = Vec::new();
        let mut i = 0;
        while i < nodes.len() {
            if nodes.len() > limit {
                return vec![true; starts.len()];
            }
            let from = i;
            for &d in self.subst_delegations(nodes[i]) {
                let Some(t) = self.subst_delegation_key(d) else { continue };
                let to = *slot.entry(t).or_insert_with(|| {
                    nodes.push(t);
                    nodes.len() - 1
                });
                edges.push((from, to));
            }
            i += 1;
        }
        let mut charged: Vec<bool> =
            nodes.iter().map(|&k| self.subst_key_charged_any_order(k)).collect();
        let mut back: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
        for &(from, to) in &edges {
            back[to].push(from);
        }
        let mut stack: Vec<usize> = (0..nodes.len()).filter(|&n| charged[n]).collect();
        while let Some(n) = stack.pop() {
            for &m in &back[n] {
                if !charged[m] {
                    charged[m] = true;
                    stack.push(m);
                }
            }
        }
        starts.iter().map(|k| charged[slot[k]]).collect()
    }

    /// The committed target of `d`, even when the target has no account.
    pub fn subst_delegation_key(&self, d: SubstDelegation) -> Option<SubstKeyId> {
        self.subst_key_of(d.kind, d.template, d.args, d.extra)
    }

    /// True when `d` has a committed target with an account, or when no
    /// target key exists and the target pattern is provably trivial. A
    /// reader must still check the accounts of the linked keys it follows.
    pub fn is_delegation_linked(&self, ast: &crate::Ast, d: SubstDelegation) -> bool {
        match self.subst_delegation_key(d) {
            Some(id) => self.subst_key(id).unaccounted().is_some(),
            None => self.is_delegation_trivial(ast, d),
        }
    }

    /// The consumer's verdict on every committed key, indexed by
    /// [`SubstKeyId::index`] (spec/ast.md §18.14.11 "Certified"). A key is
    /// certified when its own account is zero (so no skipped place that
    /// counts is on record; §18.14.15, "Known false certificates", has those missed) and
    /// every name it looked up left a row, every delegation it records
    /// has a certified target (a delegation with no committed target only
    /// when [`Self::is_delegation_trivial`]), and every key attempted at its
    /// own selection place (`SelectionPlace::Subst`) is certified.
    ///
    /// Computed as the greatest fixpoint: a cycle of keys that are otherwise
    /// clean is certified, and an uncertified key uncertifies every key that
    /// relies on it, however long the chain.
    pub fn subst_certified(&self, ast: &crate::Ast) -> Vec<bool> {
        let n = self.subst.keys.len();
        let mut relied_by: Vec<Vec<u32>> = vec![Vec::new(); n];
        let mut cert = self.subst_reliance(ast, |r, t| relied_by[t].push(r as u32));
        let mut work: Vec<usize> = (0..n).filter(|&i| !cert[i]).collect();
        while let Some(t) = work.pop() {
            for &r in &relied_by[t] {
                let r = r as usize;
                if cert[r] {
                    cert[r] = false;
                    work.push(r);
                }
            }
        }
        cert
    }

    /// The reliance graph [`Self::subst_certified`] propagates over: each
    /// committed key's own verdict (its account is zero, no looked up name is
    /// without a row, and every delegation with no committed target is
    /// trivial), indexed by
    /// [`SubstKeyId::index`], with `relies(r, t)` called for every key `r`
    /// that relies on key `t` (a delegation, or an attempt at its
    /// selection place). A key is certified when no key it reaches,
    /// itself included, fails its own verdict.
    pub fn subst_reliance(
        &self,
        ast: &crate::Ast,
        mut relies: impl FnMut(usize, usize),
    ) -> Vec<bool> {
        let mut own = vec![false; self.subst.keys.len()];
        for (id, k) in self.subst_keys() {
            let i = id.index();
            let mut ok = k.unaccounted() == Some(0) && self.subst_unrecorded(id) == 0;
            for &d in self.subst_delegations(id) {
                match self.subst_delegation_key(d) {
                    Some(t) => relies(i, t.index()),
                    None => ok &= self.is_delegation_trivial(ast, d),
                }
            }
            for &t in self.subst_attempts_at(SelectionPlace::Subst(id)) {
                // `BaseClause` reliance is governed by explicit delegations
                // (Rule B / Rule L, §18.14.11); a completion-only `Subst(id)`
                // placement does not make a `no_base_read` key rely on the
                // class's base-clause account.
                if t != id && self.subst_key(t).kind != SubstKind::BaseClause {
                    relies(i, t.index());
                }
            }
            own[i] = ok;
        }
        own
    }

    /// Every committed key, in commit order (not part of the contract:
    /// compare sorted).
    pub fn subst_keys(&self) -> impl Iterator<Item = (SubstKeyId, &SubstKey)> + '_ {
        self.subst.keys.iter().enumerate().map(|(i, k)| (SubstKeyId::from_index(i), k))
    }

    /// Key `id`.
    pub fn subst_key(&self, id: SubstKeyId) -> &SubstKey {
        &self.subst.keys[id.index()]
    }

    /// Sets the discarded-only marks the use graph decided at the end of
    /// the unit (§18.14.14, WP-5127). Marks only add information: nothing
    /// else in the table changes.
    pub fn set_discard_marks(&mut self, mut m: DiscardMarks) {
        m.marks.sort_unstable();
        m.marks.dedup();
        m.more.sort_unstable();
        m.more.dedup_by_key(|x| x.0);
        let t = &mut self.subst;
        t.discard_trials = m.trials;
        t.discard_marks = m.marks;
        t.discard_more = m.more;
        t.discard_unplaced = m.unplaced;
    }

    /// The named roots of key `id`'s discarded-only mark, as `(key, root)`
    /// (§18.14.14); empty for an unmarked key.
    pub fn subst_discard_marks(&self, id: SubstKeyId) -> &[(SubstKeyId, DiscardTrialId)] {
        let m = &self.subst.discard_marks;
        let lo = m.partition_point(|x| x.0 < id);
        let hi = m.partition_point(|x| x.0 <= id);
        &m[lo..hi]
    }

    /// The number of roots of key `id`'s mark beyond the named ones
    /// (§18.14.14): a consumer that has to check every call treats a mark
    /// with unnamed roots as a gate.
    pub fn subst_discard_more(&self, id: SubstKeyId) -> u32 {
        let m = &self.subst.discard_more;
        m.binary_search_by_key(&id, |x| x.0).map_or(0, |i| m[i].1)
    }

    /// Named root `id` of a discarded-only mark (§18.14.14).
    pub fn discard_trial(&self, id: DiscardTrialId) -> &DiscardTrial {
        &self.subst.discard_trials[id.index()]
    }

    /// The number of marked keys (§18.14.14).
    pub fn subst_discard_marked_len(&self) -> usize {
        let mut n = 0;
        let mut last = None;
        for m in &self.subst.discard_marks {
            if last != Some(m.0) {
                n += 1;
                last = Some(m.0);
            }
        }
        n
    }

    /// The designator of root `id`'s candidate (§18.14.14): the function as
    /// a function key prints it, with the position of its first
    /// declaration, comparable across two images of the edited unit.
    pub fn discard_candidate_designator(
        &self,
        ast: &crate::Ast,
        sm: &SourceManager,
        main: Option<FileId>,
        id: DiscardTrialId,
    ) -> String {
        let subst_names = crate::diag_names::SubstKeyNames::new(ast, main);
        let names = dump_names(ast, sm).canonical_args().with_subst_names(Some(&subst_names));
        let pos = |loc| {
            let (file, position) = dump_position(sm, main, loc);
            file + &position
        };
        let mut c = String::new();
        Self::write_discard_candidate(self.discard_trial(id).candidate, ast, &names, &pos, &mut c);
        c
    }

    /// Candidate `d` as a function key names it, sugar-free: the two-pass
    /// check's identity of a trial (§18.14.14).
    #[must_use]
    pub fn discard_candidate_name(ast: &crate::Ast, d: DeclId) -> String {
        let mut s = String::new();
        crate::diag_names::DiagNames::of_ast(ast)
            .closures_as_lambda()
            .for_key_arguments()
            .write_key_function(d, &mut s);
        s
    }

    /// `candidate` as a discarded-only mark names it (§18.14.14): exactly
    /// the function key form a `deduce:` key header prints (return type,
    /// template head and requires-clause included), then its position.
    fn write_discard_candidate(
        cand: DeclId,
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        out: &mut String,
    ) {
        names.for_key_arguments().write_key_function(cand, out);
        let _ = write!(out, "@{}", pos(ast.decls.get(cand).loc()));
    }

    /// Records a rollback (§18.14.5) for the use graph of §18.14.14: the
    /// lowest key index it dropped (`u32::MAX` for none) and its mark,
    /// merged with any earlier one the graph has not read.
    pub(super) fn note_discard_rollback(&mut self, key_floor: u32, m: RefMark) {
        let r = &mut self.subst.discard_rollback;
        *r = Some(match *r {
            None => (key_floor, m),
            Some((k, o)) => (
                k.min(key_floor),
                RefMark {
                    entries: o.entries.min(m.entries),
                    decls: o.decls.min(m.decls),
                    token_less: o.token_less.min(m.token_less),
                    judged_checks: o.judged_checks.min(m.judged_checks),
                },
            ),
        });
    }

    /// Takes the rollback noted since the last call, if any (§18.14.14).
    pub fn take_discard_rollback(&mut self) -> Option<(u32, RefMark)> {
        self.subst.discard_rollback.take()
    }

    /// The verifier's checks of the discarded-only marks (§18.14.7,
    /// §18.14.14): a marked key exists; every named root has a candidate
    /// declaration and a live place; no key has unnamed roots and no
    /// named one; the marks are sorted and unique.
    pub fn discard_mark_faults(&self, decls: usize) -> Vec<String> {
        let t = &self.subst;
        let mut out = Vec::new();
        if !t.discard_marks.is_sorted() || t.discard_marks.windows(2).any(|w| w[0] == w[1]) {
            out.push("discarded-only marks are not sorted and unique".to_owned());
        }
        for &(k, r) in &t.discard_marks {
            if k.index() >= t.keys.len() {
                out.push(format!("discarded-only mark on missing key {}", k.index()));
            }
            let Some(trial) = t.discard_trials.get(r.index()) else {
                out.push(format!("discarded-only mark names missing root {}", r.index()));
                continue;
            };
            if trial.candidate.index() as usize > decls {
                out.push(format!("discarded-only root {} has no candidate", r.index()));
            }
            if !self.is_selection_place_live(trial.place) {
                out.push(format!("discarded-only root {} has no live place", r.index()));
            }
        }
        for &(k, _) in &t.discard_more {
            if self.subst_discard_marks(k).is_empty() {
                out.push(format!("key {} has unnamed discarded-only roots only", k.index()));
            }
        }
        out
    }

    /// The number of committed keys.
    pub fn subst_key_len(&self) -> usize {
        self.subst.keys.len()
    }

    /// The committed key with this identity (`extra` counts only for a
    /// `DefaultArg`).
    pub fn subst_key_of(
        &self,
        kind: SubstKind,
        template: DeclId,
        args: ArgListId,
        extra: u32,
    ) -> Option<SubstKeyId> {
        if self.subst.index.is_empty() {
            return None;
        }
        let (template, args, extra) = self.subst.attempts.settle(kind, template, args, extra);
        self.subst.index.get(&SubstIdentity::new(kind, template, args, extra)).copied()
    }

    /// Removes the lookup-index entry for a committed key identity (for
    /// integration tests checking that missing-key verification fires on
    /// completed substitutions).
    #[doc(hidden)]
    pub fn drop_subst_key_index(
        &mut self,
        kind: SubstKind,
        template: DeclId,
        args: ArgListId,
        extra: u32,
    ) -> bool {
        self.subst.index.remove(&SubstIdentity::new(kind, template, args, extra)).is_some()
    }

    /// Takes the resolution from the rows of key `id` for name `entry`, as if
    /// its substitution had lost them (for integration tests checking that the
    /// verifier of the alias marks still sees such a key, WP-6252).
    #[doc(hidden)]
    pub fn unbind_subst_rows(&mut self, id: SubstKeyId, entry: WrittenRefId) -> usize {
        let (start, len) = self.subst.keys[id.index()].rows;
        let lo = start as usize;
        let rows = self.subst.rows[lo..lo + len as usize].iter_mut();
        rows.filter(|r| r.entry == entry).map(|r| (r.entity, r.flags) = (None, 0)).count()
    }

    /// The rows of key `id`, in the order its substitution reached the
    /// names (§18.14.4).
    pub fn subst_rows(&self, id: SubstKeyId) -> &[SubstRef] {
        &self.subst.rows[self.subst_row_range(id)]
    }

    /// The table range of [`Self::subst_rows`].
    pub(super) fn subst_row_range(&self, id: SubstKeyId) -> std::ops::Range<usize> {
        let (start, len) = self.subst.keys[id.index()].rows;
        let lo = start as usize;
        lo..lo + len as usize
    }

    /// The keyed substitution row at handle `id` (§18.14.12, WP-5479).
    #[inline]
    pub fn subst_row(&self, id: super::SubstRefId) -> &SubstRef {
        &self.subst.rows[id.index()]
    }

    /// Handles to the recorded [`SubstRef`] rows of committed key `id`, in
    /// recorded push order (§18.14.12, WP-5479).
    pub fn subst_row_ids(
        &self,
        id: SubstKeyId,
    ) -> impl ExactSizeIterator<Item = super::SubstRefId> + DoubleEndedIterator + '_ {
        let (start, len) = self.subst.keys[id.index()].rows;
        let lo = start as usize;
        (lo..lo + len as usize).map(super::SubstRefId::from_index)
    }

    /// The root of key `id` (§18.14.10): its slots, in the order of the
    /// key's pattern (one per written argument for a `PartialMatch`).
    pub fn subst_root(&self, id: SubstKeyId) -> &[RootSlot] {
        let (start, len) = self.subst.root_spans[id.index()];
        let lo = start as usize;
        &self.subst.root_slots[lo..lo + len as usize]
    }

    /// The recording runs of `kind` that closed without committing a key
    /// (§18.14.10): matches whose deduction succeeded and that then did
    /// not complete. It counts runs, not identities, and is this parse's
    /// own (not carried).
    pub fn subst_not_completed(&self, kind: SubstKind) -> u32 {
        self.subst.not_completed[kind as usize - 1]
    }

    /// Counts one recording run of `kind` that closed without committing
    /// (nothing when keys are off).
    pub fn note_subst_not_completed(&mut self, kind: SubstKind) {
        if self.subst_keys_on() {
            let n = &mut self.subst.not_completed[kind as usize - 1];
            *n = n.saturating_add(1);
        }
    }

    /// Every keyed row of pattern entry `entry`, with its key.
    pub fn subst_rows_of(
        &self,
        entry: WrittenRefId,
    ) -> impl Iterator<Item = (SubstKeyId, &SubstRef)> + '_ {
        self.subst_all_rows().filter(move |(_, r)| r.entry == entry)
    }

    /// Every keyed row that names `d`, as its entity or as the
    /// declaration lookup found, with its key.
    pub fn subst_rows_naming(
        &self,
        d: DeclId,
    ) -> impl Iterator<Item = (SubstKeyId, &SubstRef)> + '_ {
        self.subst_all_rows().filter(move |(_, r)| r.entity == Some(d) || r.found == Some(d))
    }

    fn subst_all_rows(&self) -> impl Iterator<Item = (SubstKeyId, &SubstRef)> + '_ {
        self.subst_keys().flat_map(move |(id, _)| self.subst_rows(id).iter().map(move |r| (id, r)))
    }

    /// A keyed row's argument-dependent set (§18.7.4).
    pub fn subst_adl_set(&self, r: &SubstRef) -> Option<&AdlSet> {
        r.adl.map(|s| self.adl_set_of(s))
    }

    /// A keyed row's looked-up names (§18.16).
    pub fn subst_lookup_names(&self, r: &SubstRef) -> &[DeclName] {
        r.routes.map_or(&[], |s| self.lookup_names_of(s))
    }

    /// A keyed row's lookup routes (§18.16).
    pub fn subst_routes(&self, r: &SubstRef) -> &[Route] {
        r.routes.map_or(&[], |s| self.routes_of(s))
    }

    /// [`Self::route_selected`] for a route of a substitution-key entry.
    pub fn subst_route_selected(&self, r: &SubstRef, route: &Route) -> bool {
        self.selects_route(self.get(r.entry).role, r.routes, r.entity, r.found, route)
    }

    /// True when keyed row `r` has [`ROUTES_COMPLETE`] set (§18.16).
    pub fn subst_routes_complete(&self, r: &SubstRef) -> bool {
        r.routes.is_some_and(|s| self.route_flags_of(s) & ROUTES_COMPLETE != 0)
    }

    /// [`route_state`](Self::route_state) of keyed row `r` (§18.16.1,
    /// WP-3959).
    pub fn subst_route_state(&self, r: &SubstRef) -> RouteState {
        self.route_state_of(r.routes)
    }

    /// True when every substitution the compilation completed can have
    /// its key here: no prefix or module unit is listed as unrecorded,
    /// for the table or for its keys (§18.14.5).
    pub fn subst_keys_complete(&self) -> bool {
        self.unrecorded.is_empty()
    }

    /// The pattern node `n` was reached through an alias template-id kept
    /// only as its expansion (nothing when keys are off).
    pub fn note_expanded_node(&mut self, n: PatternNode) {
        if self.subst_keys_on() {
            self.subst.expanded_nodes.insert(n);
        }
    }

    /// Whether pattern node `n` was noted by
    /// [`note_expanded_node`](Self::note_expanded_node).
    #[inline]
    pub fn is_expanded_node(&self, n: PatternNode) -> bool {
        !self.subst.expanded_nodes.is_empty() && self.subst.expanded_nodes.contains(&n)
    }

    /// The nodes noted by [`note_expanded_node`](Self::note_expanded_node),
    /// unordered.
    pub fn expanded_nodes(&self) -> impl Iterator<Item = PatternNode> + '_ {
        self.subst.expanded_nodes.iter().copied()
    }

    /// The checked sink for selection-place attempt links (§18.14.12,
    /// WP-4790 §2.3): the ONLY producer writer of the link maps besides
    /// rollback, rekey, and the PCH/BMI loaders.
    ///
    /// Checks that `place` is live and belongs to `owner`. On a mismatch,
    /// refuses to insert the link, marks `key` [`PlaceIncomplete::Unplaced`],
    /// and records `(place, key, owner)` in [`Self::rejected_attempt_links`].
    /// Returns `true` when accepted (or already present).
    pub fn link_attempt(
        &mut self,
        place: SelectionPlace,
        key: SubstKeyId,
        owner: AttemptOwner,
        first: impl Fn(DeclId) -> DeclId,
        parent_ctx: impl Fn(DeclId) -> Option<DeclId>,
    ) -> bool {
        self.link_attempt_as(place, key, owner, DelegationRole::Attempt, first, parent_ctx)
    }

    /// Checked sink recording `(place, key)` with edge role `role` (§18.14.12,
    /// WP-5479). Repeated links of the same `(place, key)` join roles by
    /// `Produced | Attempt = Produced`.
    pub fn link_attempt_as(
        &mut self,
        place: SelectionPlace,
        key: SubstKeyId,
        owner: AttemptOwner,
        role: DelegationRole,
        first: impl Fn(DeclId) -> DeclId,
        parent_ctx: impl Fn(DeclId) -> Option<DeclId>,
    ) -> bool {
        if !self.subst_keys_on() {
            return false;
        }
        if key.index() >= self.subst.keys.len() {
            return false;
        }
        if place == SelectionPlace::Subst(key) {
            return false;
        }
        if !self.place_matches_owner(place, owner, &first, &parent_ctx) {
            self.subst.rejected_attempt_links.push((Some(place), key, owner));
            self.note_place_incomplete(key, PlaceIncomplete::Unplaced);
            return false;
        }
        self.insert_selection_attempt_unchecked(place, key, role);
        true
    }

    /// Whether [`Self::link_attempt`] accepts `place` for an attempt owned by
    /// `owner`: the sink's liveness and owner check alone, linking nothing.
    #[must_use]
    pub fn attempt_place_matches_owner(
        &self,
        place: SelectionPlace,
        owner: AttemptOwner,
        first: impl Fn(DeclId) -> DeclId,
        parent_ctx: impl Fn(DeclId) -> Option<DeclId>,
    ) -> bool {
        self.place_matches_owner(place, owner, &first, &parent_ctx)
    }

    /// Batch wrapper around [`Self::link_attempt`].
    pub fn link_attempts(
        &mut self,
        place: SelectionPlace,
        keys: &[SubstKeyId],
        owner: AttemptOwner,
        first: impl Fn(DeclId) -> DeclId,
        parent_ctx: impl Fn(DeclId) -> Option<DeclId>,
    ) {
        if !self.subst_keys_on() || keys.is_empty() {
            return;
        }
        for &key in keys {
            let _ = self.link_attempt(place, key, owner, &first, &parent_ctx);
        }
    }

    /// Records an attempt link rejected before reaching the table (e.g. a stale
    /// key scope or an invalid restamp at a keyless key-scope close; §18.14.12,
    /// WP-4790 D6): marks `key` [`PlaceIncomplete::Unplaced`] and appends to
    /// [`Self::rejected_attempt_links`].
    pub fn note_rejected_attempt(
        &mut self,
        place: Option<SelectionPlace>,
        key: SubstKeyId,
        owner: AttemptOwner,
    ) {
        if !self.subst_keys_on() {
            return;
        }
        if key.index() >= self.subst.keys.len() {
            return;
        }
        self.subst.rejected_attempt_links.push((place, key, owner));
        self.note_place_incomplete(key, PlaceIncomplete::Unplaced);
    }

    /// Loader-only helper used by BMI image import to restore a validated
    /// `(place, key)` link (§18.14.12). Producers MUST use [`Self::link_attempt`].
    pub fn restore_selection_attempt_link(&mut self, place: SelectionPlace, key: SubstKeyId) {
        self.restore_selection_attempt_link_as(place, key, DelegationRole::Attempt);
    }

    /// Loader-only helper restoring a validated `(place, key)` link with its
    /// [`DelegationRole`] (§18.14.12, WP-5479).
    pub fn restore_selection_attempt_link_as(
        &mut self,
        place: SelectionPlace,
        key: SubstKeyId,
        role: DelegationRole,
    ) {
        if !self.subst_keys_on() {
            return;
        }
        if key.index() >= self.subst.keys.len()
            || place == SelectionPlace::Subst(key)
            || !self.is_selection_place_live(place)
        {
            return;
        }
        self.insert_selection_attempt_unchecked(place, key, role);
    }

    fn place_matches_owner(
        &self,
        place: SelectionPlace,
        owner: AttemptOwner,
        first: &impl Fn(DeclId) -> DeclId,
        parent_ctx: &impl Fn(DeclId) -> Option<DeclId>,
    ) -> bool {
        if !self.is_selection_place_live(place) {
            return false;
        }
        match (owner, place) {
            (AttemptOwner::Unit, SelectionPlace::Written(_)) => true,
            (AttemptOwner::Unit, SelectionPlace::TokenLess(tl)) => {
                self.token_less(tl).spec.is_none()
            }
            (AttemptOwner::Entity { entity, .. }, SelectionPlace::Spec(sid)) => {
                first(self.spec(sid).spec) == first(entity)
            }
            (AttemptOwner::Entity { entity, synth_class }, SelectionPlace::TokenLess(tl)) => {
                let row = self.token_less(tl);
                if row.role == TokenLessRole::DefaultedCmpMember
                    && matches!(
                        row.cause,
                        super::TokenLessCause::Decl(d) if first(d) == first(entity)
                    )
                {
                    true
                } else if let Some(cls) = synth_class
                    && row.role == TokenLessRole::LambdaCapture
                    && matches!(
                        row.cause,
                        super::TokenLessCause::Decl(d)
                            if parent_ctx(d).is_some_and(|p| first(p) == first(cls))
                    )
                {
                    true
                } else if let Some(s) = row.spec {
                    first(s) == first(entity)
                } else if synth_class.is_some() {
                    let target = first(entity);
                    row.holder.is_some_and(|h| first(h) == target)
                        || matches!(
                            row.cause,
                            super::TokenLessCause::Decl(d) if first(d) == target
                        )
                } else {
                    false
                }
            }
            (AttemptOwner::Entity { entity, .. }, SelectionPlace::SpecEntry { spec, .. }) => {
                first(spec) == first(entity)
            }
            (AttemptOwner::Entity { synth_class: Some(cls), .. }, SelectionPlace::Written(w)) => {
                let target = first(cls);
                let mut cur = self.get(w).enclosing;
                for _ in 0..32 {
                    let Some(d) = cur else { break };
                    if first(d) == target {
                        return true;
                    }
                    cur = parent_ctx(d);
                }
                false
            }
            (AttemptOwner::Key { key: Some(k), .. }, SelectionPlace::Subst(p)) => p == k,
            (AttemptOwner::Key { spec_mark, .. }, SelectionPlace::Spec(sid)) => {
                sid.index() >= spec_mark
            }
            (AttemptOwner::Key { tl_mark, .. }, SelectionPlace::TokenLess(tl)) => {
                tl.index() >= tl_mark
            }
            _ => false,
        }
    }

    /// True when `place` is a row that records its selected outcome (a call,
    /// member, operator, or ud-suffix row with a resolved entity or builtin
    /// flag; a token-less row that records a selected function/builtin rather
    /// than an on-demand site anchor or tuple-trait type; or an enclosing
    /// substitution key). Type rows, `SpecEntry` places, and on-demand site
    /// rows with `entity=(none)` return `false` (§18.14.12).
    #[must_use]
    pub fn place_records_selection(&self, place: SelectionPlace) -> bool {
        if !self.is_selection_place_live(place) {
            return false;
        }
        match place {
            SelectionPlace::Written(id) => {
                let r = self.get(id);
                matches!(
                    r.role,
                    RefRole::Expr | RefRole::Member | RefRole::Operator | RefRole::UdSuffix
                ) && (r.entity.is_some() || r.flags & REF_BUILTIN != 0)
            }
            SelectionPlace::Spec(sid) => {
                let sr = self.spec(sid);
                let r = self.get(sr.entry);
                matches!(
                    r.role,
                    RefRole::Expr | RefRole::Member | RefRole::Operator | RefRole::UdSuffix
                ) && (sr.entity.is_some() || sr.flags & SPEC_BUILTIN != 0)
            }
            SelectionPlace::SpecEntry { .. } => false,
            SelectionPlace::TokenLess(tl) => {
                let row = self.token_less(tl);
                if matches!(row.role, TokenLessRole::TupleSize | TokenLessRole::TupleElement) {
                    return false;
                }
                if row.entity.is_some() {
                    return true;
                }
                matches!(
                    row.role,
                    TokenLessRole::BuiltinConversion | TokenLessRole::DefaultedCmpMember
                )
            }
            SelectionPlace::Subst(_) => true,
        }
    }

    /// Checks whether `place`'s row location matches `head` (accepting either
    /// `range.lo` or `expr_lo` when `written_range` normalized a cross-space
    /// macro range). Returns `Some(row_loc)` on mismatch, `None` on match or
    /// for `SelectionPlace::Subst`.
    #[must_use]
    pub fn selection_place_head_mismatch(&self, place: SelectionPlace, head: Loc) -> Option<Loc> {
        if !self.is_selection_place_live(place) {
            return None;
        }
        match place {
            SelectionPlace::Written(id) | SelectionPlace::SpecEntry { entry: id, .. } => {
                let row_loc = self.get(id).range.lo;
                (row_loc != head && self.expr_lo(id) != Some(head)).then_some(row_loc)
            }
            SelectionPlace::Spec(sid) => {
                let id = self.spec(sid).entry;
                let row_loc = self.get(id).range.lo;
                (row_loc != head && self.expr_lo(id) != Some(head)).then_some(row_loc)
            }
            SelectionPlace::TokenLess(tl) => {
                let row_loc = self.token_less(tl).loc;
                (row_loc != head).then_some(row_loc)
            }
            SelectionPlace::Subst(_) => None,
        }
    }

    /// Records a link rejected because the linked row's location disagreed
    /// with the performer's head location (`KILN_VERIFY_WRITTEN_REFS=1`;
    /// §18.14.12), failing closed to [`PlaceIncomplete::Unplaced`].
    pub fn note_misheaded_attempt(
        &mut self,
        place: SelectionPlace,
        key: SubstKeyId,
        head: Loc,
        row_loc: Loc,
    ) {
        if !self.subst_keys_on() {
            return;
        }
        if key.index() >= self.subst.keys.len() {
            return;
        }
        self.subst.misheaded_attempt_links.push((place, key, head, row_loc));
        self.note_place_incomplete(key, PlaceIncomplete::Unplaced);
    }

    /// Links rejected by the verifier head check (`(place, key, head, row_loc)`).
    #[inline]
    pub fn misheaded_attempt_links(&self) -> &[(SelectionPlace, SubstKeyId, Loc, Loc)] {
        &self.subst.misheaded_attempt_links
    }

    /// Records the AST/token head location for a carried pattern-place node
    /// (written only from a `Performer`'s head location, never from a row).
    #[inline]
    pub fn note_pattern_head(&mut self, node: PatternNode, head: Loc) {
        if self.subst_keys_on() && head.is_valid() {
            self.subst.pattern_heads.insert(node, head);
        }
    }

    /// The carried AST/token head location recorded for `node`, if any.
    #[inline]
    pub fn pattern_head(&self, node: PatternNode) -> Option<Loc> {
        self.subst.pattern_heads.get(&node).copied()
    }

    /// All carried `(PatternNode, Loc)` head entries sorted by node, for carriage.
    pub fn sorted_pattern_heads(&self) -> Vec<(PatternNode, Loc)> {
        let mut out: Vec<_> = self.subst.pattern_heads.iter().map(|(&n, &l)| (n, l)).collect();
        out.sort_unstable_by_key(|&(n, _)| n);
        out
    }

    /// Whether any instantiation has caller events (§18.9.3, WP-4987).
    #[inline]
    pub fn has_inst_caller_events(&self) -> bool {
        !self.subst.inst_caller_events.is_empty()
    }

    /// Produced substitution keys handed on by function template
    /// specialization `spec`'s (first declaration) signature substitution
    /// (§18.14.12, WP-5479).
    #[inline]
    pub fn fn_sig_keys(&self, spec: DeclId) -> &[SubstKeyId] {
        self.subst.fn_sig_keys.get(&spec).map_or(&[], Vec::as_slice)
    }

    /// Appends `keys` (deduplicated in insertion order) to the signature-key
    /// list of function template specialization `spec` (first declaration;
    /// §18.14.12, WP-5479). Ignored when keys are off or `keys` is empty.
    pub fn record_fn_sig_keys(&mut self, spec: DeclId, keys: &[SubstKeyId]) {
        if !self.subst_keys_on() || keys.is_empty() {
            return;
        }
        let dst = self.subst.fn_sig_keys.entry(spec).or_default();
        for &k in keys {
            if k.index() < self.subst.keys.len() && !dst.contains(&k) {
                dst.push(k);
            }
        }
        if dst.is_empty() {
            let _ = self.subst.fn_sig_keys.remove(&spec);
        }
    }

    /// Restores a carried signature-key list for function specialization `spec`
    /// (first declaration) from a PCH snapshot or BMI image (§18.14.12,
    /// WP-5479).
    pub fn restore_fn_sig_keys(&mut self, spec: DeclId, keys: Vec<SubstKeyId>) {
        if !self.subst_keys_on() || keys.is_empty() {
            return;
        }
        let dst = self.subst.fn_sig_keys.entry(spec).or_default();
        for k in keys {
            if k.index() < self.subst.keys.len() && !dst.contains(&k) {
                dst.push(k);
            }
        }
        if dst.is_empty() {
            let _ = self.subst.fn_sig_keys.remove(&spec);
        }
    }

    /// Every carried function specialization signature-key list, sorted by
    /// specialization `DeclId` (§18.14.12, WP-5479).
    pub fn sorted_fn_sig_keys(&self) -> Vec<(DeclId, Vec<SubstKeyId>)> {
        let mut out: Vec<(DeclId, Vec<SubstKeyId>)> = self
            .subst
            .fn_sig_keys
            .iter()
            .filter(|(_, ks)| !ks.is_empty())
            .map(|(&d, ks)| (d, ks.clone()))
            .collect();
        out.sort_unstable_by_key(|&(d, _)| d);
        out
    }

    /// The caller events the instantiation of `entity` (a first
    /// declaration) gave at `reach`, in the order given (§18.9.3, WP-4987).
    #[inline]
    pub fn inst_caller_events(&self, entity: DeclId, reach: InstReach) -> &[CallerEvent] {
        self.subst.inst_caller_events.get(&(entity, reach)).map_or(&[], Vec::as_slice)
    }

    /// Notes `event` in the caller-event set of `(entity, reach)`
    /// (§18.9.3, WP-4987, WP-4999). Every event kind (`Edge`, `Miss`, `Inst`)
    /// is kept once in insertion order; self-links and calls while keys are
    /// off are ignored. Returns `true` when `event` was inserted.
    pub fn note_inst_caller_event(
        &mut self,
        entity: DeclId,
        reach: InstReach,
        event: CallerEvent,
    ) -> bool {
        if !self.subst_keys_on() || event == CallerEvent::Inst(entity, reach) {
            return false;
        }
        let key = (entity, reach);
        let events = self.subst.inst_caller_events.entry(key).or_default();
        if let Some(seen) = self.subst.inst_caller_seen.get_mut(&key) {
            if !seen.insert(event) {
                return false;
            }
        } else {
            if events.contains(&event) {
                return false;
            }
            if events.len() >= super::INST_CALLER_HASH_THRESHOLD {
                let mut seen: FxHashSet<CallerEvent> = events.iter().copied().collect();
                let _ = seen.insert(event);
                self.subst.inst_caller_seen.insert(key, seen);
            }
        }
        events.push(event);
        true
    }

    /// Drops any instantiation list containing a `CallerEvent::Inst` link to
    /// an instantiation that has no list, repeating to a fixed point so the
    /// invariant "every link target has a list" holds (WP-4999).
    pub(super) fn drop_dangling_inst_links(
        map: &mut FxHashMap<(DeclId, InstReach), Vec<CallerEvent>>,
        seen: &mut FxHashMap<(DeclId, InstReach), FxHashSet<CallerEvent>>,
    ) {
        loop {
            let dead: Vec<(DeclId, InstReach)> = map
                .iter()
                .filter_map(|(&k, events)| {
                    events
                        .iter()
                        .any(
                            |e| matches!(*e, CallerEvent::Inst(e, r) if !map.contains_key(&(e, r))),
                        )
                        .then_some(k)
                })
                .collect();
            if dead.is_empty() {
                break;
            }
            for k in dead {
                map.remove(&k);
                seen.remove(&k);
            }
        }
    }

    /// Every instantiation's caller events, sorted by `(entity, reach)`,
    /// for carriage (§18.10.1, WP-4987).
    pub fn sorted_inst_caller_events(&self) -> Vec<((DeclId, InstReach), Vec<CallerEvent>)> {
        let mut out: Vec<_> =
            self.subst.inst_caller_events.iter().map(|(&k, v)| (k, v.clone())).collect();
        out.sort_unstable_by_key(|&(k, _)| k);
        out
    }

    /// Increments the measurement counter of written rows created while a
    /// declared performer was open in the same home.
    #[inline]
    pub fn note_written_row_under_declared_performer(&mut self) {
        if self.subst_keys_on() {
            self.subst.written_rows_under_declared_performer =
                self.subst.written_rows_under_declared_performer.saturating_add(1);
        }
    }

    /// Count of written rows created while a declared performer was open in
    /// the same home.
    #[inline]
    pub fn written_rows_under_declared_performer(&self) -> u64 {
        self.subst.written_rows_under_declared_performer
    }

    /// Marks key `key` (any kind; WP-4981) as `PLACE_INCOMPLETE` with
    /// `reason` (§18.14.12, WP-4790), keeping the strongest severity
    /// (`Unplaced < Unswept* < UnrecordedSelection < ConstEval < DeductionGuide <
    /// ClassDefinition`)
    /// so an exemption never hides a stronger reason.
    ///
    /// The first reason that is not exempt (a bare `place=unplaced`) also
    /// charges the key's account by one, once per key (WP-5838): a reader of
    /// the account alone then sees that a place is missing. The mark is never
    /// taken back, and neither is the charge: a place linked at another site
    /// does not say where the lost one was.
    pub fn note_place_incomplete(&mut self, key: SubstKeyId, reason: PlaceIncomplete) {
        if !self.subst_keys_on() {
            return;
        }
        if key.index() >= self.subst.keys.len() {
            return;
        }
        let was_charged = self.subst.place_charged(key);
        self.subst.note_place_incomplete(key, reason);
        if !was_charged && self.subst.place_charged(key) {
            self.charge_committed_key(key);
        }
    }

    /// Loader-only: gives key `key`, committed from a module image with the
    /// account the image stores, the mark the image stores for it. That
    /// account already holds the charge of a bare missing place, so nothing
    /// is added, unless it is zero but for the key's skipped places (an
    /// unknown reason byte, which fails closed to
    /// [`PlaceIncomplete::Unplaced`]).
    pub fn restore_place_incomplete(&mut self, key: SubstKeyId, reason: PlaceIncomplete) {
        if !self.subst_keys_on() || key.index() >= self.subst.keys.len() {
            return;
        }
        self.subst.note_place_incomplete(key, reason);
        if self.subst.place_charged(key) && self.subst_lookup_account(key) == Some(0) {
            self.charge_committed_key(key);
        }
    }

    /// Marks every committed key that has neither a place nor a reason
    /// [`PlaceIncomplete::Unplaced`] (§18.14.12, WP-5838), at the end of the
    /// unit, when no key can get a place any more. Nothing when a prefix or a
    /// module unit left its keys unrecorded.
    pub fn mark_keys_without_a_place(&mut self) {
        if !self.subst_keys_on() || !self.subst_keys_complete() {
            return;
        }
        for i in 0..self.subst.keys.len() {
            let id = SubstKeyId::from_index(i);
            if !self.subst.places_by_attempt.contains_key(&id)
                && !self.subst.key_place_incomplete.contains_key(&id)
            {
                self.note_place_incomplete(id, PlaceIncomplete::Unplaced);
            }
        }
    }

    /// The `PLACE_INCOMPLETE` reason for `key`, if any (§18.14.12).
    ///
    /// Combines explicit per-key flags (`Unplaced`, `Unswept*`, `ConstEval`,
    /// `DeductionGuide`, or carried `UnrecordedSelection`) with the derived
    /// `UnrecordedSelection` check (a key whose linked places are all rows
    /// that record no selected function is flagged `UnrecordedSelection`,
    /// whereas linking any outcome-recording row clears `UnrecordedSelection`).
    /// The derived check is the attempt kinds' (`Deduction`, `PartialMatch`)
    /// only: another kind's places name where it was substituted, not a
    /// selection (WP-4981).
    #[inline]
    pub fn subst_place_incomplete(&self, key: SubstKeyId) -> Option<PlaceIncomplete> {
        let explicit = self.subst.key_place_incomplete.get(&key).copied();
        let places = self.subst_attempt_places(key);
        if places.is_empty()
            || !self.subst.keys.get(key.index()).is_some_and(|k| k.kind.is_selection_attempt())
        {
            return explicit;
        }
        if places.iter().any(|&p| self.place_records_selection(p)) {
            if explicit == Some(PlaceIncomplete::UnrecordedSelection) { None } else { explicit }
        } else {
            let derived = PlaceIncomplete::UnrecordedSelection;
            Some(match explicit {
                Some(e) if e < derived => e,
                _ => derived,
            })
        }
    }

    /// True when `key` carries `PLACE_INCOMPLETE` (§18.14.12).
    #[inline]
    pub fn is_subst_place_incomplete(&self, key: SubstKeyId) -> bool {
        self.subst_place_incomplete(key).is_some()
    }

    /// All `(SubstKeyId, PlaceIncomplete)` flags sorted by key id for
    /// deterministic serialization.
    pub fn sorted_place_incomplete(&self) -> Vec<(SubstKeyId, PlaceIncomplete)> {
        let mut out = Vec::new();
        for idx in 0..self.subst.keys.len() {
            let kid = SubstKeyId::from_index(idx);
            if let Some(reason) = self.subst_place_incomplete(kid) {
                out.push((kid, reason));
            }
        }
        out
    }

    /// Links rejected by [`Self::link_attempt`] due to owner mismatch or
    /// stale/invalid attempt home.
    #[inline]
    pub fn rejected_attempt_links(&self) -> &[(Option<SelectionPlace>, SubstKeyId, AttemptOwner)] {
        &self.subst.rejected_attempt_links
    }

    /// Records a hand-over attempt key left unconsumed at the end of its home
    /// (verified under `KILN_VERIFY_WRITTEN_REFS=1`, §2.3 check 4).
    pub fn note_dangling_handover(&mut self, loc: Loc, key: SubstKeyId) {
        if self.subst_keys_on() {
            self.subst.dangling_handovers.push((loc, key));
        }
    }

    /// Unconsumed hand-over attempt keys left when their home ended.
    #[inline]
    pub fn dangling_handovers(&self) -> &[(Loc, SubstKeyId)] {
        &self.subst.dangling_handovers
    }

    /// Inserts `(place, key)` into both forward and reverse indices if not
    /// already present (deduplicating against the shorter side in O(1)
    /// amortized time), joining roles by `Produced | Attempt = Produced`.
    pub(super) fn insert_selection_attempt_unchecked(
        &mut self,
        place: SelectionPlace,
        key: SubstKeyId,
        role: DelegationRole,
    ) {
        if matches!(place, SelectionPlace::Subst(_)) {
            self.subst.account_epoch = self.subst.account_epoch.wrapping_add(1);
        }
        if role == DelegationRole::Produced {
            self.subst.produced_place_links.insert((place, key));
        }
        let already = match (
            self.subst.attempts_by_place.get(&place),
            self.subst.places_by_attempt.get(&key),
        ) {
            (Some(by_place), Some(by_key)) => {
                if by_place.len() <= by_key.len() {
                    by_place.as_slice().contains(&key)
                } else {
                    by_key.as_slice().contains(&place)
                }
            }
            _ => false,
        };
        if already {
            return;
        }
        self.subst
            .attempts_by_place
            .entry(place)
            .and_modify(|s| s.push_unchecked(key))
            .or_insert(SmallIds::One(key));
        self.subst
            .places_by_attempt
            .entry(key)
            .and_modify(|s| s.push_unchecked(place))
            .or_insert(SmallIds::One(place));
        if self.subst.key_place_incomplete.get(&key) == Some(&PlaceIncomplete::UnrecordedSelection)
            && self.place_records_selection(place)
        {
            self.subst.key_place_incomplete.remove(&key);
        }
    }

    /// Removes all candidate-attempt links and deduction-input provenance
    /// records attached to dropped `place`.
    pub(super) fn drop_selection_place(&mut self, place: SelectionPlace) {
        if let Some(keys) = self.subst.attempts_by_place.remove(&place) {
            for &key in keys.as_slice() {
                self.subst.produced_place_links.remove(&(place, key));
                if let std::collections::hash_map::Entry::Occupied(mut e) =
                    self.subst.places_by_attempt.entry(key)
                    && e.get_mut().remove_item(place)
                {
                    e.remove();
                }
            }
        }
        if let Some(dids) = self.subst.deduction_inputs_by_place.remove(&place) {
            for &did in dids.as_slice() {
                let rec = &mut self.subst.deduction_inputs[did.index()];
                rec.live = false;
                if let Some(k) = rec.key
                    && let std::collections::hash_map::Entry::Occupied(mut e) =
                        self.subst.deduction_inputs_by_key.entry(k)
                    && e.get_mut().remove_item(did)
                {
                    e.remove();
                }
            }
        }
    }

    /// Moves all candidate-attempt links and deduction-input provenance
    /// records from deduplicated `from` onto the surviving `to` place.
    pub(super) fn rekey_selection_place(&mut self, from: SelectionPlace, to: SelectionPlace) {
        if from == to {
            return;
        }
        if let Some(keys) = self.subst.attempts_by_place.remove(&from) {
            for &key in keys.as_slice() {
                let role = if self.subst.produced_place_links.remove(&(from, key)) {
                    DelegationRole::Produced
                } else {
                    DelegationRole::Attempt
                };
                if let std::collections::hash_map::Entry::Occupied(mut e) =
                    self.subst.places_by_attempt.entry(key)
                    && e.get_mut().remove_item(from)
                {
                    e.remove();
                }
                self.insert_selection_attempt_unchecked(to, key, role);
            }
        }
        if let Some(dids) = self.subst.deduction_inputs_by_place.remove(&from) {
            for &did in dids.as_slice() {
                let rec = self.subst.deduction_inputs[did.index()];
                if !rec.live {
                    continue;
                }
                if rec.key.is_some_and(|k| to == SelectionPlace::Subst(k))
                    || self.place_has_equal_deduction_input(to, &rec)
                {
                    self.subst.deduction_inputs[did.index()].live = false;
                    if let Some(k) = rec.key
                        && let std::collections::hash_map::Entry::Occupied(mut e) =
                            self.subst.deduction_inputs_by_key.entry(k)
                        && e.get_mut().remove_item(did)
                    {
                        e.remove();
                    }
                    continue;
                }
                self.subst.deduction_inputs[did.index()].place = to;
                self.subst
                    .deduction_inputs_by_place
                    .entry(to)
                    .and_modify(|s| s.push_unchecked(did))
                    .or_insert(SmallIds::One(did));
            }
        }
    }

    /// True if `place` already carries a live [`DeductionInput`] equal to
    /// `cand` in template, key, spec, completeness, and parameter provenance.
    fn place_has_equal_deduction_input(
        &self,
        place: SelectionPlace,
        cand: &DeductionInput,
    ) -> bool {
        let existing = self.subst_deduction_inputs_at(place);
        if existing.is_empty() {
            return false;
        }
        let cand_params = self.subst_deduction_input_params(cand);
        existing.iter().any(|&eid| {
            let e = &self.subst.deduction_inputs[eid.index()];
            e.live
                && e.template == cand.template
                && e.key == cand.key
                && e.spec == cand.spec
                && e.complete == cand.complete
                && {
                    let ep = self.subst_deduction_input_params(e);
                    ep.len() == cand_params.len()
                        && ep.iter().zip(cand_params).all(|(a, b)| {
                            a.kind == b.kind
                                && self.subst_deduction_param_operands(a)
                                    == self.subst_deduction_param_operands(b)
                        })
                }
        })
    }

    /// Records deduction-input provenance for one function template deduction
    /// attempt at `place` (§18.14.12, WP-5232). Nothing when keys are off.
    /// Deduplicates identical records already recorded at `place`.
    pub fn record_deduction_input(
        &mut self,
        place: SelectionPlace,
        template: DeclId,
        key: Option<SubstKeyId>,
        spec: Option<DeclId>,
        complete: bool,
        params: &[(DeductionParamKind, &[ExprId])],
    ) -> Option<DeductionInputId> {
        if !self.subst_keys_on() {
            return None;
        }
        if key.is_some_and(|k| place == SelectionPlace::Subst(k)) {
            return None;
        }
        // Deduplicate against records already at `place`.
        for &eid in self.subst_deduction_inputs_at(place) {
            let e = &self.subst.deduction_inputs[eid.index()];
            if e.live
                && e.template == template
                && e.key == key
                && e.spec == spec
                && e.complete == complete
            {
                let ep = self.subst_deduction_input_params(e);
                if ep.len() == params.len()
                    && ep.iter().zip(params).all(|(a, &(bk, bops))| {
                        a.kind == bk && self.subst_deduction_param_operands(a) == bops
                    })
                {
                    return Some(eid);
                }
            }
        }
        let pstart = u32::try_from(self.subst.deduction_input_params.len())
            .expect("deduction-input param pool exhausted");
        let plen = u32::try_from(params.len()).expect("deduction-input param pool exhausted");
        for &(kind, ops) in params {
            let ostart = u32::try_from(self.subst.deduction_input_operands.len())
                .expect("deduction-input operand pool exhausted");
            let olen = u32::try_from(ops.len()).expect("deduction-input operand pool exhausted");
            self.subst.deduction_input_operands.extend_from_slice(ops);
            self.subst
                .deduction_input_params
                .push(DeductionParamInput { kind, operands: (ostart, olen) });
        }
        let id = DeductionInputId::from_index(self.subst.deduction_inputs.len());
        self.subst.deduction_inputs.push(DeductionInput {
            place,
            template,
            key,
            spec,
            complete,
            live: true,
            params: (pstart, plen),
        });
        self.subst
            .deduction_inputs_by_place
            .entry(place)
            .and_modify(|s| s.push_unchecked(id))
            .or_insert(SmallIds::One(id));
        if let Some(k) = key {
            self.subst
                .deduction_inputs_by_key
                .entry(k)
                .and_modify(|s| s.push_unchecked(id))
                .or_insert(SmallIds::One(id));
        }
        Some(id)
    }

    /// Deduction-input provenance records for every function template deduction
    /// attempt (failed or successful) at `place`, in O(1) (§18.14.12, WP-5232).
    #[inline]
    pub fn subst_deduction_inputs_at(&self, place: SelectionPlace) -> &[DeductionInputId] {
        self.subst.deduction_inputs_by_place.get(&place).map_or(&[], SmallIds::as_slice)
    }

    /// Deduction-input provenance records linked to committed `Deduction` key
    /// `key` across all places that tried it, in O(1) (§18.14.12, WP-5232).
    #[inline]
    pub fn subst_deduction_inputs_for_key(&self, key: SubstKeyId) -> &[DeductionInputId] {
        self.subst.deduction_inputs_by_key.get(&key).map_or(&[], SmallIds::as_slice)
    }

    /// The deduction-input provenance record for committed `Deduction` key
    /// `key` at `place`, if any (§18.14.12, WP-5232).
    pub fn subst_deduction_input_at_key(
        &self,
        place: SelectionPlace,
        key: SubstKeyId,
    ) -> Option<&DeductionInput> {
        let by_place = self.subst_deduction_inputs_at(place);
        let by_key = self.subst_deduction_inputs_for_key(key);
        if by_place.len() <= by_key.len() {
            by_place
                .iter()
                .map(|&id| &self.subst.deduction_inputs[id.index()])
                .find(|d| d.live && d.key == Some(key))
        } else {
            by_key
                .iter()
                .map(|&id| &self.subst.deduction_inputs[id.index()])
                .find(|d| d.live && d.place == place)
        }
    }

    /// The deduction-input provenance record `id` (§18.14.12, WP-5232).
    #[inline]
    pub fn subst_deduction_input(&self, id: DeductionInputId) -> &DeductionInput {
        &self.subst.deduction_inputs[id.index()]
    }

    /// Per-parameter provenance entries of `input`, in template parameter
    /// order (§18.14.12, WP-5232).
    #[inline]
    pub fn subst_deduction_input_params(&self, input: &DeductionInput) -> &[DeductionParamInput] {
        let (lo, len) = input.params;
        &self.subst.deduction_input_params[lo as usize..(lo as usize + len as usize)]
    }

    /// Operand expressions (`ExprId`s, deduplicated in argument order) from
    /// which `param` was deduced (§18.14.12, WP-5232).
    #[inline]
    pub fn subst_deduction_param_operands(&self, param: &DeductionParamInput) -> &[ExprId] {
        let (lo, len) = param.operands;
        &self.subst.deduction_input_operands[lo as usize..(lo as usize + len as usize)]
    }

    /// All live deduction-input provenance records in the table (§18.14.12,
    /// WP-5232).
    pub fn subst_deduction_inputs(
        &self,
    ) -> impl Iterator<Item = (DeductionInputId, &DeductionInput)> + '_ {
        self.subst
            .deduction_inputs
            .iter()
            .enumerate()
            .filter(|(_, d)| d.live)
            .map(|(i, d)| (DeductionInputId::from_index(i), d))
    }

    /// The keys substituted at `place`, in O(1) (§18.14.12): the
    /// `Deduction` and `PartialMatch` keys of candidates tried there
    /// (WP-4790) and the `Alias`, `DefaultArg`, `Satisfaction` and
    /// `NttpType` keys substituted or reused there (WP-4981).
    #[inline]
    pub fn subst_attempts_at(&self, place: SelectionPlace) -> &[SubstKeyId] {
        self.subst.attempts_by_place.get(&place).map_or(&[], SmallIds::as_slice)
    }

    /// Every selection place that tried, substituted or reused key `key`,
    /// of any kind, in O(1) (§18.14.12, WP-4790, WP-4981).
    #[inline]
    pub fn subst_attempt_places(&self, key: SubstKeyId) -> &[SelectionPlace] {
        self.subst.places_by_attempt.get(&key).map_or(&[], SmallIds::as_slice)
    }

    /// The [`DelegationRole`] of the `(place, key)` attachment, or `None` if
    /// `key` is not linked to `place` (§18.14.12, WP-5479).
    #[inline]
    #[must_use]
    pub fn subst_place_attempt_role(
        &self,
        place: SelectionPlace,
        key: SubstKeyId,
    ) -> Option<DelegationRole> {
        if !self.subst_attempts_at(place).contains(&key) {
            return None;
        }
        Some(if self.subst.produced_place_links.contains(&(place, key)) {
            DelegationRole::Produced
        } else {
            DelegationRole::Attempt
        })
    }

    /// The `(key, role)` attachments recorded at `place` (§18.14.12, WP-5479).
    pub fn subst_attempts_at_with_roles(
        &self,
        place: SelectionPlace,
    ) -> impl Iterator<Item = (SubstKeyId, DelegationRole)> + '_ {
        self.subst_attempts_at(place).iter().map(move |&key| {
            let role = if self.subst.produced_place_links.contains(&(place, key)) {
                DelegationRole::Produced
            } else {
                DelegationRole::Attempt
            };
            (key, role)
        })
    }

    /// The `(place, role)` attachments recorded for `key` (§18.14.12, WP-5479).
    pub fn subst_attempt_places_with_roles(
        &self,
        key: SubstKeyId,
    ) -> impl Iterator<Item = (SelectionPlace, DelegationRole)> + '_ {
        self.subst_attempt_places(key).iter().map(move |&place| {
            let role = if self.subst.produced_place_links.contains(&(place, key)) {
                DelegationRole::Produced
            } else {
                DelegationRole::Attempt
            };
            (place, role)
        })
    }

    /// Every `(SelectionPlace, SubstKeyId)` link in the table (unordered;
    /// §18.14.12, WP-4790).
    pub fn selection_attempt_links(
        &self,
    ) -> impl Iterator<Item = (SelectionPlace, SubstKeyId)> + '_ {
        self.subst
            .attempts_by_place
            .iter()
            .flat_map(|(&place, keys)| keys.as_slice().iter().map(move |&key| (place, key)))
    }

    /// Every `(SelectionPlace, SubstKeyId, DelegationRole)` link in the table
    /// (unordered; §18.14.12, WP-5479).
    pub fn selection_attempt_links_with_roles(
        &self,
    ) -> impl Iterator<Item = (SelectionPlace, SubstKeyId, DelegationRole)> + '_ {
        self.selection_attempt_links().map(|(place, key)| {
            let role = if self.subst.produced_place_links.contains(&(place, key)) {
                DelegationRole::Produced
            } else {
                DelegationRole::Attempt
            };
            (place, key, role)
        })
    }

    /// All `(SelectionPlace, SubstKeyId, DelegationRole)` links, sorted by
    /// `(place, key)` for deterministic serialization (§18.14.12, WP-5479).
    pub fn sorted_selection_attempt_links_with_roles(
        &self,
    ) -> Vec<(SelectionPlace, SubstKeyId, DelegationRole)> {
        let mut links: Vec<_> = self.selection_attempt_links_with_roles().collect();
        links.sort_unstable_by_key(|&(place, key, _)| (place, key));
        links
    }

    /// True when `place` is in bounds and refers to a live entry/row/key.
    pub fn is_selection_place_live(&self, place: SelectionPlace) -> bool {
        match place {
            SelectionPlace::Written(id) => id.index() < self.entries.len(),
            SelectionPlace::Spec(id) => {
                self.specs.get(id.index()).is_some_and(|r| r.flags & SPEC_DEAD == 0)
            }
            SelectionPlace::TokenLess(id) => {
                self.token_less.get(id.index()).is_some_and(|r| r.flags & TOKEN_LESS_DEAD == 0)
            }
            SelectionPlace::Subst(id) => id.index() < self.subst.keys.len(),
            SelectionPlace::SpecEntry { entry, .. } => entry.index() < self.entries.len(),
        }
    }

    /// All `(SelectionPlace, SubstKeyId)` links, sorted for deterministic
    /// serialization (§18.14.12, WP-4790).
    pub fn sorted_selection_attempt_links(&self) -> Vec<(SelectionPlace, SubstKeyId)> {
        let mut links: Vec<_> = self.selection_attempt_links().collect();
        links.sort_unstable();
        links
    }

    /// [`truncate`](Self::truncate)'s part (§18.14.5): a key with a row
    /// whose entry is dropped goes whole, the rows are compacted; an
    /// expanded node whose entry is dropped goes.
    /// [`truncate`](Self::truncate)'s part (§18.14.5, WP-4245 §6.4): drops
    /// regions and `outer_bound` runs whose entries were dropped, drops every
    /// key with a dropped row or whose region lost an entry (including
    /// zero-row keys), compacts parallel pools, and drops expanded nodes of
    /// dropped entries.
    #[allow(
        clippy::too_many_lines,
        clippy::many_single_char_names,
        reason = "compacts all parallel keyed-table pools together"
    )]
    pub(super) fn truncate_subst(&mut self, m: RefMark, tl_truncated: bool) {
        let n = m.entries as usize;
        let entries_truncated = n < self.entries.len();
        if tl_truncated && !self.subst.token_less_made_by.is_empty() {
            let tl_len = self.token_less.len();
            self.truncate_made_by(None, tl_len);
        }
        // The use graph of §18.14.14 forgets what the rollback can renumber
        // or reuse: the key floor is filled in below once the dropped keys
        // are known. Marks set at the end of the unit cannot survive a
        // later rollback.
        self.note_discard_rollback(u32::MAX, m);
        if !self.subst.discard_marks.is_empty() || !self.subst.discard_more.is_empty() {
            self.subst.discard_marks.clear();
            self.subst.discard_more.clear();
            self.subst.discard_trials.clear();
        }
        let t = &mut self.subst;
        // A passed `Deduction` step of a template the rollback drops goes
        // with it (WP-5001).
        t.deduction_passed.retain(|d| d.template.index() <= m.decls);
        t.deduction_failed_regions.retain(|d| d.template.index() <= m.decls);
        t.attempts.truncate(m.decls);
        t.conserved_certified.retain(|d| d.1.index() <= m.decls);
        // A check first made after the mark is judged anew.
        t.judged_checks.retain(|_, at| *at < m.judged_checks);
        if !t.inst_caller_events.is_empty() {
            // An instantiation, attempt delegation, or linked instantiation
            // made after the mark is gone: its declaration ids are reused
            // (WP-4987, WP-4999).
            let live = |d: DeclId| d.index() <= m.decls;
            t.inst_caller_events.retain(|&(entity, _), events| {
                live(entity)
                    && events.iter().all(|e| match e {
                        CallerEvent::Edge(d) => live(d.template) && d.parameter().is_none_or(live),
                        CallerEvent::Miss => true,
                        CallerEvent::Inst(e, _) => live(*e),
                    })
            });
            t.inst_caller_seen.retain(|k, _| t.inst_caller_events.contains_key(k));
            Self::drop_dangling_inst_links(&mut t.inst_caller_events, &mut t.inst_caller_seen);
        }
        if t.keys.is_empty()
            && t.expanded_nodes.is_empty()
            && t.regions.is_empty()
            && t.outer_bound.is_empty()
            && t.attempts_by_place.is_empty()
            && t.deduction_inputs.is_empty()
        {
            return;
        }
        // Track declarations whose region lost an entry or was dropped.
        let mut dropped_regions: HashSet<DeclId> = HashSet::new();
        if !t.regions.is_empty() {
            let mut any_dropped = false;
            for (&d, &(lo, len)) in &t.regions {
                let spans = &t.region_spans[lo as usize..lo as usize + len as usize];
                if spans.iter().any(|s| s.hi as usize > n || (s.lo as usize > n)) {
                    dropped_regions.insert(d);
                    any_dropped = true;
                }
            }
            if any_dropped {
                let mut new_spans = Vec::with_capacity(t.region_spans.len());
                let mut new_regions = HashMap::with_capacity(t.regions.len());
                for (&d, &(lo, len)) in &t.regions {
                    if dropped_regions.contains(&d) {
                        continue;
                    }
                    let start = new_spans.len() as u32;
                    new_spans.extend_from_slice(
                        &t.region_spans[lo as usize..lo as usize + len as usize],
                    );
                    new_regions.insert(d, (start, len));
                }
                t.regions = new_regions;
                t.region_spans = new_spans;
            }
        }
        if !t.outer_bound.is_empty() {
            let any_ob_dropped = t.outer_bound.values().any(|&(lo, len)| {
                t.outer_bound_entries[lo as usize..lo as usize + len as usize]
                    .iter()
                    .any(|e| e.entry.index() >= n)
            });
            if any_ob_dropped {
                let mut new_entries = Vec::with_capacity(t.outer_bound_entries.len());
                let mut new_ob = HashMap::with_capacity(t.outer_bound.len());
                for (&d, &(lo, len)) in &t.outer_bound {
                    let slice = &t.outer_bound_entries[lo as usize..lo as usize + len as usize];
                    if slice.iter().any(|e| e.entry.index() >= n) {
                        continue;
                    }
                    let start = new_entries.len() as u32;
                    new_entries.extend_from_slice(slice);
                    new_ob.insert(d, (start, len));
                }
                t.outer_bound = new_ob;
                t.outer_bound_entries = new_entries;
            }
        }
        // (The pending scratch is dropped with the entries, by `truncate`.)
        let key_gone = |i: usize, k: &SubstKey, t: &super::SubstTable| {
            let id = SubstKeyId::from_index(i);
            let lo = k.rows.0 as usize;
            if t.rows[lo..lo + k.rows.1 as usize].iter().any(|r| r.entry.index() >= n) {
                return true;
            }
            if t.key_failures.get(&id).and_then(|f| f.entry).is_some_and(|e| e.index() >= n) {
                return true;
            }
            let rdecl = t.key_region_decl.get(&id).copied().unwrap_or(k.template);
            if dropped_regions.contains(&rdecl) || dropped_regions.contains(&k.template) {
                return true;
            }
            if let Some(&(nr_lo, nr_len)) = t.key_not_reached_spans.get(&id)
                && t.key_not_reached[nr_lo as usize..(nr_lo + nr_len) as usize]
                    .iter()
                    .any(|e| e.index() >= n)
            {
                return true;
            }
            if let Some(&(rs_lo, rs_len)) = t.key_reach_short_spans.get(&id)
                && t.key_reach_short[rs_lo as usize..(rs_lo + rs_len) as usize]
                    .iter()
                    .any(|e| e.index() >= n)
            {
                return true;
            }
            if let Some(r) = t.key_skips.get(&id)
                && t.skipped_names[r.lo as usize..(r.lo + r.len) as usize]
                    .iter()
                    .any(|s| s.entry.is_some_and(|e| e.index() >= n))
            {
                return true;
            }
            false
        };
        let mut key_remap: Option<Vec<Option<SubstKeyId>>> = None;
        if (0..t.keys.len()).any(|i| key_gone(i, &t.keys[i], t)) {
            let gone: Vec<_> = t.keys.iter().enumerate().map(|(i, k)| key_gone(i, k, t)).collect();
            let floor = gone.iter().position(|&g| g).map_or(u32::MAX, |i| i as u32);
            if let Some((k, _)) = &mut t.discard_rollback {
                *k = (*k).min(floor);
            }
            let mut remap = vec![None; t.keys.len()];
            let mut keys = Vec::with_capacity(t.keys.len());
            let mut rows = Vec::with_capacity(t.rows.len());
            let mut spans = Vec::with_capacity(t.root_spans.len());
            let mut slots = Vec::with_capacity(t.root_slots.len());
            let mut dspans = Vec::with_capacity(t.delegation_spans.len());
            let mut delegs = Vec::with_capacity(t.delegations.len());
            let mut droles = Vec::with_capacity(t.delegation_roles.len());
            let mut key_region_decl = HashMap::new();
            let mut key_spelling = FxHashMap::default();
            let mut key_foreign = HashMap::new();
            let mut key_misses = HashMap::new();
            let mut key_failures = HashMap::new();
            let mut key_diverged = HashSet::new();
            let mut key_after_failure = HashMap::new();
            let mut key_not_reached_spans = HashMap::new();
            let mut key_not_reached = Vec::new();
            let mut key_reach_short_spans = HashMap::new();
            let mut key_reach_short = Vec::new();
            let mut key_skips = FxHashMap::default();
            let mut skipped_names = Vec::new();
            let mut skip_stops = Vec::new();
            let mut key_exempt = FxHashMap::default();
            let mut key_place_incomplete = FxHashMap::default();
            let mut lost_waiters: Vec<(SubstIdentity, SubstKeyId)> = Vec::new();
            // Per old key, how many keys before it are kept: a spelling's
            // run start (§18.14.13) in new ids.
            let mut kept_before: Vec<u32> = Vec::with_capacity(t.keys.len());
            for i in 0..t.keys.len() {
                let k = &t.keys[i];
                kept_before.push(keys.len() as u32);
                if gone[i] {
                    continue;
                }
                let old_id = SubstKeyId::from_index(i);
                let new_id = SubstKeyId::from_index(keys.len());
                remap[i] = Some(new_id);
                let r = k.rows.0 as usize;
                let start = rows.len() as u32;
                rows.extend_from_slice(&t.rows[r..r + k.rows.1 as usize]);
                let (dlo, dlen) = t.delegation_spans[i];
                let edges = &t.delegations[dlo as usize..(dlo + dlen) as usize];
                let mut lost = 0usize;
                for d in edges {
                    if t.index.get(&d.identity()).is_some_and(|id| {
                        let child = &t.keys[id.index()];
                        gone[id.index()] && child.unaccounted().is_some()
                    }) {
                        lost += 1;
                        if k.unaccounted().is_some() {
                            lost_waiters.push((d.identity(), new_id));
                        }
                    }
                }
                let mut kept = SubstKey { rows: (start, k.rows.1), ..*k };
                add_unaccounted(&mut kept, u16::try_from(lost).unwrap_or(u16::MAX));
                keys.push(kept);
                let (lo, len) = t.root_spans[i];
                spans.push((slots.len() as u32, len));
                slots.extend_from_slice(&t.root_slots[lo as usize..(lo + len) as usize]);
                dspans.push((delegs.len() as u32, dlen));
                delegs.extend_from_slice(edges);
                droles.extend_from_slice(&t.delegation_roles[dlo as usize..(dlo + dlen) as usize]);
                if let Some(&rd) = t.key_region_decl.get(&old_id) {
                    key_region_decl.insert(new_id, rd);
                }
                if let Some(&sp) = t.key_spelling.get(&old_id) {
                    let run_start = kept_before.get(sp.run_start as usize).copied();
                    let run_start = run_start.unwrap_or(new_id.index() as u32);
                    key_spelling.insert(new_id, super::KeySpelling { run_start, ..sp });
                }
                if let Some(&f) = t.key_foreign.get(&old_id) {
                    key_foreign.insert(new_id, f);
                }
                if let Some(&ms) = t.key_misses.get(&old_id) {
                    key_misses.insert(new_id, ms);
                }
                if let Some(&f) = t.key_failures.get(&old_id) {
                    key_failures.insert(new_id, f);
                }
                if t.key_diverged.contains(&old_id) {
                    key_diverged.insert(new_id);
                }
                if let Some(&count) = t.key_after_failure.get(&old_id) {
                    key_after_failure.insert(new_id, count);
                }
                if let Some(&(nr_lo, nr_len)) = t.key_not_reached_spans.get(&old_id) {
                    let s = key_not_reached.len() as u32;
                    key_not_reached.extend_from_slice(
                        &t.key_not_reached[nr_lo as usize..(nr_lo + nr_len) as usize],
                    );
                    key_not_reached_spans.insert(new_id, (s, nr_len));
                }
                if let Some(&(rs_lo, rs_len)) = t.key_reach_short_spans.get(&old_id) {
                    let s = key_reach_short.len() as u32;
                    key_reach_short.extend_from_slice(
                        &t.key_reach_short[rs_lo as usize..(rs_lo + rs_len) as usize],
                    );
                    key_reach_short_spans.insert(new_id, (s, rs_len));
                }
                if let Some(&rec) = t.key_skips.get(&old_id) {
                    let lo = skipped_names.len() as u32;
                    skipped_names.extend_from_slice(
                        &t.skipped_names[rec.lo as usize..(rec.lo + rec.len) as usize],
                    );
                    let stop_lo = skip_stops.len() as u32;
                    let stops = rec.stop_lo as usize..rec.stop_lo as usize + usize::from(rec.stops);
                    skip_stops.extend_from_slice(&t.skip_stops[stops]);
                    key_skips.insert(new_id, super::skips::KeySkipRec { lo, stop_lo, ..rec });
                }
                if let Some(reached) = t.key_exempt.remove(&old_id) {
                    key_exempt.insert(new_id, reached);
                }
                if let Some(&pi) = t.key_place_incomplete.get(&old_id) {
                    key_place_incomplete.insert(new_id, pi);
                }
            }
            t.index = keys
                .iter()
                .enumerate()
                .map(|(i, k)| (k.identity(), SubstKeyId::from_index(i)))
                .collect();
            let mut unlinked_waiters: FxHashMap<SubstIdentity, Vec<SubstKeyId>> =
                FxHashMap::default();
            for (ident, old_callers) in std::mem::take(&mut t.unlinked_waiters) {
                let mapped: Vec<SubstKeyId> =
                    old_callers.into_iter().filter_map(|old_id| remap[old_id.index()]).collect();
                if !mapped.is_empty() {
                    unlinked_waiters.insert(ident, mapped);
                }
            }
            for (ident, caller) in lost_waiters {
                unlinked_waiters.entry(ident).or_default().push(caller);
            }
            t.unlinked_waiters = unlinked_waiters;
            // Key ids were remapped and kept callers may have been charged:
            // a memoized certification verdict is stale.
            t.account_epoch = t.account_epoch.wrapping_add(1);
            t.keys = keys;
            t.rows = rows;
            t.root_spans = spans;
            t.root_slots = slots;
            t.delegation_spans = dspans;
            t.delegations = delegs;
            t.delegation_roles = droles;
            t.key_region_decl = key_region_decl;
            t.key_spelling = key_spelling;
            t.key_foreign = key_foreign;
            t.key_misses = key_misses;
            t.key_failures = key_failures;
            t.key_diverged = key_diverged;
            t.key_after_failure = key_after_failure;
            t.key_not_reached_spans = key_not_reached_spans;
            t.key_not_reached = key_not_reached;
            t.key_reach_short_spans = key_reach_short_spans;
            t.key_reach_short = key_reach_short;
            t.key_skips = key_skips;
            t.skipped_names = skipped_names;
            t.skip_stops = skip_stops;
            t.key_exempt = key_exempt;
            t.key_place_incomplete = key_place_incomplete;
            t.attempt_keys = u32::try_from(
                t.keys
                    .iter()
                    .filter(|k| matches!(k.outcome, SubstOutcome::Failed | SubstOutcome::Rejected))
                    .count(),
            )
            .unwrap_or(u32::MAX);
            key_remap = Some(remap);
        }
        // No key is committed inside a tentative parse that is then rolled
        // back past its template.
        debug_assert!(t.keys.iter().all(|k| k.template.index() <= m.decls));
        let nodes = &self.spec_nodes;
        t.expanded_nodes.retain(|x| nodes.get(x).is_some_and(|id| id.index() < n));
        t.pattern_heads.retain(|x, _| match *x {
            PatternNode::DeclType(d) => t.decl_type_nodes.get(&d).is_some_and(|id| id.index() < n),
            PatternNode::ExprType(e) => t.expr_type_nodes.get(&e).is_some_and(|id| id.index() < n),
            PatternNode::ExprRow(e) => t.expr_row_nodes.get(&e).is_some_and(|id| id.index() < n),
            _ => nodes.get(x).is_some_and(|id| id.index() < n),
        });
        if !self.subst.attempts_by_place.is_empty()
            && (key_remap.is_some() || entries_truncated || tl_truncated)
        {
            let old_by_place = std::mem::take(&mut self.subst.attempts_by_place);
            let old_produced = std::mem::take(&mut self.subst.produced_place_links);
            self.subst.places_by_attempt.clear();
            for (old_place, old_keys) in old_by_place {
                let new_place = match old_place {
                    SelectionPlace::Written(id) => (id.index() < n).then_some(old_place),
                    SelectionPlace::Spec(id) => self
                        .specs
                        .get(id.index())
                        .is_some_and(|r| r.flags & SPEC_DEAD == 0 && r.entry.index() < n)
                        .then_some(old_place),
                    SelectionPlace::TokenLess(id) => self
                        .token_less
                        .get(id.index())
                        .is_some_and(|r| r.flags & TOKEN_LESS_DEAD == 0)
                        .then_some(old_place),
                    SelectionPlace::Subst(old_k) => match key_remap.as_deref() {
                        Some(map) => {
                            map.get(old_k.index()).copied().flatten().map(SelectionPlace::Subst)
                        }
                        None => (old_k.index() < self.subst.keys.len()).then_some(old_place),
                    },
                    SelectionPlace::SpecEntry { entry, .. } => {
                        (entry.index() < n).then_some(old_place)
                    }
                };
                let Some(place) = new_place else { continue };
                for &old_key in old_keys.as_slice() {
                    let new_key = match key_remap.as_deref() {
                        Some(map) => map.get(old_key.index()).copied().flatten(),
                        None => (old_key.index() < self.subst.keys.len()).then_some(old_key),
                    };
                    if let Some(key) = new_key
                        && place != SelectionPlace::Subst(key)
                    {
                        let role = if old_produced.contains(&(old_place, old_key)) {
                            DelegationRole::Produced
                        } else {
                            DelegationRole::Attempt
                        };
                        self.insert_selection_attempt_unchecked(place, key, role);
                    }
                }
            }
        }
        if !self.subst.fn_sig_keys.is_empty()
            && (key_remap.is_some() || self.subst.fn_sig_keys.keys().any(|d| d.index() > m.decls))
        {
            let old_fn_sig = std::mem::take(&mut self.subst.fn_sig_keys);
            for (spec, old_keys) in old_fn_sig {
                if spec.index() > m.decls {
                    continue;
                }
                let mut kept = Vec::with_capacity(old_keys.len());
                for old_k in old_keys {
                    let new_k = match key_remap.as_deref() {
                        Some(map) => map.get(old_k.index()).copied().flatten(),
                        None => (old_k.index() < self.subst.keys.len()).then_some(old_k),
                    };
                    if let Some(k) = new_k
                        && !kept.contains(&k)
                    {
                        kept.push(k);
                    }
                }
                if !kept.is_empty() {
                    self.subst.fn_sig_keys.insert(spec, kept);
                }
            }
        }
        if !self.subst.deduction_inputs.is_empty()
            && (key_remap.is_some()
                || entries_truncated
                || tl_truncated
                || self.subst.deduction_inputs.iter().any(|d| {
                    d.live
                        && (d.template.index() > m.decls
                            || d.spec.is_some_and(|s| s.index() > m.decls))
                }))
        {
            let old_inputs = std::mem::take(&mut self.subst.deduction_inputs);
            let old_params = std::mem::take(&mut self.subst.deduction_input_params);
            let old_operands = std::mem::take(&mut self.subst.deduction_input_operands);
            self.subst.deduction_inputs_by_place.clear();
            self.subst.deduction_inputs_by_key.clear();
            for d in old_inputs {
                if !d.live
                    || d.template.index() > m.decls
                    || d.spec.is_some_and(|s| s.index() > m.decls)
                {
                    continue;
                }
                let new_place = match d.place {
                    SelectionPlace::Written(id) => (id.index() < n).then_some(d.place),
                    SelectionPlace::Spec(id) => self
                        .specs
                        .get(id.index())
                        .is_some_and(|r| r.flags & SPEC_DEAD == 0 && r.entry.index() < n)
                        .then_some(d.place),
                    SelectionPlace::TokenLess(id) => self
                        .token_less
                        .get(id.index())
                        .is_some_and(|r| r.flags & TOKEN_LESS_DEAD == 0)
                        .then_some(d.place),
                    SelectionPlace::Subst(old_k) => match key_remap.as_deref() {
                        Some(map) => {
                            map.get(old_k.index()).copied().flatten().map(SelectionPlace::Subst)
                        }
                        None => (old_k.index() < self.subst.keys.len()).then_some(d.place),
                    },
                    SelectionPlace::SpecEntry { spec, entry } => {
                        (entry.index() < n && spec.index() <= m.decls).then_some(d.place)
                    }
                };
                let Some(place) = new_place else { continue };
                let new_key = match d.key {
                    None => None,
                    Some(old_k) => {
                        let mapped = match key_remap.as_deref() {
                            Some(map) => map.get(old_k.index()).copied().flatten(),
                            None => (old_k.index() < self.subst.keys.len()).then_some(old_k),
                        };
                        let Some(k) = mapped else { continue };
                        if place == SelectionPlace::Subst(k) {
                            continue;
                        }
                        Some(k)
                    }
                };
                let pstart = self.subst.deduction_input_params.len() as u32;
                let (param_lo, param_len) = d.params;
                for p in &old_params[param_lo as usize..(param_lo as usize + param_len as usize)] {
                    let ostart = self.subst.deduction_input_operands.len() as u32;
                    let (op_lo, op_len) = p.operands;
                    self.subst.deduction_input_operands.extend_from_slice(
                        &old_operands[op_lo as usize..(op_lo as usize + op_len as usize)],
                    );
                    self.subst
                        .deduction_input_params
                        .push(DeductionParamInput { kind: p.kind, operands: (ostart, op_len) });
                }
                let id = DeductionInputId::from_index(self.subst.deduction_inputs.len());
                self.subst.deduction_inputs.push(DeductionInput {
                    place,
                    template: d.template,
                    key: new_key,
                    spec: d.spec,
                    complete: d.complete,
                    live: true,
                    params: (pstart, param_len),
                });
                self.subst
                    .deduction_inputs_by_place
                    .entry(place)
                    .and_modify(|s| s.push_unchecked(id))
                    .or_insert(SmallIds::One(id));
                if let Some(k) = new_key {
                    self.subst
                        .deduction_inputs_by_key
                        .entry(k)
                        .and_modify(|s| s.push_unchecked(id))
                        .or_insert(SmallIds::One(id));
                }
            }
        }
        if let Some(map) = key_remap.as_deref() {
            let tl_len = self.token_less.len();
            self.truncate_made_by(Some(map), tl_len);
        }
    }

    /// The bytes (live, reserved) of the region tables (§18.14, WP-4245).
    pub fn regions_mem(&self) -> (u64, u64) {
        let t = &self.subst;
        let reg = (size_of::<(DeclId, (u32, u16))>() as u64) * 2;
        let rspan = size_of::<RegionSpan>() as u64;
        (
            t.regions.len() as u64 * reg + t.region_spans.len() as u64 * rspan,
            t.regions.capacity() as u64 * reg + t.region_spans.capacity() as u64 * rspan,
        )
    }

    /// The bytes (live, reserved) of the keyed table (§18.14.7): keys,
    /// rows, the identity index, delegations, outer-bound records, account
    /// metadata, the expanded nodes and the pending overload sets (a hash
    /// slot counted twice its element, as in
    /// [`provenance_mem`](Self::provenance_mem)).
    #[allow(clippy::too_many_lines, reason = "accounts for every field of SubstTable")]
    pub fn subst_mem(&self) -> (u64, u64) {
        let t = &self.subst;
        let key = size_of::<SubstKey>() as u64;
        let row = size_of::<SubstRef>() as u64;
        let slot = (size_of::<(SubstIdentity, SubstKeyId)>() as u64) * 2;
        let node = (size_of::<PatternNode>() as u64) * 2;
        let pend = (size_of::<(ExprId, (WrittenRefId, super::ScopeRef))>() as u64) * 2;
        let dspan = size_of::<(u32, u32)>() as u64;
        let deleg = size_of::<SubstDelegation>() as u64;
        let drole = size_of::<DelegationRole>() as u64;
        let ob = (size_of::<(DeclId, (u32, u32))>() as u64) * 2;
        let obe = size_of::<OuterBoundEntry>() as u64;
        let kdecl = (size_of::<(SubstKeyId, DeclId)>() as u64) * 2;
        let kspelling = (size_of::<(SubstKeyId, super::KeySpelling)>() as u64) * 2;
        let ku16 = (size_of::<(SubstKeyId, u16)>() as u64) * 2;
        let kspan = (size_of::<(SubstKeyId, (u32, u32))>() as u64) * 2;
        let wid = size_of::<WrittenRefId>() as u64;
        let kfail = (size_of::<(SubstKeyId, SubstFail)>() as u64) * 2;
        let kafter = (size_of::<(SubstKeyId, u32)>() as u64) * 2;
        let kdiverged = (size_of::<SubstKeyId>() as u64) * 2;
        let kskips = (size_of::<(SubstKeyId, super::skips::KeySkipRec)>() as u64) * 2;
        let skipped = size_of::<super::SkippedName>() as u64;
        let stop = size_of::<super::SkipStop>() as u64;
        let exempt_slot = (size_of::<(SubstKeyId, Box<[super::ExemptReach]>)>() as u64) * 2;
        let exempt_heap = t.key_exempt.values().map(|r| size_of_val(&**r) as u64).sum::<u64>();
        let exempt_live = t.key_exempt.len() as u64 * exempt_slot + exempt_heap;
        let by_place_slot = (size_of::<(SelectionPlace, SmallIds<SubstKeyId>)>() as u64) * 2;
        let by_attempt_slot = (size_of::<(SubstKeyId, SmallIds<SelectionPlace>)>() as u64) * 2;
        let prod_place_slot = (size_of::<(SelectionPlace, SubstKeyId)>() as u64) * 2;
        let kpi_slot = (size_of::<(SubstKeyId, PlaceIncomplete)>() as u64) * 2;
        let decl_node_slot = (size_of::<(DeclId, WrittenRefId)>() as u64) * 2;
        let expr_node_slot = (size_of::<(ExprId, WrittenRefId)>() as u64) * 2;
        let waiter_slot = (size_of::<(SubstIdentity, Vec<SubstKeyId>)>() as u64) * 2;
        let (waiter_vec_live, waiter_vec_res) =
            t.unlinked_waiters.values().fold((0u64, 0u64), |(l, r), v| {
                (
                    l + v.len() as u64 * size_of::<SubstKeyId>() as u64,
                    r + v.capacity() as u64 * size_of::<SubstKeyId>() as u64,
                )
            });
        let (place_many_live, place_many_res) =
            t.attempts_by_place.values().fold((0u64, 0u64), |(l, r), s| match s {
                SmallIds::One(_) => (l, r),
                SmallIds::Many(v) => (
                    l + v.len() as u64 * size_of::<SubstKeyId>() as u64,
                    r + v.capacity() as u64 * size_of::<SubstKeyId>() as u64,
                ),
            });
        let trivial_slot = (size_of::<((DeclId, ArgListId), u32)>() as u64) * 2;
        let (attempt_many_live, attempt_many_res) =
            t.places_by_attempt.values().fold((0u64, 0u64), |(l, r), s| match s {
                SmallIds::One(_) => (l, r),
                SmallIds::Many(v) => (
                    l + v.len() as u64 * size_of::<SelectionPlace>() as u64,
                    r + v.capacity() as u64 * size_of::<SelectionPlace>() as u64,
                ),
            });
        let (rlive, rres) = self.regions_mem();
        let (caller_live, caller_res) = self.inst_caller_events_mem();
        let (fn_sig_live, fn_sig_res) = self.fn_sig_keys_mem();
        let (ded_live, ded_res) = self.deduction_inputs_mem();
        let live = t.keys.len() as u64 * key
            + t.rows.len() as u64 * row
            + t.index.len() as u64 * slot
            + t.expanded_nodes.len() as u64 * node
            + t.pending.len() as u64 * pend
            + t.delegation_spans.len() as u64 * dspan
            + t.delegations.len() as u64 * deleg
            + t.delegation_roles.len() as u64 * drole
            + t.outer_bound.len() as u64 * ob
            + t.outer_bound_entries.len() as u64 * obe
            + t.key_region_decl.len() as u64 * kdecl
            + t.judged_checks.len() as u64 * trivial_slot
            + t.key_spelling.len() as u64 * kspelling
            + t.key_foreign.len() as u64 * ku16
            + t.key_misses.len() as u64 * ku16
            + t.key_not_reached_spans.len() as u64 * kspan
            + t.key_not_reached.len() as u64 * wid
            + t.key_reach_short_spans.len() as u64 * kspan
            + t.key_reach_short.len() as u64 * wid
            + t.key_failures.len() as u64 * kfail
            + t.key_after_failure.len() as u64 * kafter
            + t.key_diverged.len() as u64 * kdiverged
            + t.key_skips.len() as u64 * kskips
            + t.skipped_names.len() as u64 * skipped
            + t.skip_stops.len() as u64 * stop
            + exempt_live
            + t.deduction_passed.len() as u64 * deleg * 2
            + t.deduction_failed_regions.len() as u64 * deleg * 2
            + t.attempts_by_place.len() as u64 * by_place_slot
            + t.places_by_attempt.len() as u64 * by_attempt_slot
            + t.produced_place_links.len() as u64 * prod_place_slot
            + t.key_place_incomplete.len() as u64 * kpi_slot
            + t.decl_type_nodes.len() as u64 * decl_node_slot
            + (t.expr_type_nodes.len() + t.expr_row_nodes.len()) as u64 * expr_node_slot
            + t.unlinked_waiters.len() as u64 * waiter_slot
            + waiter_vec_live
            + place_many_live
            + attempt_many_live
            + caller_live
            + fn_sig_live
            + ded_live
            + rlive;
        let reserved = t.keys.capacity() as u64 * key
            + t.rows.capacity() as u64 * row
            + t.index.capacity() as u64 * slot
            + t.expanded_nodes.capacity() as u64 * node
            + t.pending.capacity() as u64 * pend
            + t.delegation_spans.capacity() as u64 * dspan
            + t.delegations.capacity() as u64 * deleg
            + t.delegation_roles.capacity() as u64 * drole
            + t.outer_bound.capacity() as u64 * ob
            + t.outer_bound_entries.capacity() as u64 * obe
            + t.key_region_decl.capacity() as u64 * kdecl
            + t.judged_checks.capacity() as u64 * trivial_slot
            + t.key_spelling.capacity() as u64 * kspelling
            + t.key_foreign.capacity() as u64 * ku16
            + t.key_misses.capacity() as u64 * ku16
            + t.key_not_reached_spans.capacity() as u64 * kspan
            + t.key_not_reached.capacity() as u64 * wid
            + t.key_reach_short_spans.capacity() as u64 * kspan
            + t.key_reach_short.capacity() as u64 * wid
            + t.key_failures.capacity() as u64 * kfail
            + t.key_after_failure.capacity() as u64 * kafter
            + t.key_diverged.capacity() as u64 * kdiverged
            + t.key_skips.capacity() as u64 * kskips
            + t.skipped_names.capacity() as u64 * skipped
            + t.skip_stops.capacity() as u64 * stop
            + t.key_exempt.capacity() as u64 * exempt_slot
            + exempt_heap
            + t.deduction_passed.capacity() as u64 * deleg * 2
            + t.deduction_failed_regions.capacity() as u64 * deleg * 2
            + t.attempts_by_place.capacity() as u64 * by_place_slot
            + t.places_by_attempt.capacity() as u64 * by_attempt_slot
            + t.produced_place_links.capacity() as u64 * prod_place_slot
            + t.key_place_incomplete.capacity() as u64 * kpi_slot
            + t.decl_type_nodes.capacity() as u64 * decl_node_slot
            + (t.expr_type_nodes.capacity() + t.expr_row_nodes.capacity()) as u64 * expr_node_slot
            + t.unlinked_waiters.capacity() as u64 * waiter_slot
            + waiter_vec_res
            + place_many_res
            + attempt_many_res
            + caller_res
            + fn_sig_res
            + ded_res
            + rres;
        (live, reserved)
    }

    /// Live and reserved bytes of the deduction-input provenance pools and
    /// indices (WP-5232).
    fn deduction_inputs_mem(&self) -> (u64, u64) {
        let t = &self.subst;
        let inp = size_of::<DeductionInput>() as u64;
        let param = size_of::<DeductionParamInput>() as u64;
        let op = size_of::<ExprId>() as u64;
        let place_slot = (size_of::<(SelectionPlace, SmallIds<DeductionInputId>)>() as u64) * 2;
        let key_slot = (size_of::<(SubstKeyId, SmallIds<DeductionInputId>)>() as u64) * 2;
        let did = size_of::<DeductionInputId>() as u64;
        let (place_live, place_res) =
            t.deduction_inputs_by_place.values().fold((0u64, 0u64), |(l, r), s| match s {
                SmallIds::One(_) => (l, r),
                SmallIds::Many(v) => (l + v.len() as u64 * did, r + v.capacity() as u64 * did),
            });
        let (key_live, key_res) =
            t.deduction_inputs_by_key.values().fold((0u64, 0u64), |(l, r), s| match s {
                SmallIds::One(_) => (l, r),
                SmallIds::Many(v) => (l + v.len() as u64 * did, r + v.capacity() as u64 * did),
            });
        (
            t.deduction_inputs.len() as u64 * inp
                + t.deduction_input_params.len() as u64 * param
                + t.deduction_input_operands.len() as u64 * op
                + t.deduction_inputs_by_place.len() as u64 * place_slot
                + t.deduction_inputs_by_key.len() as u64 * key_slot
                + place_live
                + key_live,
            t.deduction_inputs.capacity() as u64 * inp
                + t.deduction_input_params.capacity() as u64 * param
                + t.deduction_input_operands.capacity() as u64 * op
                + t.deduction_inputs_by_place.capacity() as u64 * place_slot
                + t.deduction_inputs_by_key.capacity() as u64 * key_slot
                + place_res
                + key_res,
        )
    }

    /// Live and reserved bytes of function specialization signature key lists
    /// (WP-5479).
    fn fn_sig_keys_mem(&self) -> (u64, u64) {
        let t = &self.subst;
        if t.fn_sig_keys.is_empty() {
            return (0, 0);
        }
        let slot = (size_of::<(DeclId, Vec<SubstKeyId>)>() + 1) as u64;
        let elem = size_of::<SubstKeyId>() as u64;
        let vec_live: u64 = t.fn_sig_keys.values().map(|v| v.len() as u64 * elem).sum();
        let vec_res: u64 = t.fn_sig_keys.values().map(|v| v.capacity() as u64 * elem).sum();
        (
            t.fn_sig_keys.len() as u64 * slot + vec_live,
            t.fn_sig_keys.capacity() as u64 * slot + vec_res,
        )
    }

    /// Live and reserved bytes of the instantiations' caller events (WP-4987).
    fn inst_caller_events_mem(&self) -> (u64, u64) {
        let t = &self.subst.inst_caller_events;
        let slot = (size_of::<((DeclId, InstReach), Vec<CallerEvent>)>() as u64) * 2;
        let event = size_of::<CallerEvent>() as u64;
        t.values().fold((t.len() as u64 * slot, t.capacity() as u64 * slot), |(l, r), v| {
            (l + v.len() as u64 * event, r + v.capacity() as u64 * event)
        })
    }

    /// The memory rows `written_refs.subst.regions` (count: region spans) and
    /// `written_refs.subst.unaccounted` (count: sum of known unaccounted
    /// counts; no bytes), only when keys are recorded (WP-4245 §5.3).
    pub fn subst_account_mem_rows(&self) -> Option<[MemRow; 2]> {
        if !self.subst_keys_on() {
            return None;
        }
        let (live, reserved) = self.regions_mem();
        let spans = self.subst.region_spans.len() as u64;
        let unacc: u64 =
            self.subst.keys.iter().filter_map(|k| k.unaccounted().map(u64::from)).sum();
        Some([
            MemRow::new("written_refs.subst.regions", spans, live, reserved),
            MemRow::new("written_refs.subst.unaccounted", unacc, 0, 0),
        ])
    }

    /// The memory row `written_refs.subst` (count: keyed rows), only when
    /// keys are recorded. Its bytes are not in the `written_refs` row.
    pub fn subst_mem_row(&self) -> Option<MemRow> {
        if !self.subst_keys_on() {
            return None;
        }
        let (live, reserved) = self.subst_mem();
        Some(MemRow::new("written_refs.subst", self.subst.rows.len() as u64, live, reserved))
    }

    /// The bytes (live, reserved) of the keys' roots (§18.14.10): the
    /// spans and the slots (the argument lists they name are the type
    /// context's).
    pub fn roots_mem(&self) -> (u64, u64) {
        let t = &self.subst;
        let span = size_of::<(u32, u32)>() as u64;
        let slot = size_of::<RootSlot>() as u64;
        (
            t.root_spans.len() as u64 * span + t.root_slots.len() as u64 * slot,
            t.root_spans.capacity() as u64 * span + t.root_slots.capacity() as u64 * slot,
        )
    }

    /// Counts completed dependent default runs withheld by the coverage policy.
    pub fn subst_withheld_defaults(&self) -> u32 {
        self.subst.withheld_defaults
    }

    /// Records one withheld dependent default run. The count is parse-local.
    pub fn note_subst_withheld_default(&mut self) {
        self.subst.withheld_defaults = self.subst.withheld_defaults.saturating_add(1);
    }

    /// Counts completed dependent runs withheld by the coverage policy across
    /// all dependent-capable kinds (`DefaultArg`, `Alias`, `NttpType`).
    pub fn subst_withheld_runs(&self) -> u32 {
        self.subst.withheld_runs
    }

    /// Records one withheld dependent run (parse-local).
    pub fn note_subst_withheld_run(&mut self) {
        if self.subst_keys_on() {
            self.subst.withheld_runs = self.subst.withheld_runs.saturating_add(1);
        }
    }

    /// Counts inert dependent keys that committed with no qualifying rows,
    /// delegations, or misses (parse-local).
    pub fn subst_inert_key_commits(&self) -> u32 {
        self.subst.inert_key_commits
    }

    /// Records one inert dependent key commit (parse-local).
    pub fn note_subst_inert_key_commit(&mut self) {
        if self.subst_keys_on() {
            self.subst.inert_key_commits = self.subst.inert_key_commits.saturating_add(1);
        }
    }

    /// Counts dependent runs that committed with `SUBST_NO_ACCOUNT` (parse-local).
    pub fn subst_dependent_no_account_commits(&self) -> u32 {
        self.subst.dependent_no_account_commits
    }

    /// Records one dependent run with no account committing (parse-local).
    pub fn note_subst_dependent_no_account_commit(&mut self) {
        if self.subst_keys_on() {
            self.subst.dependent_no_account_commits =
                self.subst.dependent_no_account_commits.saturating_add(1);
        }
    }

    /// Counts non-committing failed/aborted runs that skipped re-marking
    /// ordinary `Twin` rows as unkeyed (parse-local).
    pub fn subst_failed_run_no_remark(&self) -> u32 {
        self.subst.failed_run_no_remark
    }

    /// Records one failed/aborted run that did not re-mark ordinary `Twin` rows
    /// (parse-local).
    pub fn note_subst_failed_run_no_remark(&mut self) {
        if self.subst_keys_on() {
            self.subst.failed_run_no_remark = self.subst.failed_run_no_remark.saturating_add(1);
        }
    }

    /// Per-event-letter extent charge counts `(a)`..`(h)` (parse-local, WP-5026).
    pub fn extent_charges(&self) -> [u64; super::ExtentChargeEvent::ALL.len()] {
        self.subst.extent_charges
    }

    /// Records one extent-accounting charge for event `ev` (parse-local, WP-5026).
    pub fn note_extent_charge(&mut self, ev: super::ExtentChargeEvent) {
        if self.subst_keys_on() {
            let slot = &mut self.subst.extent_charges[ev as usize];
            *slot = slot.saturating_add(1);
        }
    }

    /// Dropped `note_extent_miss` event counts by holder kind (parse-local, WP-5093).
    pub fn extent_drop_holders(&self) -> [u64; super::ExtentDropHolder::ALL.len()] {
        self.subst.extent_drop_holders
    }

    /// Dropped `note_extent_miss` event counts by declaration kind (parse-local, WP-5093).
    pub fn extent_drop_decls(&self) -> [u64; super::ExtentDropDeclKind::ALL.len()] {
        self.subst.extent_drop_decls
    }

    /// Records one dropped `note_extent_miss` event by holder kind and
    /// declaration kind (parse-local, WP-5093).
    #[inline]
    pub fn note_extent_drop(
        &mut self,
        holder: super::ExtentDropHolder,
        decl: super::ExtentDropDeclKind,
    ) {
        if self.subst_keys_on() {
            let h = &mut self.subst.extent_drop_holders[holder as usize];
            *h = h.saturating_add(1);
            let d = &mut self.subst.extent_drop_decls[decl as usize];
            *d = d.saturating_add(1);
        }
    }

    /// Count of debug-only row-funnel naming audit misses (parse-local, WP-5093).
    pub fn naming_audit_misses(&self) -> u64 {
        self.subst.naming_audit_misses
    }

    /// Records one debug-only row-funnel naming audit miss (parse-local, WP-5093).
    pub fn note_naming_audit_miss(&mut self) {
        if self.subst_keys_on() {
            self.subst.naming_audit_misses = self.subst.naming_audit_misses.saturating_add(1);
        }
    }

    /// Counts attempts withheld after hitting the attempt-key table limit.
    pub fn subst_attempt_limit_hits(&self) -> u32 {
        self.subst.attempt_limit_hits
    }

    /// Whether the attempt-key table limit has been reached.
    #[inline]
    pub fn subst_attempt_limit_reached(&self) -> bool {
        let limit = self.subst.attempt_limit_override.unwrap_or(super::ATTEMPT_KEY_LIMIT);
        self.subst.attempt_keys >= limit
    }

    /// Records one attempt withheld by the attempt-key table limit (parse-local).
    pub fn note_subst_attempt_limit(&mut self) {
        if self.subst_keys_on() {
            self.subst.attempt_limit_hits = self.subst.attempt_limit_hits.saturating_add(1);
        }
    }

    /// Overrides the attempt-key table limit for unit and integration tests.
    #[doc(hidden)]
    pub fn set_attempt_key_limit(&mut self, limit: u32) {
        self.subst.attempt_limit_override = Some(limit);
    }

    /// The memory rows `written_refs.roots` (count: slots) and
    /// the close counters (counts only), when keys are recorded.
    pub fn roots_mem_rows(&self) -> Option<[MemRow; 4]> {
        if !self.subst_keys_on() {
            return None;
        }
        let (live, reserved) = self.roots_mem();
        let slots = self.subst.root_slots.len() as u64;
        let failed: u64 = self.subst.not_completed.iter().map(|&n| u64::from(n)).sum();
        Some([
            MemRow::new("written_refs.roots", slots, live, reserved),
            MemRow::new("written_refs.subst.not_completed", failed, 0, 0),
            MemRow::new(
                "written_refs.subst.withheld_defaults",
                u64::from(self.subst_withheld_defaults()),
                0,
                0,
            ),
            MemRow::new(
                "written_refs.subst.attempt_limit",
                u64::from(self.subst_attempt_limit_hits()),
                0,
                0,
            ),
        ])
    }

    /// The keyed rows grouped by pattern entry, for the dump.
    pub(super) fn keyed_by_entry(&self) -> HashMap<WrittenRefId, Vec<(SubstKeyId, &SubstRef)>> {
        let mut m: HashMap<WrittenRefId, Vec<(SubstKeyId, &SubstRef)>> = HashMap::new();
        for (id, r) in self.subst_all_rows() {
            m.entry(r.entry).or_default().push((id, r));
        }
        m
    }

    /// Find distinct committed identities that share one public dump header.
    pub fn duplicate_subst_headers(
        &self,
        ast: &crate::Ast,
        sm: &SourceManager,
        main: Option<FileId>,
    ) -> Vec<(DeclId, String)> {
        if self.subst_key_len() == 0 {
            return Vec::new();
        }
        let subst_names = crate::diag_names::SubstKeyNames::new(ast, main);
        let names = dump_names(ast, sm).canonical_args().with_subst_names(Some(&subst_names));
        let pos = |loc| {
            let (file, position) = dump_position(sm, main, loc);
            file + &position
        };
        let headers = self.subst_headers(ast, &names, &pos);
        let mut seen = HashSet::new();
        self.subst_keys()
            .zip(headers)
            .filter_map(|((_, key), header)| {
                (!seen.insert(header.clone())).then_some((key.template, header))
            })
            .collect()
    }

    /// Precompute the same semantic spelling for every reference to a
    /// committed key, in the key table's order.
    pub(super) fn subst_headers(
        &self,
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
    ) -> Vec<String> {
        self.subst_keys()
            .map(|(_, key)| {
                let mut header = String::new();
                Self::write_key(key, ast, names, pos, &mut header);
                header
            })
            .collect()
    }

    /// The dump's name of key `k` (§18.14.6): `<kind>:<template>@<pos>`
    /// and the canonical arguments; a `PartialMatch` names the primary
    /// template at the partial specialization's position, a `DefaultArg`
    /// adds `#<parameter index>`.
    fn write_key(
        k: &SubstKey,
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        out: &mut String,
    ) {
        Self::write_key_identity((k.kind, k.template, k.args, k.extra), ast, names, pos, out);
    }

    pub(super) fn write_key_identity(
        (kind, template, args, extra): (SubstKind, DeclId, ArgListId, u32),
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        out: &mut String,
    ) {
        out.push_str(kind.spelling());
        out.push(':');
        let shown = match kind {
            SubstKind::PartialMatch => {
                ast.partial_spec_info(template).map_or(template, |(_, p)| p.template)
            }
            _ => template,
        };
        let names = names.for_key_arguments();
        let parameter = Self::key_parameter(kind, extra);
        if kind == SubstKind::Deduction {
            names.write_key_function(shown, out);
        } else {
            let start = out.len();
            names.write_decl_name(shown, true, out);
            if out.len() == start {
                out.push_str("(anonymous)");
            }
            out.push('@');
            out.push_str(&pos(ast.decls.get(names.key_decl_origin(template, parameter)).loc()));
        }
        crate::types::write_arg_list_scoped_of(&ast.types, &names, shown, args, out);
        if let Some(p) = parameter {
            let i = ast.template_parm(p).map_or(0, |i| i.index);
            let _ = write!(out, "#{i}");
        } else if kind == SubstKind::Deduction
            && let Some(d) = DeductionExtra::decode(extra)
        {
            let _ = write!(out, "#{}", d.step.spelling());
            if d.step.has_index() {
                let _ = write!(out, "{}", d.index);
            }
            let _ = write!(out, "/e{}", d.explicit_count);
        }
    }

    /// The template parameter that a key of `kind` with `extra` is about.
    fn key_parameter(kind: SubstKind, extra: u32) -> Option<DeclId> {
        matches!(kind, SubstKind::DefaultArg | SubstKind::NttpType)
            .then(|| DeclId::try_new(extra))
            .flatten()
    }

    /// The declaration of its template that the text of key `id` names by
    /// position ([`Self::write_key_identity`]): a definition, when there is
    /// one.
    pub fn subst_key_origin(&self, ast: &crate::Ast, sm: &SourceManager, id: SubstKeyId) -> DeclId {
        let k = self.subst_key(id);
        dump_names(ast, sm).key_decl_origin(k.template, Self::key_parameter(k.kind, k.extra))
    }

    /// Whether the header of a key with this identity has a part known to
    /// say less than the identity: the printer's `...` for an expression it
    /// cannot print (`^^T::a`), or a closure's ordinal, which is the same in
    /// two signatures that differ only in the lambda-expression (§18.14.3,
    /// WP-5613). A header with neither can still be another identity's.
    #[must_use]
    pub fn subst_header_has_shared_part(
        ast: &crate::Ast,
        kind: SubstKind,
        template: DeclId,
        args: ArgListId,
        extra: u32,
    ) -> bool {
        let shared = std::cell::Cell::new(false);
        let names = crate::diag_names::DiagNames::of_ast(ast).noting_shared_part(&shared);
        let identity = (kind, template, ast.types.canonical_args(args), extra);
        Self::write_key_identity(identity, ast, &names, &|_| String::new(), &mut String::new());
        shared.get()
    }

    /// The keyed lines of entry `r` (`rows`), each starting with `head`
    /// (the entry's positions, role and spelling), sorted and without
    /// duplicates (§18.14.6).
    #[allow(clippy::too_many_arguments, reason = "the dump's shared printers")]
    pub(super) fn dump_keyed(
        &self,
        r: &WrittenRef,
        rows: &[(SubstKeyId, &SubstRef)],
        head: &str,
        ast: &crate::Ast,
        keys: (&crate::diag_names::DiagNames<'_>, &[String]),
        pos: &dyn Fn(Loc) -> String,
        decl: &dyn Fn(DeclId, &mut String),
        out: &mut String,
    ) {
        let (names, headers) = keys;
        let mut lines: Vec<String> = rows
            .iter()
            .map(|&(id, sr)| {
                let k = self.subst_key(id);
                let mut l = head.to_owned();
                match sr.entity {
                    Some(d) => decl(d, &mut l),
                    None if sr.flags & SUBST_DEPENDENT != 0 => l.push_str("(dependent)"),
                    None if sr.flags & SPEC_BUILTIN != 0 => l.push_str("(builtin)"),
                    None => l.push_str("(unresolved)"),
                }
                if let Some(f) = sr.found {
                    l.push_str(" found=");
                    decl(f, &mut l);
                }
                l.push_str(" key=");
                l.push_str(&headers[id.index()]);
                Self::dump_naming_class(sr.entity, sr.naming_class, ast, names, pos, &mut l);
                dump_rewrite_flags(sr.flags, &mut l);
                if sr.how != sr.default_how(r) {
                    l.push_str(" how=");
                    l.push_str(sr.how.spelling());
                }
                if let Some(u) = sr.udir {
                    dump_udir(u, ast, names, pos, &mut l);
                }
                if let Some(set) = self.subst_adl_set(sr) {
                    dump_adl(set, ast, pos, decl, &mut l);
                }
                if let Some(rs) = sr.routes {
                    self.dump_routes(rs, ast, names, pos, decl, &mut l);
                }
                self.dump_candidates(
                    self.subst_call_candidates(sr).map(|c| CallCandidates { ordinary: None, ..c }),
                    (sr.entity, sr.found),
                    (
                        sr.routes,
                        false,
                        sr.entity.is_none() && sr.flags & (SPEC_BUILTIN | SUBST_DEPENDENT) == 0,
                    ),
                    ast,
                    (pos, decl),
                    &mut l,
                );
                if k.outcome == SubstOutcome::Unsatisfied {
                    l.push_str(k.outcome.suffix());
                }
                if sr.flags & SUBST_EXPANDED != 0 {
                    l.push_str(" expanded");
                }
                if k.outcome != SubstOutcome::Unsatisfied {
                    l.push_str(k.outcome.suffix());
                }
                l.push('\n');
                l
            })
            .collect();
        lines.sort();
        lines.dedup();
        for l in lines {
            out.push_str(&l);
        }
    }

    /// The header line of key `id`'s block: `keys  <key> rows=<n>
    /// unaccounted=<k>[ foreign=<f>][ diverged][ <outcome>][ parameter-only=<p>][
    /// behind-failure=<b>] cert=<0|1>`.
    fn key_header_line(&self, id: SubstKeyId, key: &str, certified: bool) -> String {
        let k = self.subst_key(id);
        let mut l = format!("keys  {key} rows={}", k.rows.1);
        match k.unaccounted() {
            Some(u) => {
                let _ = write!(l, " unaccounted={u}");
            }
            None => l.push_str(" unaccounted=?"),
        }
        let foreign = self.subst_foreign(id);
        if foreign != 0 {
            let _ = write!(l, " foreign={foreign}");
        }
        if self.subst_diverged(id) {
            l.push_str(" diverged");
        }
        l.push_str(k.outcome.suffix());
        let plain = self.subst_parameter_only(id);
        if plain != 0 {
            let _ = write!(l, " parameter-only={plain}");
        }
        let behind = self.subst_behind_failure(id);
        if behind != 0 {
            let _ = write!(l, " behind-failure={behind}");
        }
        let _ = write!(l, " cert={}", u8::from(certified));
        l.push('\n');
        l
    }

    /// The lines that say where the counted misses of a key stand.
    fn dump_miss_lines(
        &self,
        ast: &crate::Ast,
        sm: &SourceManager,
        id: SubstKeyId,
        key: &str,
        pos: &dyn Fn(Loc) -> String,
        out: &mut String,
    ) {
        for m in self.subst_miss_places(ast, sm, id) {
            let (at, word) = (pos(m.at), m.reason.spelling());
            let _ = writeln!(out, "keys  {key} miss-at={at} reason={word}");
        }
    }

    /// What the account of `id` holds beside the entries and delegations it
    /// names: misses, a divergence, left-out text and a bare missing place.
    fn charges_without_entry(&self, id: SubstKeyId) -> usize {
        usize::from(self.subst_misses(id))
            + usize::from(self.subst_diverged(id))
            + usize::from(self.subst_skip_charge(id))
            + usize::from(self.subst_place_charged(id))
    }

    /// The `keys` block (§18.14.6, WP-4245 §5.5), after the entries: per key
    /// one line `keys  key=<...> rows=<n> unaccounted=<k>[ foreign=<f>][ diverged][ <outcome>][ parameter-only=<p>][ behind-failure=<b>] cert=<0|1>`
    /// (`unaccounted=?` when no account is available; `cert` the consumer's
    /// verdict, [`Self::subst_certified`]), then one line per slot
    /// of its root (`root[<i>]=<text>`, as written: [`Self::write_root_slot`]);
    /// the blocks sorted by their first line, each once.
    pub(super) fn dump_key_blocks(
        &self,
        ast: &crate::Ast,
        sm: &SourceManager,
        keys: (&crate::diag_names::DiagNames<'_>, &[String]),
        written: &crate::diag_names::DiagNames<'_>,
        (pos, made): (&dyn Fn(Loc) -> String, &FxHashMap<SubstKeyId, Vec<String>>),
        out: &mut String,
    ) {
        let (canon, headers) = keys;
        let dependent_args = TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK;
        let dependent_alias_names = written.for_dependent_alias_root();
        let certified = self.subst_certified(ast);
        let text_only = self.subst_text_only(ast);
        let through = self.subst_relies_on_skips(ast);
        let mut blocks: Vec<(String, String)> = self
            .subst_keys()
            .map(|(id, k)| {
                let key = format!("key={}", headers[id.index()]);
                let l = self.key_header_line(id, &key, certified[id.index()]);
                let mut body = String::new();
                let verdicts = (text_only[id.index()], through[id.index()]);
                self.dump_skip_lines(ast, id, &key, verdicts, pos, &mut body);
                for (reason, n) in self.subst_exempt(ast, &certified, id) {
                    let _ = writeln!(body, "keys  {key} exempt={}:{n}", reason.spelling());
                }
                if self.subst.entity_dump {
                    self.dump_entity_line(ast, sm, canon, id, &key, &mut body);
                }
                let made = made.get(&id).map_or(&[][..], Vec::as_slice);
                self.dump_attempt_lines(id, &key, ast, sm, (canon, headers), pos, made, &mut body);
                let root_names = if matches!(k.kind, SubstKind::Alias | SubstKind::NttpType)
                    && ast.types.arg_list_flags(k.args).intersects(dependent_args)
                {
                    &dependent_alias_names
                } else {
                    written
                };
                for (i, slot) in self.subst_root(id).iter().enumerate() {
                    let _ = write!(body, "keys  {key} root[{i}]=");
                    Self::write_root_slot(slot, ast, root_names, &mut body);
                    body.push('\n');
                }
                if self.subst.spelling_dump {
                    self.dump_spelling_lines(id, &key, ast, root_names, pos, &mut body);
                }
                if let Some(count) = k.unaccounted().filter(|&n| n != 0) {
                    let mut named = 0usize;
                    let mut write_entry = |entry: WrittenRefId, short: bool| {
                        let r = self.get(entry);
                        let reason = if short { "reach-short" } else { "silent" };
                        let at = pos(r.range.lo);
                        let role = r.role.spelling();
                        let spelling = sm.span_text(r.range).unwrap_or("?");
                        let _ = writeln!(
                            body,
                            "keys  {key} unaccounted-{reason}={at} {role} '{spelling}'"
                        );
                        named += 1;
                    };
                    if k.kind == SubstKind::Deduction {
                        for &entry in self.subst_reach_short(id) {
                            write_entry(entry, true);
                        }
                    } else {
                        for (entry, _, short) in self.subst_unaccounted_region_entries(ast, id) {
                            write_entry(entry, short);
                        }
                    }
                    for &d in self.subst_delegations(id) {
                        if self.is_delegation_linked(ast, d) {
                            continue;
                        }
                        let _ = write!(body, "keys  {key} unaccounted-delegation=");
                        if let Some(other) = self.subst_delegation_key(d) {
                            body.push_str(&headers[other.index()]);
                        } else {
                            Self::write_key_identity(
                                (d.kind, d.template, d.args, d.extra),
                                ast,
                                canon,
                                pos,
                                &mut body,
                            );
                        }
                        body.push('\n');
                        named += 1;
                    }
                    let misses = self.subst_misses(id);
                    if misses != 0 {
                        let _ = writeln!(body, "keys  {key} unaccounted-misses={misses}");
                        self.dump_miss_lines(ast, sm, id, &key, pos, &mut body);
                    }
                    let place = self.subst_place_charged(id);
                    if place {
                        let _ = writeln!(body, "keys  {key} unaccounted-place=1");
                    }
                    let remainder =
                        usize::from(count).saturating_sub(named + self.charges_without_entry(id));
                    if remainder != 0 {
                        let _ = writeln!(body, "keys  {key} unaccounted-other={remainder}");
                    }
                }
                (l, body)
            })
            .collect();
        blocks.sort();
        blocks.dedup();
        out.extend(blocks.into_iter().flat_map(|(l, body)| [l, body]));
    }

    /// Per key, the sorted `made=` lines of the template-keyed rows its run
    /// recorded (§18.14.12): `spec:<lo>-<hi> <role> '<text>' -> <row>` with
    /// the row's `specs()` text, or `tokenless:<row>` with its token-less
    /// text. Distinct rows never print alike.
    pub(super) fn made_by_lines(
        &self,
        ast: &crate::Ast,
        sm: &SourceManager,
        canon: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        canon_decl: &dyn Fn(DeclId, &mut String),
    ) -> FxHashMap<SubstKeyId, Vec<String>> {
        let mut out: FxHashMap<SubstKeyId, Vec<String>> = FxHashMap::default();
        for (key, (rows, tls)) in super::made_by::made_by_reverse(self) {
            let mut lines = Vec::with_capacity(rows.len() + tls.len());
            for row in rows {
                let sr = self.spec(row);
                let r = self.get(sr.entry);
                let text = sm.span_text(r.range).unwrap_or("?");
                let mut l = format!(
                    "spec:{}-{} {} '{text}' -> ",
                    pos(r.range.lo),
                    pos(r.range.hi),
                    r.role.spelling()
                );
                self.write_spec_row_tail(r, row, sr, ast, (canon, None), pos, canon_decl, &mut l);
                lines.push(l);
            }
            for id in tls {
                let mut l = String::from("tokenless:");
                let _ = self.write_token_less_row(
                    (id, self.token_less(id)),
                    ast,
                    (canon, canon),
                    pos,
                    (canon_decl, canon_decl),
                    &mut l,
                );
                lines.push(l);
            }
            lines.sort();
            lines.dedup();
            out.insert(key, lines);
        }
        out
    }

    /// The attempt lines of key `id` (§18.14.12): its failure point, the
    /// entries not reached after the failure, every delegation with a
    /// committed target (§18.14.11: the edges a consumer follows), and the
    /// selection places that tried or reused `id`.
    #[allow(clippy::too_many_arguments, reason = "the dump's shared printers")]
    fn dump_attempt_lines(
        &self,
        id: SubstKeyId,
        key: &str,
        ast: &crate::Ast,
        sm: &SourceManager,
        keys: (&crate::diag_names::DiagNames<'_>, &[String]),
        pos: &dyn Fn(Loc) -> String,
        made: &[String],
        body: &mut String,
    ) {
        let (canon, _) = keys;
        if let Some(failure) = self.subst_fail(id) {
            self.dump_failure_point(id, failure, key, ast, canon, pos, body);
        }
        for &skipped in self.subst_after_failure(id) {
            let at = pos(self.get(skipped).range.lo);
            let _ = writeln!(body, "keys  {key} not-reached=after-failure at={at}");
        }
        for &d in self.subst_delegations(id) {
            if let Some(other) = self.subst_delegation_key(d) {
                let _ = write!(body, "keys  {key} delegation=");
                Self::write_key(self.subst_key(other), ast, canon, pos, body);
                body.push('\n');
            }
        }
        let places = self.subst_attempt_places(id);
        if !places.is_empty() {
            let mut rendered: Vec<String> = places
                .iter()
                .map(|&place| self.format_selection_place(place, ast, sm, keys, pos))
                .collect();
            rendered.sort();
            rendered.dedup();
            for p in rendered {
                let _ = writeln!(body, "keys  {key} place={p}");
            }
        }
        // The template-keyed rows this key's run recorded (§18.14.12).
        for m in made {
            let _ = writeln!(body, "keys  {key} made={m}");
        }
        // The discarded-only mark (§18.14.14): one line per named root,
        // the last one with the count of the unnamed ones.
        let marks = self.subst_discard_marks(id);
        if !marks.is_empty() {
            let mut lines: Vec<String> = marks
                .iter()
                .map(|&(_, r)| {
                    let t = self.discard_trial(r);
                    let mut l = String::from("discarded-only=candidate:");
                    Self::write_discard_candidate(t.candidate, ast, canon, pos, &mut l);
                    let place = self.format_selection_place(t.place, ast, sm, keys, pos);
                    let _ = write!(l, " for={place}@{}", pos(t.at));
                    l
                })
                .collect();
            lines.sort();
            lines.dedup();
            let more = self.subst_discard_more(id);
            let last = lines.len() - 1;
            for (i, l) in lines.iter().enumerate() {
                if i == last && more != 0 {
                    let _ = writeln!(body, "keys  {key} {l} more={more}");
                } else {
                    let _ = writeln!(body, "keys  {key} {l}");
                }
            }
        }
        if let Some(reason) = self.subst_place_incomplete(id) {
            match reason.reason_spelling() {
                Some(why) => {
                    let _ = writeln!(body, "keys  {key} place=unplaced reason={why}");
                }
                None => {
                    let _ = writeln!(body, "keys  {key} place=unplaced");
                }
            }
        }
    }

    fn format_selection_place(
        &self,
        place: SelectionPlace,
        ast: &crate::Ast,
        sm: &SourceManager,
        keys: (&crate::diag_names::DiagNames<'_>, &[String]),
        pos: &dyn Fn(Loc) -> String,
    ) -> String {
        let (canon, headers) = keys;
        match place {
            SelectionPlace::Written(id) => {
                let r = self.get(id);
                let mut s = format!("written:{}@{}", r.role.spelling(), pos(r.range.lo));
                if sm.is_macro_loc(r.range.lo) {
                    let _ = write!(s, "(exp={})", pos(sm.expansion_loc(r.range.lo)));
                }
                s
            }
            SelectionPlace::Spec(id) => {
                let sr = self.spec(id);
                let r = self.get(sr.entry);
                let mut s = format!("spec:{}@{} in=", r.role.spelling(), pos(r.range.lo));
                Self::write_spec_decl(sr.spec, ast, canon, pos, &mut s);
                s
            }
            SelectionPlace::TokenLess(id) => {
                let tl = self.token_less(id);
                let mut s = format!("tokenless:{}", tl.role.spelling());
                if tl.role.is_indexed() {
                    let _ = write!(s, "#{}", tl.index);
                }
                let _ = write!(s, "@{}", pos(tl.loc));
                if let Some(spec) = tl.spec {
                    s.push_str(" in=");
                    Self::write_spec_decl(spec, ast, canon, pos, &mut s);
                }
                s
            }
            SelectionPlace::Subst(parent) => format!("subst:{}", headers[parent.index()]),
            SelectionPlace::SpecEntry { spec, entry } => {
                let r = self.get(entry);
                let mut s = format!("spec-entry:{}@{} in=", r.role.spelling(), pos(r.range.lo));
                Self::write_spec_decl(spec, ast, canon, pos, &mut s);
                s
            }
        }
    }

    #[allow(clippy::too_many_arguments, reason = "the dump's shared printers")]
    fn dump_failure_point(
        &self,
        id: SubstKeyId,
        failure: SubstFail,
        key: &str,
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        pos: &dyn Fn(Loc) -> String,
        out: &mut String,
    ) {
        let _ = write!(out, "keys  {key} fail={}", failure.reason.spelling());
        if let Some(entry) = failure.entry {
            let _ = write!(out, " at={}", pos(self.get(entry).range.lo));
        }
        if failure.child != SubstFail::NO_CHILD
            && let Some(d) = self.subst_delegations(id).get(usize::from(failure.child))
        {
            out.push_str(" child=");
            Self::write_key_identity((d.kind, d.template, d.args, d.extra), ast, names, pos, out);
        }
        out.push('\n');
    }

    /// A committed key's unaccounted region entries, without a qualifying
    /// row or positive exemption.
    /// The final flag identifies a recorded multi-reach shortfall.
    pub fn subst_unaccounted_region_entries<'a>(
        &'a self,
        ast: &'a crate::Ast,
        id: SubstKeyId,
    ) -> impl Iterator<Item = (WrittenRefId, RegionPart, bool)> + 'a {
        let bound: HashSet<_> = self
            .subst_rows(id)
            .iter()
            .filter(|r| {
                r.flags & SUBST_EXPANDED == 0
                    && (r.entity.is_some()
                        || r.flags & (SPEC_BUILTIN | SUBST_DEPENDENT | REF_UNRESOLVED) != 0)
            })
            .map(|r| r.entry)
            .chain(self.subst_outer_bound(id).iter().map(|r| r.entry))
            .chain(self.subst_not_reached(id).iter().copied())
            .collect();
        let short: HashSet<_> = self.subst_reach_short(id).iter().copied().collect();
        let mut seen = HashSet::new();
        self.subst_region(ast, id).filter_map(move |(entry, part, _)| {
            let is_short = short.contains(&entry);
            ((is_short || !bound.contains(&entry)) && seen.insert(entry))
                .then_some((entry, part, is_short))
        })
    }

    /// Formats one operand expression `e` of a deduction-input provenance
    /// record as `#<index>:<ExprKind>[(<detail>)]@<pos>` (WP-5232).
    fn format_deduction_operand(
        e: ExprId,
        ast: &crate::Ast,
        pos: &dyn Fn(Loc) -> String,
        out: &mut String,
    ) {
        use crate::expr::ExprKind;

        let kind = ast.exprs.get(e).kind();
        let _ = write!(out, "#{}:{kind:?}", e.index());
        match kind {
            ExprKind::DeclRefExpr => {
                let d = ast.exprs.decl(e);
                if let Some(id) = ast.decls.get(d).name().as_ident() {
                    let _ = write!(out, "({})", id.as_str(ast.symbols()));
                }
            }
            ExprKind::StringLiteral => {
                let bytes = ast.strings.bytes(ast.exprs.string_lit(e));
                out.push_str("(\"");
                for &b in bytes {
                    for ch in std::ascii::escape_default(b) {
                        out.push(ch as char);
                    }
                }
                out.push_str("\")");
            }
            _ => {}
        }
        let loc = ast.exprs.get(e).loc();
        if loc.is_valid() {
            out.push('@');
            out.push_str(&pos(loc));
        }
    }

    /// Deterministic dump of all live deduction-input provenance records
    /// (`-fkiln-dump-deduction-inputs`, spec/ast.md §18.14.12, WP-5232).
    pub fn dump_deduction_inputs(
        &self,
        ast: &crate::Ast,
        sm: &SourceManager,
        main: Option<FileId>,
    ) -> String {
        if self.subst.deduction_inputs.is_empty() {
            return String::new();
        }
        let subst_names = crate::diag_names::SubstKeyNames::new(ast, main);
        let canon = dump_names(ast, sm).canonical_args().with_subst_names(Some(&subst_names));
        let pos = |loc| {
            let (file, position) = dump_position(sm, main, loc);
            file + &position
        };
        let headers = self.subst_headers(ast, &canon, &pos);
        let keys = (&canon, headers.as_slice());
        let mut lines: Vec<String> = self
            .subst_deduction_inputs()
            .map(|(_, d)| {
                let mut l = String::from("deduction-input  place=");
                l.push_str(&self.format_selection_place(d.place, ast, sm, keys, &pos));
                l.push_str(" template=");
                Self::write_spec_decl(d.template, ast, &canon, &pos, &mut l);
                if let Some(k) = d.key {
                    l.push_str(" key=");
                    l.push_str(&headers[k.index()]);
                }
                if let Some(s) = d.spec {
                    l.push_str(" spec=");
                    Self::write_spec_decl(s, ast, &canon, &pos, &mut l);
                }
                let _ = write!(l, " complete={} params=[", u8::from(d.complete));
                for (param_idx, p) in self.subst_deduction_input_params(d).iter().enumerate() {
                    if param_idx > 0 {
                        l.push_str(", ");
                    }
                    let label = match p.kind {
                        DeductionParamKind::Deduced => Some("deduced"),
                        DeductionParamKind::Pack => Some("pack"),
                        DeductionParamKind::Explicit => {
                            l.push_str("explicit");
                            None
                        }
                        DeductionParamKind::Default => {
                            l.push_str("default");
                            None
                        }
                        DeductionParamKind::Other => {
                            l.push_str("other");
                            None
                        }
                        DeductionParamKind::Undeduced => {
                            l.push_str("undeduced");
                            None
                        }
                    };
                    if let Some(tag) = label {
                        l.push_str(tag);
                        l.push('(');
                        for (op_idx, &e) in
                            self.subst_deduction_param_operands(p).iter().enumerate()
                        {
                            if op_idx > 0 {
                                l.push(',');
                            }
                            Self::format_deduction_operand(e, ast, &pos, &mut l);
                        }
                        l.push(')');
                    }
                }
                l.push_str("]\n");
                l
            })
            .collect();
        lines.sort();
        lines.dedup();
        let mut out = String::new();
        for l in lines {
            out.push_str(&l);
        }
        out
    }

    /// Machine-readable completeness census dump (`-fkiln-dump-written-ref-census`,
    /// WP-4245 §7.2): one line per committed key summarizing kind, completeness,
    /// counts, and unaccounted items by role and reason. Ordinary
    /// occurrence misses are counted separately from per-key misses.
    #[allow(clippy::too_many_lines, reason = "emits per-key rows, breakdowns, and census counters")]
    pub fn dump_census(&self, ast: &crate::Ast) -> String {
        let mut out = String::new();
        let names = crate::diag_names::DiagNames::of_ast(ast);
        let mut leaves: BTreeMap<(&'static str, String), (usize, usize)> = BTreeMap::new();
        let mut diverged_by_template: BTreeMap<(&'static str, String), usize> = BTreeMap::new();
        let certified = self.subst_certified(ast);
        for (id, k) in self.subst_keys() {
            let no_account = k.unaccounted().is_none();
            let unacc = k.unaccounted().unwrap_or(0);
            let complete = !no_account && unacc == 0;
            let foreign = self.subst_foreign(id);
            let misses = self.subst_misses(id);
            let after_failure = self.subst_after_failure(id).len();
            let not_reached = self.subst_not_reached(id).len() - after_failure;
            let failed = u8::from(k.outcome == SubstOutcome::Failed);
            let rejected = u8::from(k.outcome == SubstOutcome::Rejected);
            let is_diverged = self.subst_diverged(id);
            let diverged = u8::from(is_diverged);
            let short_circuited: u64 = self
                .subst_root(id)
                .iter()
                .map(|slot| u64::from(slot.short_circuited_lookups()))
                .sum();
            let reach_short = self.subst_reach_short(id);
            let rows = self.subst_rows(id);
            let expanded = rows.iter().filter(|r| r.flags & SUBST_EXPANDED != 0).count();
            let mut unlinked_alias = 0usize;
            let mut unlinked_sat = 0usize;
            let mut unlinked_default = 0usize;
            let mut unlinked_nttp = 0usize;
            let mut unlinked_attempt = 0usize;
            let mut unlinked_base = 0usize;
            let mut unlinked_var_init = 0usize;
            let mut unlinked_constexpr_body = 0usize;
            let mut committed_no_account_delegs = 0usize;
            for &d in self.subst_delegations(id) {
                if !self.is_delegation_linked(ast, d) {
                    if self
                        .subst_delegation_key(d)
                        .is_some_and(|target| self.subst_key(target).unaccounted().is_none())
                    {
                        committed_no_account_delegs += 1;
                    }
                    match d.kind {
                        SubstKind::Alias => unlinked_alias += 1,
                        SubstKind::Satisfaction => unlinked_sat += 1,
                        SubstKind::DefaultArg => unlinked_default += 1,
                        SubstKind::NttpType => unlinked_nttp += 1,
                        SubstKind::PartialMatch | SubstKind::Deduction => unlinked_attempt += 1,
                        SubstKind::BaseClause => unlinked_base += 1,
                        SubstKind::VarInit => unlinked_var_init += 1,
                        SubstKind::ConstexprBody => unlinked_constexpr_body += 1,
                    }
                }
            }
            if no_account || usize::from(unacc) > committed_no_account_delegs {
                let family = Self::census_template_family(ast, &names, k.template);
                let entry = leaves.entry((k.kind.spelling(), family)).or_default();
                if no_account {
                    entry.1 += 1;
                } else {
                    entry.0 += 1;
                }
            }
            if is_diverged {
                let family = Self::census_template_family(ast, &names, k.template);
                *diverged_by_template.entry((k.kind.spelling(), family)).or_default() += 1;
            }
            let mut silent_roles: HashMap<&'static str, usize> = HashMap::new();
            let mut ttp_roles: HashMap<&'static str, usize> = HashMap::new();
            let mut nttp_roles: HashMap<&'static str, usize> = HashMap::new();
            let mut reach_roles: HashMap<&'static str, usize> = HashMap::new();
            if !no_account {
                if k.kind == SubstKind::Deduction {
                    for &w in reach_short {
                        let role = self.get(w).role.spelling();
                        *reach_roles.entry(role).or_default() += 1;
                    }
                } else {
                    for (w, part, short) in self.subst_unaccounted_region_entries(ast, id) {
                        let role = self.get(w).role.spelling();
                        if short {
                            *reach_roles.entry(role).or_default() += 1;
                        } else {
                            match part {
                                RegionPart::TtpParams => *ttp_roles.entry(role).or_default() += 1,
                                RegionPart::NttpType => *nttp_roles.entry(role).or_default() += 1,
                                _ => *silent_roles.entry(role).or_default() += 1,
                            }
                        }
                    }
                }
            }
            let fmt_roles = |m: &HashMap<&'static str, usize>| -> String {
                if m.is_empty() {
                    return "-".to_owned();
                }
                let mut pairs: Vec<(&'static str, usize)> =
                    m.iter().map(|(&k, &v)| (k, v)).collect();
                pairs.sort_unstable();
                pairs.into_iter().map(|(k, v)| format!("{k}:{v}")).collect::<Vec<_>>().join(",")
            };
            let _ = writeln!(
                out,
                "census kind={} rows={} complete={} no_account={} unaccounted={} foreign={} expanded={} not_reached={} short_circuited={short_circuited} misses={} reach_short={} unlinked_alias={} unlinked_sat={} unlinked_default={} unlinked_nttp={unlinked_nttp} silent={} ttp_head={} nttp_type={} reach_short_roles={} failed={failed} rejected={rejected} diverged={diverged} after_failure={after_failure} unlinked_attempt={unlinked_attempt} unlinked_base={unlinked_base} unlinked_var_init={unlinked_var_init} unlinked_constexpr_body={unlinked_constexpr_body} certified={}",
                k.kind.spelling(),
                rows.len(),
                u8::from(complete),
                u8::from(no_account),
                unacc,
                foreign,
                expanded,
                not_reached,
                misses,
                reach_short.len(),
                unlinked_alias,
                unlinked_sat,
                unlinked_default,
                fmt_roles(&silent_roles),
                fmt_roles(&ttp_roles),
                fmt_roles(&nttp_roles),
                fmt_roles(&reach_roles),
                u8::from(certified[id.index()]),
            );
        }
        self.dump_unkeyed_census(&mut out);
        self.dump_spec_miss_census(&mut out);
        let mut misses_by_template: BTreeMap<(String, super::SpecMissFrame), usize> =
            BTreeMap::new();
        for miss in self.spec_misses() {
            let family = Self::census_template_family(ast, &names, miss.spec);
            *misses_by_template.entry((family, miss.frame)).or_default() += 1;
        }
        for ((tmpl, frame), count) in misses_by_template {
            let _ = writeln!(
                out,
                "census-spec-miss count={count} frame={} template={tmpl}",
                frame.spelling()
            );
        }
        for ((kind, tmpl), (unacc, na)) in leaves {
            let _ = writeln!(
                out,
                "census-leaf kind={kind} unaccounted={unacc} no_account={na} template={tmpl}"
            );
        }
        for ((kind, tmpl), count) in diverged_by_template {
            let _ = writeln!(out, "census-diverged kind={kind} count={count} template={tmpl}");
        }
        let _ = writeln!(out, "census-withheld-run {}", self.subst_withheld_runs());
        let _ = writeln!(out, "census-inert-key-commits {}", self.subst_inert_key_commits());
        // The discarded-only marks (§18.14.14): marked keys, named
        // `(key, root)` pairs, keys with unnamed roots, roots dropped for a
        // place that never resolved.
        let _ = writeln!(out, "census-discarded-only-keys {}", self.subst_discard_marked_len());
        let _ = writeln!(out, "census-discarded-only-roots {}", self.subst.discard_marks.len());
        let _ = writeln!(out, "census-discarded-only-more {}", self.subst.discard_more.len());
        let _ = writeln!(out, "census-discarded-only-unplaced {}", self.subst.discard_unplaced);
        let _ = writeln!(
            out,
            "census-dependent-no-account-commits {}",
            self.subst_dependent_no_account_commits()
        );
        let _ = writeln!(out, "census-failed-run-no-remark {}", self.subst_failed_run_no_remark());
        self.dump_place_incomplete_census(&mut out);
        self.dump_nested_place_census(ast, &mut out);
        let _ = writeln!(
            out,
            "census-written-rows-under-declared-performer {}",
            self.written_rows_under_declared_performer()
        );
        let ec = self.extent_charges();
        let _ = writeln!(
            out,
            "census-extent-charges a={} b={} c={} d={} e={} f={} g={} h={} i={} j={}",
            ec[0], ec[1], ec[2], ec[3], ec[4], ec[5], ec[6], ec[7], ec[8], ec[9],
        );
        let dh = self.extent_drop_holders();
        let dd = self.extent_drop_decls();
        out.push_str("census-extent-drops");
        for (h, &n) in super::ExtentDropHolder::ALL.iter().zip(&dh) {
            let _ = write!(out, " {}={n}", h.label());
        }
        out.push_str("  by-decl:");
        for (d, &n) in super::ExtentDropDeclKind::ALL.iter().zip(&dd) {
            let _ = write!(out, " {}={n}", d.label());
        }
        out.push('\n');
        let _ = writeln!(out, "census-late-charges {}", self.subst_late_charges());
        let _ = writeln!(out, "census-naming-audit-misses {}", self.naming_audit_misses());
        out
    }

    /// `census-nested-place construct= reason= cycle= dead=` over the keys
    /// whose places are all `Subst` (where each chain ends), then
    /// `census-operand-rows made= unkeyed= unattributed=` over the
    /// template-keyed rows (§18.14.12, WP-5087). `cycle`, `dead` and
    /// `unattributed` are defects.
    fn dump_nested_place_census(&self, ast: &crate::Ast, out: &mut String) {
        let mut counts = [0u64; 4];
        for end in self.nested_place_ends().into_iter().flatten() {
            counts[end as usize] += 1;
        }
        let _ = writeln!(
            out,
            "census-nested-place construct={} reason={} cycle={} dead={}",
            counts[0], counts[1], counts[2], counts[3]
        );
        let template_owner =
            |d: DeclId| crate::templates::is_template_kind(ast.decls.get(d).kind());
        let c = self.operand_row_census_with(&template_owner);
        let _ = writeln!(
            out,
            "census-operand-rows made={} unkeyed={} unattributed={}",
            c.made, c.unkeyed, c.unattributed
        );
    }

    /// `census-place-incomplete <reason> <n>` per reason over the attempt
    /// kinds (`Deduction`, `PartialMatch`), then (WP-4981)
    /// `census-subst-place-incomplete <kind> <reason> <n>` per other kind and
    /// reason, kept apart so the attempt kinds' counts and ratchet stay as
    /// they were.
    fn dump_place_incomplete_census(&self, out: &mut String) {
        let mut counts = [0u64; PlaceIncomplete::ALL.len()];
        let mut other = [[0u64; PlaceIncomplete::ALL.len()]; SubstKind::ALL.len()];
        for (id, k) in self.subst_keys() {
            if let Some(reason) = self.subst_place_incomplete(id) {
                if k.kind.is_selection_attempt() {
                    counts[reason as usize] += 1;
                } else if let Some(i) = SubstKind::ALL.iter().position(|&x| x == k.kind) {
                    other[i][reason as usize] += 1;
                }
            }
        }
        for reason in PlaceIncomplete::ALL {
            let n = counts[reason as usize];
            if n != 0 {
                let label = reason.reason_spelling().unwrap_or("unplaced");
                let _ = writeln!(out, "census-place-incomplete {label} {n}");
            }
        }
        for (kind, row) in SubstKind::ALL.into_iter().zip(&other) {
            for reason in PlaceIncomplete::ALL {
                let n = row[reason as usize];
                if n != 0 {
                    let label = reason.reason_spelling().unwrap_or("unplaced");
                    let _ = writeln!(
                        out,
                        "census-subst-place-incomplete {} {label} {n}",
                        kind.spelling()
                    );
                }
            }
        }
    }

    fn dump_spec_miss_census(&self, out: &mut String) {
        let _ = writeln!(out, "census-spec-misses {}", self.spec_misses().len());
        for frame in super::SpecMissFrame::ALL {
            let n = self.spec_misses().iter().filter(|m| m.frame == frame).count();
            if n != 0 {
                let _ = writeln!(out, "census-spec-miss-frame {} {n}", frame.spelling());
            }
        }
    }

    fn census_template_family(
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        decl: DeclId,
    ) -> String {
        let mut d = Self::subst_written_decl(ast, decl);
        if let Some((_, p)) = ast.partial_spec_info(d) {
            d = Self::subst_written_decl(ast, p.template);
        } else if let Some((_, info)) = ast.spec_info(d) {
            d = Self::subst_written_decl(ast, info.template);
        }
        if ast.decls.get(d).kind() == DeclKind::TranslationUnit {
            return "(tu)".to_owned();
        }
        let mut s = String::new();
        names.write_decl_name(d, true, &mut s);
        if s.contains(['\n', '\r']) {
            s = s.replace(['\n', '\r'], " ");
        }
        let trimmed = s.trim();
        if trimmed.is_empty() { "(anonymous)".to_owned() } else { trimmed.to_owned() }
    }

    fn dump_unkeyed_census(&self, out: &mut String) {
        let kinds = SpecUnkeyedKind::ALL;
        let mut unkeyed = [0usize; SpecUnkeyedKind::ALL.len()];
        for (_, row) in self.specs() {
            for (kind, count) in kinds.into_iter().zip(&mut unkeyed) {
                *count += usize::from(row.was_unkeyed(kind));
            }
        }
        for (kind, count) in kinds.into_iter().zip(unkeyed) {
            let _ = writeln!(out, "census-unkeyed {} {count}", kind.spelling());
        }
    }

    /// A root slot's dump text (§18.14.6): an `Args` slot's elements as
    /// written (not canonical), comma-separated, `<empty>` for none; `-`
    /// for `NotReached`, `failed` for `Failed`; an `Expr` or `Type` slot
    /// as written. No source position.
    pub(super) fn write_root_slot(
        slot: &RootSlot,
        ast: &crate::Ast,
        names: &crate::diag_names::DiagNames<'_>,
        out: &mut String,
    ) {
        match slot.tag {
            RootTag::NotReached => out.push('-'),
            RootTag::Failed => out.push_str("failed"),
            RootTag::Args => match slot.as_args() {
                Some(l) if !ast.types.args(l).is_empty() => {
                    let mut s = String::new();
                    crate::types::write_arg_list_scoped(&ast.types, names, l, &mut s);
                    // `<a, b>` without its brackets.
                    let inner = s
                        .strip_prefix('<')
                        .and_then(|x| x.strip_suffix('>'))
                        .unwrap_or(&s)
                        .trim_end_matches(' ');
                    out.push_str(inner);
                }
                _ => out.push_str("<empty>"),
            },
            RootTag::Type => match slot.as_type() {
                Some(q) => crate::types::write_type(
                    &ast.types,
                    names,
                    q,
                    crate::types::PrintOptions::default(),
                    out,
                ),
                None => out.push('?'),
            },
            RootTag::Expr => match slot.as_expr() {
                Some(e) => names.write_expr(e, out),
                None => out.push('?'),
            },
        }
    }

    /// Notes a gap of the keyed table (nothing when keys are off, or when
    /// the table already lists the source as unrecorded as a whole).
    pub fn note_unrecorded_keys(&mut self, u: Unrecorded) {
        debug_assert!(u.keys_only());
        if self.subst_keys_on() {
            self.unrecorded.push(u);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::written_refs::{REF_DEPENDENT, RefLookup, RefQualifier, RefRole};
    use kiln_source::Span;

    fn table(keys: bool) -> WrittenRefs {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        t.set_keys_on(keys);
        t
    }

    #[test]
    fn suspended_fill_counts_only_with_keys() {
        for keys in [false, true] {
            let mut refs = table(keys);
            let outer = refs.enter_quiet();
            let inner = refs.enter_quiet();
            refs.note_quiet_fill();
            refs.leave_quiet(inner);
            refs.note_quiet_fill();
            refs.leave_quiet(outer);
            refs.note_quiet_fill();
            assert_eq!(refs.suspended_instantiations(), if keys { 2 } else { 0 });
        }
    }

    fn dep_entry(t: &mut WrittenRefs) -> WrittenRefId {
        t.push(WrittenRef {
            range: Span::new(Loc::from_raw(5), Loc::from_raw(6)),
            entity: None,
            found: None,
            enclosing: None,
            qualifier: RefQualifier::NONE,
            role: RefRole::Expr,
            flags: REF_DEPENDENT,
            extra_flags: 0,
            how: RefLookup::None,
        })
        .expect("on")
    }

    fn row(entry: WrittenRefId, entity: u32) -> SubstRef {
        SubstRef {
            entry,
            entity: Some(DeclId::new(entity)),
            found: None,
            adl: None,
            udir: None,
            naming_class: None,
            routes: None,
            flags: 0,
            how: RefLookup::Unqualified,
        }
    }

    fn args(n: u32) -> ArgListId {
        ArgListId::new(n)
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "one graph pins the attempt dump contract")]
    fn attempt_headers_and_failures() {
        use crate::types::{ExcSpec, FuncInfo, TemplateArg};
        use crate::written_refs::{DeductionStep, FailReason};
        use crate::{Ast, DeclHead, QualType};
        use kiln_source::symbol::Interner;
        use std::sync::Arc;

        let sm = SourceManager::new();
        let file = sm.add_virtual("m.cpp", "type\nS\nEn\nfwd\nX\nother\n".into()).unwrap();
        let mut ast = Ast::new(Arc::new(Interner::new()), crate::types::TypeContext::default());
        let tu = ast.tu;
        let [partial, alias, naming] = [("S", 5), ("En", 7), ("X", 14)].map(|(name, offset)| {
            let name = DeclName::ident(ast.symbols().intern(name));
            ast.builder().namespace(DeclHead::new(tu, name, sm.loc(file, offset)), false, None)
        });
        let at = sm.loc(file, 10);
        let param = ast.builder().template_type_parm(
            DeclHead::new(tu, DeclName::EMPTY, at),
            0,
            0,
            false,
            false,
        );
        let input = ast.decls.get(param).ty().unwrap();
        let ty = ast.types.function(QualType::INT, &[input], FuncInfo::new(), ExcSpec::None);
        let name = DeclName::ident(ast.symbols().intern("fwd"));
        let pattern = ast.builder().function(
            DeclHead::new(tu, name, at),
            DeclKind::Function,
            ty,
            crate::decl::FnSpec::new(),
            None,
        );
        let head = ast.builder().template_param_list(at, at, at, 0, &[param], None);
        let fwd = ast.builder().template_decl(DeclKind::FunctionTemplate, pattern, head, None);
        let args = ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
        let mut t = table(true);
        let mut entry = |lo, hi| {
            t.push(WrittenRef {
                range: Span::new(sm.loc(file, lo), sm.loc(file, hi)),
                entity: None,
                found: None,
                enclosing: None,
                qualifier: RefQualifier::NONE,
                role: RefRole::Type,
                flags: REF_DEPENDENT,
                extra_flags: 0,
                how: RefLookup::None,
            })
            .unwrap()
        };
        let name = entry(0, 4);
        let later = entry(16, 21);
        let unresolved = SubstRef {
            entry: name,
            entity: None,
            naming_class: Some(naming),
            flags: REF_UNRESOLVED,
            how: RefLookup::None,
            ..row(name, naming.index())
        };
        let failure = SubstFail {
            entry: Some(name),
            child: SubstFail::NO_CHILD,
            reason: FailReason::diagnostic(kiln_diag::DiagId::sema_no_member),
        };
        let alias_key = t
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Failed,
                alias,
                args,
                0,
                &[unresolved],
                &[],
                SubstAccountCommit { unaccounted: 0, failure: Some(failure), ..Default::default() },
            )
            .unwrap();
        let child = SubstDelegation { kind: SubstKind::Alias, template: alias, args, extra: 0 };
        let partial_key = t
            .commit_subst_with_account(
                SubstKind::PartialMatch,
                SubstOutcome::Failed,
                partial,
                args,
                0,
                &[],
                &[RootSlot::FAILED],
                SubstAccountCommit {
                    unaccounted: 0,
                    failure: Some(SubstFail { entry: None, child: 0, reason: FailReason::CHILD }),
                    delegations: &[child],
                    after_failure: &[later],
                    ..Default::default()
                },
            )
            .unwrap();
        let deduction = DeductionExtra::new(DeductionStep::Deduce, 1, 0);
        let rejected = t
            .commit_subst_with_account(
                SubstKind::Deduction,
                SubstOutcome::Rejected,
                fwd,
                args,
                deduction.encode(),
                &[row(name, naming.index())],
                &[],
                SubstAccountCommit { unaccounted: 0, ..Default::default() },
            )
            .unwrap();
        t.mark_subst_diverged(rejected);
        t.mark_subst_diverged(rejected);
        assert_eq!(t.subst_key(rejected).unaccounted(), Some(1));
        assert_eq!(t.subst_key(rejected).deduction(), Some(deduction));
        assert_eq!(t.subst_fail(alias_key), Some(failure));
        assert_eq!(t.subst_fail(rejected), None);
        assert_eq!(t.subst_not_reached(partial_key), [later]);
        assert_eq!(t.subst_after_failure(partial_key), [later]);
        assert_eq!(t.subst_delegation_key(child), Some(alias_key));
        let out = t.dump(&ast, &sm, Some(file));
        for sample in [
            "1:1-1:5  type  'type' -> (unresolved) key=alias:En@3:1<int> naming=X@5:1 failed",
            "keys  key=alias:En@3:1<int> rows=1 unaccounted=0 failed cert=1",
            "keys  key=alias:En@3:1<int> fail=sema_no_member at=1:1",
            "keys  key=partial:S@2:1<int> rows=0 unaccounted=0 failed cert=1",
            "keys  key=partial:S@2:1<int> fail=child child=alias:En@3:1<int>",
            "keys  key=partial:S@2:1<int> not-reached=after-failure at=6:1",
            "keys  key=partial:S@2:1<int> delegation=alias:En@3:1<int>",
            concat!(
                "keys  key=deduce:fwd(type-parameter-0-0) -> int ",
                "template<type-parameter-0-0><int>#deduce/e1 rows=1 unaccounted=1 diverged rejected cert=0",
            ),
        ] {
            assert!(out.lines().any(|line| line == sample), "missing {sample:?}\n{out}");
        }
    }

    #[test]
    fn rollback_retains_and_charges_a_lost_attempt_edge() {
        let mut t = table(true);
        let candidate = DeclId::new(3);
        let caller = DeclId::new(2);
        let mark = t.mark(5);
        let failed_entry = dep_entry(&mut t);
        let edge = SubstDelegation {
            kind: SubstKind::Alias,
            template: candidate,
            args: args(1),
            extra: 0,
        };
        let already_missing = SubstDelegation { args: args(2), ..edge };
        t.commit_subst_with_account(
            edge.kind,
            SubstOutcome::Failed,
            edge.template,
            edge.args,
            edge.extra,
            &[],
            &[],
            SubstAccountCommit {
                unaccounted: 0,
                failure: Some(SubstFail {
                    entry: Some(failed_entry),
                    child: SubstFail::NO_CHILD,
                    reason: crate::written_refs::FailReason::MISMATCH,
                }),
                ..Default::default()
            },
        )
        .unwrap();
        t.commit_subst_with_account(
            SubstKind::DefaultArg,
            SubstOutcome::Substituted,
            caller,
            args(1),
            1,
            &[],
            &[],
            SubstAccountCommit {
                unaccounted: 1,
                delegations: &[edge, already_missing],
                ..Default::default()
            },
        )
        .unwrap();

        t.truncate(mark);
        let kept = t.subst_key_of(SubstKind::DefaultArg, caller, args(1), 1).unwrap();
        assert_eq!(t.subst_delegation_key(edge), None);
        assert_eq!(t.subst_delegations(kept), &[edge, already_missing]);
        assert_eq!(t.subst_key(kept).unaccounted(), Some(2));
        t.truncate(mark);
        assert_eq!(t.subst_key(kept).unaccounted(), Some(2));
    }

    /// A check that was trivial in a trial is judged anew once the trial is
    /// rolled back; one made before the mark keeps its answer, also when it
    /// is made again after the mark (§18.14.4, WP-6214).
    #[test]
    fn rollback_drops_the_judged_checks_past_the_mark() {
        let c = DeclId::new(3);
        let mut t = table(true);
        t.note_judged_check(c, args(2));
        let mark = t.mark(100);
        t.note_judged_check(c, args(1));
        t.note_judged_check(c, args(2));
        assert_eq!(t.judged_checks_sorted(), [(c, args(1)), (c, args(2))]);
        let later = t.mark(100);
        t.note_judged_check(c, args(3));
        t.truncate(later);
        assert_eq!(t.judged_checks_sorted(), [(c, args(1)), (c, args(2))]);
        t.truncate(mark);
        assert_eq!(t.judged_checks_sorted(), [(c, args(2))]);
        // A check made after a rollback is not older than the next mark.
        let mark = t.mark(100);
        t.note_judged_check(c, args(1));
        t.truncate(mark);
        assert_eq!(t.judged_checks_sorted(), [(c, args(2))]);
        // The lower of two marks that the use graph has not read counts.
        t.note_judged_check(c, args(1));
        t.truncate(t.mark(100));
        let _ = t.take_discard_rollback();
        let (low, high) = (mark, t.mark(100));
        t.note_discard_rollback(u32::MAX, high);
        t.note_discard_rollback(u32::MAX, low);
        assert_eq!(t.take_discard_rollback().map(|(_, m)| m.judged_checks), Some(1));
        // Keys off: nothing is kept.
        let mut off = table(false);
        off.note_judged_check(c, args(1));
        assert!(off.judged_checks_sorted().is_empty());
    }

    /// §18.14.11 (WP-4666 / WP-4787): report-only census counters stay zero
    /// when keys are off, increment when keys are on, and appear in
    /// `dump_census`.
    #[test]
    fn wp4666_census_counters_are_counted_and_dumped() {
        let mut off = table(false);
        off.note_subst_withheld_run();
        off.note_subst_inert_key_commit();
        off.note_subst_dependent_no_account_commit();
        off.note_subst_failed_run_no_remark();
        assert_eq!(off.subst_withheld_runs(), 0);
        assert_eq!(off.subst_inert_key_commits(), 0);
        assert_eq!(off.subst_dependent_no_account_commits(), 0);
        assert_eq!(off.subst_failed_run_no_remark(), 0);

        let mut on = table(true);
        on.note_subst_withheld_run();
        on.note_subst_withheld_run();
        on.note_subst_inert_key_commit();
        on.note_subst_dependent_no_account_commit();
        on.note_subst_failed_run_no_remark();
        assert_eq!(on.subst_withheld_runs(), 2);
        assert_eq!(on.subst_inert_key_commits(), 1);
        assert_eq!(on.subst_dependent_no_account_commits(), 1);
        assert_eq!(on.subst_failed_run_no_remark(), 1);

        let ast = crate::Ast::new(
            std::sync::Arc::new(kiln_source::symbol::Interner::new()),
            crate::types::TypeContext::default(),
        );
        let census = on.dump_census(&ast);
        assert!(census.contains("census-withheld-run 2\n"), "{census}");
        assert!(census.contains("census-inert-key-commits 1\n"), "{census}");
        assert!(census.contains("census-dependent-no-account-commits 1\n"), "{census}");
        assert!(census.contains("census-failed-run-no-remark 1\n"), "{census}");
        assert!(census.contains("census-late-charges 0\n"), "{census}");
        assert!(census.contains("census-naming-audit-misses 0\n"), "{census}");
    }

    /// §18.14.11 (WP-5093): dropped `note_extent_miss` events and naming audit
    /// misses are ignored while keys are off and printed in `dump_census`
    /// while keys are on.
    #[test]
    fn wp5093_extent_drops_and_naming_audit_counters_are_dumped() {
        use crate::written_refs::{ExtentDropDeclKind, ExtentDropHolder};

        let mut off = table(false);
        off.note_extent_drop(ExtentDropHolder::None, ExtentDropDeclKind::Function);
        off.note_naming_audit_miss();
        assert_eq!(off.extent_drop_holders(), [0; ExtentDropHolder::ALL.len()]);
        assert_eq!(off.extent_drop_decls(), [0; ExtentDropDeclKind::ALL.len()]);
        assert_eq!(off.naming_audit_misses(), 0);

        let mut on = table(true);
        on.note_extent_drop(ExtentDropHolder::None, ExtentDropDeclKind::Function);
        on.note_extent_drop(ExtentDropHolder::Blocked, ExtentDropDeclKind::Var);
        on.note_extent_drop(ExtentDropHolder::Repeat, ExtentDropDeclKind::Alias);
        on.note_extent_drop(ExtentDropHolder::None, ExtentDropDeclKind::Function);
        on.note_naming_audit_miss();
        assert_eq!(on.extent_drop_holders(), [2, 1, 1]);
        assert_eq!(on.extent_drop_decls()[ExtentDropDeclKind::Function as usize], 2);
        assert_eq!(on.extent_drop_decls()[ExtentDropDeclKind::Var as usize], 1);
        assert_eq!(on.extent_drop_decls()[ExtentDropDeclKind::Alias as usize], 1);
        assert_eq!(on.naming_audit_misses(), 1);

        let ast = crate::Ast::new(
            std::sync::Arc::new(kiln_source::symbol::Interner::new()),
            crate::types::TypeContext::default(),
        );
        let census = on.dump_census(&ast);
        assert!(
            census.contains(
                "census-extent-drops none=2 blocked=1 repeat=1  by-decl: ns=0 class=0 class-tmpl=0 fn=2 fn-tmpl=0 var=1 var-tmpl=0 alias=1 enum=0 field=0 param=0 concept=0 other=0\n"
            ),
            "{census}"
        );
        assert!(census.contains("census-naming-audit-misses 1\n"), "{census}");
    }

    /// §18.14.11 (WP-5107): a key marked `diverged` after an extent
    /// conserved it as certified is one late charge, counted once; a key no
    /// extent conserved is not counted.
    #[test]
    fn wp5107_late_charges_count_conserved_keys_that_diverge() {
        let commit = |t: &mut WrittenRefs, template: u32| {
            t.commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                DeclId::new(template),
                ArgListId::new(1),
                0,
                &[],
                &[],
                SubstAccountCommit { unaccounted: 0, ..Default::default() },
            )
            .unwrap()
        };
        let mut t = table(true);
        let conserved = commit(&mut t, 2);
        let other = commit(&mut t, 3);
        t.note_subst_conserved_certified(conserved);
        assert_eq!(t.subst_late_charges(), 0);
        t.mark_subst_diverged(other);
        assert_eq!(t.subst_late_charges(), 0);
        t.mark_subst_diverged(conserved);
        t.mark_subst_diverged(conserved);
        assert_eq!(t.subst_late_charges(), 1);
        assert_eq!(t.subst_key(conserved).unaccounted(), Some(1));
    }

    /// §18.14.11 (WP-5838): a key relies on the keys attempted at its own
    /// selection place, not only on those it delegates to. A walk over the
    /// delegations alone finds nothing on `outer`, which is not certified; a
    /// `BaseClause` attempt is no such edge.
    #[test]
    fn a_key_relies_on_a_charged_attempt_at_its_own_place() {
        let commit = |t: &mut WrittenRefs, kind, template: u32, unaccounted: u16| {
            t.commit_subst_with_account(
                kind,
                SubstOutcome::Substituted,
                DeclId::new(template),
                ArgListId::new(1),
                0,
                &[],
                &[],
                SubstAccountCommit { unaccounted, ..Default::default() },
            )
            .unwrap()
        };
        let mut t = table(true);
        let charged = commit(&mut t, SubstKind::Alias, 2, 1);
        let base = commit(&mut t, SubstKind::BaseClause, 3, 1);
        let outer = commit(&mut t, SubstKind::Alias, 4, 0);
        let class = commit(&mut t, SubstKind::Alias, 5, 0);
        for (place, key) in [(outer, charged), (class, base)] {
            assert!(t.link_attempt(
                SelectionPlace::Subst(place),
                key,
                AttemptOwner::Key { key: Some(place), spec_mark: 0, tl_mark: 0 },
                |d| d,
                |_| None,
            ));
        }
        for k in [outer, class] {
            assert_eq!(t.subst_key(k).unaccounted(), Some(0));
            assert!(!t.subst_diverged(k) && t.subst_delegations(k).is_empty());
        }
        let ast = crate::Ast::new(
            std::sync::Arc::new(kiln_source::symbol::Interner::new()),
            crate::types::TypeContext::default(),
        );
        let cert = t.subst_certified(&ast);
        assert!(!cert[charged.index()] && !cert[base.index()]);
        assert!(!cert[outer.index()], "the attempt at its place takes the certificate");
        assert!(cert[class.index()], "a `BaseClause` attempt does not");
    }

    /// §18.14.12 (WP-5838): a bare missing place charges its key's account
    /// once, whatever other marks come before or after it; an exempt reason
    /// charges nothing; an account of `?` stays; a `diverged` mark adds its
    /// own one; and an extent that conserved the key hears of it.
    #[test]
    fn a_bare_missing_place_charges_its_key_once() {
        let commit = |t: &mut WrittenRefs, template: u32, unaccounted: u16| {
            t.commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                DeclId::new(template),
                ArgListId::new(1),
                0,
                &[],
                &[],
                SubstAccountCommit { unaccounted, ..Default::default() },
            )
            .unwrap()
        };
        let account = |t: &WrittenRefs, k| t.subst_key(k).unaccounted();
        let mut t = table(true);

        let twice = commit(&mut t, 2, 0);
        assert!(!t.subst_place_charged(twice) && t.subst_rows_accounted(twice));
        t.note_subst_conserved_certified(twice);
        t.note_place_incomplete(twice, PlaceIncomplete::Unplaced);
        t.note_place_incomplete(twice, PlaceIncomplete::Unplaced);
        t.note_place_incomplete(twice, PlaceIncomplete::UnsweptHook);
        assert_eq!(account(&t, twice), Some(1));
        assert_eq!(t.subst_place_incomplete(twice), Some(PlaceIncomplete::Unplaced));
        assert!(t.subst_place_charged(twice) && t.subst_rows_accounted(twice));
        assert_eq!(t.subst_late_charges(), 1);

        let exempt = commit(&mut t, 3, 0);
        for reason in PlaceIncomplete::ALL.into_iter().filter(|r| r.is_exempt()) {
            t.note_place_incomplete(exempt, reason);
            assert_eq!(account(&t, exempt), Some(0), "{reason:?}");
        }
        t.note_place_incomplete(exempt, PlaceIncomplete::Unplaced);
        assert_eq!(account(&t, exempt), Some(1));

        let unknown = commit(&mut t, 4, crate::written_refs::SUBST_NO_ACCOUNT);
        t.note_place_incomplete(unknown, PlaceIncomplete::Unplaced);
        assert_eq!(account(&t, unknown), None);
        assert!(!t.subst_rows_accounted(unknown));

        // Beside other charges, and never taken back with them.
        let both = commit(&mut t, 5, 2);
        t.note_place_incomplete(both, PlaceIncomplete::Unplaced);
        t.mark_subst_diverged(both);
        assert_eq!(account(&t, both), Some(4));
        assert!(!t.subst_rows_accounted(both));
        t.adjust_subst_unaccounted(both, -100);
        assert_eq!(account(&t, both), Some(2));
    }

    /// WP-5838: a rollback that drops keys keeps the mark and the charge of
    /// each key that stays, and does not count them again.
    #[test]
    fn a_rollback_keeps_the_charge_of_a_missing_place() {
        let mut t = table(true);
        dep_entry(&mut t);
        let mark = t.mark(5);
        let gone = dep_entry(&mut t);
        let done = SubstOutcome::Substituted;
        let commit = |t: &mut WrittenRefs, template: u32, rows: &[SubstRef]| {
            let account = SubstAccountCommit { unaccounted: 0, ..Default::default() };
            let (kind, template) = (SubstKind::Alias, DeclId::new(template));
            t.commit_subst_with_account(kind, done, template, args(1), 0, rows, &[], account)
                .unwrap()
        };
        let dropped = commit(&mut t, 2, &[row(gone, 7)]);
        let kept = commit(&mut t, 3, &[]);
        let before = t.subst_key(kept).unaccounted().unwrap();
        for key in [dropped, kept] {
            t.note_place_incomplete(key, PlaceIncomplete::Unplaced);
        }
        assert_eq!(t.subst_key(kept).unaccounted(), Some(before + 1));
        t.truncate(mark);
        assert!(t.subst_key_of(SubstKind::Alias, DeclId::new(2), args(1), 0).is_none());
        let now = t.subst_key_of(SubstKind::Alias, DeclId::new(3), args(1), 0).unwrap();
        assert_ne!(now, kept);
        t.note_place_incomplete(now, PlaceIncomplete::Unplaced);
        assert!(t.subst_place_charged(now));
        assert_eq!(t.subst_key(now).unaccounted(), Some(before + 1));
    }

    /// §18.14.12 (WP-5838): a mark a loader restores is in the stored account
    /// already, except on an account of zero.
    #[test]
    fn a_restored_missing_place_is_not_charged_again() {
        let mut t = table(true);
        for (template, stored, want) in [(2, 3, 3), (3, 1, 1), (4, 0, 1)] {
            let key = t
                .commit_subst_with_account(
                    SubstKind::Alias,
                    SubstOutcome::Substituted,
                    DeclId::new(template),
                    ArgListId::new(1),
                    0,
                    &[],
                    &[],
                    SubstAccountCommit { unaccounted: stored, ..Default::default() },
                )
                .unwrap();
            t.restore_place_incomplete(key, PlaceIncomplete::Unplaced);
            assert_eq!(t.subst_key(key).unaccounted(), Some(want));
            t.note_place_incomplete(key, PlaceIncomplete::Unplaced);
            assert_eq!(t.subst_key(key).unaccounted(), Some(want));
        }
    }

    /// §18.14.12 (WP-5838), the end of the unit: a key that is not placed yet
    /// is not charged, and is not charged at the end when it got a place in
    /// between; one that never got a place or a reason is; a key marked at one
    /// site and linked at another stays charged.
    #[test]
    fn keys_without_a_place_are_charged_at_the_end_of_the_unit() {
        use super::super::SelectionPlace;
        let mut t = table(true);
        let entry = dep_entry(&mut t);
        let commit = |t: &mut WrittenRefs, template: u32| {
            t.commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                DeclId::new(template),
                ArgListId::new(1),
                0,
                &[],
                &[],
                SubstAccountCommit { unaccounted: 0, ..Default::default() },
            )
            .unwrap()
        };
        let later = commit(&mut t, 2);
        let never = commit(&mut t, 3);
        let elsewhere = commit(&mut t, 4);
        let reasoned = commit(&mut t, 5);
        t.note_place_incomplete(elsewhere, PlaceIncomplete::Unplaced);
        t.note_place_incomplete(reasoned, PlaceIncomplete::ConstEval);
        assert!(!t.subst_place_charged(later));
        for key in [later, elsewhere] {
            t.restore_selection_attempt_link(SelectionPlace::Written(entry), key);
        }
        t.mark_keys_without_a_place();
        t.mark_keys_without_a_place();
        for (key, want) in [(later, 0), (never, 1), (elsewhere, 1), (reasoned, 0)] {
            assert_eq!(t.subst_key(key).unaccounted(), Some(want));
        }
        assert_eq!(t.subst_place_incomplete(later), None);
        assert!(t.subst_place_charged(never) && t.subst_place_charged(elsewhere));
        assert_eq!(t.subst_place_incomplete(reasoned), Some(PlaceIncomplete::ConstEval));
        assert!(!t.subst_place_charged(reasoned));
    }

    /// §18.14.12 (WP-5838): a key gap (a prefix or a module unit without keys)
    /// leaves the unplaced keys of the unit unmarked at its end, because their
    /// places can be what is missing from the table.
    #[test]
    fn keys_without_a_place_are_not_charged_behind_a_key_gap() {
        for gap in [false, true] {
            let mut t = table(true);
            if gap {
                t.note_unrecorded_keys(Unrecorded::PrefixKeys { files: 1 });
            }
            assert_eq!(t.subst_keys_complete(), !gap);
            let key = t
                .commit_subst_with_account(
                    SubstKind::Alias,
                    SubstOutcome::Substituted,
                    DeclId::new(2),
                    args(1),
                    0,
                    &[],
                    &[],
                    SubstAccountCommit { unaccounted: 0, ..Default::default() },
                )
                .unwrap();
            t.mark_keys_without_a_place();
            assert_eq!(t.subst_place_charged(key), !gap);
            assert_eq!(t.subst_key(key).unaccounted(), Some(u16::from(!gap)));
        }
    }

    /// §18.14.11 (WP-4998, WP-5838): a late target takes the charge of its
    /// waiting edge back and nothing below it: not the one of a `diverged`
    /// mark and not the one of a bare missing place. The third column is a
    /// module image's unknown reason byte on an account that holds the
    /// waiting edge only: that one unit is kept as the charge of the place.
    #[test]
    fn a_settled_delegation_keeps_the_charge_of_a_missing_place() {
        for (diverged, live, unknown, want) in [
            (false, false, false, 0),
            (true, false, false, 1),
            (false, true, false, 1),
            (true, true, false, 2),
            (false, false, true, 1),
        ] {
            let mut t = table(true);
            let commit = |t: &mut WrittenRefs, template: u32, unaccounted: u16| {
                let account = SubstAccountCommit { unaccounted, ..Default::default() };
                let (kind, done) = (SubstKind::Alias, SubstOutcome::Substituted);
                t.commit_subst_with_account(
                    kind,
                    done,
                    DeclId::new(template),
                    args(1),
                    0,
                    &[],
                    &[],
                    account,
                )
                .unwrap()
            };
            let caller = commit(&mut t, 2, 1);
            let target = SubstDelegation {
                kind: SubstKind::Alias,
                template: DeclId::new(3),
                args: args(1),
                extra: 0,
            };
            t.note_subst_unlinked_delegation(caller, target);
            if diverged {
                t.mark_subst_diverged(caller);
            }
            if live {
                t.note_place_incomplete(caller, PlaceIncomplete::Unplaced);
            }
            if unknown {
                t.restore_place_incomplete(caller, PlaceIncomplete::from_u8_fail_closed(250));
                assert_eq!(t.subst_key(caller).unaccounted(), Some(1));
            }
            commit(&mut t, 3, 0);
            let what = format!("diverged {diverged}, live {live}, unknown {unknown}");
            assert_eq!(t.subst_key(caller).unaccounted(), Some(want), "{what}");
            assert_eq!(t.subst_place_charged(caller), live || unknown, "{what}");
        }
    }

    /// spec/ast.md §18.14.1, §18.14.2: a key is 24 bytes and a keyed row is
    /// 32 bytes.
    #[test]
    fn sizes() {
        assert_eq!(size_of::<SubstKey>(), 24);
        assert_eq!(size_of::<SubstRef>(), 32);
        // §18.14.10: a root slot is 12 bytes, a root's span 8.
        assert_eq!(size_of::<RootSlot>(), 12);
    }

    /// §18.14.10: a root is committed with its key, one span per key (an
    /// empty root too), read back by `subst_root`; a refused commit keeps
    /// no slot; a rollback keeps the kept keys' roots and drops the
    /// others'; the memory row counts slots.
    #[test]
    fn roots_are_committed_with_their_keys() {
        let mut t = table(true);
        let first = dep_entry(&mut t);
        let mark = t.mark(5);
        let second = dep_entry(&mut t);
        let (pm, done) = (SubstKind::PartialMatch, SubstOutcome::Substituted);
        let r1 = [RootSlot::args(args(4)), RootSlot::args(args(5))];
        let r3 = [
            RootSlot::NOT_REACHED,
            RootSlot::FAILED,
            RootSlot::ty(crate::ids::QualType::unqual(crate::ids::TypeId::new(12))),
        ];
        let k1 = t.commit_subst(pm, done, DeclId::new(3), args(1), 0, &[row(second, 7)], &r1);
        let k2 = t.commit_subst(pm, done, DeclId::new(3), args(2), 0, &[], &[]);
        let k3 = t.commit_subst(pm, done, DeclId::new(3), args(3), 0, &[row(first, 8)], &r3);
        let (k1, k2, k3) = (k1.unwrap(), k2.unwrap(), k3.unwrap());
        assert_eq!(t.subst_root(k1), &r1);
        assert!(t.subst_root(k2).is_empty());
        assert_eq!(t.subst_root(k3), &r3);
        assert_eq!(t.subst_root(k1)[1].as_args(), Some(args(5)));
        assert_eq!(t.subst_root(k3)[0].as_args(), None);
        assert_eq!(t.commit_subst(pm, done, DeclId::new(3), args(1), 0, &[], &r3), None);
        let rows = t.roots_mem_rows().expect("keys on");
        assert_eq!((rows[0].name.as_str(), rows[0].count), ("written_refs.roots", 5));
        assert_eq!(rows[0].live_bytes, 3 * 8 + 5 * 12);
        // Rolled back past the second entry: the first key goes, its root
        // with it.
        t.truncate(mark);
        let kept: Vec<(u32, Vec<RootSlot>)> =
            t.subst_keys().map(|(id, k)| (k.args.index(), t.subst_root(id).to_vec())).collect();
        assert_eq!(kept, [(2, vec![]), (3, r3.to_vec())]);
        assert_eq!(t.roots_mem_rows().expect("keys on")[0].count, 3);
    }

    /// §18.14.10: the runs that did not complete are counted by kind (keys
    /// on only), into a row without bytes.
    #[test]
    fn not_completed_runs_are_counted() {
        let mut t = table(true);
        t.note_subst_not_completed(SubstKind::PartialMatch);
        t.note_subst_not_completed(SubstKind::PartialMatch);
        t.note_subst_not_completed(SubstKind::Alias);
        assert_eq!(t.subst_not_completed(SubstKind::PartialMatch), 2);
        assert_eq!(t.subst_not_completed(SubstKind::Alias), 1);
        assert_eq!(t.subst_not_completed(SubstKind::DefaultArg), 0);
        let rows = t.roots_mem_rows().expect("keys on");
        assert_eq!(
            (rows[1].name.as_str(), rows[1].count, rows[1].live_bytes),
            ("written_refs.subst.not_completed", 3, 0)
        );
        let mut off = table(false);
        off.note_subst_not_completed(SubstKind::PartialMatch);
        assert_eq!(off.subst_not_completed(SubstKind::PartialMatch), 0);
        assert!(off.roots_mem_rows().is_none());
    }

    /// §18.14.4: a commit makes one contiguous run, read back by
    /// `subst_rows`; an empty run is a key too, between two keys with rows
    /// and as the last key; an identity is committed once.
    #[test]
    fn commit_makes_one_run_per_key_and_refuses_a_second() {
        let mut t = table(true);
        let (first, second) = (dep_entry(&mut t), dep_entry(&mut t));
        let alias = SubstKind::Alias;
        let done = SubstOutcome::Substituted;
        let k1 = t.commit_subst(
            alias,
            done,
            DeclId::new(3),
            args(1),
            0,
            &[row(first, 7), row(second, 8)],
            &[],
        );
        let k2 = t.commit_subst(SubstKind::DefaultArg, done, DeclId::new(3), args(1), 9, &[], &[]);
        let k3 = t.commit_subst(alias, done, DeclId::new(3), args(2), 0, &[row(second, 9)], &[]);
        let k4 =
            t.commit_subst(SubstKind::PartialMatch, done, DeclId::new(4), args(2), 5, &[], &[]);
        let (k1, k2, k3, k4) = (k1.unwrap(), k2.unwrap(), k3.unwrap(), k4.unwrap());
        assert_eq!(t.subst_rows(k1), &[row(first, 7), row(second, 8)]);
        assert!(t.subst_rows(k2).is_empty());
        assert_eq!(t.subst_rows(k3), &[row(second, 9)]);
        assert!(t.subst_rows(k4).is_empty());
        assert_eq!(t.subst_key_len(), 4);
        assert_eq!(t.subst_key(k2).parameter(), Some(DeclId::new(9)));
        assert_eq!(t.subst_key(k4).deduced(), Some(args(5)));
        // Refused: the same identity, whatever the rows; a `PartialMatch`'s
        // payload is not part of its identity, a `DefaultArg`'s is.
        assert_eq!(t.commit_subst(alias, done, DeclId::new(3), args(1), 0, &[], &[]), None);
        assert_eq!(
            t.commit_subst(SubstKind::PartialMatch, done, DeclId::new(4), args(2), 6, &[], &[]),
            None
        );
        assert!(
            t.commit_subst(SubstKind::DefaultArg, done, DeclId::new(3), args(1), 10, &[], &[])
                .is_some()
        );
        assert_eq!(t.subst_key_of(alias, DeclId::new(3), args(2), 0), Some(k3));
        assert_eq!(t.subst_key_of(SubstKind::PartialMatch, DeclId::new(4), args(2), 77), Some(k4));
        assert_eq!(t.subst_rows_of(second).map(|(id, _)| id).collect::<Vec<_>>(), [k1, k3]);
        assert_eq!(t.subst_rows_naming(DeclId::new(8)).count(), 1);
        let ids: Vec<SubstKeyId> = t.subst_keys().map(|(id, _)| id).collect();
        assert_eq!(ids.len(), 5);
    }

    /// §18.14.5: rolling back the table drops every key with a dropped
    /// entry's row whole, compacts the rows, keeps the others' ids
    /// readable, and drops the expanded nodes of dropped entries.
    #[test]
    fn truncate_drops_whole_keys() {
        let mut t = table(true);
        let first = dep_entry(&mut t);
        let mark = t.mark(5);
        let second = dep_entry(&mut t);
        let done = SubstOutcome::Substituted;
        let alias = SubstKind::Alias;
        let _ = t.commit_subst(
            alias,
            done,
            DeclId::new(3),
            args(1),
            0,
            &[row(first, 7), row(second, 8)],
            &[],
        );
        let _ = t.commit_subst(alias, done, DeclId::new(3), args(2), 0, &[], &[]);
        let _ = t.commit_subst(alias, done, DeclId::new(3), args(3), 0, &[row(first, 9)], &[]);
        t.note_pattern_node(PatternNode::Decl(DeclId::new(2)), second);
        t.note_expanded_node(PatternNode::Decl(DeclId::new(2)));
        t.truncate(mark);
        assert_eq!(t.subst_key_len(), 2);
        let kept: Vec<(u32, Vec<SubstRef>)> =
            t.subst_keys().map(|(id, key)| (key.args.index(), t.subst_rows(id).to_vec())).collect();
        assert_eq!(kept, [(2, vec![]), (3, vec![row(first, 9)])]);
        assert_eq!(
            t.subst_key_of(alias, DeclId::new(3), args(3), 0).map(SubstKeyId::index),
            Some(1)
        );
        assert_eq!(t.subst_key_of(alias, DeclId::new(3), args(1), 0), None);
        assert!(!t.is_expanded_node(PatternNode::Decl(DeclId::new(2))));
    }

    /// §18.9.3 (WP-4987): a rollback drops the caller events of an
    /// instantiation declared after the mark, and those of one declared
    /// before it whose events name a delegation target declared after it;
    /// an instantiation and targets both before the mark keep theirs, in
    /// order.
    #[test]
    fn truncate_drops_caller_events_past_the_mark() {
        let mut t = table(true);
        let _ = dep_entry(&mut t);
        let mark = t.mark(5);
        let edge = |template: u32| {
            CallerEvent::Edge(SubstDelegation {
                kind: SubstKind::Alias,
                template: DeclId::new(template),
                args: args(1),
                extra: 0,
            })
        };
        let reach = InstReach::Definition;
        // (a) The instantiation is declared after the mark.
        t.note_inst_caller_event(DeclId::new(7), reach, CallerEvent::Miss);
        // (b) Declared before it, delegating to a target declared after it.
        t.note_inst_caller_event(DeclId::new(3), reach, edge(2));
        t.note_inst_caller_event(DeclId::new(3), reach, edge(8));
        // (c) Both before it (the mark's last declaration included).
        t.note_inst_caller_event(DeclId::new(4), reach, edge(5));
        t.note_inst_caller_event(DeclId::new(4), reach, CallerEvent::Miss);
        t.note_inst_caller_event(DeclId::new(5), InstReach::Body, CallerEvent::Miss);
        assert_eq!(t.sorted_inst_caller_events().len(), 4);
        t.truncate(mark);
        assert_eq!(
            t.sorted_inst_caller_events(),
            [
                ((DeclId::new(4), reach), vec![edge(5), CallerEvent::Miss]),
                ((DeclId::new(5), InstReach::Body), vec![CallerEvent::Miss]),
            ]
        );
        assert!(t.inst_caller_events(DeclId::new(7), reach).is_empty());
        assert!(t.inst_caller_events(DeclId::new(3), reach).is_empty());
    }

    /// §18.9.3 (WP-4999): dedup of `Edge`, `Miss`, and `Inst` holds past the
    /// linear threshold (hash index), self-links are rejected, and a rollback
    /// cascades across `Inst` links to a fixed point.
    #[test]
    fn caller_event_set_dedup_past_limit_and_rollback_cascade() {
        let mut t = table(true);
        let _ = dep_entry(&mut t);
        let reach = InstReach::Definition;
        // Dedup past INST_CALLER_HASH_THRESHOLD (= 16).
        let host = DeclId::new(1);
        assert!(!t.note_inst_caller_event(host, reach, CallerEvent::Inst(host, reach)));
        for i in 2..=24 {
            assert!(t.note_inst_caller_event(
                host,
                reach,
                CallerEvent::Inst(DeclId::new(i), reach)
            ));
        }
        assert!(t.note_inst_caller_event(host, reach, CallerEvent::Miss));
        assert!(!t.note_inst_caller_event(host, reach, CallerEvent::Miss));
        assert!(!t.note_inst_caller_event(host, reach, CallerEvent::Inst(DeclId::new(2), reach)));
        assert!(!t.note_inst_caller_event(host, reach, CallerEvent::Inst(DeclId::new(24), reach)));
        assert_eq!(t.inst_caller_events(host, reach).len(), 24);

        // Rollback cascade: 2 -> 3 -> 4 (4 has a target past mark=5), plus
        // surviving 5. Dropping 4 cascades to 3 and 2, leaving only 5.
        let mut t2 = table(true);
        let _ = dep_entry(&mut t2);
        let mark = t2.mark(5);
        assert!(t2.note_inst_caller_event(DeclId::new(6), reach, CallerEvent::Miss));
        assert!(t2.note_inst_caller_event(
            DeclId::new(4),
            reach,
            CallerEvent::Inst(DeclId::new(6), reach)
        ));
        assert!(t2.note_inst_caller_event(
            DeclId::new(3),
            reach,
            CallerEvent::Inst(DeclId::new(4), reach)
        ));
        assert!(t2.note_inst_caller_event(
            DeclId::new(2),
            reach,
            CallerEvent::Inst(DeclId::new(3), reach)
        ));
        assert!(t2.note_inst_caller_event(DeclId::new(5), reach, CallerEvent::Miss));
        t2.truncate(mark);
        assert_eq!(
            t2.sorted_inst_caller_events(),
            [((DeclId::new(5), reach), vec![CallerEvent::Miss])]
        );
    }

    /// §18.14.7: with the table on and keys off nothing is kept or
    /// allocated, and there is no memory row; keys on, the row is there
    /// with 0 rows until a key with rows commits.
    #[test]
    fn keys_off_allocates_nothing() {
        let mut t = table(false);
        let a = dep_entry(&mut t);
        let s = SubstOutcome::Substituted;
        assert_eq!(
            t.commit_subst(SubstKind::Alias, s, DeclId::new(3), args(1), 0, &[row(a, 7)], &[]),
            None
        );
        t.note_expanded_node(PatternNode::Decl(DeclId::new(2)));
        assert_eq!(t.subst_mem(), (0, 0));
        assert!(t.subst_mem_row().is_none());
        // The sub-switch needs the table.
        let mut off = WrittenRefs::default();
        off.set_keys_on(true);
        assert!(!off.subst_keys_on());
        let on = table(true);
        let r = on.subst_mem_row().expect("keys on");
        assert_eq!((r.name.as_str(), r.count, r.live_bytes), ("written_refs.subst", 0, 0));
    }

    /// §18.14.5: the key gaps are listed (keys on only) and make the keyed
    /// table incomplete; they do not make the main table's gap rows.
    #[test]
    fn key_gaps_are_listed() {
        let mut t = table(true);
        assert!(t.subst_keys_complete());
        t.note_unrecorded_keys(Unrecorded::PrefixKeys { files: 2 });
        t.set_prefix_files(4);
        assert_eq!(t.unrecorded(), &[Unrecorded::PrefixKeys { files: 4 }]);
        assert!(!t.subst_keys_complete());
        assert!(t.unrecorded()[0].keys_only());
        let mut off = table(false);
        off.note_unrecorded_keys(Unrecorded::ModuleKeysLeftOut {
            module: "M".into(),
            keys: 1,
            rows: 2,
        });
        assert!(off.unrecorded().is_empty());
    }

    /// WP-4245: `RegionSpan` is 12 bytes, `SubstKey` stays 24 bytes,
    /// `unaccounted()` distinguishes `0xFFFF` (`None`) from counts, regions,
    /// `outer_bound` and delegations round-trip, keys-off allocates nothing,
    /// and truncation drops regions, `outer_bound` and zero-row keys whose
    /// region lost an entry.
    #[test]
    fn account_regions_outer_bound_delegations_and_truncate() {
        assert_eq!(size_of::<SubstKey>(), 24);
        assert_eq!(size_of::<RegionSpan>(), 12);
        // Keys off: nothing allocated even when calling region/outer_bound/commit.
        let mut off = table(false);
        let e0 = dep_entry(&mut off);
        off.set_subst_region(
            DeclId::new(3),
            &[RegionSpan { lo: 0, hi: 1, part: RegionPart::Args, index: 0 }],
        );
        off.set_outer_bound(DeclId::new(4), &[OuterBoundEntry { entry: e0, spec: DeclId::new(2) }]);
        assert!(!off.has_subst_region(DeclId::new(3)));
        assert!(off.subst_outer_bound_of(DeclId::new(4)).is_empty());
        assert_eq!(off.subst_mem(), (0, 0));
        assert!(off.subst_account_mem_rows().is_none());

        // Keys on: regions, outer_bound, delegations, unaccounted, truncation.
        let mut t = table(true);
        let first = dep_entry(&mut t);
        let mark = t.mark(5);
        let second = dep_entry(&mut t);
        let pm = SubstKind::PartialMatch;
        let done = SubstOutcome::Substituted;
        let d_kept = DeclId::new(2);
        let d_drop = DeclId::new(3);
        let d_mem = DeclId::new(4);
        t.set_subst_region(
            d_kept,
            &[RegionSpan { lo: 0, hi: 1, part: RegionPart::Args, index: 0 }],
        );
        t.set_subst_region(
            d_drop,
            &[RegionSpan { lo: 0, hi: 2, part: RegionPart::Args, index: 0 }],
        );
        t.set_outer_bound(d_mem, &[OuterBoundEntry { entry: second, spec: DeclId::new(1) }]);
        let deleg = SubstDelegation {
            kind: SubstKind::Alias,
            template: DeclId::new(5),
            args: args(1),
            extra: 0,
        };
        let k_kept = t
            .commit_subst_with_account(
                pm,
                done,
                d_kept,
                args(1),
                0,
                &[row(first, 7)],
                &[],
                SubstAccountCommit {
                    unaccounted: 0,
                    foreign: 1,
                    delegations: &[deleg],
                    ..Default::default()
                },
            )
            .unwrap();
        // Zero-row key whose region covers `second` (which will be truncated!).
        let k_zero_drop = t
            .commit_subst_with_account(
                pm,
                done,
                d_drop,
                args(2),
                0,
                &[],
                &[],
                SubstAccountCommit { unaccounted: 2, misses: 1, ..Default::default() },
            )
            .unwrap();
        // Key with no account (`0xFFFF`).
        let k_noacc = t.commit_subst(pm, done, DeclId::new(5), args(3), 0, &[], &[]).unwrap();
        assert_eq!(t.subst_key(k_kept).unaccounted(), Some(0));
        assert_eq!(t.subst_foreign(k_kept), 1);
        assert_eq!(t.subst_delegations(k_kept), &[deleg]);
        assert_eq!(t.subst_key(k_zero_drop).unaccounted(), Some(2));
        assert_eq!(t.subst_misses(k_zero_drop), 1);
        assert_eq!(t.subst_key(k_noacc).unaccounted(), None);
        assert_eq!(t.subst_key(k_noacc).unaccounted_raw(), super::super::SUBST_NO_ACCOUNT);
        let reg: Vec<_> = t.subst_region_for(d_drop, pm).collect();
        assert_eq!(reg, [(first, RegionPart::Args, 0), (second, RegionPart::Args, 0)]);

        // Truncate past `second`: `d_drop`'s region, `d_mem`'s outer_bound, and
        // the zero-row key `k_zero_drop` MUST all be dropped!
        t.truncate(mark);
        assert!(t.has_subst_region(d_kept));
        assert!(!t.has_subst_region(d_drop));
        assert!(t.subst_outer_bound_of(d_mem).is_empty());
        assert_eq!(t.subst_key_len(), 2);
        let k_kept_after = t.subst_key_of(pm, d_kept, args(1), 0).unwrap();
        assert_eq!(t.subst_foreign(k_kept_after), 1);
        assert_eq!(t.subst_delegations(k_kept_after), &[deleg]);
        assert_eq!(t.subst_key_of(pm, d_drop, args(2), 0), None);
        let k_noacc_after = t.subst_key_of(pm, DeclId::new(5), args(3), 0).unwrap();
        assert_eq!(t.subst_key(k_noacc_after).unaccounted(), None);
    }

    /// A passed `Deduction` step marks a committed key with its identity
    /// `diverged` in either order: every `Failed` key, a `Rejected` key only
    /// at `Default`; other identities and repeats stay untouched; a rollback
    /// drops the passes of templates it drops (§18.14.12, WP-5001).
    #[test]
    fn passed_deduction_steps_mark_contradicted_keys() {
        use crate::written_refs::{DeductionStep, FailReason};
        let mut t = table(true);
        let ft = DeclId::new(3);
        let ex = |step, index| DeductionExtra::new(step, 1, index).encode();
        let commit = |t: &mut WrittenRefs, outcome, a, extra| {
            let failure = (outcome == SubstOutcome::Failed).then_some(SubstFail {
                entry: None,
                child: SubstFail::NO_CHILD,
                reason: FailReason::MISMATCH,
            });
            let account = SubstAccountCommit { unaccounted: 0, failure, ..Default::default() };
            t.commit_subst_with_account(
                SubstKind::Deduction,
                outcome,
                ft,
                args(a),
                extra,
                &[],
                &[],
                account,
            )
            .unwrap()
        };
        let diverged = |t: &WrittenRefs, k| (t.subst_diverged(k), t.subst_key(k).unaccounted());
        // Failed, then passed: marked once.
        let failed = commit(&mut t, SubstOutcome::Failed, 1, ex(DeductionStep::Default, 1));
        t.note_deduction_passed(ft, args(2), ex(DeductionStep::Default, 1));
        t.note_deduction_passed(ft, args(1), ex(DeductionStep::Default, 2));
        t.note_deduction_passed(ft, args(1), ex(DeductionStep::Signature, 0));
        t.note_deduction_passed(DeclId::new(4), args(1), ex(DeductionStep::Default, 1));
        assert_eq!(diverged(&t, failed), (false, Some(0)));
        t.note_deduction_passed(ft, args(1), ex(DeductionStep::Default, 1));
        t.note_deduction_passed(ft, args(1), ex(DeductionStep::Default, 1));
        assert_eq!(diverged(&t, failed), (true, Some(1)));
        // Passed, then failed: marked when committed.
        t.note_deduction_passed(ft, args(5), ex(DeductionStep::Post, 0));
        let late = commit(&mut t, SubstOutcome::Failed, 5, ex(DeductionStep::Post, 0));
        assert_eq!(diverged(&t, late), (true, Some(1)));
        // `Rejected`: only at `Default`.
        let deduce = commit(&mut t, SubstOutcome::Rejected, 6, ex(DeductionStep::Deduce, 0));
        t.note_deduction_passed(ft, args(6), ex(DeductionStep::Deduce, 0));
        assert_eq!(diverged(&t, deduce), (false, Some(0)));
        t.note_deduction_passed(ft, args(7), ex(DeductionStep::Default, 1));
        let default = commit(&mut t, SubstOutcome::Rejected, 7, ex(DeductionStep::Default, 1));
        assert_eq!(diverged(&t, default), (true, Some(1)));
        assert!(t.deduction_passed(ft, args(6), ex(DeductionStep::Deduce, 0)));
        assert_eq!(t.deduction_passed_sorted().len(), 8);
        // A rollback drops the passes and failed regions of templates
        // created after its mark.
        let deduce = ex(DeductionStep::Deduce, 0);
        let trailing = DeduceRegion::TrailingReturn;
        t.note_deduction_failed_region(DeclId::new(4), args(1), deduce, trailing);
        t.note_deduction_failed_region(ft, args(1), deduce, DeduceRegion::Params);
        assert_eq!(t.deduction_failed_regions_sorted().len(), 2);
        t.truncate(RefMark { entries: 0, decls: 3, token_less: 0, judged_checks: 0 });
        assert_eq!(t.deduction_failed_regions_sorted().len(), 1);
        assert!(t.deduction_passed(ft, args(6), ex(DeductionStep::Deduce, 0)));
        assert!(!t.deduction_passed(DeclId::new(4), args(1), ex(DeductionStep::Default, 1)));
        // Keys off: nothing is recorded.
        let mut off = table(false);
        off.note_deduction_passed(ft, args(1), ex(DeductionStep::Default, 1));
        assert!(off.deduction_passed_sorted().is_empty());
    }

    /// A `Deduce`-step pass contradicts a `Failed` key there when the
    /// regions it substituted contain a region the key failed in (any pass
    /// for `Neutral`); a key with no recorded region is never contradicted;
    /// in either order (§18.14.12, WP-5001).
    #[test]
    fn deduce_step_passes_contradict_the_failed_region() {
        use crate::written_refs::FailReason;
        let mut t = table(true);
        let ft = DeclId::new(3);
        let deduce = DeductionExtra::new(DeductionStep::Deduce, 1, 0).encode();
        let commit = |t: &mut WrittenRefs, a| {
            let failure = Some(SubstFail {
                entry: None,
                child: SubstFail::NO_CHILD,
                reason: FailReason::MISMATCH,
            });
            let account = SubstAccountCommit { unaccounted: 0, failure, ..Default::default() };
            let k = SubstKind::Deduction;
            t.commit_subst_with_account(
                k,
                SubstOutcome::Failed,
                ft,
                args(a),
                deduce,
                &[],
                &[],
                account,
            )
            .unwrap()
        };
        let pass = |t: &mut WrittenRefs, a, set: DeduceRegions| {
            t.note_deduction_passed(ft, args(a), set.tag(deduce));
        };
        // A trailing return type failure, then a call's pass: not
        // contradicted; a declaration's (whole type) pass is.
        let trailing = commit(&mut t, 1);
        pass(&mut t, 1, DeduceRegions::CALL);
        assert!(!t.subst_diverged(trailing));
        t.note_deduction_key_region(trailing, DeduceRegion::TrailingReturn);
        assert!(!t.subst_diverged(trailing));
        pass(&mut t, 1, DeduceRegions::WHOLE_NO_EXC);
        assert!(t.subst_diverged(trailing));
        // A parameter type failure, then a call's pass: contradicted.
        let params = commit(&mut t, 2);
        t.note_deduction_key_region(params, DeduceRegion::Params);
        assert!(!t.subst_diverged(params));
        pass(&mut t, 2, DeduceRegions::CALL);
        assert!(t.subst_diverged(params));
        // An address's pass first, then a call failing at a leading return
        // type: marked when the region is recorded.
        pass(&mut t, 3, DeduceRegions::WHOLE);
        let leading = commit(&mut t, 3);
        assert!(!t.subst_diverged(leading));
        t.note_deduction_key_region(leading, DeduceRegion::LeadingReturn);
        assert!(t.subst_diverged(leading));
        // An exception specification failure: only a whole-type pass.
        let exc = commit(&mut t, 4);
        t.note_deduction_key_region(exc, DeduceRegion::ExceptionSpec);
        pass(&mut t, 4, DeduceRegions::CALL.with(DeduceRegion::TrailingReturn));
        pass(&mut t, 4, DeduceRegions::WHOLE_NO_EXC);
        assert!(!t.subst_diverged(exc));
        pass(&mut t, 4, DeduceRegions::WHOLE);
        assert!(t.subst_diverged(exc));
        // A `Neutral` failure (the constraints) is contradicted by any pass
        // of the step, not by another step's.
        let neutral = commit(&mut t, 5);
        t.note_deduction_key_region(neutral, DeduceRegion::Neutral);
        pass(&mut t, 5, DeduceRegions::NONE);
        assert!(!t.subst_diverged(neutral));
        pass(&mut t, 5, DeduceRegions::CALL);
        assert!(t.subst_diverged(neutral));
        assert_eq!(t.subst_key(neutral).unaccounted(), Some(1));
        // Several failing points: a pass containing any of them.
        let both = commit(&mut t, 6);
        t.note_deduction_key_region(both, DeduceRegion::ExceptionSpec);
        pass(&mut t, 6, DeduceRegions::CALL);
        assert!(!t.subst_diverged(both));
        t.note_deduction_key_region(both, DeduceRegion::Params);
        assert!(t.subst_diverged(both));
        assert_eq!(t.deduction_failed_regions_sorted().len(), 7);
    }

    /// The region tags round-trip and validate (§18.14.12, WP-5001).
    #[test]
    fn deduce_region_tags() {
        let deduce = DeductionExtra::new(DeductionStep::Deduce, 2, 0);
        let post = DeductionExtra::new(DeductionStep::Post, 2, 0);
        for r in DeduceRegion::ALL {
            assert_eq!(DeduceRegion::split(r.tag(deduce.encode())), (deduce.encode(), Some(r)));
            assert_eq!(DeduceRegion::tagged_ok(r.tag(deduce.encode())), Some(deduce));
            assert_eq!(DeduceRegion::tagged_ok(r.tag(post.encode())), None);
        }
        assert_eq!(DeduceRegion::split(deduce.encode() | 5 << 28).1, None);
        for set in DeduceRegions::PASSES {
            assert_eq!(DeduceRegions::split(set.tag(deduce.encode())), (deduce.encode(), set));
            assert_eq!(DeduceRegions::tagged_ok(set.tag(deduce.encode())), Some(deduce));
            assert_eq!(DeduceRegions::tagged_ok(set.tag(post.encode())), None);
            assert!(set.contains(DeduceRegion::Neutral));
            assert!(set.contains(DeduceRegion::Params));
            assert!(set.contains(DeduceRegion::LeadingReturn));
        }
        assert_eq!(DeduceRegions::tagged_ok(post.encode()), Some(post));
        assert_eq!(DeduceRegions::tagged_ok(deduce.encode()), None);
        let odd = DeduceRegions::NONE.with(DeduceRegion::ExceptionSpec);
        assert_eq!(DeduceRegions::tagged_ok(odd.tag(deduce.encode())), None);
        assert!(!DeduceRegions::NONE.contains(DeduceRegion::Neutral));
        assert!(!DeduceRegions::CALL.contains(DeduceRegion::TrailingReturn));
        assert!(DeduceRegions::WHOLE_NO_EXC.contains(DeduceRegion::TrailingReturn));
        assert!(!DeduceRegions::WHOLE_NO_EXC.contains(DeduceRegion::ExceptionSpec));
        assert!(DeduceRegions::WHOLE.contains(DeduceRegion::ExceptionSpec));
    }

    /// PR1 carry-forward: `DeductionExtra::try_new` rejects `index > u16::MAX`
    /// on indexed steps (`Explicit`, `Default`), ignores index on non-indexed
    /// steps, and saturates `explicit_count` at 255.
    #[test]
    fn deduction_extra_try_new_overflow_guard() {
        use crate::written_refs::{DeductionExtra, DeductionStep};

        let max = usize::from(u16::MAX);
        assert_eq!(
            DeductionExtra::try_new(DeductionStep::Explicit, 300, max),
            Some(DeductionExtra {
                step: DeductionStep::Explicit,
                explicit_count: u8::MAX,
                index: u16::MAX,
            })
        );
        assert_eq!(DeductionExtra::try_new(DeductionStep::Explicit, 1, max + 1), None);
        assert_eq!(DeductionExtra::try_new(DeductionStep::Default, 0, max + 1), None);
        assert_eq!(
            DeductionExtra::try_new(DeductionStep::Signature, 2, max + 1),
            Some(DeductionExtra { step: DeductionStep::Signature, explicit_count: 2, index: 0 })
        );
        assert_eq!(
            DeductionExtra::try_new(DeductionStep::Deduce, 1, max + 1),
            Some(DeductionExtra { step: DeductionStep::Deduce, explicit_count: 1, index: 0 })
        );
        assert_eq!(
            DeductionExtra::try_new(DeductionStep::Post, 0, max + 1),
            Some(DeductionExtra { step: DeductionStep::Post, explicit_count: 0, index: 0 })
        );
    }

    /// WP-4670 PR4: the attempt-key table limit bounds committed `Failed` and
    /// `Rejected` keys, counts hits in `written_refs.subst.attempt_limit`,
    /// stays invisible when keys are off, and adjusts on truncation.
    #[test]
    fn attempt_key_limit_enforces_bound_and_reports_mem_row() {
        use crate::written_refs::{DeductionExtra, DeductionStep, FailReason, SubstFail};

        let mut off = table(false);
        off.note_subst_attempt_limit();
        assert_eq!(off.subst_attempt_limit_hits(), 0);
        assert!(off.roots_mem_rows().is_none());

        let mut t = table(true);
        t.set_attempt_key_limit(1);
        let e0 = dep_entry(&mut t);
        let mark = t.mark(10);
        let e1 = dep_entry(&mut t);
        let extra = DeductionExtra::new(DeductionStep::Signature, 0, 0).encode();
        let fail =
            SubstFail { entry: Some(e0), child: SubstFail::NO_CHILD, reason: FailReason::MISMATCH };
        let k1 = t
            .commit_subst_with_account(
                SubstKind::Deduction,
                SubstOutcome::Failed,
                DeclId::new(2),
                args(1),
                extra,
                &[row(e1, 3)],
                &[],
                SubstAccountCommit { unaccounted: 0, failure: Some(fail), ..Default::default() },
            )
            .expect("first attempt commits");
        assert_eq!(t.subst_key(k1).outcome, SubstOutcome::Failed);
        assert!(t.subst_attempt_limit_reached());
        let k2 = t.commit_subst_with_account(
            SubstKind::Deduction,
            SubstOutcome::Rejected,
            DeclId::new(2),
            args(2),
            DeductionExtra::new(DeductionStep::Deduce, 1, 0).encode(),
            &[row(e0, 3)],
            &[],
            SubstAccountCommit { unaccounted: 0, ..Default::default() },
        );
        assert_eq!(k2, None);
        assert_eq!(t.subst_attempt_limit_hits(), 1);
        let rows = t.roots_mem_rows().expect("keys on");
        assert_eq!(
            (rows[3].name.as_str(), rows[3].count, rows[3].live_bytes),
            ("written_refs.subst.attempt_limit", 1, 0)
        );
        assert!(
            t.commit_subst(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                DeclId::new(3),
                args(1),
                0,
                &[],
                &[],
            )
            .is_some()
        );
        t.truncate(mark);
        assert!(!t.subst_attempt_limit_reached());
    }

    /// WP-4742 ([temp.deduct]/7-8, [except.spec]/13): `RegionPart` variants
    /// for `Deduction` (`ReturnType`, `ParamType`, `Noexcept`, `Explicit`)
    /// round-trip through `from_u8`, belong only to `SubstKind::Deduction`,
    /// and `has_subst_region_for` isolates `Deduction` spans from other kinds.
    #[test]
    fn deduction_region_parts_and_has_subst_region_for() {
        for (raw, part) in [
            (0u8, RegionPart::Args),
            (1, RegionPart::NttpType),
            (2, RegionPart::TtpParams),
            (3, RegionPart::AliasType),
            (4, RegionPart::DefaultArg),
            (5, RegionPart::Constraint),
            (6, RegionPart::ReturnType),
            (7, RegionPart::ParamType),
            (8, RegionPart::Noexcept),
            (9, RegionPart::Explicit),
            (10, RegionPart::BaseClause),
            (11, RegionPart::VarInit),
            (12, RegionPart::ConstexprBody),
            (13, RegionPart::DeclType),
            (14, RegionPart::EnumBase),
            (15, RegionPart::Contract),
            (16, RegionPart::Body),
            (17, RegionPart::Members),
            (18, RegionPart::FunctionDefault),
            (19, RegionPart::EnclosingNttpType),
            (20, RegionPart::EnclosingTtpParams),
            (21, RegionPart::EnclosingConstraint),
            (22, RegionPart::AbbreviatedConstraint),
            (23, RegionPart::EnclosingArgs),
        ] {
            assert_eq!(RegionPart::from_u8(raw), Some(part));
        }
        assert_eq!(RegionPart::from_u8(24), None);
        for part in [
            RegionPart::DeclType,
            RegionPart::EnumBase,
            RegionPart::Contract,
            RegionPart::Body,
            RegionPart::Members,
            RegionPart::FunctionDefault,
            RegionPart::EnclosingNttpType,
            RegionPart::EnclosingTtpParams,
            RegionPart::EnclosingConstraint,
            RegionPart::AbbreviatedConstraint,
            RegionPart::EnclosingArgs,
        ] {
            assert!(SubstKind::ALL.into_iter().all(|kind| !part.belongs_to(kind)));
        }
        assert!(RegionPart::BaseClause.belongs_to(SubstKind::BaseClause));
        assert!(!RegionPart::BaseClause.belongs_to(SubstKind::Deduction));
        assert!(!RegionPart::Args.belongs_to(SubstKind::BaseClause));
        assert!(RegionPart::VarInit.belongs_to(SubstKind::VarInit));
        assert!(!RegionPart::VarInit.belongs_to(SubstKind::BaseClause));
        assert!(RegionPart::ConstexprBody.belongs_to(SubstKind::ConstexprBody));
        assert!(!RegionPart::ConstexprBody.belongs_to(SubstKind::VarInit));
        for part in [
            RegionPart::ReturnType,
            RegionPart::ParamType,
            RegionPart::Noexcept,
            RegionPart::Explicit,
        ] {
            assert!(part.belongs_to(SubstKind::Deduction));
            assert!(!part.belongs_to(SubstKind::PartialMatch));
            assert!(!part.belongs_to(SubstKind::Alias));
            assert!(!part.belongs_to(SubstKind::DefaultArg));
            assert!(!part.belongs_to(SubstKind::Satisfaction));
        }
        assert!(!RegionPart::Args.belongs_to(SubstKind::Deduction));
        assert!(!RegionPart::AliasType.belongs_to(SubstKind::Deduction));
        assert!(RegionPart::NttpType.belongs_to(SubstKind::Deduction));
        assert!(RegionPart::TtpParams.belongs_to(SubstKind::Deduction));
        assert!(RegionPart::DefaultArg.belongs_to(SubstKind::Deduction));
        assert!(RegionPart::Constraint.belongs_to(SubstKind::Deduction));

        let mut t = table(true);
        let e0 = dep_entry(&mut t);
        let e1 = dep_entry(&mut t);
        let e2 = dep_entry(&mut t);
        let ft = DeclId::new(2);
        t.set_subst_region(
            ft,
            &[
                RegionSpan { lo: 0, hi: 1, part: RegionPart::ReturnType, index: 0 },
                RegionSpan { lo: 1, hi: 2, part: RegionPart::ParamType, index: 1 },
                RegionSpan { lo: 2, hi: 3, part: RegionPart::Noexcept, index: 0 },
            ],
        );
        assert!(t.has_subst_region_for(ft, SubstKind::Deduction));
        assert!(!t.has_subst_region_for(ft, SubstKind::Satisfaction));
        assert!(!t.has_subst_region_for(ft, SubstKind::Alias));
        assert!(!t.has_subst_region_for(ft, SubstKind::PartialMatch));
        assert!(!t.has_subst_region_for(ft, SubstKind::DefaultArg));
        let reg: Vec<_> = t.subst_region_for(ft, SubstKind::Deduction).collect();
        assert_eq!(
            reg,
            [
                (e0, RegionPart::ReturnType, 0),
                (e1, RegionPart::ParamType, 1),
                (e2, RegionPart::Noexcept, 0),
            ]
        );
    }

    /// Overflowing `u16::MAX` region spans must withhold the region cleanly
    /// (clearing any prior region, no panic).
    #[test]
    fn an_overflowing_subst_region_is_withheld() {
        let mut t = table(true);
        dep_entry(&mut t);
        let ft = DeclId::new(2);
        let span = RegionSpan { lo: 0, hi: 1, part: RegionPart::ReturnType, index: 0 };
        t.set_subst_region(ft, &[span]);
        assert!(t.has_subst_region_for(ft, SubstKind::Deduction));
        let huge = vec![
            RegionSpan { lo: 0, hi: 1, part: RegionPart::DefaultArg, index: 0 };
            usize::from(u16::MAX) + 1
        ];
        t.set_subst_region(ft, &huge);
        assert!(!t.has_subst_region(ft));
        assert!(!t.has_subst_region_for(ft, SubstKind::Deduction));
        assert!(t.subst_region_spans(ft).is_empty());
    }

    /// The region of an implicit declaration, `Constraint` spans only, is one
    /// of a `Satisfaction` key: a `Deduction` key also relies on names of the
    /// parameter types, which it would leave out of the account (WP-5685).
    #[test]
    fn constraint_spans_alone_are_no_deduction_region() {
        let mut t = table(true);
        let _ = [dep_entry(&mut t), dep_entry(&mut t)];
        let guide = DeclId::new(2);
        let constraint = RegionSpan { lo: 0, hi: 1, part: RegionPart::Constraint, index: 0 };
        t.set_subst_region(guide, &[constraint]);
        assert!(t.has_subst_region_for(guide, SubstKind::Satisfaction));
        assert!(!t.has_subst_region_for(guide, SubstKind::Deduction));
        let ret = RegionSpan { lo: 1, hi: 2, part: RegionPart::ReturnType, index: 0 };
        t.set_subst_region(guide, &[constraint, ret]);
        assert!(t.has_subst_region_for(guide, SubstKind::Deduction));
        assert_eq!(t.subst_region_for(guide, SubstKind::Deduction).count(), 2);
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "exercises bidirectional links, rekeying, drop, and truncation together"
    )]
    fn selection_attempt_links_bidirectional_rekey_drop_and_truncate() {
        use super::super::{
            DeductionStep, RefLookup, SelectionPlace, SpecRef, SubstAccountCommit, TokenLessCause,
            TokenLessRole, TokenLessSelection,
        };
        use crate::ids::ExprId;

        // Off: zero allocations and no links recorded.
        let mut off = table(false);
        let w_off = dep_entry(&mut off);
        assert!(!off.link_attempt(
            SelectionPlace::Written(w_off),
            SubstKeyId::from_index(0),
            AttemptOwner::Unit,
            |d| d,
            |_| None,
        ));
        assert!(off.subst_attempts_at(SelectionPlace::Written(w_off)).is_empty());
        assert_eq!(off.subst_mem(), (0, 0));

        // On: commit an Alias key (not linkable as target), a PartialMatch key,
        // and two Deduction keys (k1 will be dropped on truncate, k2 survives and remaps).
        let mut t = table(true);
        let e0 = dep_entry(&mut t);
        let w_place0 = SelectionPlace::Written(e0);
        let alias = t
            .commit_subst(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                DeclId::new(1),
                ArgListId::new(1),
                0,
                &[],
                &[],
            )
            .unwrap();
        let pm = t
            .commit_subst(
                SubstKind::PartialMatch,
                SubstOutcome::Substituted,
                DeclId::new(2),
                ArgListId::new(2),
                0,
                &[],
                &[],
            )
            .unwrap();
        let ded_extra = DeductionExtra::new(DeductionStep::Deduce, 0, 0).encode();
        let ded_acct = SubstAccountCommit { unaccounted: 0, ..SubstAccountCommit::default() };

        // Mark before e1 + temporary keys/places.
        let mark = t.mark(10);
        let e1 = dep_entry(&mut t);
        let ded_dropped = t
            .commit_subst_with_account(
                SubstKind::Deduction,
                SubstOutcome::Rejected,
                DeclId::new(3),
                ArgListId::new(3),
                ded_extra,
                &[SubstRef {
                    entry: e1,
                    entity: None,
                    found: None,
                    adl: None,
                    udir: None,
                    naming_class: None,
                    routes: None,
                    flags: 0,
                    how: RefLookup::Unqualified,
                }],
                &[],
                ded_acct,
            )
            .unwrap();
        let ded_kept = t
            .commit_subst_with_account(
                SubstKind::Deduction,
                SubstOutcome::Rejected,
                DeclId::new(4),
                ArgListId::new(4),
                ded_extra,
                &[],
                &[],
                ded_acct,
            )
            .unwrap();

        let link = |t: &mut WrittenRefs, place, key, owner| {
            t.link_attempt(place, key, owner, |d| d, |_| None)
        };
        // An out-of-range target is ignored; self-link is ignored.
        assert!(!link(&mut t, w_place0, SubstKeyId::from_index(99), AttemptOwner::Unit));
        assert!(!link(
            &mut t,
            SelectionPlace::Subst(ded_kept),
            ded_kept,
            AttemptOwner::Key { key: Some(ded_kept), spec_mark: 0, tl_mark: 0 },
        ));
        assert!(t.subst_attempts_at(w_place0).is_empty());
        assert!(t.rejected_attempt_links().is_empty());

        // Forward and reverse links, dedup, One -> Many.
        assert!(link(&mut t, w_place0, pm, AttemptOwner::Unit));
        assert!(link(&mut t, w_place0, pm, AttemptOwner::Unit));
        assert!(link(&mut t, w_place0, ded_dropped, AttemptOwner::Unit));
        assert!(link(&mut t, w_place0, ded_kept, AttemptOwner::Unit));
        assert!(link(
            &mut t,
            SelectionPlace::Subst(alias),
            ded_kept,
            AttemptOwner::Key { key: Some(alias), spec_mark: 0, tl_mark: 0 },
        ));
        assert!(link(&mut t, SelectionPlace::Written(e1), ded_kept, AttemptOwner::Unit));
        assert_eq!(t.subst_attempts_at(w_place0), &[pm, ded_dropped, ded_kept]);
        assert_eq!(
            t.subst_attempt_places(ded_kept),
            &[w_place0, SelectionPlace::Subst(alias), SelectionPlace::Written(e1)]
        );

        // Spec drop & merge rekeying.
        let s1 = t.push_spec(SpecRef {
            entry: e0,
            spec: DeclId::new(5),
            entity: Some(DeclId::new(6)),
            found: None,
            adl: None,
            udir: None,
            naming_class: None,
            routes: None,
            flags: 0,
            how: RefLookup::Unqualified,
            unkeyed: 0,
        });
        let s2 = t.push_spec(SpecRef {
            entry: e0,
            spec: DeclId::new(7),
            entity: Some(DeclId::new(6)),
            found: None,
            adl: None,
            udir: None,
            naming_class: None,
            routes: None,
            flags: 0,
            how: RefLookup::Unqualified,
            unkeyed: 0,
        });
        assert!(link(
            &mut t,
            SelectionPlace::Spec(s2),
            pm,
            AttemptOwner::Entity { entity: DeclId::new(7), synth_class: None },
        ));
        // Merging s2 into s1 moves the link to s1.
        let merged = t.update_spec(s2, |r| r.spec = DeclId::new(5));
        assert_eq!(merged, s1);
        assert!(t.subst_attempts_at(SelectionPlace::Spec(s2)).is_empty());
        assert_eq!(t.subst_attempts_at(SelectionPlace::Spec(s1)), &[pm]);
        // Dropping s1 drops its link cleanly.
        t.drop_specs_since(0, |d| d == DeclId::new(5));
        assert!(t.subst_attempts_at(SelectionPlace::Spec(s1)).is_empty());
        assert_eq!(t.subst_attempt_places(pm), &[w_place0]);

        // TokenLess rekey merge & drop.
        let tl_row = TokenLessSelection {
            cause: TokenLessCause::Expr(ExprId::new(1)),
            loc: Loc::from_raw(10),
            holder: None,
            spec: None,
            entity: Some(DeclId::new(8)),
            found: None,
            udir: None,
            adl: None,
            routes: None,
            index: 0,
            role: TokenLessRole::ConvertingCtor,
            how: RefLookup::Member,
            flags: 0,
        };
        let tl1 = t.push_token_less(tl_row).unwrap();
        let tl2 = t
            .push_token_less(TokenLessSelection {
                cause: TokenLessCause::Expr(ExprId::new(2)),
                ..tl_row
            })
            .unwrap();
        assert!(link(&mut t, SelectionPlace::TokenLess(tl2), ded_kept, AttemptOwner::Unit));
        t.replace_token_less_cause(
            TokenLessCause::Expr(ExprId::new(2)),
            TokenLessCause::Expr(ExprId::new(1)),
        );
        assert!(t.subst_attempts_at(SelectionPlace::TokenLess(tl2)).is_empty());
        assert_eq!(t.subst_attempts_at(SelectionPlace::TokenLess(tl1)), &[ded_kept]);

        // SpecEntry place on e0 survives truncation; e1 SpecEntry drops.
        let se0 = SelectionPlace::SpecEntry { spec: DeclId::new(9), entry: e0 };
        let se1 = SelectionPlace::SpecEntry { spec: DeclId::new(9), entry: e1 };
        assert!(link(
            &mut t,
            se0,
            ded_kept,
            AttemptOwner::Entity { entity: DeclId::new(9), synth_class: None },
        ));
        assert!(link(
            &mut t,
            se1,
            ded_kept,
            AttemptOwner::Entity { entity: DeclId::new(9), synth_class: None },
        ));
        t.note_place_incomplete(ded_kept, PlaceIncomplete::DeductionGuide);

        // Truncate rolls back e1, tl1, and ded_dropped, and remaps ded_kept!
        t.truncate(mark);
        let ded_kept_remapped = t
            .subst_key_of(SubstKind::Deduction, DeclId::new(4), ArgListId::new(4), ded_extra)
            .expect("surviving deduction key remapped");
        assert_ne!(ded_kept_remapped, ded_kept);
        assert_eq!(t.subst_attempts_at(w_place0), &[pm, ded_kept_remapped]);
        assert_eq!(t.subst_attempts_at(SelectionPlace::Subst(alias)), &[ded_kept_remapped]);
        assert_eq!(t.subst_attempts_at(se0), &[ded_kept_remapped]);
        assert!(t.subst_attempts_at(se1).is_empty());
        assert!(t.subst_attempts_at(SelectionPlace::Written(e1)).is_empty());
        assert!(t.subst_attempts_at(SelectionPlace::TokenLess(tl1)).is_empty());
        assert_eq!(
            t.subst_place_incomplete(ded_kept_remapped),
            Some(PlaceIncomplete::DeductionGuide)
        );
        let mut places = t.subst_attempt_places(ded_kept_remapped).to_vec();
        places.sort_unstable();
        assert_eq!(places, vec![w_place0, SelectionPlace::Subst(alias), se0]);

        // WP-4981: a key of another kind links too, both ways, and derives
        // no `UnrecordedSelection` from a row that records no selection.
        assert!(link(&mut t, w_place0, alias, AttemptOwner::Unit));
        assert_eq!(t.subst_attempt_places(alias), &[w_place0]);
        assert!(t.subst_attempts_at(w_place0).contains(&alias));
        assert_eq!(t.subst_place_incomplete(alias), None);
        t.note_place_incomplete(alias, PlaceIncomplete::ClassDefinition);
        assert_eq!(t.subst_place_incomplete(alias), Some(PlaceIncomplete::ClassDefinition));
        t.note_place_incomplete(alias, PlaceIncomplete::UnsweptSpecReplay);
        assert_eq!(t.subst_place_incomplete(alias), Some(PlaceIncomplete::UnsweptSpecReplay));
    }

    /// WP-4790 §2.3 & Case 19: `WrittenRefs::link_attempt` enforces the home
    /// owner table — rejecting cross-home links (e.g. a `Unit` `Written` place
    /// under `Entity(E)`, or a `Spec` belonging to another entity), setting
    /// `PlaceIncomplete::Unplaced` (stronger than exemptions), and recording
    /// the rejected pair for verification.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "exercises all AttemptOwner and PlaceIncomplete cases"
    )]
    fn link_attempt_enforces_home_owner_and_place_incomplete() {
        use super::super::{
            RefLookup, RefQualifier, RefRole, SelectionPlace, SpecRef, TokenLessCause,
            TokenLessRole, TokenLessSelection,
        };
        use crate::ids::ExprId;

        let mut t = table(true);
        let cls = DeclId::new(10);
        let field = DeclId::new(11);
        let other_entity = DeclId::new(12);
        let synth_ctor = DeclId::new(13);
        let e_unit = dep_entry(&mut t);
        let e_field = t
            .push(WrittenRef {
                range: Span::new(Loc::from_raw(20), Loc::from_raw(21)),
                entity: None,
                found: None,
                enclosing: Some(field),
                qualifier: RefQualifier::NONE,
                role: RefRole::Type,
                flags: 0,
                extra_flags: 0,
                how: RefLookup::None,
            })
            .unwrap();
        let pm = t
            .commit_subst(
                SubstKind::PartialMatch,
                SubstOutcome::Substituted,
                DeclId::new(2),
                ArgListId::new(2),
                0,
                &[],
                &[],
            )
            .unwrap();
        let alias = t
            .commit_subst(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                DeclId::new(3),
                ArgListId::new(3),
                0,
                &[],
                &[],
            )
            .unwrap();
        let spec_row = t.push_spec(SpecRef {
            entry: e_unit,
            spec: other_entity,
            entity: Some(DeclId::new(20)),
            found: None,
            adl: None,
            udir: None,
            naming_class: None,
            routes: None,
            flags: 0,
            how: RefLookup::Unqualified,
            unkeyed: 0,
        });
        let tl_unit = t
            .push_token_less(TokenLessSelection {
                cause: TokenLessCause::Expr(ExprId::new(1)),
                loc: Loc::from_raw(10),
                holder: None,
                spec: None,
                entity: Some(DeclId::new(21)),
                found: None,
                udir: None,
                adl: None,
                routes: None,
                index: 0,
                role: TokenLessRole::ConvertingCtor,
                how: RefLookup::Member,
                flags: 0,
            })
            .unwrap();

        let parent_ctx = |d: DeclId| (d == field).then_some(cls);

        // Synth member of non-template class `cls` accepts `Written(e_field)`
        // whose enclosing chain reaches `cls`, and rejects unrelated `Written(e_unit)`.
        let synth_owner = AttemptOwner::Entity { entity: synth_ctor, synth_class: Some(cls) };
        assert!(t.link_attempt(
            SelectionPlace::Written(e_field),
            pm,
            synth_owner,
            |d| d,
            parent_ctx,
        ));
        assert!(t.rejected_attempt_links().is_empty());

        // Linking only a type row leaves the key non-proving (`UnrecordedSelection`),
        // which outranks weaker exemptions (`DeductionGuide`), and a rejected link
        // escalates to `Unplaced` without inserting.
        let entity_owner = AttemptOwner::Entity { entity: other_entity, synth_class: None };
        assert_eq!(t.subst_place_incomplete(pm), Some(PlaceIncomplete::UnrecordedSelection));
        t.note_place_incomplete(pm, PlaceIncomplete::DeductionGuide);
        assert_eq!(t.subst_place_incomplete(pm), Some(PlaceIncomplete::UnrecordedSelection));
        assert!(!t.link_attempt(
            SelectionPlace::Written(e_unit),
            pm,
            entity_owner,
            |d| d,
            parent_ctx,
        ));
        assert_eq!(t.rejected_attempt_links().len(), 1);
        // Unplaced overrides weaker exemption.
        assert_eq!(t.subst_place_incomplete(pm), Some(PlaceIncomplete::Unplaced));
        assert!(t.subst_attempts_at(SelectionPlace::Written(e_unit)).is_empty());

        // Unit rejects Spec and SpecEntry places; Entity rejects Unit TokenLess;
        // Key rejects Spec created before spec_mark and accepts Spec created after.
        assert!(!t.link_attempt(
            SelectionPlace::Spec(spec_row),
            pm,
            AttemptOwner::Unit,
            |d| d,
            parent_ctx,
        ));
        assert!(!t.link_attempt(
            SelectionPlace::TokenLess(tl_unit),
            pm,
            entity_owner,
            |d| d,
            parent_ctx,
        ));
        assert!(!t.link_attempt(
            SelectionPlace::Spec(spec_row),
            pm,
            AttemptOwner::Key { key: Some(alias), spec_mark: 1, tl_mark: 0 },
            |d| d,
            parent_ctx,
        ));
        assert!(t.link_attempt(
            SelectionPlace::Spec(spec_row),
            pm,
            AttemptOwner::Key { key: Some(alias), spec_mark: 0, tl_mark: 0 },
            |d| d,
            parent_ctx,
        ));
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "exercises waiter reversal, no-account commit, diverged clamp, and truncate"
    )]
    fn unlinked_waiters_reverse_on_commit_and_survive_truncate() {
        use crate::ids::RawId as _;

        let mut t = table(true);
        let e0 = dep_entry(&mut t);
        let mark = t.mark(10);
        let e1 = dep_entry(&mut t);
        let d_alias = SubstDelegation {
            kind: SubstKind::Alias,
            template: DeclId::new(2),
            args: ArgListId::new(1),
            extra: 0,
        };
        let d_sat = SubstDelegation {
            kind: SubstKind::Satisfaction,
            template: DeclId::new(3),
            args: ArgListId::new(2),
            extra: 0,
        };
        let d_noacc = SubstDelegation {
            kind: SubstKind::DefaultArg,
            template: DeclId::new(4),
            args: ArgListId::new(3),
            extra: DeclId::new(5).raw(),
        };

        // Caller waiting on duplicate edge to `d_alias` plus one edge to `d_noacc`.
        let caller = t
            .commit_subst_with_account(
                SubstKind::DefaultArg,
                SubstOutcome::Substituted,
                DeclId::new(6),
                ArgListId::new(4),
                DeclId::new(7).raw(),
                &[row(e0, 8)],
                &[],
                SubstAccountCommit {
                    unaccounted: 3,
                    delegations: &[d_alias, d_alias, d_noacc],
                    ..Default::default()
                },
            )
            .unwrap();
        t.note_subst_unlinked_delegation(caller, d_alias);
        t.note_subst_unlinked_delegation(caller, d_alias);
        t.note_subst_unlinked_delegation(caller, d_noacc);

        // Committing `d_noacc` with `SUBST_NO_ACCOUNT` does NOT decrement `caller`.
        t.commit_subst_with_account(
            d_noacc.kind,
            SubstOutcome::Substituted,
            d_noacc.template,
            d_noacc.args,
            d_noacc.extra,
            &[],
            &[],
            SubstAccountCommit::default(),
        )
        .unwrap();
        assert_eq!(t.subst_key(caller).unaccounted(), Some(3));

        // Committing `d_alias` with a numeric account reverses BOTH waiting edges.
        t.commit_subst_with_account(
            d_alias.kind,
            SubstOutcome::Substituted,
            d_alias.template,
            d_alias.args,
            d_alias.extra,
            &[row(e0, 9)],
            &[],
            SubstAccountCommit { unaccounted: 0, ..Default::default() },
        )
        .unwrap();
        assert_eq!(t.subst_key(caller).unaccounted(), Some(1));

        // Diverged key keeps minimum unaccounted count of 1.
        t.mark_subst_diverged(caller);
        assert_eq!(t.subst_key(caller).unaccounted(), Some(2));
        t.adjust_subst_unaccounted(caller, -10);
        assert_eq!(t.subst_key(caller).unaccounted(), Some(1));

        // Truncation dropping a `Substituted` accounted child (`d_sat`) charges
        // `+1` to its kept caller and registers a waiter so a later re-commit
        // reverses the charge back to 0.
        let sat_caller = t
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Substituted,
                DeclId::new(8),
                ArgListId::new(5),
                0,
                &[row(e0, 8)],
                &[],
                SubstAccountCommit { unaccounted: 0, delegations: &[d_sat], ..Default::default() },
            )
            .unwrap();
        let _sat_child = t
            .commit_subst_with_account(
                d_sat.kind,
                SubstOutcome::Substituted,
                d_sat.template,
                d_sat.args,
                d_sat.extra,
                &[row(e1, 9)],
                &[],
                SubstAccountCommit { unaccounted: 0, ..Default::default() },
            )
            .unwrap();
        t.truncate(mark);
        let sat_caller_after =
            t.subst_key_of(SubstKind::Alias, DeclId::new(8), ArgListId::new(5), 0).unwrap();
        assert_eq!(sat_caller_after, sat_caller);
        assert_eq!(t.subst_key(sat_caller_after).unaccounted(), Some(1));
        t.commit_subst_with_account(
            d_sat.kind,
            SubstOutcome::Substituted,
            d_sat.template,
            d_sat.args,
            d_sat.extra,
            &[row(e0, 9)],
            &[],
            SubstAccountCommit { unaccounted: 0, ..Default::default() },
        )
        .unwrap();
        assert_eq!(t.subst_key(sat_caller_after).unaccounted(), Some(0));
    }
}
