//! Index written spans in source order for qualifier certification.

use std::cmp::Reverse;

use kiln_ast::decl_order::{token_cmp, tu_cmp};
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::ns_lookup::record_view_steps;
use kiln_source::{Loc, SourceManager, Span};

/// Most spans lie in one file instance. An inclusion can split a
/// declarator, so use TU order for spans crossing instance boundaries.
///
/// Same-file spans are stored sorted by `(span.lo ASC, span.hi DESC)` and
/// augmented with an implicit 1-indexed max-`hi` binary segment tree so
/// stabbing queries [`Self::at`] run in `O((k + 1) log N)` even when an outer
/// span (such as a `namespace` or class opening) covers the whole file, and
/// batch innermost-owner queries [`Self::visit_innermost_sorted`] run in one
/// linear `O(N + Q)` sweep (WP-4784).
pub(super) struct Positions<T> {
    rows: Vec<(Span, T)>,
    tree: Vec<Loc>,
    tree_base: usize,
    split: Vec<(Span, T)>,
}

impl<T: Copy> Positions<T> {
    pub(super) fn empty() -> Self {
        Self { rows: Vec::new(), tree: Vec::new(), tree_base: 0, split: Vec::new() }
    }

    pub(super) fn new(sm: &SourceManager, spans: impl IntoIterator<Item = (Span, T)>) -> Self {
        let mut rows = Vec::new();
        let mut split = Vec::new();
        let mut scanned = 0usize;
        for (span, data) in spans {
            scanned += 1;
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
        record_view_steps(scanned);
        rows.sort_unstable_by_key(|(span, _)| (span.lo, Reverse(span.hi)));
        let (tree, tree_base) = if rows.is_empty() {
            (Vec::new(), 0)
        } else {
            let base = rows.len().next_power_of_two();
            let mut tree = vec![Loc::INVALID; base * 2];
            for (i, (span, _)) in rows.iter().enumerate() {
                tree[base + i] = span.hi;
            }
            for i in (1..base).rev() {
                tree[i] = tree[2 * i].max(tree[2 * i + 1]);
            }
            (tree, base)
        };
        Self { rows, tree, tree_base, split }
    }

    pub(super) fn at<'a>(&'a self, sm: &'a SourceManager, at: Loc) -> PositionsAt<'a, T> {
        let end = self.rows.partition_point(|(span, _)| span.lo <= at);
        let mut stack = [(0usize, 0usize, 0usize); 65];
        let mut stack_len = 0usize;
        if end > 0 && self.tree_base > 0 && at < self.tree[1] {
            stack[0] = (1, 0, self.tree_base);
            stack_len = 1;
        }
        PositionsAt { positions: self, sm, at, end, stack, stack_len, split_idx: 0 }
    }

    /// For each `(at, query)` in `queries` (which must be sorted by `at`
    /// ascending), invokes `f` with the innermost span containing `at` under
    /// `tu_cmp(sm, b.lo, a.lo).then_with(|| tu_cmp(sm, a.hi, b.hi))`.
    ///
    /// Runs in `O(rows.len() + queries.len())` when `split` is empty: because
    /// `rows` is sorted by `(lo ASC, hi DESC)`, any span that beats the top of
    /// `active` is pushed after it, and any span popped at an earlier `at' <= at`
    /// has `hi <= at' <= at` and cannot contain `at`.
    pub(super) fn visit_innermost_sorted<Q>(
        &self,
        sm: &SourceManager,
        queries: &[(Loc, Q)],
        mut f: impl FnMut(Loc, &Q, T),
    ) {
        let mut active: Vec<(Span, T)> = Vec::new();
        let mut next = 0usize;
        for (at, query) in queries {
            let at = *at;
            record_view_steps(1);
            while next < self.rows.len() && self.rows[next].0.lo <= at {
                record_view_steps(1);
                if at < self.rows[next].0.hi {
                    active.push(self.rows[next]);
                }
                next += 1;
            }
            while active.last().is_some_and(|&(span, _)| span.hi <= at) {
                record_view_steps(1);
                active.pop();
            }
            let mut best = active.last().copied();
            for &(span, data) in &self.split {
                record_view_steps(1);
                if !contains(sm, span, at) {
                    continue;
                }
                best = match best {
                    None => Some((span, data)),
                    Some((cur_span, cur_data)) => {
                        let cmp = tu_cmp(sm, cur_span.lo, span.lo)
                            .then_with(|| tu_cmp(sm, span.hi, cur_span.hi));
                        if cmp.is_lt() { Some((span, data)) } else { Some((cur_span, cur_data)) }
                    }
                };
            }
            if let Some((_, data)) = best {
                f(at, query, data);
            }
        }
    }
}

pub(super) struct PositionsAt<'a, T> {
    positions: &'a Positions<T>,
    sm: &'a SourceManager,
    at: Loc,
    end: usize,
    /// Explicit DFS stack of `(node, range_lo, range_hi)` over `[0, tree_base)`.
    /// At most one sibling per binary-tree level is queued, so depth never
    /// exceeds `usize::BITS + 1 = 65`.
    stack: [(usize, usize, usize); 65],
    stack_len: usize,
    split_idx: usize,
}

