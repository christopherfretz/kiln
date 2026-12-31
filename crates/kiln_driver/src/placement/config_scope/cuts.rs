//! TU-wide hazard queries. Keep raw findings separate from deduplication
//! classes (two occurrences can have different raising sites) and from
//! completed records (the same occurrence can change order at a later cut).

#[cfg(test)]
pub(super) mod steps;

use std::ops::Range;
use std::sync::{
    Arc, Mutex, MutexGuard, OnceLock,
    atomic::{AtomicU64, Ordering},
};

use super::{
    A5UnknownContributor, Ast, ConfigScopeIndex, FileId, FxHashMap, FxHashSet, HazardOrigin,
    HazardSink, InstanceScan, Loc, PlacementEvidence, PlacementHazard, PlacementHazardReport,
    PlacementHazardRule, PlacementIndex, PlacementOptions, PlacementReason, PlacementSite,
    PpRecord, SourceManager, a7, expand_child_body, expandable_child, provenance, records,
    same_hazard_payload,
};
use crate::placement::{
    A7PasteProductPolicy, CutOrder, ObservedObligation, ScopeClaim, observed_evidence,
    placement_admissible_lexical, placement_hazards, source_instances, unit_scope,
};

/// Identity of one hazard table in this process. Never persist it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct PlacementHazardTableId(u64);

impl Default for PlacementHazardTableId {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(
            NEXT.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .expect("exhausted hazard table ids"),
        )
    }
}

/// The record of a row at a cut. Compare this together with the table id
/// and row number. The numbers are local to a table and can depend on query
/// order. Do not persist them.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum PlacementHazardVariant {
    /// The default before-cut record for this row.
    Before,
    /// The default after-cut record for this row.
    After,
    /// A particular other record, including its waiver, route and observation.
    Explicit(usize),
}

/// Consecutive rows with the same variant, in report order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlacementHazardRange {
    pub rows: Range<usize>,
    pub variant: PlacementHazardVariant,
}

/// A compact answer to a translation-unit placement query. Within a table,
/// equal (row, variant) pairs denote findings equal in **every** field,
/// across cuts and regardless of query order. The numeric keys are ephemeral.
/// Materializing the report gives the same answer as [`placement_hazards`].
#[derive(Clone)]
pub struct PlacementHazardCut {
    pub verdict: Result<PlacementEvidence, PlacementReason>,
    pub has_blocking: bool,
    pub first_unknown_a5: Option<A5UnknownContributor>,
    /// Expand each range in ascending order, visiting ranges in list order.
    pub ranges: Vec<PlacementHazardRange>,
    table: Arc<Table>,
}

impl std::fmt::Debug for PlacementHazardCut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlacementHazardCut")
            .field("verdict", &self.verdict)
            .field("first_unknown_a5", &self.first_unknown_a5)
            .field("has_blocking", &self.has_blocking)
            .field("ranges", &self.ranges)
            .field("table", &self.table())
            .finish()
    }
}

impl PlacementHazardCut {
    /// The shared table for this unit and options, or this answer's own
    /// table on the one-shot path.
    #[must_use]
    pub fn table(&self) -> PlacementHazardTableId {
        self.table.id
    }

    /// Look up any pair returned by any cut of this table, even a later cut.
    #[must_use]
    pub fn finding(
        &self,
        row: usize,
        variant: PlacementHazardVariant,
    ) -> Option<Arc<PlacementHazard>> {
        self.table.data().rows.get(row)?.get(variant).cloned()
    }

    /// Expand the ordered ranges into the ordinary hazard report.
    #[must_use]
    pub fn materialize(&self) -> PlacementHazardReport {
        let data = self.table.data();
        let mut hazards = Vec::new();
        for range in &self.ranges {
            for id in range.rows.clone() {
                let h = data.rows[id].get(range.variant).expect("variant returned by this table");
                hazards.push((**h).clone());
            }
        }
        PlacementHazardReport {
            verdict: self.verdict.clone(),
            hazards,
            first_unknown_a5: self.first_unknown_a5.clone(),
        }
    }

