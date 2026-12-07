//! Selection ledger for partial-specialization charging
//! (`docs/design/partial-selection-charging.md`, spec/ast.md §18.14.13,
//! WP-4654).
//!
//! Records consumption events (E1/E2), elaboration intervals and lexical
//! entry ranges (E3), and partial-selection records (E4). Empty and never
//! allocated unless `-fkiln-written-ref-keys` is on.

use kiln_source::SourceManager;
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::{RefMark, RegionPart, RegionSpan, SubstKind, Unrecorded, WrittenRefs};
use crate::Ast;
use crate::decl::DeclKind;
use crate::ids::{ArgListId, DeclId};
use crate::mem::MemRow;
use crate::templates::SpecKind;

/// Maximum distinct declarations visited by one key's closure walk before
/// stopping and charging a budget miss (doc §2.6, §3).
pub const SEL_WALK_MAX: usize = 8192;

/// Maximum distinct `(partial, canonical_args)` edges emitted by one key's
/// closure walk before stopping and charging a budget miss (doc §2.6, §3).
pub const SEL_EDGE_MAX: usize = 2048;

#[cfg(debug_assertions)]
std::thread_local! {
    static SEL_LOOKUP_STEPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Counts one O(1) lookup-time ledger step in debug builds (for the
/// no-per-lookup-scan structural test, doc §6).
#[inline]
pub fn note_sel_lookup_step(n: u64) {
    #[cfg(debug_assertions)]
    SEL_LOOKUP_STEPS.with(|c| c.set(c.get() + n));
    #[cfg(not(debug_assertions))]
    let _ = n;
}

/// Current thread's lookup-time ledger step count (`None` in release builds).
#[cfg(debug_assertions)]
#[must_use]
pub fn sel_lookup_steps() -> Option<u64> {
    Some(SEL_LOOKUP_STEPS.with(std::cell::Cell::get))
}

/// Current thread's lookup-time ledger step count (`None` in release builds).
#[cfg(not(debug_assertions))]
#[must_use]
pub fn sel_lookup_steps() -> Option<u64> {
    None
}

/// One consumption event in the append-only consumption log (8 bytes, doc §2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct SelEvent {
    /// Number of written-reference entries recorded when this event fired.
    pub stamp: u32,
    /// Declaration obtained.
    pub decl: DeclId,
}

/// Half-open `[lo, hi)` interval of positions in [`SelLedger::log`] for one
/// elaboration unit (doc §2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct SelInterval {
    /// Inclusive start position in `sel.log`.
    pub lo: u32,
    /// Exclusive end position in `sel.log`.
    pub hi: u32,
}

/// Half-open `[lo, hi)` range of indices in `WrittenRefs::entries` for one
/// lexical unit, paired with its consumption-log bounds `[log_lo, log_hi)`
/// (when `log_lo != u32::MAX`, the exact log slice is used directly; otherwise
/// `sel_stamp_slice_capped(lo, hi, log_hi)` is used; doc §2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct SelRange {
    /// Inclusive start index in `entries`.
    pub lo: u32,
    /// Exclusive end index in `entries`.
    pub hi: u32,
    /// Inclusive start position in `sel.log`, or `u32::MAX` when only entry
    /// bounds were supplied (lookahead `claim_range`).
    pub log_lo: u32,
    /// Exclusive end position in `sel.log` when the lexical unit was claimed.
    pub log_hi: u32,
}

/// Selection record for one selection point `(first(template), canonical_args)`
/// (doc §2.1, §2.6).
#[derive(Clone, Debug, Default, PartialEq, Eq, kiln_snap::Snap)]
pub struct SelRecord {
    /// Candidate partials (`first(partial)`) whose match opened a
    /// `PartialMatch` key scope (matched or discarded).
    pub partials: Vec<DeclId>,
    /// True when a candidate opened a scope without committing a key,
    /// selection was ambiguous, or an unrecorded selection could not be
    /// reconstructed completely.
    pub gap: bool,
}

/// Walk and edge budgets for [`Ast::sel_resolve`] (doc §2.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelLimits {
    /// Maximum distinct declarations visited.
    pub max_walk: usize,
    /// Maximum distinct `PartialMatch` edges emitted.
    pub max_edges: usize,
}

impl Default for SelLimits {
    fn default() -> Self {
        Self { max_walk: SEL_WALK_MAX, max_edges: SEL_EDGE_MAX }
    }
}

/// Bitmask of reasons a resolution fell back to a miss (doc §2.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelGapReasons(u8);

impl SelGapReasons {
    /// No fallback triggered.
    pub const NONE: Self = Self(0);
    /// Selection record had `gap == true` (missing key or ambiguity).
    pub const RECORD_GAP: Self = Self(1 << 0);
    /// Unrecorded selection could not be reconstructed completely.
    pub const UNRECORDED_SELECTION: Self = Self(1 << 1);
    /// Consumed declaration was imported without its unit footprint.
    pub const UNKNOWN_UNIT: Self = Self(1 << 2);
    /// Closure walk exceeded `max_walk`.
    pub const WALK_BUDGET: Self = Self(1 << 3);
    /// Closure walk exceeded `max_edges`.
    pub const EDGE_BUDGET: Self = Self(1 << 4);

    /// Raw bitmask.
    #[inline]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// True when no fallback reason is set.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// True when `flag` is set.
    #[inline]
    pub const fn contains(self, flag: Self) -> bool {
        (self.0 & flag.0) == flag.0
    }

    /// Combines two reason masks.
    #[inline]
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Cumulative counts of ledger misses by fallback reason for this compilation
/// (transient, never serialized).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelGapCounts {
    /// Keys that hit a selection record gap (missing `PartialMatch` key or ambiguity).
    pub record_gap: u32,
    /// Keys that hit an unrecorded selection gap.
    pub unrecorded_selection: u32,
    /// Keys that hit an imported unknown unit.
    pub unknown_unit: u32,
    /// Keys that hit `SEL_WALK_MAX`.
    pub walk_budget: u32,
    /// Keys that hit `SEL_EDGE_MAX`.
    pub edge_budget: u32,
}

