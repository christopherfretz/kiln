//! Which live row holds what is written inside another definition.
//!
//! A closure, a local class and a local enumeration have no row. What the
//! rows wrote of them is recorded where it is written
//! ([`Walker::first_definition`](super::stream::Walker)); where it was
//! expected to be written ([`holder`]) makes rows live and proves nothing.

use kiln_ast::decl::DeclKind as K;
use kiln_ast::{Ast, DeclId};
use kiln_source::fx::FxHashSet;

use super::local::holder;
use super::stream::fact;
use super::{Row, RowKind, RowState, UnitOutcome};

/// What the live rows of a unit recorded.
#[derive(Debug, Default)]
pub(super) struct Cover {
    rows: Vec<Written>,
}

/// One row the walk wrote.
#[derive(Debug)]
struct Written {
    decl: DeclId,
    /// The block-scope definitions in its stream.
    defined: Vec<DeclId>,
}

impl Cover {
    /// The row of `decl` was written, with a digest or not.
    pub(super) fn wrote(&mut self, decl: DeclId, defined: Vec<DeclId>) {
        self.rows.push(Written { decl, defined });
    }

    /// Every member in `forced`, which the unit emits without a use, must be
    /// in the stream of a live row that has a digest. For one that is not,
    /// the unit gets a live row that says so, and the row expected to hold it
    /// loses its digest, unless that row is live and unknown itself.
    pub(super) fn check_emitted(&self, ast: &Ast, forced: &[DeclId], out: &mut UnitOutcome) {
        let digests = digests(out);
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
        let mut rows = Vec::new();
        let mut holders = FxHashSet::default();
        for &decl in forced.iter().filter(|d| !held.contains(d)) {
            let holder = holder(ast, decl);
            if holder.is_none_or(|h| !unknown.contains(&h)) {
                rows.push(Row { kind: kind(ast, decl), decl, live: true, state });
                holders.extend(holder);
            }
        }
        for r in out.rows.values_mut() {
            if holders.contains(&r.decl) && digests.contains(&r.decl) {
                r.state = state;
            }
        }
        // The live rows are first.
        let at = out.unkeyed.iter().take_while(|r| r.live).count();
        out.unkeyed.splice(at..at, rows);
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
