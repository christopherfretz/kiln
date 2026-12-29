//! The comparison of two outcomes.

use kiln_ast::DeclId;

use super::sequence::OrderReason;
use super::{Digest, Order, Row, RowKind, RowState, UnitOutcome, UnknownReason};

/// One of the two outcomes of a comparison: whose declarations a
/// [`DeclId`] is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EditSide {
    /// The unit before the edit.
    Before,
    /// The unit after it.
    After,
}

/// What [`compare`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparison {
    /// The verdict over the unit's items and its live rows.
    pub unit: UnitVerdict,
    /// Every row of either side: the keyed ones by key, then those without
    /// a key.
    pub rows: Vec<RowPair>,
    /// How many pairs of `rows` that are live on neither side are not
    /// equal: added, removed or of another kind. The unit verdict does not
    /// count them. A pair of rows of one kind is not among them; it was not
    /// compared ([`RowVerdict::NotCompared`]).
    pub non_live_unequal: usize,
    /// The order in which the unit starts the variables that need code.
    /// The unit verdict is at best [`UnitVerdict::EqualInCore`] when it
    /// differs, and unknown when it is not known.
    pub init_order: RowVerdict,
}

/// The verdict on a whole unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitVerdict {
    /// Every live pair is equal and neither side has a live row alone.
    Equal,
    /// The same, with some pairs equal in core.
    EqualInCore,
    /// Nothing live is known to be unequal, and something is not known. The
    /// reason is that of the whole unit or of its items, if one of them has
    /// one, with the side it is of; the rows have theirs.
    Unknown(Option<(EditSide, UnknownReason)>),
    /// Not shown equal.
    Different,
}

/// One row on both sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowPair {
    /// The row key; `None` for an entity without one.
    pub key: Option<u128>,
    /// The kind of the row before the edit, else after it.
    pub kind: RowKind,
    /// The entity in the parse before the edit.
    pub before: Option<DeclId>,
    /// The entity in the parse after it.
    pub after: Option<DeclId>,
    /// Either side is live.
    pub live: bool,
    /// The verdict.
    pub verdict: RowVerdict,
}

/// The verdict on one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowVerdict {
    /// All components are equal.
    Equal,
    /// The core is equal and the named components are not.
    EqualInCore(Components),
    /// The core differs.
    Different,
    /// A side has no digest: which one, and why. Before the edit if both
    /// have none. A declaration in the reason is one of that side. After the
    /// edit, too, if it is their order alone that differs.
    Unknown(EditSide, UnknownReason),
    /// Only after the edit.
    Added,
    /// Only before the edit.
    Removed,
    /// Live on one side only, so the other has no digest: the two units
    /// depend on different entities. Of this one nothing is known.
    LiveOnOneSide,
    /// Live on neither side, so neither has a digest.
    NotCompared,
}

/// The components beside the core in which two digests differ.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Components {
    /// Values at source-position sites.
    pub position: bool,
    /// Strings made from names.
    pub name_text: bool,
    /// Strings made from written tokens.
    pub spelled_text: bool,
}

/// Compares the outcome of a unit under an edit's name map with the
/// outcome of the edited unit under the identity map.
pub fn compare(before: &UnitOutcome, after: &UnitOutcome) -> Comparison {
    let unknown = |r| Comparison {
        unit: UnitVerdict::Unknown(r),
        rows: Vec::new(),
        non_live_unequal: 0,
        init_order: RowVerdict::NotCompared,
    };
    for (side, of) in [(EditSide::Before, before), (EditSide::After, after)] {
        if let Some(r) = of.unknown {
            return unknown(Some((side, r)));
        }
    }
    if before.scheme != after.scheme || before.config != after.config {
        return unknown(None);
    }
    let mut rows = Vec::new();
    let mut right = after.rows.iter().peekable();
    for (key, b) in &before.rows {
        while let Some((k, a)) = right.next_if(|(k, _)| *k < key) {
            rows.push(alone(*k, a, EditSide::After));
        }
        rows.push(match right.next_if(|(k, _)| *k == key) {
            Some((_, a)) => pair(*key, b, a),
            None => alone(*key, b, EditSide::Before),
        });
    }
    rows.extend(right.map(|(k, a)| alone(*k, a, EditSide::After)));
    rows.extend(before.unkeyed.iter().map(|r| unkeyed(r, EditSide::Before)));
    rows.extend(after.unkeyed.iter().map(|r| unkeyed(r, EditSide::After)));
    let non_live_unequal = rows.iter().filter(|r| !r.live && is_unequal(r.verdict)).count();
    let init_order = match states(before.init_order, after.init_order) {
        // The digest holds nothing but the order.
        RowVerdict::EqualInCore(_) => RowVerdict::Different,
        v => v, // outcome: open ok: a verdict, kept as it is
    };
    let items = match states(before.unit, after.unit) {
        RowVerdict::Equal => order(before.order, after.order),
        v => v, // outcome: open ok: a verdict, kept as it is
    };
    let unit = verdict(items, init_order, &rows);
    Comparison { unit, rows, non_live_unequal, init_order }
}