/// Output of resolving a scope's roots through the selection ledger (doc R4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelResolution {
    /// Deduplicated `(first(partial), canonical_args)` `PartialMatch` edges in
    /// discovery order.
    pub edges: Vec<(DeclId, ArgListId)>,
    /// True if any fallback triggered (charges one miss on the key).
    pub gap: bool,
    /// Fallback reason bitmask.
    pub reasons: SelGapReasons,
}

/// Selection ledger tables stored on [`WrittenRefs`]. Empty unless
/// `subst_keys_on()` is true.
#[derive(Clone, Debug, Default)]
pub(super) struct SelLedger {
    /// Append-only consumption log, monotone in `stamp`.
    pub(super) log: Vec<SelEvent>,
    /// Elaboration-unit log intervals, keyed by `first(entity)`.
    pub(super) elab: FxHashMap<DeclId, Vec<SelInterval>>,
    /// Lexical-unit entry ranges, keyed by written `DeclId`.
    pub(super) lexical: FxHashMap<DeclId, Vec<SelRange>>,
    /// Partial-selection records, keyed by `(first(template), canonical_args)`.
    pub(super) records: FxHashMap<(DeclId, ArgListId), SelRecord>,
    /// Resolved footprints imported from module declaration images, keyed by
    /// `DeclId` (doc §4).
    pub(super) imported_roots: FxHashMap<DeclId, Box<[DeclId]>>,
    /// Declarations imported without their unit footprint or with an unmappable
    /// reference (doc §2.6 "Unknown unit").
    pub(super) unknown_units: FxHashSet<DeclId>,
    /// Consumption-log length at the moment each pattern region was recorded
    /// (`set_subst_region`), preventing later declarations' events from bleeding
    /// into earlier pattern regions across a shared entry boundary.
    pub(super) region_log_hi: FxHashMap<DeclId, u32>,
    /// Memoized deduplicated declarations extracted from a lexical `SelRange`
    /// (transient, invalidated on rollback).
    pub(super) range_cache: FxHashMap<SelRange, Box<[DeclId]>>,
    /// Transient cumulative gap counters by reason for census reporting.
    pub(super) gap_counts: SelGapCounts,
}

impl SelLedger {
    pub(super) fn is_empty(&self) -> bool {
        self.log.is_empty()
            && self.elab.is_empty()
            && self.lexical.is_empty()
            && self.records.is_empty()
            && self.imported_roots.is_empty()
            && self.unknown_units.is_empty()
            && self.region_log_hi.is_empty()
            && self.range_cache.is_empty()
    }
}

impl WrittenRefs {
    /// Appends a consumption event for `decl` stamped with the current entry
    /// table length (E1/E2, doc §2.2). No-op unless substitution keys are on.
    #[inline]
    pub fn sel_note(&mut self, decl: DeclId) {
        if !self.subst.on {
            return;
        }
        note_sel_lookup_step(1);
        let stamp = self.entries.len() as u32;
        self.sel.log.push(SelEvent { stamp, decl });
    }

    /// Current consumption log position, for bracketing an elaboration unit
    /// (E3, doc §2.2).
    #[inline]
    pub fn sel_mark(&self) -> u32 {
        if !self.subst.on {
            return 0;
        }
        self.sel.log.len() as u32
    }

    /// Closes an elaboration unit for `entity_first` (`first(entity)`) opened
    /// at log position `lo` (E3, doc §2.2). Records nothing when the log did
    /// not grow.
    pub fn sel_close_elaboration(&mut self, entity_first: DeclId, lo: u32) {
        if !self.subst.on {
            return;
        }
        let hi = self.sel.log.len() as u32;
        if hi <= lo {
            return;
        }
        let list = self.sel.elab.entry(entity_first).or_default();
        if let Some(last) = list.last_mut()
            && last.hi == lo
        {
            last.hi = hi;
            return;
        }
        list.push(SelInterval { lo, hi });
    }

    /// Stores the selection record for selection point
    /// `(tmpl_first, canonical)` (E4, doc §2.2).
    pub fn sel_set_record(
        &mut self,
        tmpl_first: DeclId,
        canonical: ArgListId,
        partials: Vec<DeclId>,
        gap: bool,
    ) {
        if !self.subst.on {
            return;
        }
        let mut dedup = Vec::with_capacity(partials.len());
        for p in partials {
            if !dedup.contains(&p) {
                dedup.push(p);
            }
        }
        self.sel.records.insert((tmpl_first, canonical), SelRecord { partials: dedup, gap });
    }

    /// Selection record for `(tmpl_first, canonical)`, if recorded.
    pub fn sel_record(&self, tmpl_first: DeclId, canonical: ArgListId) -> Option<&SelRecord> {
        self.sel.records.get(&(tmpl_first, canonical))
    }

    /// Records a lexical unit entry range `[lo, hi)` (and optional exact
    /// consumption-log start `sel_log_lo`) for `decl` (E3, called from
    /// [`Self::claim`] / [`Self::claim_range`]).
    pub(super) fn sel_record_lexical(
        &mut self,
        decl: DeclId,
        lo: u32,
        hi: u32,
        sel_log_lo: Option<u32>,
    ) {
        if !self.subst.on {
            return;
        }
        let log_hi = self.sel.log.len() as u32;
        let log_lo = sel_log_lo.unwrap_or(u32::MAX);
        let has_log = log_lo != u32::MAX && log_lo < log_hi;
        if lo >= hi && !has_log {
            return;
        }
        let range = SelRange { lo, hi, log_lo, log_hi };
        let list = self.sel.lexical.entry(decl).or_default();
        if !list.contains(&range) {
            list.push(range);
        }
    }

    /// Notes the current consumption-log length as the upper bound for pattern
    /// region `decl` (called from [`Self::set_subst_region`]).
    pub(super) fn sel_note_region_log_hi(&mut self, decl: DeclId) {
        if self.subst.on {
            self.sel.region_log_hi.insert(decl, self.sel.log.len() as u32);
        }
    }

