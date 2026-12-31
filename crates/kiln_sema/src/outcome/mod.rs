//! The outcome digest (spec/sema.md "Outcome digest"): per entity of one
//! finished unit, a digest of what the front end decided about it, under a
//! name map, and the comparison of two such outcomes.
//!
//! A row is equal only if its whole stream was written. Whatever the
//! walker does not cover makes the row unknown with a reason, never an
//! equal digest.
//!
//! Rules inside this module: no `_ =>` arm, no `..` in a pattern, no
//! `matches!` with a wildcard; a field that is not hashed is named and
//! bound to `_` with its class in a comment. The walker instantiates
//! nothing, looks nothing up and writes nothing to the [`Ast`]. No hash
//! map order and no arena id reaches a stream.

mod bytes;
mod class;
mod compare;
mod cover;
mod decl;
mod events;
mod expr;
mod live;
mod local;
pub(crate) use local::Ordinals;
mod masks;
mod names;
mod order;
mod place;
mod queries;
mod rows;
mod sequence;
mod stmt;
mod stream;
#[cfg(test)]
mod tables;
mod touched;
mod trace;
mod value;
mod written;

use std::collections::BTreeMap;
use std::fmt;

use kiln_abi::emission::EmissionOpts;
use kiln_abi::startup::StaticDestructors;
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::stmt::StmtKind;
use kiln_ast::visibility::VisibilityOptions;
use kiln_ast::{Ast, DeclId};
use kiln_source::SourceManager;

use crate::{DeclIdentityMove, NamespaceRename, UnkeyableReason};

pub use bytes::OutcomeBytesError;
pub use compare::{Comparison, Components, EditSide, RowPair, RowVerdict, UnitVerdict, compare};
pub use events::{
    OrderDifference, OrderEvent, OrderPosition, OrderSequence, OrderStep, first_order_difference,
    order_sequence,
};
pub use place::{EntityInfo, Place};
pub use sequence::OrderEventKind;
pub use touched::{Exempt, Fault, Gap, Touch, TouchedReport, Use, check_touched};
pub use trace::{
    NoRowStream, NodeInfo, NodeKind, RowStream, StreamDifference, StreamNode, first_difference,
};

/// The name of the stream format. Digests are comparable only between
/// outcomes of one kiln build with the same scheme.
pub const SCHEME: &str = "kiln-outcome-1";

/// How the names of one parse correspond to those of the other: the unit
/// before an edit is digested with the edit's map, the unit after it with
/// [`OutcomeMap::Identity`].
#[derive(Clone, Copy, Debug)]
pub enum OutcomeMap<'a> {
    /// Every name stands for itself.
    Identity,
    /// Every namespace path that starts with one prefix starts with another.
    Namespace(NamespaceRename<'a>),
    /// Some declarations of a namespace move to another.
    Move(&'a DeclIdentityMove<'a>),
}

/// What a caller sets for one run.
///
/// It has no default: `visibility`, `emission` and `static_destructors` are
/// the options that code generation gets for the same command line. Under
/// other ones a row can be equal where the generated code is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(Default))]
pub struct OutcomeConfig {
    /// The parse kept the builtin-macro literal table (spec/ast.md §22), so
    /// that `__LINE__` is told from `#` and `##`. Without it every literal
    /// the preprocessor made is in [`Digest::spelled_text`].
    pub literal_table: bool,
    /// The command line makes code generation write the place of nodes that
    /// have no record of it, as the `UBSan` checks that report, a coverage
    /// mapping and the link-time metadata do. The unit is then
    /// [`UnknownReason::NodePlaces`].
    pub node_places: bool,
    /// The parse recorded every ordered pragma of the unit, and the caller
    /// adds them to [`UnitOutcome::unit`]. Without it a pragma that names
    /// a symbol and changed no declaration makes the unit's items unknown.
    pub ordered_pragmas: bool,
    /// The options of the visibility rule.
    pub visibility: VisibilityOptions,
    /// The options of the rules that say what the unit emits.
    pub emission: EmissionOpts,
    /// Which variables register their destructors.
    pub static_destructors: StaticDestructors,
}

