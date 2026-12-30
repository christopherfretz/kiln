//! A8 records of a hazard report (spec/ast.md §4.3.1, WP-5416).
//!
//! Under [`ScopeClaim::ObservedUnit`](crate::placement::ScopeClaim) the
//! step-7 walk runs as under fleet scope, and every finding becomes a record:
//! a finding fleet scope would refuse on is demoted (waived by
//! `A8-observed-unit`), and each finding gets the instance of its raising
//! site, its order relative to the cut and the narrowest obligation kiln can
//! state from what this command observed. Nothing here changes a verdict.

use std::cell::Cell;
use std::cmp::Ordering;

use super::{
    AssumedExternalMacros, AssumedObservedArms, CondArmMap, CondIx, CondKind, ConfigScopeIndex,
    FxHashMap, HazardOrigin, Loc, PlacementAssumptions, PlacementHazard, PlacementIndex, PpRecord,
    SourceManager, WaivedArmTarget, site_of_cond, site_of_directive_line, tu_cmp_paths, tu_path,
};
use crate::placement::ArmLiveness;
use crate::placement::unit_scope::{
    ChainObservation, CutOrder, InstanceCounts, InstanceKey, ObservedHazard, ObservedObligation,
    instance_key, unentered_key,
};

/// For a fixed cut instance, only the last path coordinate varies. Each
/// comparison used below tests *strictly earlier*. The same branches are
/// therefore taken throughout the intersection of their half-open intervals.
#[derive(Clone, Copy)]
pub(super) struct Window {
    base: Loc,
    after: Option<Loc>,
    through: Option<Loc>,
}

impl Window {
    pub(super) fn new(base: Loc) -> Self {
        Self { base, after: None, through: None }
    }

    pub(super) fn contains(self, base: Loc, at: Loc) -> bool {
        self.base == base
            && self.after.is_none_or(|p| p < at)
            && self.through.is_none_or(|p| at <= p)
    }

    pub(super) fn intersect(&mut self, other: Self) {
        debug_assert_eq!(self.base, other.base);
        self.after = self.after.max(other.after);
        if let Some(end) = other.through {
            self.through = Some(self.through.map_or(end, |p| p.min(end)));
        }
    }
}

/// The cut of an A8 hazard report, with what ordering and keying need.
pub(super) struct Cut<'a> {
    sm: &'a SourceManager,
    pp: &'a PpRecord,
    index: &'a PlacementIndex,
    cs: &'a ConfigScopeIndex,
    window: Cell<Option<Window>>,
    counts: InstanceCounts<'a>,
    /// Root-to-leaf translation-unit path of the cut.
    path: Vec<(Loc, Loc)>,
    /// For each instance on the cut's includer path but the cut's own, the
    /// physical span `[lo, hi]` of the directive that entered the next one.
    entering: Vec<(Loc, Loc, Loc)>,
    keys: FxHashMap<Loc, Option<InstanceKey>>,
}

/// A file location for a raising location in a macro expansion.
fn physical(sm: &SourceManager, loc: Loc) -> Loc {
    if loc.is_file() { loc } else { sm.expansion_loc(loc) }
}

impl<'a> Cut<'a> {
    pub(super) fn new(
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        index: &'a PlacementIndex,
        cs: &'a ConfigScopeIndex,
        base: Loc,
        at: Loc,
    ) -> Self {
        let path = tu_path(sm, index, base, at);
        let mut entering = Vec::new();
        for pair in path.windows(2) {
            let (parent, child) = (pair[0].0, pair[1].0);
            if let Some(directive) = index.sources.entries.get(&child) {
                entering.push((
                    parent,
                    sm.expansion_loc(directive.lo),
                    sm.expansion_loc(directive.hi),
                ));
            }
        }
        Self {
            sm,
            pp,
            index,
            cs,
            window: Cell::new(None),
            counts: InstanceCounts::new(sm, index),
            path,
            entering,
            keys: FxHashMap::default(),
        }
    }