    /// Removes the recorded log upper bound for pattern region `decl`.
    pub(super) fn sel_clear_region_log_hi(&mut self, decl: DeclId) {
        self.sel.region_log_hi.remove(&decl);
    }

    /// Upper bound in `sel.log` for pattern region `decl` (defaults to the
    /// current log length when not separately recorded, e.g. synthetic tests).
    #[inline]
    pub fn sel_region_log_hi(&self, decl: DeclId) -> u32 {
        self.sel.region_log_hi.get(&decl).copied().unwrap_or(self.sel.log.len() as u32)
    }

    /// Region log-hi map (for carriage and tests).
    pub fn sel_region_log_hi_map(&self) -> &FxHashMap<DeclId, u32> {
        &self.sel.region_log_hi
    }

    /// Records an imported unit's resolved root footprint (from a module
    /// declaration image, doc §4).
    pub fn sel_set_imported_roots(&mut self, decl: DeclId, roots: Box<[DeclId]>) {
        if !self.subst.on || roots.is_empty() {
            return;
        }
        self.sel.imported_roots.insert(decl, roots);
    }

    /// Marks `decl` as an unknown unit whose footprint is unavailable (doc §2.6).
    pub fn sel_mark_unknown_unit(&mut self, decl: DeclId) {
        if !self.subst.on {
            return;
        }
        self.sel.unknown_units.insert(decl);
    }

    /// Full consumption log slice.
    pub fn sel_log(&self) -> &[SelEvent] {
        &self.sel.log
    }

    /// Elaboration intervals map (for carriage and tests).
    pub fn sel_elab_map(&self) -> &FxHashMap<DeclId, Vec<SelInterval>> {
        &self.sel.elab
    }

    /// Lexical ranges map (for carriage and tests).
    pub fn sel_lexical_map(&self) -> &FxHashMap<DeclId, Vec<SelRange>> {
        &self.sel.lexical
    }

    /// Selection records map (for carriage and tests).
    pub fn sel_records_map(&self) -> &FxHashMap<(DeclId, ArgListId), SelRecord> {
        &self.sel.records
    }

    /// Imported roots map (for carriage and tests).
    pub fn sel_imported_roots_map(&self) -> &FxHashMap<DeclId, Box<[DeclId]>> {
        &self.sel.imported_roots
    }

    /// Unknown units set (for carriage and tests).
    pub fn sel_unknown_units(&self) -> &FxHashSet<DeclId> {
        &self.sel.unknown_units
    }

    /// Cumulative ledger gap counts by reason (transient).
    pub fn sel_gap_counts(&self) -> SelGapCounts {
        self.sel.gap_counts
    }

    /// Records the gap reasons of one resolved key into the cumulative
    /// counters.
    pub fn sel_note_gap_reasons(&mut self, reasons: SelGapReasons) {
        if reasons.contains(SelGapReasons::RECORD_GAP) {
            self.sel.gap_counts.record_gap = self.sel.gap_counts.record_gap.saturating_add(1);
        }
        if reasons.contains(SelGapReasons::UNRECORDED_SELECTION) {
            self.sel.gap_counts.unrecorded_selection =
                self.sel.gap_counts.unrecorded_selection.saturating_add(1);
        }
        if reasons.contains(SelGapReasons::UNKNOWN_UNIT) {
            self.sel.gap_counts.unknown_unit = self.sel.gap_counts.unknown_unit.saturating_add(1);
        }
        if reasons.contains(SelGapReasons::WALK_BUDGET) {
            self.sel.gap_counts.walk_budget = self.sel.gap_counts.walk_budget.saturating_add(1);
        }
        if reasons.contains(SelGapReasons::EDGE_BUDGET) {
            self.sel.gap_counts.edge_budget = self.sel.gap_counts.edge_budget.saturating_add(1);
        }
    }

    /// Clamped half-open slice of [`Self::sel_log`].
    pub fn sel_log_slice(&self, lo: u32, hi: u32) -> &[SelEvent] {
        let hi = (hi as usize).min(self.sel.log.len());
        let lo = (lo as usize).min(hi);
        &self.sel.log[lo..hi]
    }

    /// Events in [`Self::sel_log`] whose stamp lies in `entry_lo < stamp <= entry_hi`,
    /// clamped to `self.entries.len()`. Empty ranges (`entry_lo >= entry_hi`)
    /// return `&[]` (doc R2). Strict lower bound excludes trailing events
    /// stamped at `entry_lo` after the preceding declaration's last entry.
    pub fn sel_stamp_slice(&self, entry_lo: u32, entry_hi: u32) -> &[SelEvent] {
        self.sel_stamp_slice_capped(entry_lo, entry_hi, self.sel.log.len() as u32)
    }

    /// Like [`Self::sel_stamp_slice`], restricted to the log prefix
    /// `..log_hi` (excluding events recorded after the region/unit closed).
    pub fn sel_stamp_slice_capped(&self, entry_lo: u32, entry_hi: u32, log_hi: u32) -> &[SelEvent] {
        let entry_hi = entry_hi.min(self.entries.len() as u32);
        let log_end = (log_hi as usize).min(self.sel.log.len());
        let log = &self.sel.log[..log_end];
        if entry_lo >= entry_hi || log.is_empty() {
            return &[];
        }
        let start = log.partition_point(|ev| ev.stamp <= entry_lo);
        let end = log.partition_point(|ev| ev.stamp <= entry_hi);
        &log[start..end]
    }

    /// Appends every declaration referenced by lexical unit `range` (its log
    /// slice plus entry `entity` and `found` fields) to `out`.
    pub fn sel_range_decls(&self, range: SelRange, out: &mut Vec<DeclId>) {
        let events = if range.log_lo == u32::MAX {
            self.sel_stamp_slice_capped(range.lo, range.hi, range.log_hi)
        } else {
            self.sel_log_slice(range.log_lo, range.log_hi)
        };
        for ev in events {
            out.push(ev.decl);
        }
        let end = (range.hi as usize).min(self.entries.len());
        let start = (range.lo as usize).min(end);
        for r in &self.entries[start..end] {
            if let Some(e) = r.entity {
                out.push(e);
            }
            if let Some(f) = r.found {
                out.push(f);
            }
        }
    }

