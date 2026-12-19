//! The table cut at the first fatal error (spec/parse.md §2.9,
//! spec/driver.md "Front-end library entry"; WP-5444).
//!
//! On a unit cut short, a row is kept only if it was complete when the
//! first fatal error was raised: recorded before it, awaiting nothing,
//! and not written since. Sema's `note_fatal` arms the cut
//! ([`WrittenRefs::arm_cut`]); from then on every in-place writer of an
//! existing row goes through one choke point ([`WrittenRefs::wrote`] and
//! its siblings for the token-less rows, the per-specialization rows and
//! the keys), which moves the row's sequence's floor down to the row it
//! wrote. [`WrittenRefs::apply_cut`] then drops every row at or past its
//! floor. Row ids are positions, so a dropped row cannot leave a hole:
//! each sequence keeps the prefix of its rows recorded before the first
//! one that was not complete at the fatal error.
//!
//! Unarmed, every floor is 0: no row is below it, and the choke point is
//! one load and one compare.
#![expect(
    clippy::inline_always,
    reason = "the choke point is on every in-place write: one load and one compare, inlined into \
              each writer (WP-5444's cost line)"
)]

use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::ids::{DeclId, ExprId};

use super::{
    REF_DEPENDENT, RefMark, SelectionPlace, SpecRef, SubstKey, TokenLessSelection, WrittenRef,
    WrittenRefId, WrittenRefs,
};

/// The floor of each row sequence ([`WrittenRefs::arm_cut`]): a row at or
/// past it is dropped at the cut. 0 when no cut is armed. Atomic only so
/// that a fatal error raised where sema holds the table shared can arm it;
/// every writer holds the table mutably and reads it as a plain `u32`.
#[derive(Default)]
pub(crate) struct CutFloors {
    rows: AtomicU32,
    token_less: AtomicU32,
    specs: AtomicU32,
    keys: AtomicU32,
}

impl Clone for CutFloors {
    fn clone(&self) -> Self {
        let f = |a: &AtomicU32| AtomicU32::new(a.load(Relaxed));
        Self {
            rows: f(&self.rows),
            token_less: f(&self.token_less),
            specs: f(&self.specs),
            keys: f(&self.keys),
        }
    }
}

impl fmt::Debug for CutFloors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let g = |a: &AtomicU32| a.load(Relaxed);
        write!(
            f,
            "CutFloors({}, {}, {}, {})",
            g(&self.rows),
            g(&self.token_less),
            g(&self.specs),
            g(&self.keys)
        )
    }
}

impl CutFloors {
    /// Lowers the keys' floor to `at` (a rollback renumbered the keys from
    /// `at` on).
    pub(super) fn lower_keys(&mut self, at: usize) {
        lower(&mut self.keys, at);
    }

    /// Lowers the rows' floor to `at` ([`WrittenRefs::wrote`]).
    #[inline(always)]
    pub(super) fn lower_rows(&mut self, at: usize) {
        lower(&mut self.rows, at);
    }
}

/// Lowers `floor` to `at`.
#[inline(always)]
fn lower(floor: &mut AtomicU32, at: usize) {
    let f = floor.get_mut();
    if at < *f as usize {
        *f = at as u32;
    }
}

/// The table at the first fatal error ([`WrittenRefs::arm_cut`]): the
/// declaration arena's length then, and a copy of each row sequence, which
/// [`WrittenRefs::apply_cut`] compares with the rows below their floors.
#[derive(Clone, Debug)]
pub struct RefCut {
    decls: u32,
    rows: Vec<WrittenRef>,
    token_less: Vec<TokenLessSelection>,
    specs: Vec<SpecRef>,
    keys: Vec<SubstKey>,
    /// The prototype parameters' owners and the member defaults'
    /// specialization owners.
    owners: [Vec<(DeclId, DeclId)>; 2],
}

impl RefCut {
    /// The declaration arena's length at the fatal error.
    pub fn decls(&self) -> u32 {
        self.decls
    }
}