    fn key(&mut self, base: Loc) -> Option<InstanceKey> {
        let (sm, pp, index, counts) = (self.sm, self.pp, self.index, &self.counts);
        self.keys.entry(base).or_insert_with(|| instance_key(sm, pp, index, counts, base)).clone()
    }

    fn cmp_cut(&self, base: Loc, loc: Loc) -> Ordering {
        let event = tu_path(self.sm, self.index, base, loc);
        if let Some(mut w) = self.window.get()
            && let Some(&(b, p)) = event.get(self.path.len() - 1)
            && b == w.base
        {
            if p < self.path[self.path.len() - 1].1 {
                w.after = w.after.max(Some(p));
            } else {
                w.through = Some(w.through.map_or(p, |q| q.min(p)));
            }
            self.window.set(Some(w));
        }
        tu_cmp_paths(self.cs, &event, &self.path)
    }

    /// The order of the event at `loc` in instance `base`. A directive that
    /// entered an instance on the cut's includer path encloses the cut; an
    /// event at the cut itself follows text pasted there.
    fn point_order(&self, base: Loc, loc: Loc) -> CutOrder {
        if self.entering.iter().any(|&(parent, lo, hi)| parent == base && lo <= loc && loc <= hi) {
            return CutOrder::Encloses;
        }
        match self.cmp_cut(base, loc) {
            Ordering::Less => CutOrder::Before,
            Ordering::Equal | Ordering::Greater => CutOrder::After,
        }
    }

    /// The order of the whole instance starting at `base`: an instance on
    /// the cut's includer path encloses the cut, any other one lies wholly
    /// before or after it.
    fn instance_order(&self, base: Loc) -> CutOrder {
        if self.path.iter().any(|&(b, _)| b == base) {
            return CutOrder::Encloses;
        }
        match self.cmp_cut(base, base) {
            Ordering::Less => CutOrder::Before,
            Ordering::Equal | Ordering::Greater => CutOrder::After,
        }
    }

    /// The order of the conditional chain `chain` (its opener): `Before`
    /// when its `#endif` precedes the cut, `After` when it opens at or after
    /// the cut, `Encloses` otherwise (an unterminated chain open at the cut
    /// included). A cut at the `#` of the `#endif` lies in the group.
    fn chain_order(&self, chain: CondIx) -> CutOrder {
        let opener = self.pp.cond(chain);
        let open = physical(self.sm, opener.hash);
        let Some((base, _)) = self.sm.entry_bounds(open) else {
            return CutOrder::Encloses;
        };
        if self.cmp_cut(base, open) != Ordering::Less {
            return CutOrder::After;
        }
        let mut cur = opener.next();
        let mut steps = 0usize;
        while let Some(c) = cur {
            let row = self.pp.cond(c);
            if row.kind() == CondKind::Endif {
                let end = physical(self.sm, row.hash);
                return if self.cmp_cut(base, end) == Ordering::Less {
                    CutOrder::Before
                } else {
                    CutOrder::Encloses
                };
            }
            steps += 1;
            if steps > 100_000 {
                break;
            }
            cur = row.next();
        }
        CutOrder::Encloses
    }

    /// The instance that holds the raising location of `origin`.
    fn raising_base(&self, origin: &HazardOrigin) -> Option<Loc> {
        let at = origin.at?;
        if origin.instance {
            return Some(at);
        }
        self.sm.entry_bounds(physical(self.sm, at)).map(|(base, _)| base)
    }

    fn chain_base(&self, origin: &HazardOrigin) -> Option<Loc> {
        let (chain, _) = origin.witness?;
        self.sm.entry_bounds(physical(self.sm, self.pp.cond(chain).hash)).map(|(base, _)| base)
    }

    /// The instances a finding was raised in, for deduplication.
    pub(super) fn dedup_key(&self, origin: &HazardOrigin) -> (Option<Loc>, Option<Loc>) {
        (self.raising_base(origin), self.chain_base(origin))
    }