    /// True if any non-empty span in `spans` has at least one consumption event
    /// in its clamped stamp slice (doc §2.6 "Triviality").
    pub fn sel_spans_have_log_events(&self, spans: &[RegionSpan]) -> bool {
        if self.sel.log.is_empty() {
            return false;
        }
        spans.iter().any(|s| !self.sel_stamp_slice(s.lo, s.hi).is_empty())
    }

    /// Collects R2 roots for pattern-region `spans` matching `filter`
    /// (unbounded log prefix; prefer [`Self::sel_region_roots_for`] when the
    /// owning region declaration is known).
    pub fn sel_region_roots(
        &self,
        spans: &[RegionSpan],
        filter: impl Fn(RegionPart) -> bool,
        out: &mut Vec<DeclId>,
    ) {
        self.sel_region_roots_capped(spans, self.sel.log.len() as u32, filter, out);
    }

    /// Collects R2 roots for pattern-region `spans` of `region_decl` matching
    /// `filter`, capped at `region_decl`'s recorded log position (doc R2).
    pub fn sel_region_roots_for(
        &self,
        region_decl: DeclId,
        spans: &[RegionSpan],
        filter: impl Fn(RegionPart) -> bool,
        out: &mut Vec<DeclId>,
    ) {
        self.sel_region_roots_capped(spans, self.sel_region_log_hi(region_decl), filter, out);
    }

    fn sel_region_roots_capped(
        &self,
        spans: &[RegionSpan],
        log_hi: u32,
        filter: impl Fn(RegionPart) -> bool,
        out: &mut Vec<DeclId>,
    ) {
        let limit = self.entries.len();
        for s in spans {
            if !filter(s.part) {
                continue;
            }
            let hi = (s.hi as usize).min(limit);
            let lo = (s.lo as usize).min(hi);
            if lo >= hi {
                continue;
            }
            for ev in self.sel_stamp_slice_capped(lo as u32, hi as u32, log_hi) {
                out.push(ev.decl);
            }
            for r in &self.entries[lo..hi] {
                if let Some(e) = r.entity {
                    out.push(e);
                }
                if let Some(f) = r.found {
                    out.push(f);
                }
            }
        }
    }

    /// True when all selection-ledger tables are empty.
    pub fn sel_is_empty(&self) -> bool {
        self.sel.is_empty()
    }

    /// The memory row `written_refs.sel` (count: consumption log events),
    /// reported only when substitution keys are on (doc §6 "Off").
    pub fn sel_mem_row(&self) -> Option<MemRow> {
        if !self.subst.on {
            return None;
        }
        let s = &self.sel;
        let mut live = (s.log.len() * size_of::<SelEvent>()) as u64;
        let mut reserved = (s.log.capacity() * size_of::<SelEvent>()) as u64;

        let map_bytes = |len: usize, cap: usize, k: usize, v: usize| -> (u64, u64) {
            let entry = (k + v) as u64;
            (len as u64 * entry, cap as u64 * entry)
        };

        let (l, r) = map_bytes(
            s.elab.len(),
            s.elab.capacity(),
            size_of::<DeclId>(),
            size_of::<Vec<SelInterval>>(),
        );
        live += l;
        reserved += r;
        for v in s.elab.values() {
            live += (v.len() * size_of::<SelInterval>()) as u64;
            reserved += (v.capacity() * size_of::<SelInterval>()) as u64;
        }

        let (l, r) = map_bytes(
            s.lexical.len(),
            s.lexical.capacity(),
            size_of::<DeclId>(),
            size_of::<Vec<SelRange>>(),
        );
        live += l;
        reserved += r;
        for v in s.lexical.values() {
            live += (v.len() * size_of::<SelRange>()) as u64;
            reserved += (v.capacity() * size_of::<SelRange>()) as u64;
        }

        let (l, r) = map_bytes(
            s.records.len(),
            s.records.capacity(),
            size_of::<(DeclId, ArgListId)>(),
            size_of::<SelRecord>(),
        );
        live += l;
        reserved += r;
        for v in s.records.values() {
            live += (v.partials.len() * size_of::<DeclId>()) as u64;
            reserved += (v.partials.capacity() * size_of::<DeclId>()) as u64;
        }

        let (l, r) = map_bytes(
            s.imported_roots.len(),
            s.imported_roots.capacity(),
            size_of::<DeclId>(),
            size_of::<Box<[DeclId]>>(),
        );
        live += l;
        reserved += r;
        for v in s.imported_roots.values() {
            let b = (v.len() * size_of::<DeclId>()) as u64;
            live += b;
            reserved += b;
        }

        let (l, r) =
            map_bytes(s.unknown_units.len(), s.unknown_units.capacity(), size_of::<DeclId>(), 0);
        live += l;
        reserved += r;

        let (l, r) = map_bytes(
            s.region_log_hi.len(),
            s.region_log_hi.capacity(),
            size_of::<DeclId>(),
            size_of::<u32>(),
        );
        live += l;
        reserved += r;

        let (l, r) = map_bytes(
            s.range_cache.len(),
            s.range_cache.capacity(),
            size_of::<SelRange>(),
            size_of::<Box<[DeclId]>>(),
        );
        live += l;
        reserved += r;
        for v in s.range_cache.values() {
            let b = (v.len() * size_of::<DeclId>()) as u64;
            live += b;
            reserved += b;
        }

        Some(MemRow::new("written_refs.sel", s.log.len() as u64, live, reserved))
    }

