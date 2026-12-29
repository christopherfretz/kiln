//! The entities that code generation touched, held against the live rows of
//! an outcome (spec/sema.md "The touched-set check"): each has to be in a
//! live row, or its row can change what the unit emits and no comparison
//! says so.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use kiln_abi::emission::Emit;
use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::{Ast, DeclId};
use kiln_source::SourceManager;

use super::class::named_class;
use super::local::{embedded, holder};
use super::masks::Sites;
use super::names::Names;
use super::place::name;
use super::queries::Queries;
use super::rows::{is_pattern, is_predeclared_tag, row_key, row_kind};
use super::{OutcomeConfig, OutcomeMap, RowKind, RowState, UnitOutcome, UnknownReason};

/// What code generation did with an entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Use {
    /// It made a symbol for a function.
    Function,
    /// It made a symbol for a variable.
    Variable,
    /// It asked for the vtable of a class.
    Vtable,
    /// It read the layout of a class.
    Layout,
}

impl fmt::Display for Use {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Function => "function",
            Self::Variable => "variable",
            Self::Vtable => "vtable",
            Self::Layout => "layout",
        })
    }
}

/// One entity that code generation touched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Touch {
    /// What was done with it.
    pub what: Use,
    /// Any of its declarations.
    pub decl: DeclId,
    /// The entity whose code needed it first, if one did.
    pub reader: Option<DeclId>,
}

/// The entities that need no row. The list is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Exempt {
    /// A builtin function of the compiler.
    Builtin,
    /// A library function that the compiler knows by its name.
    LibraryBuiltin,
    /// A class that the compiler declares for the target.
    PredeclaredClass,
    /// The object of a class-type template argument. The ABI names it by
    /// its value, which the rows that use it hold in the argument.
    TemplateParameterObject,
}

impl fmt::Display for Exempt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Builtin => "builtin",
            Self::LibraryBuiltin => "library builtin",
            Self::PredeclaredClass => "predeclared class",
            Self::TemplateParameterObject => "template parameter object",
        })
    }
}

/// What is missing for a touched entity to be in a live row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Gap {
    /// It has a row of this kind, and no live row refers to it.
    NotReached(RowKind),
    /// It has no definition here, and no live row refers to it.
    NotDeclared,
    /// It is written inside another entity, whose row is not live.
    HolderNotReached,
    /// It is a template's pattern, or inside one, and has no row.
    Pattern,
}

impl fmt::Display for Gap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotReached(kind) => write!(f, "no live row refers to its {kind} row"),
            Self::NotDeclared => f.write_str("no live row refers to the declaration"),
            Self::HolderNotReached => f.write_str("the row it is written in is not live"),
            Self::Pattern => f.write_str("it is a pattern, which has no row"),
        }
    }
}

/// A touched entity in no live row, and no unknown row is known to be the
/// reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    /// What code generation did with it.
    pub what: Use,
    /// Its declaration's kind.
    pub kind: String,
    /// Its name, as in [`EntityInfo`](super::EntityInfo).
    pub name: String,
    /// What is missing.
    pub gap: Gap,
    /// The name of the entity whose code needed it first.
    pub reader: Option<String>,
}

/// How the touched entities of a unit are accounted for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TouchedReport {
    /// Those with a live row of their own.
    pub live: usize,
    /// Those written inside an entity with a live row.
    pub held: usize,
    /// Those whose row key another entity's live row has, which is then
    /// unknown ([`UnknownReason::DuplicateKey`]).
    pub shared: usize,
    /// The live rows that are unknown.
    pub unknown_rows: usize,
    /// Those that need no row.
    pub exempt: BTreeMap<Exempt, usize>,
    /// Those in no live row that an entity with an unknown row needs, by
    /// the reason of that row: the entity whose code needed the touched one
    /// first, or the one whose code needed that one, and so on up to the
    /// first with a live row. An unknown row refers only to what was
    /// written before its walk stopped, and its unit is never equal.
    pub masked: BTreeMap<String, usize>,
    /// The others.
    pub faults: Vec<Fault>,
}