    /// Record the interval on which this finding keeps the same observation.
    pub(super) fn observe_one(
        &mut self,
        h: &mut PlacementHazard,
        origin: HazardOrigin,
        base: Loc,
    ) -> Window {
        self.window.set(Some(Window::new(base)));
        self.observe(std::slice::from_mut(h), &[origin]);
        self.window.take().unwrap()
    }

    /// Fills `observed` on every finding and demotes the blocking ones.
    pub(super) fn observe(&mut self, hazards: &mut [PlacementHazard], origins: &[HazardOrigin]) {
        for (h, origin) in hazards.iter_mut().zip(origins.iter().copied()) {
            let demoted = h.waived_by.is_empty();
            if demoted {
                h.waived_by = PlacementAssumptions::A8_OBSERVED_UNIT;
            }
            let (instance, order) = self.place(h, &origin);
            // An open A5 or A6 dependency is about text the finding's arm
            // would read; when this instance did not take that arm, a unit
            // with an equal chain observation does not read it either.
            let closed = dependencies_closed(h)
                || (self.raised_at_chain(&origin)
                    && origin.witness.is_some_and(|(_, arm)| {
                        !self.cs.cond_arm_map.arm_live_in_instance(self.pp.cond(arm).hash)
                    }));
            let obligation = if order == CutOrder::After || !closed {
                ObservedObligation::Agreement
            } else {
                self.obligation(h, &origin).unwrap_or(ObservedObligation::Agreement)
            };
            h.observed = Some(ObservedHazard { instance, order, obligation, demoted });
        }
    }

    /// The instance and order of a finding's raising site, else of its
    /// chain. A finding with neither is about the whole command and encloses
    /// the cut.
    fn place(
        &mut self,
        h: &PlacementHazard,
        origin: &HazardOrigin,
    ) -> (Option<InstanceKey>, CutOrder) {
        if let Some(at) = origin.at {
            if origin.instance {
                return (self.key(at), self.instance_order(at));
            }
            let loc = physical(self.sm, at);
            let Some((base, _)) = self.sm.entry_bounds(loc) else {
                return (None, CutOrder::Encloses);
            };
            let mut order = self.point_order(base, loc);
            if let Some((chain, _)) = origin.witness
                && self.chain_order(chain) == CutOrder::Encloses
            {
                // The finding's chain is open at the cut, whichever side
                // of it the raising site lies on.
                order = CutOrder::Encloses;
            }
            if origin.unentered {
                return (self.unentered(h, loc), order);
            }
            return (self.key(base), order);
        }
        if let Some((chain, _)) = origin.witness
            && let Some(base) = self.chain_base(origin)
        {
            return (self.key(base), self.chain_order(chain));
        }
        (None, CutOrder::Encloses)
    }

    /// The key of the unentered header that holds `h`'s raising site,
    /// reached through the skipped include at `hash`.
    fn unentered(&self, h: &PlacementHazard, hash: Loc) -> Option<InstanceKey> {
        let file = h.raising_site.as_ref()?.file.clone();
        let site = site_of_directive_line(self.sm, hash)?;
        unentered_key(self.sm, self.pp, self.index, &self.counts, file, hash, site)
    }

    fn obligation(
        &mut self,
        h: &PlacementHazard,
        origin: &HazardOrigin,
    ) -> Option<ObservedObligation> {
        // `IncludeState` is reserved and not produced yet (WP-5416): a
        // finding with no conditional of its own records `Agreement`.
        let (chain, _) = origin.witness?;
        if !self.raised_at_chain(origin) {
            return None;
        }
        self.chain_state(h, chain).map(ObservedObligation::ChainState)
    }

