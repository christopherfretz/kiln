//! Late charges (spec/ast.md §18.14.11, WP-5121).
//!
//! An extent conserves a child key into its one bit (rule K): a key that is
//! certified when the extent takes it leaves the bit clear. A committed key
//! can still be charged later in the unit, when a repeat of its identity
//! disagrees with its first run and marks it `diverged` (§18.14.12). A key
//! consumer sees such a late charge through its delegation edge; a bit has
//! no edge, so an extent that conserved the key as certified would keep its
//! bit clear, and every reader of the bit would stay certified while its
//! verdict follows declaration order.
//!
//! So a charge that can still arrive late stays pending until the end of
//! the unit. An extent that ends with a clear bit after it conserved a
//! certified key publishes the bit as pending ([`LateNode`]): its clear
//! state waits on that key. A reader that finds a pending bit clear relies
//! on the wait as it would on a set bit: a key holder keeps the waited
//! keys with its key when it commits, an extent holder waits on them in
//! turn (its own bit, if it ends clear, is pending on them), a
//! deduced-default attempt hands them to its caller, a memoized
//! satisfaction keeps them for its later readers. At the end of the unit
//! ([`Sema::settle_late_charges`]) every key that waits on a key that is no
//! longer certified is charged one miss, as an eager reader of a set bit
//! would have been; the others keep their certificates (a wait that never
//! receives a charge costs nothing). The pending bits and the waiting keys
//! are part of `TemplState`: PCH snapshots and module images carry them,
//! and a PCH prefix does not settle (the unit that includes it does).

use kiln_ast::written_refs::{SubstDelegation, SubstKeyId};
use kiln_ast::{ArgListId, DeclId};
use kiln_source::fx::FxHashMap;

use super::{ChargeTarget, ExtentHolder, KeyScopeId};
use crate::Sema;

/// A bit an extent published clear whose state still waits on a late
/// charge (spec/ast.md §18.14.11, WP-5121).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, kiln_snap::Snap)]
pub(crate) enum LateNode {
    /// The entity's declaration-extent bit (`TemplState::extent_miss`,
    /// first declaration).
    Extent(DeclId),
    /// A function's exception-specification bit (`TemplState::exc_spec_miss`).
    ExcSpec(DeclId),
    /// A function's body bit (`TemplState::body_miss`).
    Body(DeclId),
    /// A cached satisfaction's bit (`TemplState::sat_memo_miss`).
    Sat(DeclId, ArgListId),
}

/// The pending bits and the keys that wait on a late charge (spec/ast.md
/// §18.14.11, WP-5121). Carried in PCH snapshots and module images
/// (the satisfaction bits only in PCH snapshots, as the cache).
#[derive(Clone, Debug, Default, kiln_snap::Snap)]
pub(crate) struct LateBits {
    /// Each pending bit and the committed keys (by identity) its clear
    /// state waits on: certified when the extent relied on them.
    pub(crate) nodes: FxHashMap<LateNode, Vec<SubstDelegation>>,
    /// Each committed key (by identity) that relied on a pending bit, and
    /// the keys it waits on.
    pub(crate) keys: FxHashMap<SubstDelegation, Vec<SubstDelegation>>,
}

/// A read of a pending bit queued with the holder it charges at the read
/// ([`Sema::late_read`]), applied by [`Sema::drain_late_reads`] before
/// that holder closes, as a base-choice read is.
#[derive(Clone, Copy, Debug)]
pub(super) struct LateRead {
    pub(super) node: LateNode,
    pub(super) target: ChargeTarget,
}

/// Adds `waits` to `list`, once each.
pub(crate) fn add_waits<T: Copy + PartialEq>(list: &mut Vec<T>, waits: &[T]) {
    for &w in waits {
        if !list.contains(&w) {
            list.push(w);
        }
    }
}

impl Sema<'_, '_> {
    /// Whether waits are recorded now: keys on, and not a shadow replay
    /// or an image build, which commit nothing.
    pub(super) fn late_recording(&self) -> bool {
        self.records_written_refs()
            && self.ast.written_refs.subst_keys_on()
            && self.key_scopes.shadow_alias_replays == 0
            && self.key_scopes.image_builds == 0
    }

    /// Whether bit `n` is pending (published clear with a wait).
    #[inline]
    pub(crate) fn late_pending(&self, n: LateNode) -> bool {
        let nodes = &self.templ.late.nodes;
        !nodes.is_empty() && nodes.contains_key(&n)
    }

    /// Whether no extent bit is set and none is pending: a reader of the
    /// extent bits has nothing to read.
    #[inline]
    pub(crate) fn no_extent_bits(&self) -> bool {
        self.templ.extent_miss.is_empty() && self.templ.late.nodes.is_empty()
    }