/// Holds `touched` against the live rows of `out`, the outcome of the same
/// parse. An outcome without rows ([`UnitOutcome::unknown`]) says nothing
/// about a unit, and there is nothing to hold.
#[must_use]
pub fn check_touched(
    ast: &Ast,
    sm: &SourceManager,
    cfg: &OutcomeConfig,
    out: &UnitOutcome,
    touched: &[Touch],
) -> TouchedReport {
    let mut report = TouchedReport::default();
    if out.unknown.is_some() {
        return report;
    }
    let rows = out.rows.values().chain(&out.unkeyed);
    let live: BTreeMap<DeclId, RowState> =
        rows.filter(|r| r.live).map(|r| (r.decl, r.state)).collect();
    let users: BTreeMap<DeclId, DeclId> =
        touched.iter().filter_map(|t| Some((ast.first(t.decl), t.reader?))).collect();
    report.unknown_rows = live.values().filter(|s| s.unknown().is_some()).count();
    let queries = Queries::new(ast, *cfg);
    let emit = queries.emit;
    let mut names =
        Names::new(ast, &queries.target, OutcomeMap::Identity, Sites::new(ast, sm, *cfg));
    let printed = AstNames::for_keys(ast, sm);
    for &Touch { what, decl, reader } in touched {
        let d = ast.first(decl);
        if live.contains_key(&d) {
            report.live += 1;
            continue;
        }
        if let Some(kind) = exempt(ast, what, d) {
            *report.exempt.entry(kind).or_default() += 1;
            continue;
        }
        let gap = match row_of(emit, d) {
            // The outer entity's row can itself be another one's.
            Some(h) if h != d => {
                if live.contains_key(&h) || shares_live_key(emit, &mut names, out, h) {
                    report.held += 1;
                    continue;
                }
                Gap::HolderNotReached
            }
            Some(_) if shares_live_key(emit, &mut names, out, d) => {
                report.shared += 1;
                continue;
            }
            Some(_) if ast.redecls_of(d).any(|r| is_pattern(ast, r)) => Gap::Pattern,
            Some(_) => row_kind(emit, d).map_or(Gap::NotDeclared, Gap::NotReached),
            None => Gap::Pattern,
        };
        // Up the entities that need it, to the first with a live row.
        // A vtable is needed by what needed its class's layout.
        let mut user = reader.or_else(|| users.get(&d).copied());
        let mut seen = BTreeSet::new();
        let unknown = loop {
            let Some(u) = user.map(|u| ast.first(u)).filter(|&u| seen.insert(u)) else {
                break None;
            };
            let row = row_of(emit, u).unwrap_or(u);
            match live.get(&row) {
                Some(RowState::Unknown(why)) => break Some(*why),
                Some(RowState::Digest(_) | RowState::NotLive) => break None,
                None if shares_live_key(emit, &mut names, out, row) => {
                    break Some(UnknownReason::DuplicateKey);
                }
                None => user = users.get(&u).copied(),
            }
        };
        if let Some(why) = unknown {
            *report.masked.entry(why.to_string()).or_default() += 1;
            continue;
        }
        report.faults.push(Fault {
            what,
            kind: format!("{:?}", ast.decls.get(d).kind()),
            name: name(&printed, d),
            gap,
            reader: reader.map(|r| name(&printed, r)),
        });
    }
    report
}

fn exempt(ast: &Ast, what: Use, d: DeclId) -> Option<Exempt> {
    match what {
        Use::Function if ast.decls.builtin_id(d).is_some() => Some(Exempt::Builtin),
        Use::Function if ast.decls.lib_builtin(d).is_some() => Some(Exempt::LibraryBuiltin),
        Use::Layout if is_predeclared_tag(ast, d) => Some(Exempt::PredeclaredClass),
        Use::Variable if ast.decls.get(d).kind() == DeclKind::TemplateParamObject => {
            Some(Exempt::TemplateParameterObject)
        }
        Use::Function | Use::Variable | Use::Vtable | Use::Layout => None,
    }
}

/// The entity whose row describes `d`: another one only for what has no
/// row of its own (a local entity, a closure, an anonymous class).
fn row_of(emit: Emit<'_>, d: DeclId) -> Option<DeclId> {
    let ast = emit.ast();
    let d = if ast.is_anonymous_record(d) { named_class(ast, d) } else { d };
    if embedded(ast, d) { holder(emit, d) } else { Some(d) }
}

/// Whether the key of `d`'s row is a live row's that says that two entities
/// have it. That row keeps one of them.
fn shares_live_key(emit: Emit<'_>, names: &mut Names<'_>, out: &UnitOutcome, d: DeclId) -> bool {
    let kind = row_kind(emit, d).unwrap_or(RowKind::Declared);
    row_key(names, kind, d)
        .ok()
        .and_then(|k| out.rows.get(&k))
        .is_some_and(|r| r.live && r.state == RowState::Unknown(UnknownReason::DuplicateKey))
}