/// Equal sequences say that nothing is emitted in another place. What other
/// sequences change is not known: [`Order::effects`] is no part of this.
fn order(before: Order, after: Order) -> RowVerdict {
    match states(before.sequence, after.sequence) {
        RowVerdict::Different | RowVerdict::EqualInCore(_) => {
            RowVerdict::Unknown(EditSide::After, OrderReason::Changed.reason())
        }
        v => v, // outcome: open ok: a verdict, kept as it is
    }
}

fn states(before: RowState, after: RowState) -> RowVerdict {
    match (before, after) {
        (RowState::Unknown(r), RowState::Unknown(_) | RowState::Digest(_) | RowState::NotLive) => {
            RowVerdict::Unknown(EditSide::Before, r)
        }
        (RowState::Digest(_) | RowState::NotLive, RowState::Unknown(r)) => {
            RowVerdict::Unknown(EditSide::After, r)
        }
        (RowState::Digest(b), RowState::Digest(a)) => digests(b, a),
        (RowState::Digest(_), RowState::NotLive) | (RowState::NotLive, RowState::Digest(_)) => {
            RowVerdict::LiveOnOneSide
        }
        (RowState::NotLive, RowState::NotLive) => RowVerdict::NotCompared,
    }
}

fn digests(before: Digest, after: Digest) -> RowVerdict {
    if before == after {
        return RowVerdict::Equal;
    }
    let Digest { core, position, name_text, spelled_text } = before;
    if core != after.core {
        return RowVerdict::Different;
    }
    RowVerdict::EqualInCore(Components {
        position: position != after.position,
        name_text: name_text != after.name_text,
        spelled_text: spelled_text != after.spelled_text,
    })
}

fn pair(key: u128, b: &Row, a: &Row) -> RowPair {
    let verdict = if b.kind == a.kind { states(b.state, a.state) } else { RowVerdict::Different };
    RowPair {
        key: Some(key),
        kind: b.kind,
        before: Some(b.decl),
        after: Some(a.decl),
        live: b.live || a.live,
        verdict,
    }
}

fn one(key: Option<u128>, r: &Row, side: EditSide, verdict: RowVerdict) -> RowPair {
    let (before, after) = match side {
        EditSide::Before => (Some(r.decl), None),
        EditSide::After => (None, Some(r.decl)),
    };
    RowPair { key, kind: r.kind, before, after, live: r.live, verdict }
}

fn alone(key: u128, r: &Row, side: EditSide) -> RowPair {
    let verdict = match side {
        EditSide::Before => RowVerdict::Removed,
        EditSide::After => RowVerdict::Added,
    };
    one(Some(key), r, side, verdict)
}

/// A row without a key has no partner to look for: it is unknown on its
/// own side.
fn unkeyed(r: &Row, side: EditSide) -> RowPair {
    let verdict = match r.state {
        RowState::Unknown(r) => RowVerdict::Unknown(side, r),
        RowState::Digest(_) | RowState::NotLive => RowVerdict::Different,
    };
    one(None, r, side, verdict)
}

/// Known not to be equal.
const fn is_unequal(v: RowVerdict) -> bool {
    match v {
        RowVerdict::Different | RowVerdict::Added | RowVerdict::Removed => true,
        RowVerdict::Equal
        | RowVerdict::EqualInCore(_)
        | RowVerdict::Unknown(_, _)
        | RowVerdict::LiveOnOneSide
        | RowVerdict::NotCompared => false,
    }
}

fn verdict(items: RowVerdict, init_order: RowVerdict, rows: &[RowPair]) -> UnitVerdict {
    let mut unknown = false;
    let mut in_core = false;
    let mut one_side = false;
    match init_order {
        RowVerdict::Unknown(_, _) => unknown = true,
        RowVerdict::Equal => {}
        RowVerdict::EqualInCore(_)
        | RowVerdict::Different
        | RowVerdict::Added
        | RowVerdict::Removed
        | RowVerdict::LiveOnOneSide
        | RowVerdict::NotCompared => in_core = true,
    }
    for v in rows.iter().filter(|r| r.live).map(|r| r.verdict).chain([items]) {
        match v {
            RowVerdict::Equal | RowVerdict::NotCompared => {}
            RowVerdict::EqualInCore(_) => in_core = true,
            RowVerdict::Unknown(_, _) => unknown = true,
            RowVerdict::LiveOnOneSide => one_side = true,
            RowVerdict::Different | RowVerdict::Added | RowVerdict::Removed => {
                return UnitVerdict::Different;
            }
        }
    }
    // A row that is not known can lead to more live rows than it did.
    if unknown {
        UnitVerdict::Unknown(match items {
            RowVerdict::Unknown(side, r) => Some((side, r)),
            RowVerdict::Equal
            | RowVerdict::EqualInCore(_)
            | RowVerdict::Different
            | RowVerdict::Added
            | RowVerdict::Removed
            | RowVerdict::LiveOnOneSide
            | RowVerdict::NotCompared => None,
        })
    } else if one_side {
        UnitVerdict::Different
    } else if in_core {
        UnitVerdict::EqualInCore
    } else {
        UnitVerdict::Equal
    }
}
