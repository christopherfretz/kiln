//! Which live row holds what is written inside another definition.
//!
//! A closure, a local class and a local enumeration have no row. What the
//! rows wrote of them is recorded where it is written
//! ([`Walker::first_definition`](super::stream::Walker)), and what they name
//! where a key is made ([`super::names`]). Where a definition was expected
//! to be written ([`holder`]) makes rows live and proves nothing.

use kiln_abi::emission::Emit;
use kiln_ast::decl::DeclKind as K;
use kiln_ast::{Ast, DeclId};
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::local::holder;
use super::names::sorted;
use super::stream::fact;
use super::{Row, RowKind, RowReferences, RowState, UnitOutcome};

/// What the live rows of a unit recorded.
#[derive(Debug, Default)]
pub(super) struct Cover {
    rows: Vec<Written>,
}

/// One row the walk wrote, with a digest or not.
#[derive(Debug)]
pub(super) struct Written {
    pub(super) decl: DeclId,
    pub(super) kind: RowKind,
    pub(super) key: Option<u128>,
    /// The rows it refers to.
    pub(super) refs: Vec<DeclId>,
    /// The block-scope definitions in its stream.
    pub(super) defined: Box<[DeclId]>,
    /// The local types that its key or its stream names and its stream does
    /// not define.
    pub(super) named: Box<[DeclId]>,
}

impl Cover {
    pub(super) fn rows(&self) -> &[Written] {
        &self.rows
    }

    pub(super) fn add(&mut self, row: Written) {
        self.rows.push(row);
    }

    /// Holds the rows of `out` against what was recorded.
    ///
    /// Every member in `forced`, which the unit emits without a use, must be
    /// in the stream of a live row that has a digest. And a live row with a
    /// digest that names a local type depends on the rows that hold the
    /// definition of the type: they join its references. A row that loses its
    /// digest here holds nothing any more, so both are asked again until no
    /// row does.
    pub(super) fn reconcile(&mut self, emit: Emit<'_>, forced: &[DeclId], out: &mut UnitOutcome) {
        let mut missing = Vec::new();
        loop {
            let digests = digests(out);
            let mut lost = self.unheld(emit, forced, &digests, &mut missing);
            self.unheld_names(emit, &digests, &mut lost);
            if lost.is_empty() {
                break;
            }
            for r in out.rows.values_mut() {
                if let Some(&why) = lost.get(&r.decl) {
                    r.state = why;
                }
            }
        }
        // The live rows are first.
        let at = out.unkeyed.iter().take_while(|r| r.live).count();
        out.unkeyed.splice(at..at, missing);
    }

    /// Adds a live row to `missing` for every member in `forced` that no row
    /// in `digests` holds, unless the row expected to hold it is live and
    /// unknown itself. That row loses its digest, if it has one.
    fn unheld(
        &self,
        emit: Emit<'_>,
        forced: &[DeclId],
        digests: &FxHashSet<DeclId>,
        missing: &mut Vec<Row>,
    ) -> FxHashMap<DeclId, RowState> {
        let mut held = FxHashSet::default();
        let mut unknown = FxHashSet::default();
        for w in &self.rows {
            if digests.contains(&w.decl) {
                held.extend(w.defined.iter().copied());
            } else {
                unknown.insert(w.decl);
            }
        }
        let state = RowState::Unknown(fact("emitted block-scope definition held by no row"));
        let mut lost = FxHashMap::default();
        for &decl in forced.iter().filter(|d| !held.contains(d)) {
            let holder = holder(emit, decl);
            if holder.is_some_and(|h| unknown.contains(&h))
                || missing.iter().any(|r| r.decl == decl)
            {
                continue;
            }
            missing.push(Row { kind: kind(emit.ast(), decl), decl, live: true, state });
            lost.extend(holder.filter(|h| digests.contains(h)).map(|h| (h, state)));
        }
        lost
    }

    /// Gives every row in `digests` the rows that hold the definitions of
    /// the local types it names. If only an unknown row could hold one, that
    /// row is the reference. If none can, the row goes to `lost`. A type
    /// without a definition is no more than its key.
    fn unheld_names(
        &mut self,
        emit: Emit<'_>,
        digests: &FxHashSet<DeclId>,
        lost: &mut FxHashMap<DeclId, RowState>,
    ) {
        let mut wanted: FxHashMap<DeclId, Vec<DeclId>> = FxHashMap::default();
        for w in self.rows.iter().filter(|w| digests.contains(&w.decl)) {
            let types = w.named.iter().filter(|e| emit.ast().definition(**e).is_some());
            wanted.extend(types.map(|&e| (e, Vec::new())));
        }
        if wanted.is_empty() {
            return;
        }
        let mut unknown = FxHashSet::default();
        for w in &self.rows {
            if !digests.contains(&w.decl) {
                unknown.insert(w.decl);
                continue;
            }
            for d in &w.defined {
                if let Some(rows) = wanted.get_mut(d) {
                    rows.push(w.decl);
                }
            }
        }
        for w in self.rows.iter_mut().filter(|w| digests.contains(&w.decl)) {
            for e in &w.named {
                let Some(rows) = wanted.get(e) else { continue };
                if !rows.is_empty() {
                    w.refs.extend(rows);
                } else if let Some(h) = holder(emit, *e).filter(|h| unknown.contains(h)) {
                    w.refs.push(h);
                } else {
                    let why = fact("block-scope definition held by no row");
                    lost.entry(w.decl).or_insert(RowState::Unknown(why));
                }
            }
        }
    }

    /// The references of every row, in the order of the declarations.
    pub(super) fn references(self) -> Vec<RowReferences> {
        let rows = self.rows.into_iter();
        let mut all: Vec<_> =
            rows.map(|Written { decl, kind: _, key: _, refs, defined: _, named: _ }| {
                RowReferences { decl, references: sorted(refs) }
            })
            .collect();
        all.sort_unstable_by_key(|r| r.decl.index());
        all
    }
}

/// The live rows with a digest. Two rows of one key have none.
fn digests(out: &UnitOutcome) -> FxHashSet<DeclId> {
    let has = |r: &&Row| match r.state {
        RowState::Digest(_) => r.live,
        RowState::Unknown(_) | RowState::NotLive => false,
    };
    out.rows.values().filter(has).map(|r| r.decl).collect()
}

fn kind(ast: &Ast, d: DeclId) -> RowKind {
    if ast.decls.get(d).kind() == K::CXXRecord { RowKind::Class } else { RowKind::Function }
}