    /// Whether the finding provably depends on its witness chain alone: it
    /// is raised at a directive of that chain (the opener, an `#elif` or
    /// `#else`, or the `#endif` that stands for an implicit `#else`), in the
    /// chain's own instance. A finding raised anywhere else, even inside the
    /// chain (a mention of an unstable macro, an `#include` whose operand is
    /// a macro), carries as its witness only the first chain that made the
    /// macro unstable: the macro, a macro its expansion reads, or a chain
    /// nested before the mention can have other conditional sources.
    fn raised_at_chain(&self, origin: &HazardOrigin) -> bool {
        let (Some(at), Some((chain, _))) = (origin.at, origin.witness) else {
            return false;
        };
        if origin.instance || origin.unentered {
            return false;
        }
        let Some(list) = self.cs.cond_arm_map.chain_arms.get(&chain) else {
            return false;
        };
        let at = physical(self.sm, at);
        std::iter::once(chain)
            .chain(list.explicit_arms.iter().copied())
            .chain(list.endif)
            .any(|row| physical(self.sm, self.pp.cond(row).hash) == at)
    }

    /// The observation of chain `chain` in its own instance, when every arm
    /// is identifiable, the chain is closed, the instance is anchored, the
    /// chain does not open after the cut, and the finding depends on
    /// nothing outside the chain.
    fn chain_state(&mut self, h: &PlacementHazard, chain: CondIx) -> Option<ChainObservation> {
        let (sm, pp, map) = (self.sm, self.pp, &self.cs.cond_arm_map);
        let row = pp.cond(chain);
        if !row.kind().is_opener() || !row.hash.is_file() {
            return None;
        }
        map.chain_arms.get(&chain)?.endif?;
        let opener = site_of_cond(sm, pp, chain)?;
        if !CondArmMap::has_stable_file_name(&opener.file) {
            return None;
        }
        let arms = map.chain_arm_diagnostics(sm, pp, chain);
        let list = map.chain_arms.get(&chain)?;
        let directives =
            list.explicit_arms.iter().copied().chain(list.endif.filter(|_| !list.has_else));
        if arms.is_empty() || arms.len() != directives.clone().count() {
            return None;
        }
        for (arm, ix) in arms.iter().zip(directives) {
            if arm.file != opener.file || arm.condition_text.is_empty() {
                return None;
            }
            // The arm's liveness is its outcome in this chain's own
            // instance; cross-check it against the per-instance index.
            let live = map.arm_live_in_instance(pp.cond(ix).hash);
            match arm.liveness {
                ArmLiveness::Taken if live => {}
                ArmLiveness::NotTaken | ArmLiveness::Skipped if !live => {}
                _ => return None,
            }
        }
        if !receipt_within_chain(h, &opener.file, arms[0].chain_id) {
            return None;
        }
        let (base, _) = sm.entry_bounds(row.hash)?;
        let instance = self.key(base).filter(|k| k.anchored().is_some())?;
        let order = self.chain_order(chain);
        if order == CutOrder::After {
            return None;
        }
        Some(ChainObservation { instance, opener, arms, order })
    }
}

/// A finding whose A5 or A6 dependency kiln could not close depends on
/// something it cannot name, so only the agreement rule covers it (unless
/// the instance did not take the finding's arm, see `observe`).
fn dependencies_closed(h: &PlacementHazard) -> bool {
    !matches!(h.a5_macros, AssumedExternalMacros::Unknown)
        && !matches!(h.a6_receipt, AssumedObservedArms::Unknown)
}

/// Every A6 target the finding names lies in chain `chain_id` of `file`.
fn receipt_within_chain(h: &PlacementHazard, file: &str, chain_id: u32) -> bool {
    let AssumedObservedArms::Known(targets) = &h.a6_receipt else {
        return true;
    };
    targets.iter().all(|t| match t {
        WaivedArmTarget::ConditionalArm { file: f, chain_id: c, .. }
        | WaivedArmTarget::SkippedInclude { file: f, chain_id: c, .. } => {
            f == file && *c == chain_id
        }
        WaivedArmTarget::SkippedDefinition { arm_file, chain_id: c, file: f, .. } => {
            arm_file == file && f == file && *c == chain_id
        }
    })
}