    pub(in crate::placement) fn detached(report: PlacementHazardReport) -> Self {
        let table = Arc::<Table>::default();
        let mut ranges = Vec::new();
        let has_blocking = report.blocking_hazards().next().is_some();
        let mut data = table.data();
        for h in report.hazards {
            let row = data.rows.len();
            let mut entry = Row::default();
            append(&mut ranges, row, entry.intern(h));
            data.rows.push(entry);
        }
        drop(data);
        Self {
            table,
            ranges,
            verdict: report.verdict,
            has_blocking,
            first_unknown_a5: report.first_unknown_a5,
        }
    }
}

fn append(ranges: &mut Vec<PlacementHazardRange>, row: usize, variant: PlacementHazardVariant) {
    if let Some(last) = ranges.last_mut()
        && last.rows.end == row
        && last.variant == variant
    {
        last.rows.end += 1;
    } else {
        ranges.push(PlacementHazardRange { rows: row..row + 1, variant });
    }
}

// Only a command-wide finding can report the cut itself as its site.
// Index its raw occurrences and completed records by the same key. The
// site narrows the search but never substitutes for full equality.
#[derive(Default)]
struct SiteEntries {
    raw: Vec<usize>,
    records: Vec<usize>,
}

type SiteIndex = FxHashMap<Option<PlacementSite>, SiteEntries>;

fn at_site<'a>(index: &'a mut SiteIndex, h: &PlacementHazard) -> &'a mut SiteEntries {
    index.entry(h.raising_site.clone()).or_default()
}

fn same_record(a: &PlacementHazard, b: &PlacementHazard) -> bool {
    #[cfg(test)]
    steps::count(steps::Step::Compare);
    a == b
}

#[derive(Default)]
struct Row {
    records: Vec<(PlacementHazardVariant, Arc<PlacementHazard>)>,
    before: Option<usize>,
    after: Option<usize>,
    sites: Option<Box<SiteIndex>>,
}

impl Row {
    fn get(&self, id: PlacementHazardVariant) -> Option<&Arc<PlacementHazard>> {
        use PlacementHazardVariant::{After, Before, Explicit};
        let i = match id {
            Before => self.before?,
            After => self.after?,
            Explicit(i) => i,
        };
        self.records.get(i).filter(|(v, _)| *v == id).map(|(_, h)| h)
    }

    fn intern(&mut self, h: PlacementHazard) -> PlacementHazardVariant {
        use PlacementHazardVariant::{After, Before, Explicit};
        let i = self.records.len();
        if let Some(index) = self.sites.as_mut() {
            let entries = at_site(index, &h);
            for &j in &entries.records {
                let (v, old) = &self.records[j];
                if same_record(old, &h) {
                    return *v;
                }
            }
            entries.records.push(i);
        } else if let Some((v, _)) = self.records.iter().find(|(_, old)| same_record(old, &h)) {
            return *v;
        }
        let id = match &h.observed {
            Some(o)
                if o.order == CutOrder::Before
                    && self.before.is_none()
                    && match &o.obligation {
                        ObservedObligation::Agreement => true,
                        ObservedObligation::ChainState(c) => c.order == CutOrder::Before,
                        ObservedObligation::IncludeState { order, .. } => {
                            *order == CutOrder::Before
                        }
                    } =>
            {
                self.before = Some(i);
                Before
            }
            Some(o) if o.order == CutOrder::After && self.after.is_none() => {
                self.after = Some(i);
                After
            }
            _ => Explicit(i),
        };
        self.records.push((id, Arc::new(h)));
        id
    }
}

#[derive(Default)]
pub(super) struct Tables(Mutex<FxHashMap<PlacementOptions, Arc<Table>>>);

impl Tables {
    fn get(&self, options: &PlacementOptions) -> Arc<Table> {
        let mut map = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(map.entry(options.clone()).or_default())
    }
}

#[derive(Default)]
struct Table {
    id: PlacementHazardTableId,
    data: Mutex<Data>,
}

