//! Index written spans in source order for qualifier certification.

use kiln_ast::exact_map::is_before_in_tu;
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