/// The digests of one unit under one name map. Owned data: it outlives the
/// parse, and [`Self::to_bytes`] carries it to another process.
#[derive(Clone, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct UnitOutcome {
    /// The stream format, [`SCHEME`].
    #[snap(with = "bytes::constant")]
    pub scheme: &'static str,
    /// A digest of the settings the outcome depends on.
    pub config: u128,
    /// The reason the whole unit has no rows, if it has none.
    pub unknown: Option<UnknownReason>,
    /// The unit's items that no row describes: file-scope `asm`, symbols
    /// made by an attribute, and pragmas.
    pub unit: RowState,
    /// The rows by row key: a hash of the row kind and the identity key of
    /// its entity under the map.
    pub rows: BTreeMap<u128, Row>,
    /// The rows of entities that have no key, the live ones first.
    pub unkeyed: Vec<Row>,
    /// What every declaration named in a row or its reason is, as plain
    /// data. Never compared by [`compare`].
    pub entities: BTreeMap<DeclId, EntityInfo>,
    /// The variables that need code at the start of the program, in the
    /// order the unit starts them, by row key, and the functions with a
    /// `constructor` or `destructor` attribute with their priorities, in
    /// the order they are defined; unknown when one of them is not emitted
    /// at its definition. In no row, and compared apart from the unit's
    /// items.
    pub init_order: RowState,
    /// What the unit's code takes from the order of its declarations.
    pub order: Order,
}

/// What code generation can take from the order in which it emits a unit,
/// and no row holds. [`compare`] adds the sequence to the unit's items: two
/// units with equal rows and equal sequences are emitted in the same order. Of
/// two with other sequences nothing is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct Order {
    /// Every declaration of the unit where it stands, and the answers to the
    /// questions about a place.
    pub sequence: RowState,
    /// A model of what the order changes in the code; unknown when the unit
    /// has something whose place, or whose uses, are not followed. No verdict
    /// depends on it: the tests hold it against the sequence.
    pub effects: RowState,
}

impl UnitOutcome {
    /// The entity of a row, of a [`RowPair`]'s side or of an
    /// [`UnknownReason`] of this outcome.
    #[must_use]
    pub fn entity(&self, d: DeclId) -> Option<&EntityInfo> {
        self.entities.get(&d)
    }

    /// How many live rows have no digest, with a key or without. While
    /// there is one the unit is never equal, and what that row would have
    /// made live is missing from the live rows.
    #[must_use]
    pub fn live_unknown(&self) -> usize {
        let unknown = |r: &&Row| {
            r.live
                && match r.state {
                    RowState::Unknown(_) => true,
                    RowState::Digest(_) | RowState::NotLive => false,
                }
        };
        self.rows.values().chain(&self.unkeyed).filter(unknown).count()
    }
}

/// One entity's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct Row {
    /// What the row describes.
    pub kind: RowKind,
    /// The entity's first declaration in this parse, for the caller's own
    /// reports. Never compared.
    pub decl: DeclId,
    /// The unit's emitted code can depend on the row: the unit emits the
    /// entity, or a live row refers to it.
    pub live: bool,
    /// The digest, or why there is none.
    pub state: RowState,
}

/// What a row describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, kiln_snap::Snap)]
#[repr(u8)]
pub enum RowKind {
    /// A function definition that is not a pattern.
    Function = 1,
    /// A variable definition that is not a pattern.
    Variable = 2,
    /// A default member initializer.
    MemberInit = 3,
    /// A complete class.
    Class = 4,
    /// A complete enumeration.
    Enumeration = 5,
    /// An entity that a row refers to and that has no definition here.
    Declared = 6,
}

impl fmt::Display for RowKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Function => "function",
            Self::Variable => "variable",
            Self::MemberInit => "member-initializer",
            Self::Class => "class",
            Self::Enumeration => "enumeration",
            Self::Declared => "declared",
        })
    }
}

/// A row's digest, or the reason it has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub enum RowState {
    /// The whole stream was written.
    Digest(Digest),
    /// It was not.
    Unknown(UnknownReason),
    /// The row is not live, and nothing was written.
    NotLive,
}

impl RowState {
    /// The reason, if there is no digest.
    #[must_use]
    pub const fn unknown(self) -> Option<UnknownReason> {
        match self {
            Self::Digest(_) | Self::NotLive => None,
            Self::Unknown(r) => Some(r),
        }
    }
}

/// The four components of a digest. A masked site has a marker of its kind
/// in `core` and its value in one of the others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, kiln_snap::Snap)]
pub struct Digest {
    /// Everything but the masked sites.
    pub core: u128,
    /// The values at source-position sites.
    pub position: u128,
    /// The values at sites where a name was made into a string.
    pub name_text: u128,
    /// The strings the preprocessor made from written tokens.
    pub spelled_text: u128,
}

