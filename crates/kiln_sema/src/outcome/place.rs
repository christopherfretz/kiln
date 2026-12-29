//! What a row says about its entity without the parse: a name to print and
//! where the name is written.

use std::collections::BTreeMap;
use std::sync::Arc;

use kiln_ast::decl::DeclKind as K;
use kiln_ast::dump::AstNames;
use kiln_ast::{Ast, DeclId};
use kiln_source::fx::FxHashMap;
use kiln_source::{FileId, Loc, SourceManager};

use super::{UnitOutcome, UnknownReason};

/// A position in a file of the unit. A place in a macro expansion is the
/// place of the expansion.
#[derive(Clone, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct Place {
    /// The file, as the source manager names it.
    pub file: Arc<str>,
    /// The byte offset in it, from 0.
    pub offset: u32,
}

/// An entity as plain data, readable after its parse is gone.
#[derive(Clone, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct EntityInfo {
    /// The qualified name with template arguments, and with the parameters
    /// of a function (the key printer, spec/ast.md §20.5). In the names of
    /// the entity's own parse: no map is applied.
    pub name: String,
    /// Where the name of the entity's first declaration is; for an
    /// instantiation, the name in its pattern. `None` when no file holds
    /// it.
    pub place: Option<Place>,
}

/// The files of one unit, each name stored once.
#[derive(Debug)]
pub(super) struct Places<'a> {
    sm: &'a SourceManager,
    files: FxHashMap<FileId, Arc<str>>,
}

impl<'a> Places<'a> {
    pub(super) fn new(sm: &'a SourceManager) -> Self {
        Self { sm, files: FxHashMap::default() }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "position: a place is reported and never compared"
    )]
    pub(super) fn of(&mut self, loc: Loc) -> Option<Place> {
        let (file, offset) = self.sm.file_and_offset(self.sm.expansion_loc(loc))?;
        let sm = self.sm;
        let name = self.files.entry(file).or_insert_with(|| Arc::from(sm.file_name(file)));
        Some(Place { file: Arc::clone(name), offset })
    }
}

/// The description of every declaration `out` names.
pub(super) fn entities(
    ast: &Ast,
    sm: &SourceManager,
    out: &UnitOutcome,
) -> BTreeMap<DeclId, EntityInfo> {
    let names = AstNames::for_keys(ast, sm);
    let mut places = Places::new(sm);
    let mut all = BTreeMap::new();
    for row in out.rows.values().chain(&out.unkeyed) {
        let of_reason = row.state.unknown().and_then(UnknownReason::decl);
        for d in std::iter::once(row.decl).chain(of_reason) {
            all.entry(d).or_insert_with(|| EntityInfo {
                name: name(&names, d),
                place: places.of(pattern(ast, d)),
            });
        }
    }
    all
}

/// The printed name of `d`: a class or enumeration as a type, so with its
/// arguments.
fn name(names: &AstNames<'_>, d: DeclId) -> String {
    let n = names.ast.decls.get(d);
    let tag = [K::CXXRecord, K::ClassTemplateSpecialization, K::Enum].contains(&n.kind());
    match n.ty() {
        Some(t) if tag => names.type_key(t),
        Some(_) | None => names.decl_key(d),
    }
}

/// The location of the name of `d`, of its pattern for an instantiation.
fn pattern(ast: &Ast, d: DeclId) -> Loc {
    ast.decls.get(d).loc()
}
