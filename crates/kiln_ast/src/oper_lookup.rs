//! The definition-context lookup sets of dependent operator expressions
//! (spec/ast.md §8.5, WP-2021; [temp.dep.candidate]/1,
//! [over.match.oper]/3.2).
//!
//! A unary, binary or compound-assignment operator expression with a
//! type-dependent operand, built in a template, keeps the non-member
//! operator functions the unqualified lookup of its operator name (and,
//! for a comparison, of its rewritten forms' names) found at the
//! definition. Its instantiation uses that set plus argument-dependent
//! lookup at the point of instantiation, never a new unqualified lookup.
//! The set lives here, in the `Ast`, so it survives the end of the
//! translation unit for tooling clients, and a snapshot or a module image
//! carries it with the expression.
//!
//! Sets are interned by content: one `<iostream>` template body holds
//! many `os << x` expressions whose sets of `operator<<` are equal, and
//! each is stored once.

use std::hash::{Hash, Hasher};

use kiln_source::fx::{FxHashMap, FxHasher};

use crate::ids::{DeclId, ExprId, StmtId};
use crate::mem::{MemReport, MemRow};
use crate::slot::{AlreadySet, ColdMap};

/// One non-member operator function a definition's lookup found.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
pub struct OperCandidate {
    /// The function or function template.
    pub decl: DeclId,
    /// What lookup found: the `UsingShadow` that names `decl` (`using
    /// N::operator+;`), else `decl`.
    pub found: DeclId,
}

/// An interned candidate set (an index into [`OperLookups`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
pub struct OperSetId(u32);

/// Where an interned set's candidates are in the table's candidate
/// array ([`OperLookups::span`]): `len` candidates from index `start`,
/// in lookup order. [`OperLookups::candidates`] returns the slice; a
/// client that keeps sets by position (an index of its own, a copy of
/// the array) reads the span.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
pub struct SetSpan {
    /// The index of the set's first candidate.
    pub start: u32,
    /// The number of candidates (0 for a set whose lookup found none).
    pub len: u32,
}

/// The definition-context operator lookup sets, by dependent operator
/// expression (spec/ast.md §8.5). Insert-only.
#[derive(Debug, kiln_snap::Snap)]
pub struct OperLookups {
    /// The set of each dependent operator expression that has one.
    by_expr: ColdMap<ExprId, OperSetId>,
    /// The set of each dependent range-for statement (`!=`, `==`, `++`, `*`
    /// visible at the template definition; [temp.dep.candidate]) and each
    /// coroutine template body statement (`operator co_await` visible at the
    /// template definition for implicit `initial_suspend`/`final_suspend`,
    /// WP-3888).
    by_stmt: ColdMap<StmtId, OperSetId>,
    /// The interned sets.
    sets: Vec<SetSpan>,
    /// Their candidates, back to back.
    cands: Vec<OperCandidate>,
    /// The content hash of each set (the first set of a hash; another set
    /// of the same hash is stored again): rebuilt after a snapshot is
    /// read, by [`Self::catch_up`].
    #[snap(skip)]
    index: FxHashMap<u64, OperSetId>,
    /// How many of `sets` `index` covers.
    #[snap(skip)]
    indexed: u32,
}

impl Default for OperLookups {
    fn default() -> Self {
        Self {
            by_expr: ColdMap::new("oper_lookup"),
            by_stmt: ColdMap::new("oper_lookup_stmt"),
            sets: Vec::new(),
            cands: Vec::new(),
            index: FxHashMap::default(),
            indexed: 0,
        }
    }
}

fn content_hash(cands: &[OperCandidate]) -> u64 {
    let mut h = FxHasher::default();
    cands.hash(&mut h);
    h.finish()
}

impl OperLookups {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Removes the operator-lookup entry for rolled-back expression `e`
    /// (WP-5207).
    pub(crate) fn remove_expr(&mut self, e: ExprId) {
        if !self.by_expr.is_empty() {
            let _ = self.by_expr.remove(e);
        }
    }