    /// Rollback hook called from [`Self::truncate`] (doc §4 "Rollback"):
    /// clamps stamps of later consumption events to `m.entries` (keeping log
    /// positions and monotonicity), drops lexical units of declarations
    /// created after `m.decls` (and clamps surviving ranges to `m.entries`),
    /// invalidates affected `range_cache` entries, and rolls back `sel.elab`,
    /// `sel.records`, `imported_roots`, and `unknown_units` past `m.decls`.
    pub(super) fn truncate_sel(&mut self, m: RefMark) {
        if self.sel.is_empty() {
            return;
        }
        let max_stamp = m.entries;
        for ev in self.sel.log.iter_mut().rev() {
            if ev.stamp <= max_stamp {
                break;
            }
            ev.stamp = max_stamp;
        }
        self.sel.lexical.retain(|d, ranges| {
            if d.index() > m.decls {
                return false;
            }
            for r in ranges.iter_mut() {
                r.hi = r.hi.min(max_stamp);
            }
            ranges.retain(|r| r.lo < r.hi || (r.log_lo != u32::MAX && r.log_lo < r.log_hi));
            !ranges.is_empty()
        });
        self.sel.range_cache.retain(|r, _| r.hi <= max_stamp);
        self.sel.elab.retain(|d, _| d.index() <= m.decls);
        self.sel.records.retain(|&(tmpl, _), rec| {
            if tmpl.index() > m.decls {
                return false;
            }
            rec.partials.retain(|p| p.index() <= m.decls);
            true
        });
        self.sel.imported_roots.retain(|d, _| d.index() <= m.decls);
        self.sel.unknown_units.retain(|d| d.index() <= m.decls);
        self.sel.region_log_hi.retain(|d, _| d.index() <= m.decls);
    }

    /// Read-only resolution entry point (non-memoizing; prefer
    /// [`Ast::sel_resolve`] when `&mut Ast` is available).
    pub fn sel_resolve(&self, ast: &Ast, roots: &[DeclId], limits: SelLimits) -> SelResolution {
        sel_resolve_impl(ast, None, roots, limits, None)
    }
}

impl Ast {
    /// Resolves `roots` through the selection ledger (doc R4), memoizing
    /// lexical-unit extraction per entry range and unrecorded-selection
    /// derivation once per specialization.
    pub fn sel_resolve(
        &mut self,
        roots: &[DeclId],
        limits: SelLimits,
        sm: Option<&SourceManager>,
    ) -> SelResolution {
        // Compute with read-only access to the non-ledger arenas while
        // allowing memoized mutations to `range_cache` and derived `records`.
        let mut range_cache = std::mem::take(&mut self.written_refs.sel.range_cache);
        let mut derived_records: Vec<((DeclId, ArgListId), SelRecord)> = Vec::new();
        let res = sel_resolve_inner(
            self,
            Some(&mut range_cache),
            Some(&mut derived_records),
            roots,
            limits,
            sm,
        );
        self.written_refs.sel.range_cache = range_cache;
        for (k, v) in derived_records {
            self.written_refs.sel.records.entry(k).or_insert(v);
        }
        res
    }
}

/// Written partial pattern root for a possibly-instantiated member partial
/// specialization.
fn written_partial_pattern(ast: &Ast, mut partial: DeclId) -> Option<DeclId> {
    ast.partial_spec_info(partial)?;
    while let Some(source) = ast.instantiated_from(partial) {
        if ast.partial_spec_info(source).is_none() {
            break;
        }
        partial = source;
    }
    Some(partial)
}

/// Derives a fallback [`SelRecord`] for a specialization whose template has
/// partial specializations when no selection record was stored (doc §2.6
/// "Unrecorded selection"). Returns `None` when selection has not yet run
/// (e.g. an incomplete class template specialization).
fn derive_unrecorded_selection(
    ast: &Ast,
    spec: DeclId,
    info: &crate::templates::SpecInfo,
    canonical: ArgListId,
    sm: Option<&SourceManager>,
) -> Option<(SelRecord, bool)> {
    let refs = &ast.written_refs;
    let candidates = ast.templates.partials_of(info.template);
    if info.kind == SpecKind::ExplicitSpecialization || candidates.is_empty() {
        return None;
    }
    let selected = written_partial_pattern(ast, info.from).map(|p| ast.first(p));
    let kind = ast.decls.get(spec).kind();
    let selection_ran = match kind {
        DeclKind::CXXRecord => {
            selected.is_some()
                || info.point_of_instantiation.is_valid()
                || ast.definition(spec).is_some()
        }
        DeclKind::Var => true,
        _ => false,
    };
    if !selection_ran {
        return None;
    }
    let unrecorded = sm.is_some_and(|sm| {
        let at = if info.point_of_instantiation.is_valid() {
            info.point_of_instantiation
        } else {
            ast.decls.get(spec).loc()
        };
        sm.offset_of(sm.expansion_loc(at)).is_some_and(|(file, _)| {
            refs.unrecorded().iter().any(|u| match u {
                Unrecorded::Prefix { files } | Unrecorded::PrefixKeys { files } => {
                    file.index() < *files as usize
                }
                Unrecorded::Module { files, .. } | Unrecorded::ModuleKeys { files, .. } => {
                    files.contains(&file)
                }
                Unrecorded::ModuleKeysLeftOut { .. } => false,
            })
        })
    });
    let args = ast.types.args(canonical);
    let mut partials = Vec::new();
    let mut gap = false;
    for &id in candidates {
        let Some(p) = ast.templates.partial(id) else { continue };
        let shapes = ast.templates.partial_shapes(p);
        if shapes.len() != args.len()
            || !shapes.iter().zip(args).all(|(s, &a)| s.admits(&ast.types, a))
        {
            continue;
        }
        let owner = written_partial_pattern(ast, p.partial).unwrap_or(p.partial);
        let is_selected = selected == Some(ast.first(owner));
        let partial = ast.first(p.partial);
        let keyed = refs.subst_key_of(SubstKind::PartialMatch, partial, canonical, 0).is_some();
        let missed = (is_selected && refs.subst_keys_on())
            || unrecorded
            || ast.redecls_of(owner).any(|d| refs.has_spec_miss_for(d));
        if keyed {
            if !partials.contains(&partial) {
                partials.push(partial);
            }
        } else if missed {
            gap = true;
        }
    }
    Some((SelRecord { partials, gap }, gap))
}