    /// A reader found bit `n` clear where a set bit would charge the
    /// innermost holder: when it is pending, that holder (and the
    /// recording `Deduction` scopes the holder walk passes, as for a
    /// charge) waits on what it waits on. Queued, as base-choice reads
    /// are, because most bit reads take `&self`.
    pub(crate) fn late_read(&self, n: LateNode) {
        if !self.late_pending(n) || self.key_scopes.reads_muted.get() != 0 || !self.late_recording()
        {
            return;
        }
        let (holder, tees) = self.extent_holder_tees();
        let mut q = self.key_scopes.late_reads.borrow_mut();
        if matches!(holder, ExtentHolder::Key(_) | ExtentHolder::Extent | ExtentHolder::Attempt) {
            q.push(LateRead { node: n, target: self.charge_target_for(holder) });
        }
        for t in tees {
            q.push(LateRead { node: n, target: self.charge_target_for(ExtentHolder::Key(t)) });
        }
    }

    /// Whether entity `d`'s declaration-extent bit (`d` a first
    /// declaration) is set; a clear pending one is read
    /// ([`Self::late_read`]).
    #[inline]
    pub(crate) fn extent_bit(&self, d: DeclId) -> bool {
        let set = self.templ.extent_miss.contains(&d);
        if !set {
            self.late_read(LateNode::Extent(d));
        }
        set
    }

    /// [`Self::extent_bit`] for a key scope `s` charged directly (not
    /// through the holder walk): it waits on a pending bit itself.
    pub(super) fn extent_bit_for(&self, s: &mut super::KeyScope, d: DeclId) -> bool {
        let set = self.templ.extent_miss.contains(&d);
        if !set
            && self.late_recording()
            && let Some(waits) = self.templ.late.nodes.get(&LateNode::Extent(d))
        {
            add_waits(&mut s.late, waits);
        }
        set
    }

    /// Applies the queued late reads to their holders that are still
    /// open (called with the base-choice reads, before a holder closes).
    pub(super) fn drain_late_reads(&mut self) {
        if self.key_scopes.late_reads.get_mut().is_empty() {
            return;
        }
        let mut reads = std::mem::take(self.key_scopes.late_reads.get_mut());
        for r in reads.drain(..) {
            if let Some(waits) = self.templ.late.nodes.get(&r.node) {
                let waits = waits.clone();
                self.late_apply(r.target, &waits);
            }
        }
        let q = self.key_scopes.late_reads.get_mut();
        if q.is_empty() {
            *q = reads;
        }
    }

    /// Holder `target` (if still open) waits on `waits`.
    fn late_apply(&mut self, target: ChargeTarget, waits: &[SubstDelegation]) {
        if target.suppressed || waits.is_empty() {
            return;
        }
        let ks = &mut self.key_scopes;
        let list = match target.holder {
            ExtentHolder::Key(id) => ks
                .scopes
                .get_mut(id.0 as usize)
                .filter(|s| s.serial == target.serial)
                .map(|s| &mut s.late),
            ExtentHolder::Extent => ks
                .extents
                .get_mut(target.index)
                .filter(|e| e.serial == target.serial && !e.missed)
                .map(|e| &mut e.late),
            ExtentHolder::Attempt => ks
                .deduced_default_attempts
                .get_mut(target.index)
                .filter(|a| a.serial == target.serial)
                .map(|a| if target.in_default { &mut a.late_default } else { &mut a.late }),
            ExtentHolder::Repeat | ExtentHolder::Blocked | ExtentHolder::None => None,
        };
        if let Some(list) = list {
            add_waits(list, waits);
            if ks.late_journal_depth != 0 {
                ks.late_journal.extend_from_slice(waits);
            }
        }
    }

    /// The innermost holder (and the recording `Deduction` scopes the walk
    /// passes, but `skip`) waits on `waits`: what a holder that closed
    /// clear, observed by the holder below, waited on.
    pub(super) fn late_inherit(&mut self, waits: &[SubstDelegation], skip: Option<KeyScopeId>) {
        if waits.is_empty() || !self.late_recording() {
            return;
        }
        let (mut holder, mut tees) = self.extent_holder_tees();
        if let Some(id) = skip {
            tees.retain(|&t| t != id);
            if holder == ExtentHolder::Key(id) {
                holder = ExtentHolder::None;
            }
        }
        let target = self.charge_target_for(holder);
        self.late_apply(target, waits);
        for t in tees {
            let target = self.charge_target_for(ExtentHolder::Key(t));
            self.late_apply(target, waits);
        }
    }

    /// Rule K for certified child key `k` under extent holder `target`:
    /// the extent's clear bit waits on it. Returns whether the wait is
    /// kept.
    pub(super) fn late_conserve(&mut self, target: ChargeTarget, k: SubstKeyId) -> bool {
        if !self.late_recording() {
            return false;
        }
        let identity = self.ast.written_refs.subst_key(k).delegation();
        self.late_apply(target, &[identity]);
        true
    }