impl WrittenRefs {
    /// The rows awaiting overload resolution of a callee recorded as
    /// dependent before its arguments (inside a template), with the
    /// overload set each names: [`Self::arm_cut`] drops the ones whose
    /// call is still open (no expression holds the set yet).
    pub fn pending_dependent(&self) -> impl Iterator<Item = (ExprId, WrittenRefId)> + '_ {
        self.pending
            .iter()
            .filter(|(_, id)| self.entries[id.index()].flags & REF_DEPENDENT != 0)
            .map(|(&x, &id)| (x, id))
    }

    /// Arms the cut at the first fatal error (`decls`: the declaration
    /// arena's length now): each row sequence's floor is its length now,
    /// lowered, for the rows, to the first row awaiting completion now: a
    /// non-dependent name awaiting overload resolution, or a dependent one
    /// in `open` (its call not built yet, [`Self::pending_dependent`]). A
    /// dependent name whose call is built stays pending for good (the
    /// call is resolved per specialization): it is complete. The
    /// per-specialization rows and the keys awaiting completion
    /// (`spec_pending`, the key scopes' pending sets) are recorded or
    /// committed after it, at or past their floors. Called once, on the
    /// fatal error's path only.
    pub fn arm_cut(&self, decls: usize, open: &[WrittenRefId]) -> RefCut {
        let mut rows = self.entries.len();
        for id in self.pending.values() {
            if self.entries[id.index()].flags & REF_DEPENDENT == 0 {
                rows = rows.min(id.index());
            }
        }
        for id in open {
            rows = rows.min(id.index());
        }
        let store = |a: &AtomicU32, n: usize| a.store(n as u32, Relaxed);
        store(&self.cut.rows, rows);
        store(&self.cut.token_less, self.token_less.len());
        store(&self.cut.specs, self.specs.len());
        store(&self.cut.keys, self.subst.keys.len());
        RefCut {
            decls: decls as u32,
            rows: self.entries.clone(),
            token_less: self.token_less.clone(),
            specs: self.specs.clone(),
            keys: self.subst.keys.clone(),
            owners: [self.proto_param_owners.clone(), self.member_default_spec_owners.clone()],
        }
    }

    /// The choke point of every in-place writer of an existing row and of
    /// its side rows: a row below the rows' floor written while a cut is
    /// armed is not complete at the fatal error, so the floor moves down
    /// to it.
    #[inline(always)]
    pub(super) fn wrote(&mut self, id: WrittenRefId) {
        lower(&mut self.cut.rows, id.index());
    }

    /// Entry `id`, to write in place ([`Self::wrote`]).
    #[inline(always)]
    pub(super) fn row_mut(&mut self, id: WrittenRefId) -> &mut WrittenRef {
        self.wrote(id);
        &mut self.entries[id.index()]
    }

    /// The entries in `range`, to write in place: the first written one
    /// lowers the floor ([`Self::wrote`]); `write` says whether it wrote.
    pub(super) fn rows_mut(
        &mut self,
        range: std::ops::Range<usize>,
        mut write: impl FnMut(&mut WrittenRef) -> bool,
    ) {
        let floor = self.cut.rows.get_mut();
        for (i, r) in self.entries[range.clone()].iter_mut().enumerate() {
            if write(r) && range.start + i < *floor as usize {
                *floor = (range.start + i) as u32;
            }
        }
    }

    /// [`Self::wrote`] for token-less row `i`.
    #[inline(always)]
    pub(super) fn wrote_token_less(&mut self, i: usize) {
        lower(&mut self.cut.token_less, i);
    }

    /// [`Self::wrote`] for per-specialization row `i`.
    #[inline(always)]
    pub(super) fn wrote_spec(&mut self, i: usize) {
        lower(&mut self.cut.specs, i);
    }

    /// [`Self::wrote`] for key `i`.
    #[inline(always)]
    pub(super) fn wrote_key(&mut self, i: usize) {
        lower(&mut self.cut.keys, i);
    }

    /// [`Self::wrote`] for the row of a selection place. A
    /// [`SelectionPlace::SpecEntry`] is a specialization's evidence on its
    /// pattern's entry, made by an instantiation: instantiation-derived,
    /// covered by `instantiation_cut`, it does not change the pattern's row.
    #[inline]
    pub(super) fn wrote_place(&mut self, place: SelectionPlace) {
        match place {
            SelectionPlace::Written(id) => self.wrote(id),
            SelectionPlace::Spec(id) => self.wrote_spec(id.index()),
            SelectionPlace::TokenLess(id) => self.wrote_token_less(id.index()),
            SelectionPlace::Subst(id) => self.wrote_key(id.index()),
            SelectionPlace::SpecEntry { .. } => {}
        }
    }

    /// A rollback to `m` while a cut is armed: the rows recorded after it
    /// at positions below the floors were recorded after the fatal error.
    #[inline]
    pub(super) fn cut_rollback(&mut self, m: RefMark) {
        lower(&mut self.cut.rows, m.entries as usize);
        lower(&mut self.cut.token_less, m.token_less as usize);
    }

    /// Drops every row not complete at the fatal error ([`Self::arm_cut`]):
    /// each sequence is cut at its floor, lowered to the first row below it
    /// that differs from its copy at the fatal error (a writer that went
    /// past the choke point; a debug build fails then). The rows are
    /// dropped by the rollback of the tentative parse
    /// ([`Self::truncate`]), the per-specialization rows are marked dead,
    /// the keys removed. Disarms the cut.
    pub fn apply_cut(&mut self, c: &RefCut) {
        let take = |a: &mut AtomicU32| std::mem::take(a.get_mut()) as usize;
        let floors = &mut self.cut;
        let (rows, token_less, specs, keys) = (
            take(&mut floors.rows),
            take(&mut floors.token_less),
            take(&mut floors.specs),
            take(&mut floors.keys),
        );
        let rows = first_changed(&self.entries, &c.rows, rows, "row");
        let token_less =
            first_changed(&self.token_less, &c.token_less, token_less, "token-less row");
        let specs = first_changed(&self.specs, &c.specs, specs, "per-specialization row");
        let keys = first_changed(&self.subst.keys, &c.keys, keys, "key");
        self.truncate_to(
            RefMark { entries: rows as u32, decls: c.decls, token_less: token_less as u32 },
            keys,
        );
        self.drop_specs_since(specs as u32, |_| true);
        // An owner link recorded or re-claimed after the fatal error (both
        // tables are sorted by parameter, one link each).
        let tables = [&mut self.proto_param_owners, &mut self.member_default_spec_owners];
        for (owners, then) in tables.into_iter().zip(&c.owners) {
            owners.retain(|link| then.binary_search(link).is_ok());
        }
    }
}

/// `floor`, lowered to the first row below it that differs from its copy
/// `then`.
fn first_changed<T: PartialEq + fmt::Debug>(
    now: &[T],
    then: &[T],
    floor: usize,
    what: &str,
) -> usize {
    let n = floor.min(now.len()).min(then.len());
    match now[..n].iter().zip(&then[..n]).position(|(a, b)| a != b) {
        Some(i) => {
            debug_assert_eq!(
                then[i], now[i],
                "{what} {i} was written after the fatal error past the choke point"
            );
            i
        }
        None => n,
    }
}