/// Why a unit or a row has no digest. The list is closed: every path that
/// cannot continue returns one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub enum UnknownReason {
    /// Unit: the parse reported an error (set by the caller that parsed).
    UnitHasErrors,
    /// Unit: the run ended before the end of the unit (set by the caller
    /// that parsed).
    UnitCutShort,
    /// Unit: it imports a module or a header unit.
    UnitImportsModule,
    /// Unit: it is C.
    CMode,
    /// Unit: the map's source or target is `std` or inside it.
    ReservedNamespace,
    /// Unit: the output has the places of nodes
    /// ([`OutcomeConfig::node_places`]).
    NodePlaces,
    /// Unit: the key encoder refuses the map.
    MapRejected(UnkeyableReason),
    /// Row: the entity has no identity key.
    Unkeyable(UnkeyableReason),
    /// Row: the stream names an entity that has no key. For a type, the
    /// first class or enumeration it names, else the row's own entity.
    RefersToUnkeyable(DeclId, UnkeyableReason),
    /// Row: two entities of the unit have the same row key.
    DuplicateKey,
    /// Row: the stream meets a reflection.
    Reflection,
    /// Row: the stream meets a recovery node, or a dependent node outside
    /// a pattern.
    ErrorNode,
    /// Row or unit item: a symbol name in an attribute or assembly text
    /// cannot be accounted for under the name map.
    SymbolNameString,
    /// Row: its kind, or a construct in it, is not covered yet.
    NotCovered(Uncovered),
}

impl UnknownReason {
    /// The declaration the reason names.
    #[must_use]
    pub const fn decl(self) -> Option<DeclId> {
        match self {
            Self::RefersToUnkeyable(d, _) => Some(d),
            Self::UnitHasErrors
            | Self::UnitCutShort
            | Self::UnitImportsModule
            | Self::CMode
            | Self::ReservedNamespace
            | Self::NodePlaces
            | Self::MapRejected(_)
            | Self::Unkeyable(_)
            | Self::DuplicateKey
            | Self::Reflection
            | Self::ErrorNode
            | Self::SymbolNameString
            | Self::NotCovered(_) => None,
        }
    }
}

impl fmt::Display for UnknownReason {
    /// Without the declarations and names of [`Self::RefersToUnkeyable`] and
    /// [`UnkeyableReason::UndecidedQualifier`], which have no meaning outside
    /// their parse.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnitHasErrors => f.write_str("UnitHasErrors"),
            Self::UnitCutShort => f.write_str("UnitCutShort"),
            Self::UnitImportsModule => f.write_str("UnitImportsModule"),
            Self::CMode => f.write_str("CMode"),
            Self::ReservedNamespace => f.write_str("ReservedNamespace"),
            Self::NodePlaces => f.write_str("NodePlaces"),
            Self::MapRejected(r) => write!(f, "MapRejected({})", key_reason(r)),
            Self::Unkeyable(r) => write!(f, "Unkeyable({})", key_reason(r)),
            Self::RefersToUnkeyable(_, r) => write!(f, "RefersToUnkeyable({})", key_reason(r)),
            Self::DuplicateKey => f.write_str("DuplicateKey"),
            Self::Reflection => f.write_str("Reflection"),
            Self::ErrorNode => f.write_str("ErrorNode"),
            Self::SymbolNameString => f.write_str("SymbolNameString"),
            Self::NotCovered(k) => write!(f, "NotCovered({k})"),
        }
    }
}

/// The name of `r`, without what it holds.
const fn key_reason(r: &UnkeyableReason) -> &'static str {
    match r {
        UnkeyableReason::Local => "Local",
        UnkeyableReason::InternalLinkage => "InternalLinkage",
        UnkeyableReason::UnnamedNamespace => "UnnamedNamespace",
        UnkeyableReason::UnnumberedLambda => "UnnumberedLambda",
        UnkeyableReason::UnnamedClass => "UnnamedClass",
        UnkeyableReason::TemplateParameter => "TemplateParameter",
        UnkeyableReason::Splice => "Splice",
        UnkeyableReason::OverBudget => "OverBudget",
        UnkeyableReason::RenameCollision => "RenameCollision",
        UnkeyableReason::InvalidRename => "InvalidRename",
        UnkeyableReason::Unsupported => "Unsupported",
        UnkeyableReason::UndecidedQualifier { ns: _, name: _ } => "UndecidedQualifier",
    }
}