fn sel_resolve_impl(
    ast: &Ast,
    range_cache: Option<&mut FxHashMap<SelRange, Box<[DeclId]>>>,
    roots: &[DeclId],
    limits: SelLimits,
    sm: Option<&SourceManager>,
) -> SelResolution {
    sel_resolve_inner(ast, range_cache, None, roots, limits, sm)
}

/// Scope-container declarations (`namespace`, `extern "C"`, `export { ... }`,
/// translation unit) group unrelated declarations across the translation unit
/// and are never evaluated as units when named as qualifiers.
pub fn is_sel_scope_container(kind: DeclKind) -> bool {
    matches!(
        kind,
        DeclKind::TranslationUnit
            | DeclKind::Namespace
            | DeclKind::NamespaceAlias
            | DeclKind::LinkageSpec
            | DeclKind::Export
    )
}

#[allow(clippy::too_many_lines, reason = "single closure walk implementing doc R4")]
fn sel_resolve_inner(
    ast: &Ast,
    mut range_cache: Option<&mut FxHashMap<SelRange, Box<[DeclId]>>>,
    mut derived_out: Option<&mut Vec<((DeclId, ArgListId), SelRecord)>>,
    roots: &[DeclId],
    limits: SelLimits,
    sm: Option<&SourceManager>,
) -> SelResolution {
    let refs = &ast.written_refs;
    let sel = &refs.sel;
    let mut out = SelResolution::default();
    if roots.is_empty() {
        return out;
    }

    let mut visited: FxHashSet<DeclId> = FxHashSet::default();
    let mut edges_seen: FxHashSet<(DeclId, ArgListId)> = FxHashSet::default();
    let mut derived_local: FxHashMap<(DeclId, ArgListId), SelRecord> = FxHashMap::default();
    let mut work: Vec<DeclId> = Vec::with_capacity(roots.len());
    work.extend_from_slice(roots);

    while let Some(raw_d) = work.pop() {
        let stripped = ast.strip_shadow(raw_d);
        if stripped != raw_d {
            work.push(stripped);
        }
        let canon = ast.first(raw_d);
        if is_sel_scope_container(ast.decls.get(canon).kind()) {
            continue;
        }
        if !visited.insert(canon) {
            continue;
        }
        if visited.len() > limits.max_walk {
            out.gap = true;
            out.reasons = out.reasons.union(SelGapReasons::WALK_BUDGET);
            break;
        }

        // Unknown unit check (doc §2.6).
        if sel.unknown_units.contains(&canon) || sel.unknown_units.contains(&raw_d) {
            out.gap = true;
            out.reasons = out.reasons.union(SelGapReasons::UNKNOWN_UNIT);
        }

        // Imported unit footprint (BMI carriage, doc §4).
        if let Some(imp) = sel.imported_roots.get(&canon) {
            work.extend_from_slice(imp);
        }

        // Elaboration intervals (specializations and instantiated members).
        if let Some(intervals) = sel.elab.get(&canon) {
            for iv in intervals {
                for ev in refs.sel_log_slice(iv.lo, iv.hi) {
                    work.push(ev.decl);
                }
            }
        }

        // Specialization: check selection record & link to pattern/template.
        let spec_info = ast
            .spec_info(raw_d)
            .or_else(|| ast.spec_info(canon))
            .or_else(|| ast.definition(canon).and_then(|def| ast.spec_info(def)));
        if let Some((_, info)) = spec_info {
            let tmpl = ast.first(info.template);
            let canonical = ast.types.canonical_args(info.args);
            let key = (tmpl, canonical);
            let mut hit_edge_budget = false;
            if let Some(rec) = sel.records.get(&key).or_else(|| derived_local.get(&key)) {
                if rec.gap {
                    out.gap = true;
                    out.reasons = out.reasons.union(SelGapReasons::RECORD_GAP);
                }
                for &partial in &rec.partials {
                    let edge = (partial, canonical);
                    if edges_seen.insert(edge) {
                        if out.edges.len() >= limits.max_edges {
                            out.gap = true;
                            out.reasons = out.reasons.union(SelGapReasons::EDGE_BUDGET);
                            hit_edge_budget = true;
                            break;
                        }
                        out.edges.push(edge);
                    }
                }
            } else if let Some((rec, unrec_gap)) =
                derive_unrecorded_selection(ast, canon, info, canonical, sm)
            {
                if rec.gap {
                    out.gap = true;
                    out.reasons = out.reasons.union(if unrec_gap {
                        SelGapReasons::UNRECORDED_SELECTION
                    } else {
                        SelGapReasons::RECORD_GAP
                    });
                }
                for &partial in &rec.partials {
                    let edge = (partial, canonical);
                    if edges_seen.insert(edge) {
                        if out.edges.len() >= limits.max_edges {
                            out.gap = true;
                            out.reasons = out.reasons.union(SelGapReasons::EDGE_BUDGET);
                            hit_edge_budget = true;
                            break;
                        }
                        out.edges.push(edge);
                    }
                }
                if let Some(derived) = derived_out.as_deref_mut() {
                    derived.push((key, rec.clone()));
                }
                derived_local.insert(key, rec);
            }
            if hit_edge_budget {
                break;
            }
            // Follow pattern lexical units of `from`, `template`, and primary pattern.
            work.push(info.from);
            work.push(info.template);
            if let Some(ti) = ast.template_info(info.template)
                && let Some(pat) = ti.pattern
            {
                work.push(pat);
            }
        }

        // Instantiated member -> follow its pattern (and described template).
        if let Some(src) = ast
            .instantiated_from(canon)
            .or_else(|| ast.definition(canon).and_then(|def| ast.instantiated_from(def)))
        {
            work.push(src);
        }

        // Bridge between a template declaration and its pattern so whichever
        // claimed the lexical unit is always visited.
        if let Some(ti) = ast.template_info(canon)
            && let Some(pat) = ti.pattern
        {
            work.push(pat);
        }
        if let Some(tmpl) = ast.described_template(canon) {
            work.push(tmpl);
        }

        // Lexical units over all redeclarations of `canon`.
        for rd in ast.redecls_of(canon) {
            if rd != canon && sel.unknown_units.contains(&rd) {
                out.gap = true;
                out.reasons = out.reasons.union(SelGapReasons::UNKNOWN_UNIT);
            }
            if rd != canon
                && let Some(imp) = sel.imported_roots.get(&rd)
            {
                work.extend_from_slice(imp);
            }
            if let Some(ranges) = sel.lexical.get(&rd) {
                for &range in ranges {
                    let hi = (range.hi as usize).min(refs.entries.len());
                    let lo = (range.lo as usize).min(hi);
                    let has_log = range.log_lo != u32::MAX && range.log_lo < range.log_hi;
                    if lo >= hi && !has_log {
                        continue;
                    }
                    let clamped = SelRange {
                        lo: lo as u32,
                        hi: hi as u32,
                        log_lo: range.log_lo,
                        log_hi: range.log_hi,
                    };
                    if let Some(cache) = range_cache.as_deref_mut() {
                        let decls = cache
                            .entry(clamped)
                            .or_insert_with(|| extract_range_decls(refs, clamped));
                        work.extend_from_slice(decls);
                    } else if let Some(cached) = sel.range_cache.get(&clamped) {
                        work.extend_from_slice(cached);
                    } else {
                        let decls = extract_range_decls(refs, clamped);
                        work.extend_from_slice(&decls);
                    }
                }
            }
        }
    }

    out.edges.sort_unstable();
    out
}