    /// Asserts no entry holds a rolled-back [`ExprId`] above `limit` (WP-5207).
    #[cfg(debug_assertions)]
    pub(crate) fn assert_no_dangling_expr_ids(&self, limit: u32) {
        let Self { by_expr, by_stmt: _, sets: _, cands: _, index: _, indexed: _ } = self;
        for (e, _) in by_expr.iter() {
            assert!(
                e.index() <= limit,
                "dangling ExprId {e:?} > {limit} in OperLookups::by_expr after rollback"
            );
        }
    }

    /// The interned set equal to `cands` (in order), added if new.
    pub fn intern(&mut self, cands: &[OperCandidate]) -> OperSetId {
        self.catch_up();
        let h = content_hash(cands);
        if let Some(&id) = self.index.get(&h)
            && self.candidates(id) == cands
        {
            return id;
        }
        let id = OperSetId(u32::try_from(self.sets.len()).expect("operator lookup sets exhausted"));
        let start = u32::try_from(self.cands.len()).expect("operator lookup sets exhausted");
        let len = u32::try_from(cands.len()).expect("operator lookup set too large");
        self.cands.extend_from_slice(cands);
        self.sets.push(SetSpan { start, len });
        self.index.entry(h).or_insert(id);
        self.indexed = self.sets.len() as u32;
        id
    }

    /// Indexes the sets a snapshot brought in, so equal content interns to
    /// them.
    fn catch_up(&mut self) {
        while (self.indexed as usize) < self.sets.len() {
            let id = OperSetId(self.indexed);
            let h = content_hash(self.candidates(id));
            self.index.entry(h).or_insert(id);
            self.indexed += 1;
        }
    }

    /// Records `set` as the definition-context set of the dependent
    /// operator expression `e`. Write-once.
    pub fn set(&mut self, e: ExprId, set: OperSetId) -> Result<(), AlreadySet> {
        debug_assert!((set.0 as usize) < self.sets.len(), "invariant: an interned set");
        self.by_expr.insert(e, set)
    }

    /// The set of `e`, if one was recorded.
    pub fn set_of(&self, e: ExprId) -> Option<OperSetId> {
        self.by_expr.get(e).copied()
    }

    /// Records `set` as the definition-context set of the dependent
    /// range-for statement `s`. Write-once.
    pub fn set_stmt(&mut self, s: StmtId, set: OperSetId) -> Result<(), AlreadySet> {
        debug_assert!((set.0 as usize) < self.sets.len(), "invariant: an interned set");
        self.by_stmt.insert(s, set)
    }

    /// The set of dependent range-for statement `s`, if one was recorded.
    pub fn set_of_stmt(&self, s: StmtId) -> Option<OperSetId> {
        self.by_stmt.get(s).copied()
    }

    /// Where the candidates of the interned set `id` are ([`SetSpan`]).
    pub fn span(&self, id: OperSetId) -> SetSpan {
        self.sets[id.0 as usize]
    }

    /// The candidates of the interned set `id`, in lookup order.
    pub fn candidates(&self, id: OperSetId) -> &[OperCandidate] {
        let s = self.sets[id.0 as usize];
        &self.cands[s.start as usize..(s.start + s.len) as usize]
    }

    /// The candidates recorded for `e` ([`Self::set_of`]).
    pub fn of(&self, e: ExprId) -> Option<&[OperCandidate]> {
        self.set_of(e).map(|id| self.candidates(id))
    }

    /// The candidates recorded for dependent range-for statement `s` ([`Self::set_of_stmt`]).
    pub fn of_stmt(&self, s: StmtId) -> Option<&[OperCandidate]> {
        self.set_of_stmt(s).map(|id| self.candidates(id))
    }

    /// The number of expressions with a set.
    pub fn len(&self) -> usize {
        self.by_expr.len()
    }

