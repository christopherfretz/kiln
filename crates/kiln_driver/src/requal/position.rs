//! Index written spans in source order for qualifier certification.

use std::cmp::Ordering;

use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::written_refs::{WrittenRefId, WrittenRefs};
use kiln_source::{Loc, SourceManager, Span};

/// Most spans lie in one file instance. An inclusion can split a
/// declarator, so use TU order for spans crossing instance boundaries.
pub(super) struct Positions<T> {
    rows: Vec<(Span, T)>,
    max_end: Vec<Loc>,
    split: Vec<(Span, T)>,
}

impl<T: Copy> Positions<T> {
    pub(super) fn new(sm: &SourceManager, spans: impl IntoIterator<Item = (Span, T)>) -> Self {
        let mut rows = Vec::new();
        let mut split = Vec::new();
        for (span, data) in spans {
            let span = Span::new(sm.expansion_loc(span.lo), sm.expansion_loc(span.hi));
            let Some((base, _)) = sm.entry_bounds(span.lo) else { continue };
            if sm.entry_bounds(span.hi).is_some_and(|(end_base, _)| end_base == base) {
                if span.lo < span.hi {
                    rows.push((span, data));
                }
            } else if is_before_in_tu(sm, span.lo, span.hi) {
                split.push((span, data));
            }
        }
        rows.sort_unstable_by_key(|(span, _)| span.lo);
        let mut end = Loc::INVALID;
        let max_end = rows
            .iter()
            .map(|(span, _)| {
                end = end.max(span.hi);
                end
            })
            .collect();
        Self { rows, max_end, split }
    }

    pub(super) fn at<'a>(
        &'a self,
        sm: &'a SourceManager,
        at: Loc,
    ) -> impl Iterator<Item = (Span, T)> + 'a {
        let end = self.rows.partition_point(|(span, _)| span.lo <= at);
        let start = self.max_end[..end].partition_point(|&hi| hi <= at);
        self.rows[start..end]
            .iter()
            .rev()
            .copied()
            .filter(move |(span, _)| at < span.hi)
            .chain(self.split.iter().copied().filter(move |(span, _)| contains(sm, *span, at)))
    }
}

pub(super) fn contains(sm: &SourceManager, span: Span, at: Loc) -> bool {
    (sm.expansion_loc(span.lo) == at || is_before_in_tu(sm, span.lo, at))
        && is_before_in_tu(sm, at, span.hi)
}

/// Written references sorted in exact translation-unit expansion order for
/// `O(log N + k)` span queries.
pub(super) struct WrittenRefPositions {
    rows: Vec<(Loc, WrittenRefId)>,
}

fn cmp_in_tu(sm: &SourceManager, a: Loc, b: Loc) -> Ordering {
    if a == b {
        return Ordering::Equal;
    }
    if let (Some((ba, _)), Some((bb, _))) = (sm.entry_bounds(a), sm.entry_bounds(b))
        && ba == bb
    {
        return a.cmp(&b);
    }
    if is_before_in_tu(sm, a, b) { Ordering::Less } else { Ordering::Greater }
}

impl WrittenRefPositions {
    pub(super) fn new(sm: &SourceManager, refs: &WrittenRefs) -> Self {
        let mut rows = Vec::with_capacity(refs.len());
        for (id, wref) in refs.iter() {
            let at = sm.expansion_loc(wref.range.lo);
            if at.is_file() {
                rows.push((at, id));
            }
        }
        rows.sort_by(|&(a, ai), &(b, bi)| cmp_in_tu(sm, a, b).then_with(|| ai.cmp(&bi)));
        Self { rows }
    }

    /// Returns `None` (fail closed) whenever either endpoint of `span` is a
    /// macro location, is not a file location, or does not bound a strictly
    /// non-empty interval in TU order (`lo < hi`), so callers never treat an
    /// un-boundable macro-expanded extent as having zero written references.
    pub(super) fn in_span(&self, sm: &SourceManager, span: Span) -> Option<&[(Loc, WrittenRefId)]> {
        if !span.lo.is_file() || !span.hi.is_file() || !cmp_in_tu(sm, span.lo, span.hi).is_lt() {
            return None;
        }
        let start = self.rows.partition_point(|&(at, _)| cmp_in_tu(sm, at, span.lo).is_lt());
        let end = start
            + self.rows[start..].partition_point(|&(at, _)| cmp_in_tu(sm, at, span.hi).is_lt());
        Some(&self.rows[start..end])
    }
}