fn extract_range_decls(refs: &WrittenRefs, range: SelRange) -> Box<[DeclId]> {
    let mut seen = FxHashSet::default();
    let mut out = Vec::new();
    let events = if range.log_lo == u32::MAX {
        refs.sel_stamp_slice_capped(range.lo, range.hi, range.log_hi)
    } else {
        refs.sel_log_slice(range.log_lo, range.log_hi)
    };
    for ev in events {
        if seen.insert(ev.decl) {
            out.push(ev.decl);
        }
    }
    let end = (range.hi as usize).min(refs.entries.len());
    let start = (range.lo as usize).min(end);
    for r in &refs.entries[start..end] {
        if let Some(e) = r.entity
            && seen.insert(e)
        {
            out.push(e);
        }
        if let Some(f) = r.found
            && seen.insert(f)
        {
            out.push(f);
        }
    }
    out.into_boxed_slice()
}

#[cfg(test)]
mod tests {
    use kiln_snap::{Reader, Snap, Writer};
    use kiln_source::{Loc, Span};

    use super::*;
    use crate::builder::{AstBuilder, DeclHead};
    use crate::decl::VarSpec;
    use crate::names::DeclName;
    use crate::types::{TemplateArg, TypeContext};
    use crate::written_refs::{RefLookup, RefQualifier, RefRole, WrittenRef};

    fn new_ast() -> Ast {
        Ast::new(std::sync::Arc::new(kiln_source::symbol::Interner::new()), TypeContext::default())
    }

    fn mk_entry(entity: Option<DeclId>, found: Option<DeclId>) -> WrittenRef {
        WrittenRef {
            range: Span::new(Loc::from_raw(5), Loc::from_raw(6)),
            qualifier: RefQualifier::NONE,
            entity,
            found,
            enclosing: None,
            role: RefRole::Expr,
            how: RefLookup::Unqualified,
            flags: 0,
            extra_flags: 0,
        }
    }

    fn mk_var(ast: &mut Ast, prev: Option<DeclId>) -> DeclId {
        let tu = ast.tu;
        let mut b = AstBuilder::new(ast);
        b.var(
            DeclHead::new(tu, DeclName::EMPTY, Loc::INVALID),
            crate::ids::QualType::INT,
            VarSpec::default(),
            prev,
        )
    }

    #[test]
    fn off_leaves_ledger_empty_and_zero_memory() {
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        // subst keys are OFF
        let d = mk_var(&mut ast, None);
        let m = ast.written_refs.sel_mark();
        assert_eq!(m, 0);
        ast.written_refs.sel_note(d);
        ast.written_refs.sel_close_elaboration(d, m);
        let args = ast.types.arg_list(&[]);
        ast.written_refs.sel_set_record(d, args, vec![d], true);
        let rmark = ast.written_refs.mark(ast.decls.len());
        let _ = ast.written_refs.push(mk_entry(Some(d), None));
        ast.written_refs.claim(rmark, d);

        assert!(ast.written_refs.sel_is_empty());
        assert!(ast.written_refs.sel_mem_row().is_none());
    }

    #[test]
    fn rollback_clamps_stamps_drops_lexical_units_and_bounds_clamps_reads() {
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);

        let d1 = mk_var(&mut ast, None);
        let e0 = ast.written_refs.mark(ast.decls.len());
        let _ = ast.written_refs.push(mk_entry(Some(d1), None));
        ast.written_refs.sel_note(d1); // stamp = 1
        ast.written_refs.claim(e0, d1); // lexical d1 = [0, 1)

        // Take tentative mark after d1.
        let tent = ast.written_refs.mark(ast.decls.len());
        let d2 = mk_var(&mut ast, None);
        let e1 = ast.written_refs.mark(ast.decls.len());
        let _ = ast.written_refs.push(mk_entry(Some(d2), None));
        let _ = ast.written_refs.push(mk_entry(Some(d2), None));
        ast.written_refs.sel_note(d2); // stamp = 3
        ast.written_refs.claim(e1, d2); // lexical d2 = [1, 3)

        // Also record an elaboration interval on d1 spanning the event.
        ast.written_refs.sel_close_elaboration(d1, 0);

        // Roll back to `tent`.
        ast.written_refs.truncate(tent);