    /// An extent ended with its bit `n` clear: the bit is pending on
    /// `waits`. Republished (an entity whose extent runs again) it waits
    /// on both runs' keys.
    pub(super) fn late_publish(&mut self, n: LateNode, waits: &[SubstDelegation]) {
        if waits.is_empty() || !self.late_recording() {
            return;
        }
        let list = self.templ.late.nodes.entry(n).or_default();
        let (fresh, before) = (list.is_empty(), list.len());
        add_waits(list, waits);
        let grew = list.len() != before;
        if fresh {
            // Nothing read the bit before its extent ended; a class walked
            // `Clean` meanwhile (none should be) is walked again.
            if let LateNode::Extent(d) = n
                && self.has_clean_operand_walk(d)
            {
                self.drop_clean_operand_walks();
            }
        } else if grew {
            // A republished bit (its extent ran again) gained waits that an
            // earlier reader's memoized trait-form re-evaluation lacks.
            self.key_scopes.miss_gen = self.key_scopes.miss_gen.wrapping_add(1);
        }
    }

    /// A key scope closed with `waits`: they are its key's when it
    /// committed or reused one (`key`), else the holder below's.
    pub(super) fn late_close_scope(&mut self, key: Option<SubstKeyId>, waits: &[SubstDelegation]) {
        if waits.is_empty() || !self.late_recording() {
            return;
        }
        match key {
            Some(k) => {
                let identity = self.ast.written_refs.subst_key(k).delegation();
                let waits: Vec<SubstDelegation> =
                    waits.iter().copied().filter(|&w| w != identity).collect();
                if !waits.is_empty() {
                    add_waits(self.templ.late.keys.entry(identity).or_default(), &waits);
                }
            }
            None => self.late_inherit(waits, None),
        }
    }

    /// A deduced-default attempt of caller scope `caller` (with `serial`)
    /// ended: the caller waits on the signature's waits, and on the
    /// default's when the deduction was `accepted` (as for its misses).
    pub(super) fn late_close_attempt(
        &mut self,
        caller: KeyScopeId,
        serial: u32,
        accepted: bool,
        late: &[SubstDelegation],
        late_default: &[SubstDelegation],
    ) {
        if let Some(s) = self.key_scopes.scopes.get_mut(caller.0 as usize)
            && s.serial == serial
        {
            add_waits(&mut s.late, late);
            if accepted {
                add_waits(&mut s.late, late_default);
            }
        }
    }

    /// Opens the journal of a memoized computation (rule O): every wait
    /// some holder takes while it runs is the memo's too.
    pub(super) fn late_journal_begin(&mut self) -> usize {
        self.key_scopes.late_journal_depth += 1;
        self.key_scopes.late_journal.len()
    }

    /// Ends [`Self::late_journal_begin`]: the waits taken since `mark`.
    pub(super) fn late_journal_end(&mut self, mark: usize) -> Vec<SubstDelegation> {
        let ks = &mut self.key_scopes;
        ks.late_journal_depth = ks.late_journal_depth.saturating_sub(1);
        let mut waits: Vec<SubstDelegation> =
            ks.late_journal.get(mark..).unwrap_or_default().to_vec();
        if ks.late_journal_depth == 0 {
            ks.late_journal.clear();
        }
        waits.sort_unstable();
        waits.dedup();
        waits
    }

    /// The end of the unit (spec/ast.md §18.14.11, WP-5121): every key
    /// that waits on a key no longer certified (a late charge, a
    /// `diverged` repeat above all) is charged one miss, as an eager
    /// reader of a set bit is. A charge can uncertify another waited key,
    /// so the settlement repeats until nothing changes. A key charged
    /// leaves the waiting set; the rest stays (a module image carries it to
    /// the importer, whose own end of unit settles again). Not at the end
    /// of a PCH prefix: the unit that includes it settles.
    pub fn settle_late_charges(&mut self) {
        if self.tu_prefix
            || self.templ.late.keys.is_empty()
            || !self.ast.written_refs.subst_keys_on()
        {
            return;
        }
        loop {
            let certified = self.ast.written_refs.subst_certified(&self.ast);
            let refs = &self.ast.written_refs;
            let charged_wait = |w: &SubstDelegation| {
                refs.subst_delegation_key(*w)
                    .is_some_and(|k| !certified.get(k.index()).copied().unwrap_or(true))
            };
            let mut charged: Vec<SubstDelegation> = self
                .templ
                .late
                .keys
                .iter()
                .filter(|(_, waits)| waits.iter().any(charged_wait))
                .map(|(&d, _)| d)
                .collect();
            if charged.is_empty() {
                break;
            }
            charged.sort_unstable();
            let mut any = false;
            for d in charged {
                let _ = self.templ.late.keys.remove(&d);
                if let Some(k) = self.ast.written_refs.subst_delegation_key(d) {
                    any |= self.ast.written_refs.charge_subst_late(k);
                }
            }
            if !any {
                break;
            }
        }
    }
}