impl Table {
    fn data(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

type Instance = (bool, Loc);
type ClassKey = (PlacementHazardRule, Option<PlacementSite>, (Option<Loc>, Option<Loc>));

#[derive(Default)]
struct Data {
    rows: Vec<Row>,
    raw: Vec<Raw>,
    by_origin: FxHashMap<(bool, HazardOrigin, PlacementHazardRule), Vec<usize>>,
    // One representative per command row. A synthetic diagnostic can
    // put the cut in the opener too, so index that coordinate directly.
    commands: FxHashMap<(bool, PlacementHazardRule, Option<PlacementSite>), Vec<usize>>,
    classes: FxHashMap<ClassKey, Vec<usize>>,
    children: FxHashMap<Instance, Arc<OnceLock<Vec<Event>>>>,
    spans: FxHashMap<Instance, Spans>,
    last: Option<Rendered>,
}

struct Raw {
    h: PlacementHazard,
    origin: HazardOrigin,
    row: usize,
    class: Option<usize>,
    completed: Option<PlacementHazard>,
    last: Option<(records::Window, PlacementHazardVariant)>,
}

impl Data {
    fn intern(&mut self, retry: bool, h: PlacementHazard, origin: HazardOrigin) -> usize {
        let command = origin == HazardOrigin::NONE;
        let bucket = if command {
            self.commands.entry((retry, h.rule, h.chain_opener.clone())).or_default()
        } else {
            self.by_origin.entry((retry, origin, h.rule)).or_default()
        };
        let mut row = None;
        for &id in bucket.iter() {
            let old = &self.raw[id];
            if same_record(&old.h, &h) {
                return id;
            }
            // A command-wide precheck with no witness reports the cut's
            // location. Keep its distinct sites as explicit records of
            // the same row. A source finding keeps its own raising site.
            if (origin == HazardOrigin::NONE || old.h.raising_site == h.raising_site)
                && old.h.chain_opener == h.chain_opener
                && old.h.reason == h.reason
                && old.h.include_operand == h.include_operand
                && old.h.arms == h.arms
            {
                row = Some(old.row);
            }
        }
        let id = self.raw.len();
        if !command || row.is_none() {
            bucket.push(id);
        }
        let row = row.unwrap_or_else(|| {
            self.rows.push(Row::default());
            self.rows.len() - 1
        });
        if command {
            let sites = self.rows[row].sites.get_or_insert_with(Box::default);
            let entries = at_site(sites, &h);
            if let Some(&old) = entries.raw.iter().find(|&&j| same_record(&self.raw[j].h, &h)) {
                return old;
            }
            entries.raw.push(id);
        }
        self.raw.push(Raw { h, origin, row, class: None, completed: None, last: None });
        id
    }

    fn class(&mut self, id: usize, cut: &records::Cut<'_>) -> usize {
        let r = &self.raw[id];
        if let Some(class) = r.class {
            return class;
        }
        let key = (r.h.rule, r.h.chain_opener.clone(), cut.dedup_key(&r.origin));
        let bucket = self.classes.entry(key).or_default();
        let class = bucket
            .iter()
            .copied()
            .find(|&other| same_hazard_payload(&r.h, &self.raw[other].h))
            .unwrap_or_else(|| {
                bucket.push(id);
                id
            });
        self.raw[id].class = Some(class);
        class
    }
}

// A child stores its own events only. Replay descends into each entered
// instance at most once per walk, even when the same child is reachable
// from a prefix and from the includer path.
#[derive(Clone, Copy)]
enum Event {
    Leaf(usize),
    Child(Loc),
}

struct Tail {
    ids: Vec<usize>,
    refusal: Option<PlacementReason>,
    unknown: Option<A5UnknownContributor>,
    result: Result<(), (PlacementReason, super::HazardCause)>,
}

struct Block {
    tail: OnceLock<Tail>,
    ids: Vec<usize>,
    visited: FxHashSet<Loc>,
    refusal: Option<PlacementReason>,
    unknown: Option<A5UnknownContributor>,
}

struct Spans {
    boundaries: Vec<Loc>,
    // Keep just the last prefix, not a quadratic family of growing lists.
    last: Option<(usize, Arc<Block>)>,
}

impl Spans {
    fn new(inst: &InstanceScan) -> Self {
        // Every test of 'at' in the ordinary/unterminated merge and Step A/B
        // is a strict comparison with one of these three positions.
        let mut boundaries = Vec::new();
        for h in inst.hazards.iter().chain(&inst.unterminated) {
            boundaries.push(h.at);
            boundaries.extend(h.cancelled_after);
            boundaries.extend(h.cancelled_after_a5.as_ref().map(|(at, _)| *at));
        }
        boundaries.sort_unstable();
        boundaries.dedup();
        Self { boundaries, last: None }
    }
}

#[derive(Default)]
struct Input {
    ids: Vec<usize>,
    prefix: Option<(usize, Arc<Block>)>,
    tail_at: Option<usize>,
}

impl Input {
    fn matches(&self, other: &Self) -> bool {
        self.ids == other.ids
            && self.tail_at == other.tail_at
            && match (&self.prefix, &other.prefix) {
                (Some((i, a)), Some((j, b))) => i == j && Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }

    fn ordered(&self) -> impl Iterator<Item = usize> + '_ {
        let (pos, middle) =
            self.prefix.as_ref().map_or((0, &[][..]), |(i, b)| (*i, b.ids.as_slice()));
        let (end, tail) = self.tail_at.map_or((self.ids.len(), &[][..]), |end| {
            let block = &self.prefix.as_ref().unwrap().1;
            (end, block.tail.get().unwrap().ids.as_slice())
        });
        self.ids[..pos]
            .iter()
            .chain(middle)
            .chain(&self.ids[pos..end])
            .chain(tail)
            .chain(&self.ids[end..])
            .copied()
    }
}

struct Rendered {
    input: Input,
    window: records::Window,
    ranges: Vec<PlacementHazardRange>,
}

pub(super) struct Collector {
    table: Arc<Table>,
    retry: bool,
    input: Input,
    capture: Option<Vec<Event>>,
}

impl Collector {
    fn new(table: Arc<Table>, retry: bool) -> Self {
        Self { table, retry, input: Input::default(), capture: None }
    }

    pub(super) fn retry(self) -> Self {
        Self::new(self.table, true)
    }

    pub(super) fn push(&mut self, h: PlacementHazard, o: HazardOrigin) {
        let id = self.table.data().intern(self.retry, h, o);
        if let Some(events) = &mut self.capture {
            events.push(Event::Leaf(id));
        } else {
            self.input.ids.push(id);
        }
    }

    pub(super) fn is_primary(&self) -> bool {
        self.input.prefix.is_none()
    }

    pub(super) fn len(&self) -> usize {
        self.input.ids.len()
    }

    pub(super) fn blocking(&self, start: usize) -> Option<PlacementReason> {
        let data = self.table.data();
        self.input.ids[start..]
            .iter()
            .map(|&id| &data.raw[id].h)
            .find(|h| h.waived_by.is_empty())
            .map(|h| h.reason)
    }

    pub(super) fn insert(&mut self, pos: usize, h: PlacementHazard, o: HazardOrigin) {
        let id = self.table.data().intern(self.retry, h, o);
        self.input.ids.insert(pos, id);
    }
}

pub(super) fn expand(
    sink: &mut HazardSink<'_>,
    cs: &ConfigScopeIndex,
    base: Loc,
    options: &PlacementOptions,
) {
    let batch = sink.batch.as_mut().expect("collecting row ids");
    if let Some(events) = &mut batch.capture {
        events.push(Event::Child(base));
        return;
    }
    if batch.input.prefix.as_ref().is_some_and(|(_, b)| b.visited.contains(&base))
        || !sink.visited_children.insert(base)
    {
        return;
    }
    let table = Arc::clone(&batch.table);
    let retry = batch.retry;
    let slot = Arc::clone(table.data().children.entry((retry, base)).or_default());
    let events = slot.get_or_init(|| {
        let mut child = HazardSink::new(sink.sm, sink.pp);
        let mut capture = Collector::new(Arc::clone(&table), retry);
        capture.capture = Some(Vec::new());
        child.batch = Some(capture);
        if let Some(inst) = expandable_child(cs, base) {
            expand_child_body(&mut child, cs, inst, options);
        }
        child.batch.unwrap().capture.unwrap()
    });
    for &event in events {
        #[cfg(test)]
        steps::count(steps::Step::Replay);
        match event {
            Event::Child(b) => expand(sink, cs, b, options),
            Event::Leaf(id) => {
                if sink.first_unknown_a5.is_none() {
                    sink.note_unknown(&table.data().raw[id].h);
                }
                sink.batch.as_mut().unwrap().input.ids.push(id);
            }
        }
    }
}

/// Cache only the primary R1–R3 span. It has no floor, no exemptions and
/// no previously visited children. Paste receipts and R4 still run at the
/// actual cut. A8 takes no evidence from this walk, only its diagnostics.
pub(super) fn primary(
    sink: &mut HazardSink<'_>,
    cs: &ConfigScopeIndex,
    inst: &InstanceScan,
    base: Loc,
    at: Loc,
    options: &PlacementOptions,
) {
    let batch = sink.batch.as_mut().unwrap();
    let table = Arc::clone(&batch.table);
    let key = (batch.retry, base);
    let (point, cached) = {
        let mut data = table.data();
        let spans = data.spans.entry(key).or_insert_with(|| Spans::new(inst));
        let point = spans.boundaries.partition_point(|&p| p < at);
        (point, spans.last.as_ref().filter(|(p, _)| *p == point).map(|(_, b)| Arc::clone(b)))
    };
    let block = cached.unwrap_or_else(|| {
        let mut part = HazardSink::new(sink.sm, sink.pp);
        part.batch = Some(Collector::new(Arc::clone(&table), batch.retry));
        super::collect_span(&mut part, cs, inst, base, at, &[], options);
        let block = Arc::new(Block {
            tail: OnceLock::new(),
            ids: part.batch.unwrap().input.ids,
            visited: part.visited_children,
            refusal: part.first_refusal,
            unknown: part.first_unknown_a5,
        });
        table.data().spans.get_mut(&key).unwrap().last = Some((point, Arc::clone(&block)));
        block
    });
    sink.first_refusal = sink.first_refusal.or(block.refusal);
    if sink.first_unknown_a5.is_none() {
        sink.first_unknown_a5.clone_from(&block.unknown);
    }
    batch.input.prefix = Some((batch.len(), block));
}

/// Rule E, the includer walk and command-line prefixes depend on the
/// cut's instance, not its offset. Preserve the primary block's visited set
/// when replaying children. Neither gap walk expands an entered child.
pub(super) fn tail(
    sink: &mut HazardSink<'_>,
    ast: &Ast,
    index: &PlacementIndex,
    cs: &ConfigScopeIndex,
    base: Loc,
    options: &PlacementOptions,
) -> Result<(), (PlacementReason, super::HazardCause)> {
    let batch = sink.batch.as_mut().unwrap();
    let block = &batch.input.prefix.as_ref().unwrap().1;
    let tail = block.tail.get_or_init(|| {
        let mut part = HazardSink::new(sink.sm, sink.pp);
        let mut collector = Collector::new(Arc::clone(&batch.table), batch.retry);
        collector.input.prefix = Some((0, Arc::clone(block)));
        part.batch = Some(collector);
        let result = super::collect_tail(
            ast,
            sink.sm,
            sink.pp,
            index,
            cs,
            base,
            options,
            Some(&mut part),
            &mut super::Step7Evidence::default(),
        );
        Tail {
            ids: part.batch.unwrap().input.ids,
            refusal: part.first_refusal,
            unknown: part.first_unknown_a5,
            result,
        }
    });
    sink.first_refusal = sink.first_refusal.or(tail.refusal);
    if sink.first_unknown_a5.is_none() {
        sink.first_unknown_a5.clone_from(&tail.unknown);
    }
    batch.input.tail_at = Some(batch.len());
    tail.result
}

impl Data {
    #[allow(clippy::too_many_arguments)]
    fn render(
        &mut self,
        input: Input,
        ast: &Ast,
        sm: &SourceManager,
        pp: &PpRecord,
        index: &PlacementIndex,
        cs: &ConfigScopeIndex,
        base: Loc,
        at: Loc,
    ) -> Vec<PlacementHazardRange> {
        if let Some(last) = &self.last
            && last.window.contains(base, at)
            && last.input.matches(&input)
        {
            #[cfg(test)]
            steps::count(steps::Step::Reuse);
            return last.ranges.clone();
        }
        let mut cut = records::Cut::new(sm, pp, index, cs, base, at);
        let mut window = records::Window::new(base);
        let mut ranges = Vec::new();
        let mut seen = FxHashSet::default();
        for id in input.ordered() {
            #[cfg(test)]
            steps::count(steps::Step::Visit);
            if !seen.insert(self.class(id, &cut)) {
                continue;
            }
            let r = &mut self.raw[id];
            let (bounds, variant) = if let Some(hit) = r.last.filter(|(w, _)| w.contains(base, at))
            {
                hit
            } else {
                let mut h = r
                    .completed
                    .get_or_insert_with(|| {
                        let mut h = r.h.clone();
                        provenance::complete_report(
                            ast,
                            sm,
                            pp,
                            std::slice::from_mut(&mut h),
                            Some(&[r.origin.witness.map(|(c, _)| c)]),
                        );
                        h
                    })
                    .clone();
                let bounds = cut.observe_one(&mut h, r.origin, base);
                let variant = self.rows[r.row].intern(h);
                r.last = Some((bounds, variant));
                (bounds, variant)
            };
            window.intersect(bounds);
            append(&mut ranges, r.row, variant);
        }
        self.last = Some(Rendered { input, window, ranges: ranges.clone() });
        ranges
    }
}

/// TU-wide placement hazards, returned as ranges of a shared finding table.
/// An admitted observed-unit cut shares its table with other such queries
/// on the same finished unit with equal options, including session queries.
/// Fleet queries and refusals have detached tables. See [`PlacementHazardCut`].
#[must_use]
pub fn placement_hazard_cut(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    file: FileId,
    offset: u32,
    options: &PlacementOptions,
) -> PlacementHazardCut {
    let detached =
        || PlacementHazardCut::detached(placement_hazards(ast, sm, pp, file, offset, options));
    if options.scope != ScopeClaim::ObservedUnit {
        return detached();
    }
    let Ok((placement, base, at, gap)) = placement_admissible_lexical(ast, sm, pp, file, offset)
    else {
        return detached();
    };
    let Some(index) =
        ast.placement_index(sm, std::ptr::from_ref(pp).addr(), || source_instances(sm, pp))
    else {
        return detached();
    };
    let Ok(observed) =
        unit_scope::observe(ast, sm, pp, index, file, offset, base, placement.opening, ast.tu)
    else {
        return detached();
    };
    let verdict = observed_evidence(placement, observed);
    let table = a7::tables(index).get(options);
    let mut sink = HazardSink::new(sm, pp);
    sink.batch = Some(Collector::new(Arc::clone(&table), false));
    super::walk_report(ast, sm, pp, index, placement, gap, base, at, None, &[], options, &mut sink);
    let paste = !matches!(options.a7, A7PasteProductPolicy::Off);
    let cs = a7::scope(ast, sm, pp, index, paste, false);
    let input = sink.batch.unwrap().input;
    let ranges = table.data().render(input, ast, sm, pp, index, cs, base, at);
    PlacementHazardCut {
        verdict: Ok(verdict),
        has_blocking: false,
        first_unknown_a5: sink.first_unknown_a5,
        ranges,
        table,
    }
}