        // Log stays monotone and keeps its length (2 events), with the second
        // event's stamp clamped down to `tent.entries == 1`.
        assert_eq!(ast.written_refs.sel_log().len(), 2);
        assert_eq!(ast.written_refs.sel_log()[0].stamp, 1);
        assert_eq!(ast.written_refs.sel_log()[1].stamp, 1);

        // Dropped declaration d2 has no lexical unit; d1 keeps [0, 1) with log [0, 1).
        assert!(!ast.written_refs.sel_lexical_map().contains_key(&d2));
        assert_eq!(
            ast.written_refs.sel_lexical_map().get(&d1).map(Vec::as_slice),
            Some(&[SelRange { lo: 0, hi: 1, log_lo: 0, log_hi: 1 }][..])
        );

        // Reading spans or ranges past `entries.len()` clamps safely without panic.
        assert_eq!(ast.written_refs.sel_stamp_slice(0, 999).len(), 2);
        assert!(ast.written_refs.sel_stamp_slice(50, 999).is_empty());
        assert!(ast.written_refs.sel_stamp_slice(1, 1).is_empty());
        // A following declaration starting at entry 1 must not absorb events
        // stamped at 1 from the preceding declaration.
        let _ = ast.written_refs.push(mk_entry(Some(d1), None));
        assert!(ast.written_refs.sel_stamp_slice(1, 2).is_empty());
        let mut out = Vec::new();
        ast.written_refs.sel_region_roots(
            &[
                RegionSpan { lo: 0, hi: 999, part: RegionPart::Constraint, index: 0 },
                RegionSpan { lo: 50, hi: 999, part: RegionPart::Constraint, index: 0 },
            ],
            |_| true,
            &mut out,
        );
        assert!(out.contains(&d1));
        assert!(out.contains(&d2));
    }

    #[test]
    fn resolve_follows_elab_lexical_redecls_and_enforces_budgets() {
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);

        let int_ty = crate::ids::QualType::INT;
        let args = ast.types.arg_list(&[TemplateArg::ty(int_ty)]);

        // Build a template, partial, and variable specialization.
        let tmpl = mk_var(&mut ast, None);
        let partial = mk_var(&mut ast, None);
        let spec = {
            let mut b = AstBuilder::new(&mut ast);
            b.var_spec(tmpl, args, args, int_ty, VarSpec::default())
        };
        ast.written_refs.sel_set_record(tmpl, args, vec![partial], false);

        // A non-template declaration (d_fn1) and its redeclaration (d_fn2)
        // whose lexical unit consumes `spec`.
        let d_fn1 = mk_var(&mut ast, None);
        let d_fn2 = mk_var(&mut ast, Some(d_fn1));
        let m = ast.written_refs.mark(ast.decls.len());
        let _ = ast.written_refs.push(mk_entry(Some(spec), None));
        ast.written_refs.sel_note(spec);
        ast.written_refs.claim(m, d_fn2);

        // Resolving from `d_fn1` traverses redecl `d_fn2`'s lexical unit -> `spec` -> `partial`.
        let res = ast.sel_resolve(&[d_fn1], SelLimits::default(), None);
        assert!(!res.gap);
        assert_eq!(res.edges, vec![(partial, args)]);

        // Walk budget = 1 (visits d_fn1, hits budget on spec) => gap with WALK_BUDGET.
        let res_walk = ast.sel_resolve(&[d_fn1], SelLimits { max_walk: 1, max_edges: 10 }, None);
        assert!(res_walk.gap);
        assert!(res_walk.reasons.contains(SelGapReasons::WALK_BUDGET));

        // Edge budget = 0 => gap with EDGE_BUDGET.
        let res_edge = ast.sel_resolve(&[d_fn1], SelLimits { max_walk: 10, max_edges: 0 }, None);
        assert!(res_edge.gap);
        assert!(res_edge.reasons.contains(SelGapReasons::EDGE_BUDGET));

        // Unknown unit => gap with UNKNOWN_UNIT.
        ast.written_refs.sel_mark_unknown_unit(d_fn1);
        let res_unk = ast.sel_resolve(&[d_fn1], SelLimits::default(), None);
        assert!(res_unk.gap);
        assert!(res_unk.reasons.contains(SelGapReasons::UNKNOWN_UNIT));
    }

    #[test]
    fn snap_round_trip_sel_records() {
        let d1 = DeclId::new(3);
        let d2 = DeclId::new(7);
        let ev = SelEvent { stamp: 42, decl: d1 };
        let iv = SelInterval { lo: 1, hi: 9 };
        let rg = SelRange { lo: 2, hi: 5, log_lo: 1, log_hi: 4 };
        let rec = SelRecord { partials: vec![d1, d2], gap: true };

        let mut w = Writer::new();
        w.put(&ev);
        w.put(&iv);
        w.put(&rg);
        w.put(&rec);
        let bytes = w.into_bytes();
        let mut r = Reader::new(&bytes);
        assert_eq!(SelEvent::get(&mut r).unwrap(), ev);
        assert_eq!(SelInterval::get(&mut r).unwrap(), iv);
        assert_eq!(SelRange::get(&mut r).unwrap(), rg);
        assert_eq!(SelRecord::get(&mut r).unwrap(), rec);
    }

    #[test]
    fn repeated_sel_note_is_o1_per_lookup() {
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let d = mk_var(&mut ast, None);

        let before = sel_lookup_steps();
        for _ in 0..10_000 {
            ast.written_refs.sel_note(d);
        }
        let after = sel_lookup_steps();
        if let (Some(b), Some(a)) = (before, after) {
            assert_eq!(a - b, 10_000, "each sel_note must do O(1) = 1 step");
        }
        assert_eq!(ast.written_refs.sel_log().len(), 10_000);
        let row = ast.written_refs.sel_mem_row().expect("keys on");
        assert_eq!(row.name.as_str(), "written_refs.sel");
        assert_eq!(row.count, 10_000);
        assert!(row.live_bytes >= 80_000);
    }
}
