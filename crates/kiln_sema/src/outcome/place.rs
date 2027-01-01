//! What a row says about its entity without the parse: a name to print and
//! where the name is written.

use std::collections::BTreeMap;
use std::sync::Arc;

use kiln_ast::decl::DeclKind as K;
use kiln_ast::dump::AstNames;
use kiln_ast::{Ast, DeclId};
use kiln_source::fx::FxHashMap;
use kiln_source::{FileId, Loc, SourceManager};

use super::{RowState, UnitOutcome, UnknownReason};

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
    /// the entity's own parse: no map is applied. For people, not an
    /// identity: at most [`Self::MAX_NAME`] bytes, a longer one cut and
    /// ended by `...`.
    pub name: String,
    /// Where the name of the entity's first declaration is; for an
    /// instantiation, the name in its pattern. `None` when no file holds
    /// it.
    pub place: Option<Place>,
}

impl EntityInfo {
    /// The most bytes a [`Self::name`] has.
    pub const MAX_NAME: usize = 1024;
}

/// The files of one unit, each name stored once.
#[derive(Debug)]
pub(super) struct Places<'a> {
    sm: &'a SourceManager,
    files: FxHashMap<FileId, Arc<str>>,
}

impl<'a> Places<'a> {
    #[expect(clippy::disallowed_methods, reason = "position: emission order report")]
    pub(super) fn order_position(&mut self, loc: Loc) -> Option<super::OrderPosition> {
        let at = self.sm.line_col(loc)?;
        let file = self.of(loc)?.file;
        Some(super::OrderPosition { file, line: at.line, column: at.col })
    }

    pub(super) fn new(sm: &'a SourceManager) -> Self {
        Self { sm, files: FxHashMap::default() }
    }

    #[expect(clippy::disallowed_methods, reason = "position: the caller's own reports")]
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
    let names = AstNames { length_limit: EntityInfo::MAX_NAME, ..AstNames::for_keys(ast, sm) };
    let mut places = Places::new(sm);
    let mut all = BTreeMap::new();
    let referent = |s: RowState| s.unknown().and_then(UnknownReason::decl);
    let rows = out.rows.values().chain(&out.unkeyed);
    let decls = rows.flat_map(|r| [Some(r.decl), referent(r.state)]).chain([referent(out.unit)]);
    for d in decls.flatten() {
        all.entry(d).or_insert_with(|| EntityInfo {
            name: name(&names, d),
            // An instantiation has the location of its pattern's name.
            place: places.of(ast.decls.get(d).loc()),
        });
    }
    all
}

/// The printed name of `d`: a class or enumeration as a type, so with its
/// arguments. The printer stops soon after the limit of `names`; what is
/// past it is cut here.
pub(super) fn name(names: &AstNames<'_>, d: DeclId) -> String {
    let n = names.ast.decls.get(d);
    let tag = [K::CXXRecord, K::ClassTemplateSpecialization, K::Enum].contains(&n.kind());
    let mut name = match n.ty() {
        Some(t) if tag => names.type_key(t),
        Some(_) | None => names.decl_key(d),
    };
    if name.len() > EntityInfo::MAX_NAME {
        const CUT: &str = "...";
        let mut end = EntityInfo::MAX_NAME - CUT.len();
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        name.truncate(end);
        name.push_str(CUT);
        name.shrink_to_fit();
    }
    name
}