impl<T: Copy> Iterator for PositionsAt<'_, T> {
    type Item = (Span, T);

    fn next(&mut self) -> Option<Self::Item> {
        while self.stack_len > 0 {
            self.stack_len -= 1;
            let (node, lo, hi) = self.stack[self.stack_len];
            record_view_steps(1);
            if lo >= self.end || self.positions.tree[node] <= self.at {
                continue;
            }
            if hi - lo == 1 {
                return Some(self.positions.rows[lo]);
            }
            let mid = lo + (hi - lo) / 2;
            let left = node * 2;
            // Push left before right so right (higher `lo`) is popped first,
            // preserving reverse index order.
            if lo < self.end && self.at < self.positions.tree[left] {
                self.stack[self.stack_len] = (left, lo, mid);
                self.stack_len += 1;
            }
            let right = left + 1;
            if mid < self.end && self.at < self.positions.tree[right] {
                self.stack[self.stack_len] = (right, mid, hi);
                self.stack_len += 1;
            }
        }
        while self.split_idx < self.positions.split.len() {
            let item = self.positions.split[self.split_idx];
            self.split_idx += 1;
            record_view_steps(1);
            if contains(self.sm, item.0, self.at) {
                return Some(item);
            }
        }
        None
    }
}

/// Whether `a` comes before `b`: in token expansion order when both were
/// received from one macro expansion (KM-3), else in TU order.
pub(super) fn token_before(sm: &SourceManager, a: Loc, b: Loc) -> bool {
    if !a.is_file() && !b.is_file() && sm.expansion_loc(a) == sm.expansion_loc(b) {
        token_cmp(sm, a, b).is_lt()
    } else {
        is_before_in_tu(sm, a, b)
    }
}

/// [`contains`] in [`token_before`] order.
pub(super) fn token_contains(sm: &SourceManager, span: Span, at: Loc) -> bool {
    (span.lo == at || token_before(sm, span.lo, at)) && token_before(sm, at, span.hi)
}

pub(super) fn contains(sm: &SourceManager, span: Span, at: Loc) -> bool {
    (sm.expansion_loc(span.lo) == at || is_before_in_tu(sm, span.lo, at))
        && is_before_in_tu(sm, at, span.hi)
}

#[cfg(test)]
mod tests {
    use kiln_ast::ns_lookup::view_steps;

    use super::*;

    fn test_sm(len: usize) -> (SourceManager, Loc) {
        let sm = SourceManager::new();
        let file = sm.add_virtual("positions_test.cpp", "a".repeat(len)).unwrap();
        let base = sm.loc(file, 0);
        (sm, base)
    }

    #[test]
    fn segment_tree_matches_brute_force_with_outer_span() {
        let (sm, base) = test_sm(40_000);
        let span = |lo: u32, hi: u32| Span::new(base.with_offset(lo), base.with_offset(hi));
        let mut raw: Vec<(Span, u32)> = vec![
            (span(0, 39_000), 1),    // full-file enclosing namespace
            (span(10, 5_000), 2),    // outer class
            (span(10, 2_000), 3),    // equal-lo narrower span
            (span(100, 500), 4),     // partially crossing span A
            (span(300, 700), 5),     // partially crossing span B
            (span(5_000, 5_001), 6), // 1-byte span at boundary
        ];
        for i in 0..300u32 {
            let lo = 1_000 + i * 20;
            raw.push((span(lo, lo + 10), 100 + i));
        }
        let pos = Positions::new(&sm, raw.iter().copied());

        let mut queries: Vec<(Loc, usize)> = Vec::new();
        for offset in [
            0, 9, 10, 50, 99, 100, 299, 300, 499, 500, 699, 700, 1000, 1005, 1010, 4999, 5000,
            5001, 38999, 39000,
        ] {
            let at = base.with_offset(offset);
            let mut got: Vec<u32> = pos.at(&sm, at).map(|(_, id)| id).collect();
            let mut want: Vec<u32> =
                raw.iter().filter(|&&(s, _)| s.lo <= at && at < s.hi).map(|&(_, id)| id).collect();
            got.sort_unstable();
            want.sort_unstable();
            assert_eq!(got, want, "Positions::at mismatch at offset {offset}");
            queries.push((at, offset as usize));
        }
        queries.sort_unstable_by_key(|&(at, _)| at);

        let mut sweep_results: Vec<(usize, u32)> = Vec::new();
        pos.visit_innermost_sorted(&sm, &queries, |_, &offset, id| {
            sweep_results.push((offset, id));
        });
        let expected: Vec<(usize, u32)> = queries
            .iter()
            .filter_map(|&(at, offset)| {
                pos.at(&sm, at)
                    .min_by(|(a, _), (b, _)| {
                        tu_cmp(&sm, b.lo, a.lo).then_with(|| tu_cmp(&sm, a.hi, b.hi))
                    })
                    .map(|(_, id)| (offset, id))
            })
            .collect();
        assert_eq!(sweep_results, expected);
    }

    #[test]
    fn stabbing_query_scales_logarithmically_under_enclosing_span() {
        let measure = |n: u32| -> u64 {
            let (sm, base) = test_sm((n as usize + 10) * 16);
            let span = |lo: u32, hi: u32| Span::new(base.with_offset(lo), base.with_offset(hi));
            let mut raw = Vec::with_capacity(n as usize + 1);
            raw.push((span(0, (n + 5) * 16), 0u32));
            for i in 0..n {
                raw.push((span(16 + i * 16, 16 + i * 16 + 8), i + 1));
            }
            let pos = Positions::new(&sm, raw);
            let _ = view_steps();
            let at = base.with_offset(16 + (n - 1) * 16 + 4);
            let hits: Vec<u32> = pos.at(&sm, at).map(|(_, id)| id).collect();
            let steps = view_steps();
            assert_eq!(hits.len(), 2);
            assert!(hits.contains(&0) && hits.contains(&n));
            steps
        };
        let small_steps = measure(200);
        let large_steps = measure(3200);
        assert!(small_steps > 0, "expected view_steps to be charged");
        // 16x more intervals under an enclosing span must stay O(log N), not O(N).
        assert!(
            large_steps <= small_steps * 3,
            "Positions::at appears linear instead of logarithmic: \
             N=200 -> {small_steps}, N=3200 -> {large_steps}"
        );
    }
}