    /// True if no expression has a set.
    pub fn is_empty(&self) -> bool {
        self.by_expr.is_empty()
    }

    /// The number of distinct interned sets.
    pub fn set_count(&self) -> usize {
        self.sets.len()
    }

    /// The memory rows (spec/ast.md §2.3).
    pub fn mem_rows(&self, r: &mut MemReport) {
        r.push(self.by_expr.mem_row().prefixed("templ"));
        r.push(self.by_stmt.mem_row().prefixed("templ"));
        r.push(MemRow::of_vec("templ.oper_sets", &self.sets));
        r.push(MemRow::of_vec("templ.oper_cands", &self.cands));
        r.push(MemRow::of_map("templ.oper_index", &self.index));
    }
}

impl crate::Ast {
    /// The non-member operator functions the unqualified lookup at the
    /// template's definition found for the dependent operator expression
    /// `e` (§8.5): `None` when none was recorded (a non-dependent
    /// expression, an operator without non-member candidates such as
    /// `=`, or an expression that is not an operator). An empty slice is a
    /// lookup that found nothing; the instantiation then has
    /// argument-dependent lookup only.
    pub fn dependent_oper_candidates(&self, e: ExprId) -> Option<&[OperCandidate]> {
        self.templates.oper_lookups.of(e)
    }

    /// The non-member operator functions (`!=`, `==`, `++`, `*`) the
    /// unqualified lookup at the template's definition found for dependent
    /// range-for statement `s` ([temp.dep.candidate], §18.15.2): `None` when
    /// none was recorded (a non-dependent range-for or another statement).
    pub fn dependent_stmt_oper_candidates(&self, s: StmtId) -> Option<&[OperCandidate]> {
        self.templates.oper_lookups.of_stmt(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(d: u32, f: u32) -> OperCandidate {
        OperCandidate { decl: DeclId::new(d), found: DeclId::new(f) }
    }

    #[test]
    fn equal_sets_are_stored_once() {
        let mut table = OperLookups::new();
        let first = table.intern(&[c(1, 1), c(2, 3)]);
        let again = table.intern(&[c(1, 1), c(2, 3)]);
        let empty = table.intern(&[]);
        let reordered = table.intern(&[c(2, 3), c(1, 1)]);
        assert_eq!(first, again);
        assert_ne!(first, reordered);
        assert_eq!(table.set_count(), 3);
        assert!(table.candidates(empty).is_empty());
        table.set(ExprId::new(5), first).expect("fresh");
        table.set(ExprId::new(6), empty).expect("fresh");
        assert!(table.set(ExprId::new(5), reordered).is_err(), "write-once");
        assert_eq!(table.of(ExprId::new(5)), Some(&[c(1, 1), c(2, 3)][..]));
        assert_eq!(table.of(ExprId::new(6)), Some(&[][..]));
        assert_eq!(table.of(ExprId::new(7)), None);
    }

    #[test]
    fn spans_locate_the_candidates() {
        let mut t = OperLookups::new();
        let a = t.intern(&[c(1, 1), c(2, 3)]);
        let empty = t.intern(&[]);
        let b = t.intern(&[c(4, 4)]);
        assert_eq!(t.span(a), SetSpan { start: 0, len: 2 });
        assert_eq!(t.span(empty), SetSpan { start: 2, len: 0 });
        assert_eq!(t.span(b), SetSpan { start: 2, len: 1 });
        let SetSpan { start, len } = t.span(b);
        assert_eq!(t.candidates(b), &t.cands[start as usize..(start + len) as usize]);
    }

    #[test]
    fn index_is_rebuilt_after_a_snapshot() {
        let mut t = OperLookups::new();
        let a = t.intern(&[c(4, 4)]);
        // What a snapshot read leaves: the sets, no index.
        t.index.clear();
        t.indexed = 0;
        assert_eq!(t.intern(&[c(4, 4)]), a);
        assert_eq!(t.set_count(), 1);
    }
}
