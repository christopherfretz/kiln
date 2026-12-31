//! Owned explanation of a sequence, made only on request by the digest walk.

use std::sync::Arc;

use kiln_ast::decl::DeclKind;
use kiln_ast::{Ast, DeclId};
use kiln_source::fx::FxHashMap;
use kiln_source::{Loc, SourceManager};

use super::place::Places;
use super::{OrderEventKind, OutcomeConfig, OutcomeMap, RowKind, UnknownReason, rows};

/// The fields compared for one event. No source position or arena id counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderEvent {
    /// What was written.
    pub kind: OrderEventKind,
    /// The declaration key under the map. For the corresponding row key
    /// see [`OrderStep::row`]. A completeness pair uses the user's row key
    /// here as well. Absent when only the kind is known.
    pub key: Option<u128>,
    /// The declaration kind at a declaration or definition.
    pub declaration: Option<DeclKind>,
    /// The count before the open block, when written. A [`OrderEventKind::Name`]
    /// counts numbering steps or carries `u64::MAX` if the walk never
    /// reaches the reservation. Other events count declarations.
    pub before: Option<u64>,
    /// An end-of-unit instantiation held inside another row.
    pub embedded: bool,
    /// The mapped row key of the incomplete class for a completeness pair.
    pub class: Option<u128>,
}

/// A physical source position, at the expansion for a macro.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderPosition {
    /// The file as the source manager names it.
    pub file: Arc<str>,
    /// One-based line.
    pub line: u32,
    /// One-based byte column.
    pub column: u32,
}

/// One event and the place that accounts for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderStep {
    /// The fields the digest compares.
    pub event: OrderEvent,
    /// The key of this entity's row in the outcome under the same map, if
    /// it has one. [`first_order_difference`] ignores it.
    pub row: Option<u128>,
    /// Where the event comes from, if the source is available.
    pub position: Option<OrderPosition>,
}

/// The events of one parse, owned independently of it.
#[derive(Clone, Debug)]
pub struct OrderSequence {
    /// Declaration walk, end-of-unit instantiations, then completeness pairs.
    pub events: Vec<OrderStep>,
}

/// The first pair of unequal events. A missing side ended at this index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderDifference {
    /// Zero-based event index.
    pub index: usize,
    /// The event before the edit.
    pub before: Option<OrderStep>,
    /// The event after the edit.
    pub after: Option<OrderStep>,
}

/// Compares two listings under the maps given to [`order_sequence`].
/// Differences in the positions alone do not count.
#[must_use]
pub fn first_order_difference(
    before: &OrderSequence,
    after: &OrderSequence,
) -> Option<OrderDifference> {
    let index =
        before.events.iter().zip(&after.events).take_while(|(a, b)| a.event == b.event).count();
    let before = before.events.get(index);
    let after = after.events.get(index);
    (before.is_some() || after.is_some()).then(|| OrderDifference {
        index,
        before: before.cloned(),
        after: after.cloned(),
    })
}

pub(super) type Recording = Vec<(OrderEvent, Option<DeclId>)>;

/// Lists the events written by [`super::unit_outcome`] into the sequence.
/// Use the same configuration and name map as for that call.
///
/// # Errors
///
/// The reason the unit or its sequence is unknown.
pub fn order_sequence(
    ast: &Ast,
    sm: &SourceManager,
    cfg: &OutcomeConfig,
    map: OutcomeMap<'_>,
) -> Result<OrderSequence, UnknownReason> {
    let mut recording = Vec::new();
    let (unit, _, _) = rows::record_unit(ast, sm, *cfg, map, Some(&mut recording));
    if let Some(r) = unit.unknown.or(unit.order.sequence.unknown()) {
        return Err(r);
    }
    // Rows exist only where the outcome needs them. A difference in that
    // set must not change the declaration keys compared by the sequence.
    // Live assigns one kind to each first declaration. Declared is its
    // fallback when no definition supplies a row. A field initializer
    // belongs to the field and has no declaration event of its own.
    let keys: FxHashMap<_, _> = unit
        .rows
        .iter()
        .filter_map(|(&key, r)| match r.kind {
            RowKind::Function
            | RowKind::Variable
            | RowKind::Class
            | RowKind::Enumeration
            | RowKind::Declared => Some((r.decl, key)),
            RowKind::MemberInit => None,
        })
        .collect();
    let mut places = Places::new(sm);
    let events = recording
        .into_iter()
        .map(|(event, d)| {
            // Completeness pairs are sorted and deduplicated by row keys.
            let source = d.or_else(|| unit.rows.get(&event.key?).map(|r| r.decl));
            let position = source.and_then(|d| places.order_position(location(ast, d, event.kind)));
            let row = if event.kind == OrderEventKind::Completeness {
                event.key
            } else {
                d.and_then(|d| keys.get(&ast.first(d)).copied())
            };
            OrderStep { event, row, position }
        })
        .collect();
    Ok(OrderSequence { events })
}

fn location(ast: &Ast, d: DeclId, kind: OrderEventKind) -> Loc {
    use OrderEventKind as K;
    let first = ast.first(d);
    match kind {
        K::Declaration | K::Definition | K::Completeness => return ast.decls.get(d).loc(),
        K::Directive | K::Late => {
            if let Some(&(at, _)) = ast.templates.explicit_inst_qualifiers(first).last() {
                return at;
            }
        }
        K::AtReference | K::Name | K::AtEnd => {}
    }
    ast.spec_info(first)
        .map(|(_, s)| s.point_of_instantiation)
        .or_else(|| ast.member_spec_info(first).map(|(_, s)| s.point_of_instantiation))
        .filter(|&l| l != Loc::INVALID)
        .unwrap_or_else(|| ast.decls.get(d).loc())
}