/// What [`UnknownReason::NotCovered`] met.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub enum Uncovered {
    /// A row of this kind.
    Row(RowKind),
    /// An expression of this kind.
    Expr(ExprKind),
    /// A statement of this kind.
    Stmt(StmtKind),
    /// A declaration of this kind.
    Decl(DeclKind),
    /// An attribute of this kind.
    Attr(AttrKind),
    /// A stored value, a side record or another fact, by its name.
    Fact(#[snap(with = "bytes::constant")] &'static str),
}

impl fmt::Display for Uncovered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Row(k) => write!(f, "{k}"),
            Self::Expr(k) => write!(f, "{k:?}"),
            Self::Stmt(k) => write!(f, "{k:?}"),
            Self::Decl(k) => write!(f, "{k:?}"),
            Self::Attr(k) => write!(f, "attribute {}", k.0),
            Self::Fact(s) => f.write_str(s),
        }
    }
}

/// The outcome of the finished unit `ast` under `map`.
///
/// The caller answers for what an [`Ast`] does not say: that the parse had
/// no error and ran to the end of the unit
/// ([`UnknownReason::UnitHasErrors`], [`UnknownReason::UnitCutShort`]), and
/// that both sides had the same command line and target.
pub fn unit_outcome(
    ast: &Ast,
    sm: &SourceManager,
    cfg: &OutcomeConfig,
    map: OutcomeMap<'_>,
) -> UnitOutcome {
    unit_outcome_with_pragmas(ast, sm, cfg, map, &[])
}

/// Like [`unit_outcome`], with the ordered pragmas the caller adds to
/// the unit items. Their literal targets can observe early symbol numbers.
pub fn unit_outcome_with_pragmas(
    ast: &Ast,
    sm: &SourceManager,
    cfg: &OutcomeConfig,
    map: OutcomeMap<'_>,
    pragmas: &[crate::OrderedPragmaEvent],
) -> UnitOutcome {
    let (mut out, _, _) = rows::record_unit(ast, sm, *cfg, map, pragmas, None);
    out.entities = place::entities(ast, sm, &out);
    out
}

/// The rows that one live row of a unit refers to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowReferences {
    /// The entity of the row, as in [`Row::decl`].
    pub decl: DeclId,
    /// The entities of the rows it refers to, each once, in the order of
    /// their declarations. They are live. For a closure, local class or local
    /// enumeration that the row names and does not define, they include the
    /// rows whose streams hold the definition.
    pub references: Box<[DeclId]>,
}

/// The references of every live row of the unit `ast`, in the order of the
/// declarations. A row that is equal on two sides can still depend on one
/// that is not: this says on which. Empty when the whole unit is unknown.
///
/// An aid for tests and diagnosis, not the stored form: [`UnitOutcome`] does
/// not hold the references, and this walks the whole unit again.
#[must_use]
pub fn row_references(
    ast: &Ast,
    sm: &SourceManager,
    cfg: &OutcomeConfig,
    map: OutcomeMap<'_>,
) -> Vec<RowReferences> {
    rows::unit(ast, sm, *cfg, map).1.references()
}

/// How many types the walks of [`unit_outcome`] visit, for a test that
/// their cost follows the number of types, not of the paths through them.
/// The key encoder and the name printer are not counted: each stops at a
/// limit of its own for every key and every name.
#[doc(hidden)]
pub fn unit_type_steps(
    ast: &Ast,
    sm: &SourceManager,
    cfg: &OutcomeConfig,
    map: OutcomeMap<'_>,
) -> u64 {
    rows::unit(ast, sm, *cfg, map).2
}

/// The stream of the row `key` of the unit `ast` under `cfg` and `map`,
/// written again with the node of each byte, for [`first_difference`]. It is
/// the stream of [`Digest::core`]: a masked site is its marker there.
///
/// # Errors
///
/// [`NoRowStream`] when the unit or the row is unknown, or there is no
/// such row.
pub fn row_stream(
    ast: &Ast,
    sm: &SourceManager,
    cfg: &OutcomeConfig,
    map: OutcomeMap<'_>,
    key: u128,
) -> Result<RowStream, NoRowStream> {
    rows::stream(ast, sm, *cfg, map, key).map(|side| RowStream::new(ast, sm, side))
}
