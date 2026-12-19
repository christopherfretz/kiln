//! The declaration-extent table (spec/ast.md §19, WP-2090): the source
//! extents of every declaration as written, for tooling clients that
//! rewrite source (remove, move, rename or wrap a declaration).
//!
//! Opt-in, like the written-reference table (§18): off by default, and
//! off every recording site is one branch on [`DeclExtents::is_on`] and
//! nothing is allocated. On, the parser records one [`DeclExtent`] per
//! declaration it parsed, keyed by the declaration and, for a declaration
//! written more than once under one id (an explicit instantiation, a
//! repeated explicit specialization), its ordinal among those writings
//! ([`DeclExtents::rows_of`]; WP-2470); a template shares its pattern's
//! rows. Implicit declarations and instantiations have none.
//! Module and import declarations, which are preprocessing directives
//! with no declaration node, have rows of their own kind
//! ([`ModuleDeclExtent`], spec/ast.md §19.9).

use std::fmt::{self, Write as _};
use std::iter::FusedIterator;

use kiln_source::{ExpansionKind, FileId, Loc, SourceManager, Span};

use crate::decl::{DeclFlags, DeclKind};
use crate::ids::DeclId;
use crate::mem::MemRow;
use crate::names::DeclName;
use crate::types::TypeNames;

/// What the last token of a declaration is (spec/ast.md §19.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, kiln_snap::Snap)]
#[repr(u8)]
pub enum DeclEnd {
    /// Neither a `;` nor a closing brace: a parameter, an enumerator, a
    /// template parameter, or a declaration an error cut short.
    #[default]
    Other,
    /// The `;` that ends the declaration; it is `[full.hi - 1, full.hi)`.
    Semi,
    /// The `}` that closes the body (a function body, the braces of a
    /// namespace, linkage specification or `export` block); it ends at
    /// `full.hi == body.hi`.
    Brace,
}

impl DeclEnd {
    /// The dump's spelling.
    pub const fn spelling(self) -> &'static str {
        match self {
            DeclEnd::Other => "-",
            DeclEnd::Semi => ";",
            DeclEnd::Brace => "}",
        }
    }
}

/// The extents of one declaration as written (spec/ast.md §19.2; 48
/// bytes). Every [`Span`] is `[start of its first token, end of its last
/// token)` in kiln token locations: an end inside a macro expansion is a
/// macro location, mapped by the source manager as for diagnostics.
/// Absent parts are [`Span::INVALID`] / [`Loc::INVALID`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, kiln_snap::Snap)]
pub struct DeclExtent {
    /// The whole declaration: from its first token (an attribute, the
    /// `template` of its template head, a braceless `extern "C"` or
    /// `export`, a decl-specifier, the declarator-id) to its last (see
    /// `end`). Shared by every entity one declaration declares.
    pub full: Span,
    /// The part of the declaration that is this entity's alone: the
    /// init-declarator (declarator, initializer, bit-field width,
    /// pure-specifier, function body) of a declarator, the
    /// class-specifier, enum-specifier or elaborated-type-specifier of a
    /// tag declared in a decl-specifier-seq; `full` otherwise.
    pub own: Span,
    /// The unqualified-id of the declarator-id or the declared name:
    /// `f`, `operator+`, `operator()`, `~T`, `operator int*`,
    /// `operator""_x`, `S<int>` (the template-id of a specialization).
    /// Invalid for an unnamed declaration.
    pub name: Span,
    /// The start of the nested-name-specifier before `name` (a leading
    /// `::` included), or of the enclosing namespace names of a nested
    /// namespace definition; invalid when unqualified. The qualified name
    /// is `[qual, name.hi)`.
    pub qual: Loc,
    /// The body: a function body with its ctor-initializer and a
    /// function-try-block's handlers; the braces of a class, enumeration,
    /// namespace, linkage specification or `export` block; `= default`,
    /// `= delete` (with its reason) or `= 0`. Invalid when none.
    pub body: Span,
    /// The end of the decl-specifier-seq: the shared prefix of a
    /// declarator group is `[full.lo, specs_end)`. Invalid when the
    /// declaration has none.
    pub specs_end: Loc,
    /// The declaration's point of declaration ([basic.scope.pdecl],
    /// spec/ast.md §4.6, §19.2; WP-3930): the token location where sema
    /// creates the declaration (end of declarator before initializer,
    /// trailing requires-clause or body; end of name for tags, namespaces
    /// and concepts; end of for-range-initializer for range-for and
    /// expansion-statement declarations; start of `extern`/`export`; end
    /// of declaration for aliases, using-directives, enumerators, template
    /// parameters, `static_assert` and consteval blocks). Invalid when
    /// unrecorded.
    pub locus: Loc,
    /// What the last token is.
    pub end: DeclEnd,
    /// True when the declaration was parsed inside a declaration-order exempt
    /// region (class body including delayed complete-class contexts, named
    /// enumeration's enum-base, or function's trailing requires-clause;
    /// spec/ast.md §4.6, WP-4760).
    pub order_exempt: bool,
}

impl DeclExtent {
    /// The `;` ending the declaration, when there is one.
    pub fn semi(&self) -> Option<Span> {
        (self.end == DeclEnd::Semi && self.full.hi.to_raw() > 0)
            .then(|| Span::new(Loc::from_raw(self.full.hi.to_raw() - 1), self.full.hi))
    }

    /// The qualified name `[qual, name.hi)`, or the name when unqualified.
    pub fn qualified_name(&self) -> Span {
        if self.qual.is_valid() { Span::new(self.qual, self.name.hi) } else { self.name }
    }

    /// The shared prefix of a declarator group, `[full.lo, specs_end)`.
    pub fn prefix(&self) -> Option<Span> {
        self.specs_end.is_valid().then(|| Span::new(self.full.lo, self.specs_end))
    }
}

/// What a [`ModuleDeclExtent`] is (spec/ast.md §19.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, kiln_snap::Snap)]
#[repr(u8)]
pub enum ModuleDeclKind {
    /// A module-declaration ([module.unit]/1): `export module M:P;`.
    #[default]
    Module,
    /// A module-import-declaration of a named module or a partition
    /// ([module.import]/1): `import M;`, `import :P;`.
    Import,
    /// A module-import-declaration of a header unit: `import <h>;`,
    /// `import "h";`.
    HeaderImport,
}

impl ModuleDeclKind {
    /// The dump's spelling.
    pub const fn spelling(self) -> &'static str {
        match self {
            ModuleDeclKind::Module => "ModuleDecl",
            ModuleDeclKind::Import => "ImportDecl",
            ModuleDeclKind::HeaderImport => "HeaderImportDecl",
        }
    }
}

/// The extents of a module-declaration or a module-import-declaration
/// as written (spec/ast.md §19.9; 64 bytes). They are preprocessing
/// directives ([cpp.module], [cpp.import]) that declare no declaration
/// node, so the row is keyed by its position in the unit, not by a
/// [`DeclId`], and it names the parts a [`DeclExtent`] has no field for:
/// the keyword, the partition and the attributes. Every [`Span`] is a
/// token range as in a [`DeclExtent`]; an absent part is
/// [`Span::INVALID`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, kiln_snap::Snap)]
pub struct ModuleDeclExtent {
    /// The declaration: from `export` (or the keyword) to the `;`.
    pub full: Span,
    /// `export`.
    pub export: Span,
    /// `module` or `import`.
    pub keyword: Span,
    /// The module-name, every dotted component (`a.b`), or the
    /// header-name of a header unit (`<h>`, `"h"`); invalid for
    /// `import :P;`.
    pub name: Span,
    /// The module-partition, from its `:` to its last component.
    pub partition: Span,
    /// The attribute-specifier-seq before the `;`.
    pub attrs: Span,
    /// The `;`; invalid when it is missing (an error).
    pub semi: Span,
    /// The index of the first declaration made after it (the arena's
    /// next id when it was recorded): the dump prints it before that
    /// declaration's row.
    pub before: u32,
    /// What it is.
    pub kind: ModuleDeclKind,
}

/// An attribute written on the declaration of a row that keeps no node
/// of it as written (spec/ast.md §19.2; WP-2541): an explicit
/// instantiation's, which sema merges onto the specialization (whose own
/// attribute list then holds it with the location of its name only).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct WrittenAttr {
    /// The attribute's kind.
    pub kind: crate::attr::AttrKind,
    /// How it is written (`[[...]]`, `__attribute__((...))`, a keyword).
    pub syntax: crate::attr::AttrSyntax,
    /// From its name (a scoped one's scope) to the end of its last token
    /// (the `)` of its arguments).
    pub span: Span,
}

/// The header of one namespace opening as written (spec/ast.md §19.4;
/// WP-3850, WP-3875; 16 bytes): the tokens from its `inline` or `namespace`
/// to its `{`, plus its closing `}`. Each opening of a nested definition
/// (`namespace a::inline b::c {`) has one, sharing `namespace_kw`, `rbrace`
/// and `flags`; its component's name is its row's `name`. Locations are raw
/// token locations (§19.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, kiln_snap::Snap)]
pub struct NamespaceHead {
    /// The definition's `namespace` keyword.
    pub namespace_kw: Loc,
    /// The `inline` written on this opening (before `namespace`, or
    /// before its component after `::`); invalid when none.
    pub inline_kw: Loc,
    /// The `}` token closing the definition's body; invalid when error
    /// recovery hit end of file without one (WP-3875).
    pub rbrace: Loc,
    /// Header flags, including attribute placement and macro spelling.
    pub flags: u8,
}

impl NamespaceHead {
    /// The header holds an attribute-specifier (`[[...]]`,
    /// `__attribute__((...))`, `__declspec(...)`, `alignas(...)`), whether
    /// sema keeps, ignores or drops it.
    pub const HAS_ATTRS: u8 = 1;
    /// A header token is not spelled in the file where it stands: it
    /// comes from a macro expansion, or the file text between two header
    /// tokens holds more than whitespace and comments (a `_Pragma`, a
    /// macro that expands to nothing, a directive).
    pub const NOT_SPELLED: u8 = 2;
    /// An attribute-specifier appears before the namespace name, or
    /// before the brace of an unnamed namespace.
    pub const ATTRS_BEFORE_NAME: u8 = 4;
    /// An attribute-specifier appears after the last namespace name.
    pub const ATTRS_AFTER_NAME: u8 = 8;

    /// Whether `flags` is a valid namespace-header flag byte.
    pub const fn valid_flags(flags: u8) -> bool {
        let placement = Self::ATTRS_BEFORE_NAME | Self::ATTRS_AFTER_NAME;
        flags & !(Self::HAS_ATTRS | Self::NOT_SPELLED | placement) == 0
            && (flags & placement == 0 || flags & Self::HAS_ATTRS != 0)
    }

    /// The `inline` written on this opening, if any.
    pub fn inline(&self) -> Option<Loc> {
        self.inline_kw.is_valid().then_some(self.inline_kw)
    }

    /// The `}` token closing this definition's body, if one was consumed.
    pub fn rbrace(&self) -> Option<Loc> {
        self.rbrace.is_valid().then_some(self.rbrace)
    }

    /// [`NamespaceHead::HAS_ATTRS`].
    pub const fn has_attrs(&self) -> bool {
        self.flags & Self::HAS_ATTRS != 0
    }

    /// [`NamespaceHead::NOT_SPELLED`].
    pub const fn not_spelled(&self) -> bool {
        self.flags & Self::NOT_SPELLED != 0
    }
}

/// One namespace-definition opening as the parser saw it (spec/ast.md
/// §19.4, WP-3875): one row per `Namespace` declaration the parser built
/// (each component of a nested `namespace a::b::c {` has its own row).
/// Every location is the raw [`Loc`] of the token the parser consumed
/// there, never mapped or repaired into another file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "independent namespace header flags")]
pub struct NamespaceDef {
    /// The `Namespace` declaration this opening built.
    pub decl: DeclId,
    /// The lexical parent declaration (`TranslationUnit`, enclosing
    /// `Namespace`, `LinkageSpec`, `Export`, ...).
    pub parent: DeclId,
    /// The definition's `namespace` keyword token.
    pub namespace_kw: Loc,
    /// The `inline` keyword written on this opening, if any.
    pub inline_kw: Option<Loc>,
    /// The name token span (`None` for an anonymous namespace).
    pub name: Option<Span>,
    /// The opening `{` token.
    pub lbrace: Loc,
    /// The closing `}` token (`None` when error recovery hit EOF without
    /// consuming one).
    pub rbrace: Option<Loc>,
    /// 0-based index of this component within its
    /// nested-namespace-definition (`0` for a single-component or
    /// anonymous namespace).
    pub component_index: u32,
    /// Number of components in the nested-namespace-definition (`1` for
    /// a single-component or anonymous namespace).
    pub component_count: u32,
    /// The first component's [`DeclId`] (equal to `decl` when
    /// `component_index == 0`).
    pub first_decl: DeclId,
    /// Whether an attribute-specifier was written in the header
    /// ([`NamespaceHead::HAS_ATTRS`]).
    pub has_attrs: bool,
    /// Whether an attribute-specifier precedes the name or, for an
    /// unnamed namespace, the opening brace.
    pub attrs_before_name: bool,
    /// Whether an attribute-specifier follows the last name.
    pub attrs_after_name: bool,
    /// Whether a header token was not spelled continuously in one file
    /// ([`NamespaceHead::NOT_SPELLED`]).
    pub not_spelled: bool,
}

/// Iterator over every [`NamespaceDef`] in a [`DeclExtents`] table, in
/// declaration order (spec/ast.md §19.4, WP-3875).
pub struct NamespaceDefs<'a> {
    extents: &'a DeclExtents,
    ast: &'a crate::Ast,
    pos: usize,
    group_start: usize,
    group_end: usize,
}

impl Iterator for NamespaceDefs<'_> {
    type Item = NamespaceDef;

    fn next(&mut self) -> Option<NamespaceDef> {
        let heads = &self.extents.ns_heads;
        if self.pos >= heads.len() {
            return None;
        }
        if self.pos >= self.group_end {
            self.group_start = self.pos;
            let kw = heads[self.pos].1.namespace_kw;
            self.group_end = self.pos + 1;
            while self.group_end < heads.len() && heads[self.group_end].1.namespace_kw == kw {
                self.group_end += 1;
            }
        }
        let k = self.pos;
        self.pos += 1;
        Some(self.extents.build_namespace_def(self.ast, k, self.group_start, self.group_end))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.extents.ns_heads.len() - self.pos;
        (rem, Some(rem))
    }
}

impl ExactSizeIterator for NamespaceDefs<'_> {}
impl FusedIterator for NamespaceDefs<'_> {}

impl fmt::Debug for NamespaceDefs<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NamespaceDefs").field("remaining", &self.len()).finish()
    }
}

/// A contiguous byte range `[start, end)` in one source file (spec/ast.md
/// §19.10, WP-3875).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct FileRange {
    /// The file holding the range.
    pub file: FileId,
    /// Byte offset of the first byte (inclusive).
    pub start: u32,
    /// Byte offset one past the last byte (exclusive; `start <= end`).
    pub end: u32,
}

impl FileRange {
    /// The slice of `sm.text(self.file)` covered by this range, or `None`
    /// if the offsets are not on UTF-8 boundaries or past EOF.
    pub fn text<'a>(&self, sm: &'a SourceManager) -> Option<&'a str> {
        sm.text(self.file).get(self.start as usize..self.end as usize)
    }

    /// The byte length of this range (`end - start`).
    pub const fn len(&self) -> u32 {
        self.end - self.start
    }

    /// True when `start == end`.
    pub const fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

/// Why a declaration or span has no single contiguous [`FileRange`]
/// (spec/ast.md §19.10, WP-3875). A range is never guessed or repaired
/// across files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
#[repr(u8)]
pub enum FileRangeError {
    /// The declaration has no extent row (recording was off, or the
    /// declaration is implicit or an instantiation).
    NoExtent,
    /// The declaration's tokens (after expanding macro invocations) lie in
    /// more than one file or more than one inclusion of a file.
    SpansFiles,
    /// A macro invocation contributing a token to the declaration has its
    /// start and end in different files or inclusions.
    MacroSpansFiles,
    /// A token has no real file location (invalid, unknown, or expanded
    /// directly inside a synthetic buffer such as `<built-in>`,
    /// `<command line>`, or `<scratch space>`).
    Synthetic,
    /// The span touches a file range or macro expansion recreated from a
    /// partial module-image location table, where uncarried interior
    /// `#include`/`#embed`/cross-file macro records are absent (use
    /// [`DeclExtents::decl_file_range`] / [`DeclExtents::decl_row_file_range`]
    /// to read an imported declaration's pre-computed verdict).
    Imported,
    /// The target buffer comes from a recorded or lazy module/snapshot file
    /// whose bytes on disk no longer match (modified, missing, or unreadable),
    /// so byte offsets against the buffer may not match the file on disk.
    StaleFile,
}

impl fmt::Display for FileRangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoExtent => f.write_str("declaration has no recorded extent"),
            Self::SpansFiles => f.write_str("declaration tokens span multiple files"),
            Self::MacroSpansFiles => f.write_str("macro invocation spans multiple files"),
            Self::Synthetic => f.write_str("token has no real file location"),
            Self::Imported => f.write_str("span touches partial module-image source records"),
            Self::StaleFile => {
                f.write_str("source file on disk does not match recorded module buffer")
            }
        }
    }
}

impl std::error::Error for FileRangeError {}

/// A position in the table, for rollback ([`DeclExtents::truncate`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtentMark(u32);

/// The table (spec/ast.md §19). Written into snapshots and carried in
/// module images.
#[derive(Clone, Debug, Default, kiln_snap::Snap)]
pub struct DeclExtents {
    on: bool,
    /// The rows, in recording order.
    rows: Vec<DeclExtent>,
    /// By declaration index: its first row + 1, or 0 for none. Grown on
    /// demand, so it ends at the last declaration with a row.
    index: Vec<u32>,
    /// The later rows of a declaration written more than once under one
    /// [`DeclId`] (a redeclaration the AST merges into the declaration it
    /// redeclares, an explicit instantiation of a specialization; WP-2470):
    /// `(first row, row)`, ascending.
    more: Vec<(u32, u32)>,
    /// The module and import declarations, in the order the parser saw
    /// them (WP-2091).
    modules: Vec<ModuleDeclExtent>,
    /// The written attributes of rows ([`WrittenAttr`]; WP-2541): `(row,
    /// attribute)`, ascending by row, a row's in source order.
    attrs: Vec<(u32, WrittenAttr)>,
    /// The header of each namespace opening ([`NamespaceHead`],
    /// spec/ast.md §19.4; WP-3850): `(opening, header)`, ascending by
    /// declaration; the openings of one nested definition are adjacent
    /// and share their `namespace` keyword.
    ns_heads: Vec<(DeclId, NamespaceHead)>,
    /// Pre-computed file-range verdicts for rows imported from a module
    /// image (spec/ast.md §19.10; WP-3875): `(row, verdict)`, ascending by
    /// `row`. Empty when no module-image rows were imported (0 bytes on
    /// parsed TUs and when off).
    imported_ranges: Vec<(u32, Result<FileRange, FileRangeError>)>,
}

impl DeclExtents {
    /// True when extents are recorded.
    #[inline]
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Turns recording on or off (rows already made stay).
    pub fn set_on(&mut self, on: bool) {
        self.on = on;
    }

    /// The number of rows (a template sharing its pattern's counts once;
    /// a declaration written more than once counts once per writing).
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// True when there are no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// `d`'s first row.
    fn first_row(&self, d: DeclId) -> Option<usize> {
        match self.index.get(d.index() as usize) {
            Some(&r) if r != 0 => Some(r as usize - 1),
            _ => None,
        }
    }

    /// The later rows of the declaration whose first row is `first`.
    fn more_of(&self, first: usize) -> &[(u32, u32)] {
        let f = first as u32;
        let lo = self.more.partition_point(|&(x, _)| x < f);
        let hi = self.more.partition_point(|&(x, _)| x <= f);
        &self.more[lo..hi]
    }

    /// `d`'s last row: that of the last declaration of it written.
    fn row_of(&self, d: DeclId) -> Option<usize> {
        let first = self.first_row(d)?;
        Some(self.more_of(first).last().map_or(first, |&(_, r)| r as usize))
    }

    /// The extents of declaration `d`, if it was parsed with recording
    /// on: the row of the last declaration of `d` written, when `d` was
    /// written more than once under one id ([`Self::rows_of`] has every
    /// one).
    pub fn get(&self, d: DeclId) -> Option<&DeclExtent> {
        self.row_of(d).map(|r| &self.rows[r])
    }

    /// Every row of declaration `d`, in source order: one per declaration
    /// of `d` written under this id (spec/ast.md §19.1; WP-2470).
    pub fn rows_of(&self, d: DeclId) -> impl Iterator<Item = &DeclExtent> + '_ {
        self.row_indices(d).map(|r| &self.rows[r])
    }

    /// The table indices of `d`'s rows, in source order.
    fn row_indices(&self, d: DeclId) -> impl Iterator<Item = usize> + '_ {
        let first = self.first_row(d);
        let more = first.map_or(&[][..], |f| self.more_of(f));
        first.into_iter().chain(more.iter().map(|&(_, r)| r as usize))
    }

    /// The written attributes of table row `r`.
    fn attrs_at(&self, r: usize) -> &[(u32, WrittenAttr)] {
        let r = r as u32;
        let lo = self.attrs.partition_point(|&(x, _)| x < r);
        let hi = self.attrs.partition_point(|&(x, _)| x <= r);
        &self.attrs[lo..hi]
    }

    /// The written attributes ([`WrittenAttr`]) of the `n`th row of `d`
    /// ([`Self::rows_of`] order), in source order: an explicit
    /// instantiation's (WP-2541); none for other rows.
    pub fn row_attrs(&self, d: DeclId, n: usize) -> impl Iterator<Item = WrittenAttr> + '_ {
        let at = self.row_indices(d).nth(n).map_or(&[][..], |r| self.attrs_at(r));
        at.iter().map(|&(_, a)| a)
    }

    /// Records `a` as written on `d`'s last row (the declaration being
    /// parsed); nothing when off or when `d` has no row.
    pub fn add_attr(&mut self, d: DeclId, a: WrittenAttr) {
        if !self.on {
            return;
        }
        let Some(r) = self.row_of(d) else { return };
        self.clear_imported_file_range(r);
        let r = r as u32;
        let at = self.attrs.partition_point(|&(x, _)| x <= r);
        self.attrs.insert(at, (r, a));
    }

    /// The header of namespace opening `d` (spec/ast.md §19.4; WP-3850),
    /// when it was parsed with recording on.
    pub fn namespace_head(&self, d: DeclId) -> Option<NamespaceHead> {
        let k = self.ns_heads.binary_search_by_key(&d, |&(x, _)| x).ok()?;
        Some(self.ns_heads[k].1)
    }

    /// The openings of the definition that opens `d`, in source order:
    /// `a`, `b`, `c` for any of them in `namespace a::b::c {`; `d` alone
    /// for a definition of one name; none without a header.
    pub fn namespace_openings(&self, d: DeclId) -> impl Iterator<Item = DeclId> + '_ {
        let (lo, hi) = self
            .ns_heads
            .binary_search_by_key(&d, |&(x, _)| x)
            .map_or((0, 0), |k| self.namespace_group_bounds(k));
        self.ns_heads[lo..hi].iter().map(|&(x, _)| x)
    }

    /// The half-open slice `[lo, hi)` of `ns_heads` for the definition
    /// containing `ns_heads[k]`.
    fn namespace_group_bounds(&self, k: usize) -> (usize, usize) {
        let kw = self.ns_heads[k].1.namespace_kw;
        let same = |&(_, h): &(DeclId, NamespaceHead)| h.namespace_kw == kw;
        let lo = self.ns_heads[..k].iter().rev().take_while(|x| same(x)).count();
        let hi = self.ns_heads[k + 1..].iter().take_while(|x| same(x)).count();
        (k - lo, k + 1 + hi)
    }

    /// Assembles the [`NamespaceDef`] for `ns_heads[k]` whose nested group
    /// is `ns_heads[group_start..group_end]`.
    fn build_namespace_def(
        &self,
        ast: &crate::Ast,
        k: usize,
        group_start: usize,
        group_end: usize,
    ) -> NamespaceDef {
        let (decl, h) = self.ns_heads[k];
        let ext = self.get(decl);
        let name = ext.map(|e| e.name).filter(|s| s.is_valid());
        let lbrace = ext.map_or(Loc::INVALID, |e| e.body.lo);
        let parent = ast.decls.lexical_ctx(decl).unwrap_or(ast.tu);
        NamespaceDef {
            decl,
            parent,
            namespace_kw: h.namespace_kw,
            inline_kw: h.inline(),
            name,
            lbrace,
            rbrace: h.rbrace(),
            component_index: u32::try_from(k - group_start).unwrap_or(u32::MAX),
            component_count: u32::try_from(group_end - group_start).unwrap_or(u32::MAX),
            first_decl: self.ns_heads[group_start].0,
            has_attrs: h.has_attrs(),
            attrs_before_name: h.flags & NamespaceHead::ATTRS_BEFORE_NAME != 0,
            attrs_after_name: h.flags & NamespaceHead::ATTRS_AFTER_NAME != 0,
            not_spelled: h.not_spelled(),
        }
    }

    /// The namespace-definition record of opening `d` (spec/ast.md §19.4;
    /// WP-3875), or `None` when `d` is not a recorded namespace opening or
    /// the table is off.
    pub fn namespace_def(&self, ast: &crate::Ast, d: DeclId) -> Option<NamespaceDef> {
        let k = self.ns_heads.binary_search_by_key(&d, |&(x, _)| x).ok()?;
        let (lo, hi) = self.namespace_group_bounds(k);
        Some(self.build_namespace_def(ast, k, lo, hi))
    }

    /// Every namespace-definition opening recorded in the table, in
    /// declaration order (spec/ast.md §19.4; WP-3875); empty when off.
    pub fn namespace_defs<'a>(&'a self, ast: &'a crate::Ast) -> NamespaceDefs<'a> {
        NamespaceDefs { extents: self, ast, pos: 0, group_start: 0, group_end: 0 }
    }

    /// Verifies the namespace-definition invariant (spec/ast.md §19.4;
    /// WP-3875): when recording is on, every non-implicit `Namespace`
    /// declaration with an extent row has a valid [`NamespaceDef`] whose
    /// fields agree with the AST, and every [`NamespaceDef`] names a
    /// `Namespace` declaration with an extent row.
    pub fn verify_namespace_defs(&self, ast: &crate::Ast) -> Result<(), String> {
        if !self.on {
            if !self.ns_heads.is_empty() {
                return Err("decl_extents is off but ns_heads is non-empty".to_owned());
            }
            return Ok(());
        }
        let mut expected = 0usize;
        for i in 1..=ast.decls.len() as u32 {
            let d = DeclId::new(i);
            let n = ast.decls.get(d);
            if n.kind() != DeclKind::Namespace
                || n.has(DeclFlags::IMPLICIT)
                || self.get(d).is_none()
            {
                continue;
            }
            expected += 1;
            let Some(def) = self.namespace_def(ast, d) else {
                return Err(format!("namespace {d:?} has an extent row but no NamespaceDef"));
            };
            if def.decl != d {
                return Err(format!("namespace {d:?}: NamespaceDef.decl mismatch {:?}", def.decl));
            }
            if !def.namespace_kw.is_valid() {
                return Err(format!("namespace {d:?}: invalid namespace_kw"));
            }
            if !def.lbrace.is_valid() {
                return Err(format!("namespace {d:?}: invalid lbrace"));
            }
            let is_named = n.name() != DeclName::EMPTY;
            if def.name.is_some() != is_named {
                return Err(format!(
                    "namespace {d:?}: name presence ({}) disagrees with AST ({is_named})",
                    def.name.is_some()
                ));
            }
            if def.component_count == 0 || def.component_index >= def.component_count {
                return Err(format!(
                    "namespace {d:?}: invalid component {}/{}",
                    def.component_index, def.component_count
                ));
            }
            if (def.component_index == 0) != (def.first_decl == d) {
                return Err(format!(
                    "namespace {d:?}: first_decl {:?} inconsistent with index {}",
                    def.first_decl, def.component_index
                ));
            }
            let want_parent = ast.decls.lexical_ctx(d).unwrap_or(ast.tu);
            if def.parent != want_parent {
                return Err(format!(
                    "namespace {d:?}: parent {:?} disagrees with lexical_ctx {want_parent:?}",
                    def.parent
                ));
            }
        }
        let actual = self.ns_heads.len();
        if actual != expected {
            return Err(format!(
                "namespace_defs count ({actual}) differs from written Namespace decls ({expected})"
            ));
        }
        for &(d, _) in &self.ns_heads {
            if ast.decls.get(d).kind() != DeclKind::Namespace || self.get(d).is_none() {
                return Err(format!("ns_heads entry {d:?} is not a written Namespace"));
            }
        }
        Ok(())
    }

    /// The `inline` keyword written on namespace opening `d` (spec/ast.md
    /// §19.4; WP-3850): its token location as the lexer gave it (a macro
    /// location when it comes from a macro: the source manager's
    /// `spelling_loc` and `expansion_loc` map it). `None` when the opening
    /// wrote none, even if the namespace is inline through an earlier
    /// opening ([namespace.def.general]/3), and without a header.
    pub fn written_inline(&self, d: DeclId) -> Option<Loc> {
        self.namespace_head(d)?.inline()
    }

    /// Records `h` as the header of namespace opening `d` (replacing
    /// one it has); nothing when off. The parser records a definition's
    /// openings together, before its body.
    pub fn set_namespace_head(&mut self, d: DeclId, h: NamespaceHead) {
        if !self.on {
            return;
        }
        match self.ns_heads.binary_search_by_key(&d, |&(x, _)| x) {
            Ok(k) => self.ns_heads[k].1 = h,
            Err(k) => self.ns_heads.insert(k, (d, h)),
        }
        if let Some(r) = self.first_row(d) {
            self.clear_imported_file_range(r);
        }
    }

    /// Records `rbrace` as the closing `}` token location of namespace
    /// opening `d`'s header (spec/ast.md §19.4; WP-3875); nothing when off
    /// or when `d` has no header.
    pub fn set_namespace_rbrace(&mut self, d: DeclId, rbrace: Loc) {
        if !self.on {
            return;
        }
        if let Ok(k) = self.ns_heads.binary_search_by_key(&d, |&(x, _)| x) {
            self.ns_heads[k].1.rbrace = rbrace;
            if let Some(r) = self.first_row(d) {
                self.clear_imported_file_range(r);
            }
        }
    }

    /// The smallest contiguous [`FileRange`] in one file covering `span`,
    /// expanding any macro token to its whole outermost macro invocation
    /// (spec/ast.md §19.10; WP-3875).
    pub fn span_file_range(span: Span, sm: &SourceManager) -> Result<FileRange, FileRangeError> {
        let (range_start, file, start, end) = expand_span(span, sm)?;
        check_interior(sm, range_start, start, end)?;
        if !sm.file_matches_disk(file) {
            return Err(FileRangeError::StaleFile);
        }
        Ok(FileRange { file, start, end })
    }

    /// The smallest contiguous [`FileRange`] in one file covering the
    /// `row_index`-th extent row of declaration `d` ([`Self::rows_of`]
    /// order), including whole outermost macro invocations (spec/ast.md
    /// §19.10; WP-3875). For a row imported from a module image, returns
    /// the verdict computed in the exporting unit without recomputing from
    /// partial import-side source records (verifying that an `Ok` target
    /// buffer matches the file on disk).
    pub fn decl_row_file_range(
        &self,
        d: DeclId,
        row_index: usize,
        sm: &SourceManager,
    ) -> Result<FileRange, FileRangeError> {
        let r = self.row_indices(d).nth(row_index).ok_or(FileRangeError::NoExtent)?;
        if let Ok(k) = self.imported_ranges.binary_search_by_key(&(r as u32), |&(x, _)| x) {
            return match self.imported_ranges[k].1 {
                Ok(fr) if !sm.file_matches_disk(fr.file) => Err(FileRangeError::StaleFile),
                other => other,
            };
        }
        let e = &self.rows[r];
        if !e.full.lo.is_valid() || !e.full.hi.is_valid() {
            return Err(FileRangeError::NoExtent);
        }
        let (range_start, file, mut start, mut end) = expand_span(e.full, sm)?;
        let spans = [e.own, e.name, e.body];
        for s in spans {
            if s.lo.is_valid() && s.hi.is_valid() {
                let (rs, _, s_lo, s_hi) = expand_span(s, sm)?;
                if rs != range_start {
                    return Err(FileRangeError::SpansFiles);
                }
                start = start.min(s_lo);
                end = end.max(s_hi);
            }
        }
        let mut locs = [e.qual, e.specs_end, Loc::INVALID, Loc::INVALID, Loc::INVALID];
        if row_index == 0
            && let Some(h) = self.namespace_head(d)
        {
            locs[2] = h.namespace_kw;
            locs[3] = h.inline_kw;
            locs[4] = h.rbrace;
        }
        for l in locs {
            if l.is_valid() {
                let (rs, _, l_lo, l_hi) = expand_loc(sm, l)?;
                if rs != range_start {
                    return Err(FileRangeError::SpansFiles);
                }
                start = start.min(l_lo);
                end = end.max(l_hi);
            }
        }
        for &(_, a) in self.attrs_at(r) {
            if a.span.lo.is_valid() && a.span.hi.is_valid() {
                let (rs, _, s_lo, s_hi) = expand_span(a.span, sm)?;
                if rs != range_start {
                    return Err(FileRangeError::SpansFiles);
                }
                start = start.min(s_lo);
                end = end.max(s_hi);
            }
        }
        check_interior(sm, range_start, start, end)?;
        if !sm.file_matches_disk(file) {
            return Err(FileRangeError::StaleFile);
        }
        Ok(FileRange { file, start, end })
    }

    /// The smallest contiguous [`FileRange`] in one file covering
    /// declaration `d`'s text (its last row, matching [`Self::get`]),
    /// including whole outermost macro invocations (spec/ast.md §19.10;
    /// WP-3875).
    pub fn decl_file_range(
        &self,
        d: DeclId,
        sm: &SourceManager,
    ) -> Result<FileRange, FileRangeError> {
        let count = self.row_indices(d).count();
        let last = count.checked_sub(1).ok_or(FileRangeError::NoExtent)?;
        self.decl_row_file_range(d, last, sm)
    }

    /// Records `verdict` as the pre-computed file-range verdict for `d`'s
    /// last row (imported from a module image, spec/ast.md §19.10;
    /// WP-3875); nothing when off or when `d` has no row.
    pub fn set_imported_file_range(
        &mut self,
        d: DeclId,
        verdict: Result<FileRange, FileRangeError>,
    ) {
        if !self.on {
            return;
        }
        let Some(r) = self.row_of(d) else { return };
        let r = r as u32;
        match self.imported_ranges.binary_search_by_key(&r, |&(x, _)| x) {
            Ok(k) => self.imported_ranges[k].1 = verdict,
            Err(k) => self.imported_ranges.insert(k, (r, verdict)),
        }
    }

    /// The stored imported file-range verdict for `d`'s `row_index`-th
    /// row, if it was imported from a module image.
    pub fn imported_file_range_at(
        &self,
        d: DeclId,
        row_index: usize,
    ) -> Option<Result<FileRange, FileRangeError>> {
        let r = self.row_indices(d).nth(row_index)? as u32;
        let k = self.imported_ranges.binary_search_by_key(&r, |&(x, _)| x).ok()?;
        Some(self.imported_ranges[k].1)
    }

    /// Every row, by declaration in declaration-id order, a declaration's
    /// rows in source order ([`Self::rows_of`]).
    pub fn iter(&self) -> impl Iterator<Item = (DeclId, &DeclExtent)> + '_ {
        self.index.iter().enumerate().filter(|(_, r)| **r != 0).flat_map(|(i, _)| {
            let d = DeclId::new(u32::try_from(i).unwrap_or(u32::MAX));
            self.rows_of(d).map(move |e| (d, e))
        })
    }

    /// Drops any stored imported file-range verdict for table row `r` (called
    /// when a row or its associated attributes/namespace header is mutated).
    fn clear_imported_file_range(&mut self, r: usize) {
        if !self.imported_ranges.is_empty()
            && let Ok(k) = self.imported_ranges.binary_search_by_key(&(r as u32), |&(x, _)| x)
        {
            let _ = self.imported_ranges.remove(k);
        }
    }

    /// Records `e` as `d`'s extents (replacing its last row); nothing
    /// when off.
    pub fn set(&mut self, d: DeclId, e: DeclExtent) {
        if !self.on {
            return;
        }
        if let Some(r) = self.row_of(d) {
            self.rows[r] = e;
            self.clear_imported_file_range(r);
            return;
        }
        let i = d.index() as usize;
        if self.index.len() <= i {
            self.index.resize(i + 1, 0);
        }
        self.rows.push(e);
        self.index[i] = u32::try_from(self.rows.len()).expect("extent table exhausted");
    }

    /// Starts a new, empty row for `d`, written by a later declaration of
    /// it under the same id (an explicit instantiation of a specialization
    /// declared before, a repeated explicit or partial specialization
    /// declaration, an opaque enumeration redeclared; WP-2470): the
    /// earlier rows stay, and the writes that follow (`set`, `entry`,
    /// `get_mut`) go to the new one. Nothing when off; the first row
    /// when `d` has none.
    pub fn redeclare(&mut self, d: DeclId) {
        if !self.on {
            return;
        }
        let Some(first) = self.first_row(d) else {
            self.set(d, DeclExtent::default());
            return;
        };
        self.rows.push(DeclExtent::default());
        let r = u32::try_from(self.rows.len() - 1).expect("extent table exhausted");
        // `r` is the largest row: it goes after `first`'s other rows.
        let f = first as u32;
        let at = self.more.partition_point(|&(x, _)| x <= f);
        self.more.insert(at, (f, r));
    }

    /// The module and import declarations' rows, in source order.
    pub fn module_decls(&self) -> &[ModuleDeclExtent] {
        &self.modules
    }

    /// Records a module or import declaration's row; nothing when off.
    pub fn push_module_decl(&mut self, e: ModuleDeclExtent) {
        if self.on {
            self.modules.push(e);
        }
    }

    /// Gives the table's spare capacity back (WP-2092): the parser calls
    /// it once the translation unit is parsed, when no more rows come.
    pub fn shrink_to_fit(&mut self) {
        self.rows.shrink_to_fit();
        self.index.shrink_to_fit();
        self.more.shrink_to_fit();
        self.modules.shrink_to_fit();
        self.attrs.shrink_to_fit();
        self.ns_heads.shrink_to_fit();
        self.imported_ranges.shrink_to_fit();
    }

    /// `d`'s row, created empty when it has none; `None` when off.
    pub fn entry(&mut self, d: DeclId) -> Option<&mut DeclExtent> {
        if !self.on {
            return None;
        }
        if self.row_of(d).is_none() {
            self.set(d, DeclExtent::default());
        }
        self.get_mut(d)
    }

    /// `alias` shares `d`'s row (a template and its pattern); nothing when
    /// `d` has none or `alias` has its own.
    pub fn share(&mut self, alias: DeclId, d: DeclId) {
        let Some(r) = self.index.get(d.index() as usize).copied().filter(|&r| r != 0) else {
            return;
        };
        let i = alias.index() as usize;
        if self.index.len() <= i {
            self.index.resize(i + 1, 0);
        }
        if self.index[i] == 0 {
            self.index[i] = r;
        }
    }

    /// True when `alias` shares `d`'s rows ([`Self::share`]).
    pub fn shares(&self, alias: DeclId, d: DeclId) -> bool {
        self.first_row(alias).is_some_and(|a| Some(a) == self.first_row(d))
    }

    /// Drops the rows not completed yet (no [`DeclExtent::full`]): the
    /// declarations a fatal error left open (spec/parse.md §2.9, WP-5444).
    pub fn drop_unfinished(&mut self) {
        let open = |e: &DeclExtent| !e.full.lo.is_valid();
        let rows = &self.rows;
        self.more.retain(|&(_, r)| !open(&rows[r as usize]));
        for x in &mut self.index {
            if *x != 0 && open(&rows[*x as usize - 1]) {
                *x = 0;
            }
        }
        while self.index.last() == Some(&0) {
            self.index.pop();
        }
        // A namespace's header is recorded before its body and its row at
        // its close: the header of one still open has no row.
        let mut heads = std::mem::take(&mut self.ns_heads);
        heads.retain(|&(d, _)| self.first_row(d).is_some());
        self.ns_heads = heads;
    }

    /// Drops every row, the table staying on as it is (WP-5444).
    pub fn drop_rows(&mut self) {
        *self = Self { on: self.on, ..Self::default() };
    }

    /// Drops `d`'s row, for a declaration the parse made and then
    /// discarded (the `void` of `(void)`): the row itself when it is the
    /// last one, else only `d`'s entry.
    pub fn forget(&mut self, d: DeclId) {
        let Some(r) = self.row_of(d) else { return };
        if let Some(k) = self.more.iter().position(|&(_, x)| x as usize == r) {
            // A later row of `d`: only it goes.
            self.more.remove(k);
            if r + 1 == self.rows.len() {
                self.rows.pop();
                self.attrs.retain(|&(x, _)| (x as usize) < r);
                self.imported_ranges.retain(|&(x, _)| (x as usize) < r);
            }
        } else if r + 1 == self.rows.len() {
            self.truncate(ExtentMark(r as u32));
        } else if let Some(x) = self.index.get_mut(d.index() as usize) {
            *x = 0;
        }
    }

    /// `d`'s row, to complete it (clearing any stored imported verdict on it).
    pub fn get_mut(&mut self, d: DeclId) -> Option<&mut DeclExtent> {
        let r = self.row_of(d)?;
        self.clear_imported_file_range(r);
        Some(&mut self.rows[r])
    }

    /// The table position now.
    pub fn mark(&self) -> ExtentMark {
        ExtentMark(self.rows.len() as u32)
    }

    /// Drops the rows recorded after `m` (a rolled-back parse leaves none
    /// behind).
    pub fn truncate(&mut self, m: ExtentMark) {
        let n = m.0;
        if n as usize >= self.rows.len() {
            return;
        }
        self.rows.truncate(n as usize);
        // A later row's first row is before it.
        self.more.retain(|&(_, r)| r < n);
        self.attrs.retain(|&(r, _)| r < n);
        self.imported_ranges.retain(|&(r, _)| r < n);
        for r in &mut self.index {
            if *r > n {
                *r = 0;
            }
        }
        while self.index.last() == Some(&0) {
            self.index.pop();
        }
    }

    /// The snapshot check: every index entry names a row, and no entry
    /// is past the decl arena (`decls` declarations, 1-based).
    pub fn check_restored(&self, decls: usize) -> Result<(), &'static str> {
        // Declaration indices are 1-based: `index` may reach `decls + 1`.
        if self.index.len() > decls + 1 {
            return Err("declaration extent index past the decl arena");
        }
        if self.index.iter().any(|&r| r as usize > self.rows.len()) {
            return Err("declaration extent index past its rows");
        }
        // A later row comes after its first row, inside the rows, and the
        // list ascends.
        let later_ok = self.more.iter().all(|&(f, r)| f < r && (r as usize) < self.rows.len())
            && self.more.windows(2).all(|w| w[0] < w[1]);
        if !later_ok {
            return Err("declaration extent later rows out of order");
        }
        let attrs_ok = self.attrs.iter().all(|&(r, _)| (r as usize) < self.rows.len())
            && self.attrs.windows(2).all(|w| w[0].0 <= w[1].0);
        if !attrs_ok {
            return Err("declaration extent attributes out of order");
        }
        let heads_ok = self
            .ns_heads
            .iter()
            .all(|&(d, h)| d.index() as usize <= decls && NamespaceHead::valid_flags(h.flags))
            && self.ns_heads.windows(2).all(|w| w[0].0 < w[1].0);
        if !heads_ok {
            return Err("namespace headers out of order");
        }
        let ranges_ok = self.imported_ranges.iter().all(|&(r, v)| {
            (r as usize) < self.rows.len()
                && match v {
                    Ok(fr) => fr.start <= fr.end,
                    Err(_) => true,
                }
        }) && self.imported_ranges.windows(2).all(|w| w[0].0 < w[1].0);
        if !ranges_ok {
            return Err("declaration extent imported ranges out of order");
        }
        if self.modules.iter().any(|m| m.before as usize > decls + 1) {
            return Err("module declaration extent past the decl arena");
        }
        Ok(())
    }

    /// Snapshot check against the restored [`SourceManager`]: every `Ok`
    /// entry in `imported_ranges` names an existing buffer in `sm` and lies
    /// within that buffer's byte length.
    pub fn check_restored_files(&self, sm: &SourceManager) -> Result<(), &'static str> {
        for &(_, v) in &self.imported_ranges {
            if let Ok(fr) = v {
                let Some(len) = sm.file_len(fr.file) else {
                    return Err("declaration extent imported range names an unknown file");
                };
                if fr.start > fr.end || fr.end > len {
                    return Err("declaration extent imported range past end of file");
                }
            }
        }
        Ok(())
    }

    /// The memory row (`decl_extents`), only when recording is on.
    pub fn mem_row(&self) -> Option<MemRow> {
        if !self.on {
            return None;
        }
        let sz = size_of::<DeclExtent>() as u64;
        let msz = size_of::<ModuleDeclExtent>() as u64;
        let asz = size_of::<(u32, WrittenAttr)>() as u64;
        let hsz = size_of::<(DeclId, NamespaceHead)>() as u64;
        let rsz = size_of::<(u32, Result<FileRange, FileRangeError>)>() as u64;
        Some(MemRow::new(
            "decl_extents",
            (self.rows.len() + self.modules.len()) as u64,
            self.rows.len() as u64 * sz
                + self.index.len() as u64 * 4
                + self.more.len() as u64 * 8
                + self.modules.len() as u64 * msz
                + self.attrs.len() as u64 * asz
                + self.ns_heads.len() as u64 * hsz
                + self.imported_ranges.len() as u64 * rsz,
            self.rows.capacity() as u64 * sz
                + self.index.capacity() as u64 * 4
                + self.more.capacity() as u64 * 8
                + self.modules.capacity() as u64 * msz
                + self.attrs.capacity() as u64 * asz
                + self.ns_heads.capacity() as u64 * hsz
                + self.imported_ranges.capacity() as u64 * rsz,
        ))
    }

    /// The dump of namespace opening `d`'s header (§19.4, WP-3850, WP-3875):
    /// ` ns=` (and ` ns-exp=`), ` inline=` (and ` inline-exp=`),
    /// ` rbrace=` (and ` rbrace-exp=`, or ` rbrace=none`),
    /// ` nested=<i>/<n>`, ` parent=<Kind>`, ` header-attrs`,
    /// ` attrs-before-name`, ` attrs-after-name`, ` header-unspelled`.
    fn dump_head(
        &self,
        ast: &crate::Ast,
        d: DeclId,
        sm: &SourceManager,
        pos: &dyn Fn(Loc) -> String,
        out: &mut String,
    ) {
        let Some(def) = self.namespace_def(ast, d) else { return };
        let _ = write!(out, " ns={}", pos(def.namespace_kw));
        if sm.is_macro_loc(def.namespace_kw) {
            let _ = write!(out, " ns-exp={}", pos(sm.expansion_loc(def.namespace_kw)));
        }
        if let Some(kw) = def.inline_kw {
            let _ = write!(out, " inline={}", pos(kw));
            if sm.is_macro_loc(kw) {
                let _ = write!(out, " inline-exp={}", pos(sm.expansion_loc(kw)));
            }
        }
        match def.rbrace {
            Some(rb) => {
                let _ = write!(out, " rbrace={}", pos(rb));
                if sm.is_macro_loc(rb) {
                    let _ = write!(out, " rbrace-exp={}", pos(sm.expansion_loc(rb)));
                }
            }
            None => out.push_str(" rbrace=none"),
        }
        if def.component_count > 1 {
            let _ = write!(out, " nested={}/{}", def.component_index, def.component_count);
        }
        let parent_kind = ast.decls.get(def.parent).kind();
        if matches!(parent_kind, DeclKind::LinkageSpec | DeclKind::Export) {
            let _ = write!(out, " parent={parent_kind:?}");
        }
        if def.has_attrs {
            out.push_str(" header-attrs");
        }
        if def.attrs_before_name {
            out.push_str(" attrs-before-name");
        }
        if def.attrs_after_name {
            out.push_str(" attrs-after-name");
        }
        if def.not_spelled {
            out.push_str(" header-unspelled");
        }
    }

    /// The dump (spec/ast.md §19.7): one line per declaration with
    /// extents, in declaration-id order; a module or import declaration's
    /// line comes before the row of the first declaration made after it.
    #[expect(clippy::disallowed_methods, reason = "position: decl-extents dump output")]
    pub fn dump(&self, ast: &crate::Ast, sm: &SourceManager, main: Option<FileId>) -> String {
        let names = crate::diag_names::DiagNames::new(ast, Some(sm), 22)
            .closures_as_lambda()
            .exact_floats();
        let pos = |loc: Loc| -> String {
            match sm.line_col(sm.spelling_loc(loc)) {
                Some(lc) if Some(lc.file) == main => format!("{}:{}", lc.line, lc.col),
                Some(lc) => {
                    let n = sm.file_name(lc.file);
                    let base = n.rsplit(['/', '\\']).next().unwrap_or(n);
                    format!("{base}:{}:{}", lc.line, lc.col)
                }
                None => "?".to_string(),
            }
        };
        let range = |s: Span| -> String { format!("{}-{}", pos(s.lo), pos(s.hi)) };
        let mut out = String::new();
        let mut mods = self.modules.iter().peekable();
        let module_line = |out: &mut String, m: &ModuleDeclExtent| {
            let text = |s: Span| sm.span_text(s).unwrap_or("?");
            let spelled = match (m.name.lo.is_valid(), m.partition.lo.is_valid()) {
                (true, true) => Span::new(m.name.lo, m.partition.hi),
                (true, false) => m.name,
                (false, _) => m.partition,
            };
            let end = if m.semi.lo.is_valid() { ";" } else { "-" };
            let _ = write!(
                out,
                "{} '{}'  full={} {end}",
                m.kind.spelling(),
                if spelled.lo.is_valid() { text(spelled) } else { "" },
                range(m.full)
            );
            for (label, s) in [
                ("export", m.export),
                ("keyword", m.keyword),
                ("name", m.name),
                ("partition", m.partition),
                ("attrs", m.attrs),
            ] {
                if s.lo.is_valid() {
                    let _ = write!(out, " {label}={} '{}'", range(s), text(s));
                }
            }
            out.push('\n');
        };
        let rows = self.index.iter().enumerate().filter(|(_, r)| **r != 0).flat_map(|(i, _)| {
            let d = DeclId::new(u32::try_from(i).unwrap_or(u32::MAX));
            self.row_indices(d).map(move |r| (d, r))
        });
        for (d, r) in rows {
            let e = &self.rows[r];
            while let Some(m) = mods.next_if(|m| m.before <= d.index()) {
                module_line(&mut out, m);
            }
            let n = ast.decls.get(d);
            let mut name = String::new();
            let scoped = n.kind() != DeclKind::ParmVar;
            names.write_decl_name(d, scoped, &mut name);
            if name.is_empty() || name.ends_with("::") {
                name.push_str(if n.kind() == DeclKind::Namespace {
                    "(anonymous namespace)"
                } else {
                    "(anonymous)"
                });
            }
            let name = strip_lambda_dirs(&name);
            let _ =
                write!(out, "{:?} '{name}'  full={} {}", n.kind(), range(e.full), e.end.spelling());
            if e.own != e.full && e.own.lo.is_valid() {
                let _ = write!(out, " own={}", range(e.own));
            }
            if e.name.lo.is_valid() {
                let text = sm.span_text(e.name).unwrap_or("?");
                let _ = write!(out, " name={} '{text}'", range(e.name));
            }
            if e.qual.is_valid() {
                let _ = write!(out, " qual={}", pos(e.qual));
            }
            if e.body.lo.is_valid() {
                let _ = write!(out, " body={}", range(e.body));
            }
            if e.specs_end.is_valid() {
                let _ = write!(out, " specs-end={}", pos(e.specs_end));
            }
            if sm.is_macro_loc(e.full.lo) {
                let _ = write!(out, " exp={}", pos(sm.expansion_loc(e.full.lo)));
            }
            self.dump_head(ast, d, sm, &pos, &mut out);
            for &(_, a) in self.attrs_at(r) {
                let _ = write!(out, " attr={}@{}", written_attr_name(a), range(a.span));
            }
            out.push('\n');
        }
        for m in mods {
            module_line(&mut out, m);
        }
        out
    }
}

/// Bound on macro-expansion walks (same guard as `kiln_source::editable`).
const MAX_MACRO_DEPTH: u32 = 4096;

/// True when `file` is a synthetic preprocessor buffer with no user file
/// backing (`<built-in>`, `<command line>`, `<scratch space>`).
#[expect(clippy::disallowed_methods, reason = "position: synthetic buffer check")]
fn is_synthetic_file(sm: &SourceManager, file: FileId) -> bool {
    sm.is_virtual(file)
        && matches!(sm.file_name(file), "<built-in>" | "<command line>" | "<scratch space>")
}

/// Resolves a file `Loc` into `(range_start, file, byte_offset)`, rejecting
/// invalid, unknown, synthetic, and partial image-recreated buffers.
fn resolve_file_loc(sm: &SourceManager, loc: Loc) -> Result<(Loc, FileId, u32), FileRangeError> {
    if !loc.is_file() {
        return Err(FileRangeError::Synthetic);
    }
    let (range_start, _) = sm.entry_bounds(loc).ok_or(FileRangeError::Synthetic)?;
    let (file, off) = sm.offset_of(loc).ok_or(FileRangeError::Synthetic)?;
    if is_synthetic_file(sm, file) {
        return Err(FileRangeError::Synthetic);
    }
    if sm.is_partial_entry(range_start) {
        return Err(FileRangeError::Imported);
    }
    Ok((range_start, file, off))
}

/// Maps one token `Loc` to `(range_start, file, start, end)`:
/// - a file `Loc` maps to `(range_start, file, off, off)`;
/// - a macro `Loc` walks outward to its outermost macro invocation in one
///   file, returning `(range_start, file, inv_start, inv_end)` or
///   [`FileRangeError::MacroSpansFiles`] if the invocation's bounds are not
///   in one file/inclusion.
fn expand_loc(sm: &SourceManager, loc: Loc) -> Result<(Loc, FileId, u32, u32), FileRangeError> {
    if !loc.is_valid() {
        return Err(FileRangeError::Synthetic);
    }
    if !loc.is_macro() {
        let (rs, file, off) = resolve_file_loc(sm, loc)?;
        return Ok((rs, file, off, off));
    }
    let mut lo = loc;
    for _ in 0..MAX_MACRO_DEPTH {
        if !lo.is_macro() {
            break;
        }
        let e = sm.expansion_info(lo).ok_or(FileRangeError::Synthetic)?;
        if sm.is_partial_entry(e.base) {
            return Err(FileRangeError::Imported);
        }
        if e.kind == ExpansionKind::Embed {
            return Err(FileRangeError::SpansFiles);
        }
        lo = match e.kind {
            ExpansionKind::Macro { name }
                if name.lo.is_file()
                    && e.expansion.lo.is_file()
                    && name.lo != e.expansion.lo
                    && sm.same_entry_distance(name.lo, e.expansion.lo).is_some() =>
            {
                name.lo
            }
            _ => e.expansion.lo,
        };
    }
    if lo.is_macro() {
        return Err(FileRangeError::Synthetic);
    }
    let mut hi = loc;
    for _ in 0..MAX_MACRO_DEPTH {
        if !hi.is_macro() {
            break;
        }
        let e = sm.expansion_info(hi).ok_or(FileRangeError::Synthetic)?;
        if sm.is_partial_entry(e.base) {
            return Err(FileRangeError::Imported);
        }
        hi = e.expansion.hi;
    }
    if hi.is_macro() {
        return Err(FileRangeError::Synthetic);
    }
    let (r_lo, f_lo, off_lo) = resolve_file_loc(sm, lo)?;
    let (r_hi, _, off_hi) = resolve_file_loc(sm, hi)?;
    if r_lo != r_hi || off_lo > off_hi {
        return Err(FileRangeError::MacroSpansFiles);
    }
    Ok((r_lo, f_lo, off_lo, off_hi))
}

/// Maps a token `Span` to `(range_start, file, start, end)`, expanding any
/// macro end to its whole outermost invocation.
fn expand_span(span: Span, sm: &SourceManager) -> Result<(Loc, FileId, u32, u32), FileRangeError> {
    let (r1, f1, s1, e1) = expand_loc(sm, span.lo)?;
    let (r2, _, s2, e2) = expand_loc(sm, span.hi)?;
    if r1 != r2 || s1 > e2 {
        return Err(FileRangeError::SpansFiles);
    }
    Ok((r1, f1, s1.min(s2), e1.max(e2)))
}

/// Checks that the interior of `[range_start + start, range_start + end)` does
/// not cross a cross-file macro invocation, an `#include`, or an `#embed`
/// (spec/ast.md §19.10).
fn check_interior(
    sm: &SourceManager,
    range_start: Loc,
    start: u32,
    end: u32,
) -> Result<(), FileRangeError> {
    let lo = range_start.with_offset(start);
    let hi = range_start.with_offset(end);
    if sm.has_cross_file_macro_in(lo, hi) {
        return Err(FileRangeError::MacroSpansFiles);
    }
    if sm.has_inclusion_or_embed_in(lo, hi) {
        return Err(FileRangeError::SpansFiles);
    }
    Ok(())
}

/// `name` with the directories of each `(lambda at path:L:C)` dropped,
/// so a dump does not depend on where the file is.
fn strip_lambda_dirs(name: &str) -> String {
    const AT: &str = "(lambda at ";
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(i) = rest.find(AT) {
        out.push_str(&rest[..i + AT.len()]);
        rest = &rest[i + AT.len()..];
        let end = rest.find(')').unwrap_or(rest.len());
        let path = &rest[..end];
        let cut = path.rfind(['/', '\\']).map_or(0, |k| k + 1);
        rest = &rest[cut..];
    }
    out.push_str(rest);
    out
}

/// The dump's name of a written attribute: clang's attribute class name
/// without `Attr`, or `kind<N>`.
fn written_attr_name(a: WrittenAttr) -> String {
    let node = crate::attr::AttrNode {
        kind: a.kind,
        syntax: a.syntax,
        flags: 0,
        loc: Loc::INVALID,
        a: 0,
        b: 0,
    };
    crate::dump::attrs::class_name(&node).map_or_else(|| format!("kind{}", a.kind.0), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(lo: u32, hi: u32) -> DeclExtent {
        DeclExtent {
            full: Span::new(Loc::from_raw(lo), Loc::from_raw(hi)),
            end: DeclEnd::Semi,
            ..DeclExtent::default()
        }
    }

    #[test]
    fn row_is_48_bytes() {
        assert_eq!(size_of::<DeclExtent>(), 48);
        assert_eq!(size_of::<ModuleDeclExtent>(), 64);
    }

    #[test]
    fn module_rows_only_when_on_and_shrink() {
        let mut t = DeclExtents::default();
        t.push_module_decl(ModuleDeclExtent::default());
        assert!(t.module_decls().is_empty());
        t.set_on(true);
        for i in 1..=5 {
            t.set(row_id(i), row(i, i + 1));
        }
        t.push_module_decl(ModuleDeclExtent { before: 9, ..ModuleDeclExtent::default() });
        assert_eq!(t.module_decls().len(), 1);
        assert!(t.rows.capacity() > t.rows.len());
        t.shrink_to_fit();
        assert_eq!(t.rows.capacity(), t.rows.len());
        assert_eq!(t.index.capacity(), t.index.len());
        let m = t.mem_row().map(|r| (r.live_bytes, r.reserved_bytes));
        assert!(m.is_some_and(|(b, r)| b == r), "{m:?}");
        // A module row's position must be inside the arena.
        assert_eq!(t.check_restored(8), Ok(()));
        assert!(t.check_restored(7).is_err());
    }

    #[test]
    fn off_records_nothing() {
        let mut t = DeclExtents::default();
        assert!(!t.is_on());
        t.set(DeclId::new(3), row(1, 2));
        assert!(t.is_empty());
        assert!(t.get(DeclId::new(3)).is_none());
        assert!(t.mem_row().is_none());
        assert_eq!(t.rows.capacity(), 0);
        assert_eq!(t.index.capacity(), 0);
    }

    #[test]
    fn set_replaces_and_share_aliases() {
        let mut t = DeclExtents::default();
        t.set_on(true);
        let (pattern, templ) = (DeclId::new(4), DeclId::new(9));
        t.set(pattern, row(1, 5));
        t.set(pattern, row(1, 6));
        assert_eq!(t.len(), 1);
        t.share(templ, pattern);
        assert_eq!(t.get(templ), t.get(pattern));
        assert_eq!(t.get(templ).map(|e| e.full.hi), Some(Loc::from_raw(6)));
        // A shared row is completed once for both.
        if let Some(e) = t.get_mut(pattern) {
            e.end = DeclEnd::Brace;
        }
        assert_eq!(t.get(templ).map(|e| e.end), Some(DeclEnd::Brace));
        let ids: Vec<_> = t.iter().map(|(d, _)| d).collect();
        assert_eq!(ids, [pattern, templ]);
        assert_eq!(t.get(row_id(5)), None);
    }

    fn row_id(i: u32) -> DeclId {
        DeclId::new(i)
    }

    #[test]
    fn semi_and_prefix() {
        let mut e = row(10, 20);
        assert_eq!(e.semi(), Some(Span::new(Loc::from_raw(19), Loc::from_raw(20))));
        e.end = DeclEnd::Brace;
        assert_eq!(e.semi(), None);
        assert_eq!(e.prefix(), None);
        e.specs_end = Loc::from_raw(13);
        assert_eq!(e.prefix(), Some(Span::new(Loc::from_raw(10), Loc::from_raw(13))));
        e.name = Span::new(Loc::from_raw(15), Loc::from_raw(16));
        assert_eq!(e.qualified_name(), e.name);
        e.qual = Loc::from_raw(14);
        assert_eq!(e.qualified_name(), Span::new(Loc::from_raw(14), Loc::from_raw(16)));
    }

    #[test]
    fn forget_drops_a_discarded_declaration() {
        let mut t = DeclExtents::default();
        t.set_on(true);
        let (a, b) = (DeclId::new(2), DeclId::new(3));
        t.set(a, row(1, 2));
        t.set(b, row(3, 4));
        // The last row goes with its entry.
        t.forget(b);
        assert_eq!(t.len(), 1);
        assert!(t.get(b).is_none());
        t.set(b, row(3, 4));
        // An earlier row stays, unreachable.
        t.forget(a);
        assert!(t.get(a).is_none());
        assert_eq!(t.get(b).map(|e| e.full.hi), Some(Loc::from_raw(4)));
        assert_eq!(t.iter().count(), 1);
        t.forget(a);
    }

    #[test]
    fn redeclare_keeps_every_row() {
        let mut t = DeclExtents::default();
        t.redeclare(row_id(3));
        assert!(t.is_empty());
        t.set_on(true);
        let (a, b, alias) = (row_id(3), row_id(5), row_id(6));
        // No row yet: the first one.
        t.redeclare(a);
        t.set(a, row(1, 2));
        t.set(b, row(3, 4));
        t.share(alias, b);
        t.redeclare(a);
        t.set(a, row(5, 6));
        t.redeclare(b);
        t.set(b, row(7, 8));
        t.redeclare(a);
        t.set(a, row(9, 10));
        let his = |t: &DeclExtents, d| t.rows_of(d).map(|e| e.full.hi.to_raw()).collect::<Vec<_>>();
        assert_eq!(his(&t, a), [2, 6, 10]);
        assert_eq!(his(&t, b), [4, 8]);
        // A template sharing its pattern's row shares its later rows.
        assert_eq!(his(&t, alias), [4, 8]);
        assert_eq!(t.get(a).map(|e| e.full.hi.to_raw()), Some(10));
        assert_eq!(t.len(), 5);
        let all: Vec<_> = t.iter().map(|(d, e)| (d.index(), e.full.hi.to_raw())).collect();
        assert_eq!(all, [(3, 2), (3, 6), (3, 10), (5, 4), (5, 8), (6, 4), (6, 8)]);
        assert_eq!(t.check_restored(6), Ok(()));
        // The last declaration made and dropped takes only its row.
        t.forget(a);
        assert_eq!(his(&t, a), [2, 6]);
        let m = t.mark();
        t.redeclare(b);
        t.set(b, row(11, 12));
        t.truncate(m);
        assert_eq!(his(&t, b), [4, 8]);
        t.shrink_to_fit();
        let m = t.mem_row().map(|r| (r.live_bytes, r.reserved_bytes));
        assert!(m.is_some_and(|(b, r)| b == r), "{m:?}");
    }

    #[test]
    fn lambda_names_lose_their_directories() {
        assert_eq!(strip_lambda_dirs("(lambda at /a/b/t.cpp:1:2)::w"), "(lambda at t.cpp:1:2)::w");
        assert_eq!(strip_lambda_dirs("N::f"), "N::f");
    }

    #[test]
    fn truncate_drops_later_rows_and_their_aliases() {
        let mut t = DeclExtents::default();
        t.set_on(true);
        t.set(row_id(2), row(1, 2));
        let m = t.mark();
        t.set(row_id(7), row(3, 4));
        t.share(row_id(8), row_id(7));
        t.truncate(m);
        assert_eq!(t.len(), 1);
        assert!(t.get(row_id(7)).is_none() && t.get(row_id(8)).is_none());
        assert!(t.get(row_id(2)).is_some());
        // Declaration 2 needs an arena of at least two declarations.
        assert_eq!(t.check_restored(2), Ok(()));
        assert!(t.check_restored(1).is_err());
    }

    /// The header of a namespace opening (spec/ast.md §19.4, WP-3850,
    /// WP-3875): nothing when off, one per opening kept in declaration
    /// order, the openings of one definition grouped by their `namespace`
    /// keyword, `rbrace` recorded, and counted in the memory row.
    #[test]
    fn namespace_heads_group_by_definition() {
        let l = |x| Loc::from_raw(x);
        let head = |kw, inl| NamespaceHead {
            namespace_kw: l(kw),
            inline_kw: inl,
            rbrace: Loc::INVALID,
            flags: 0,
        };
        assert_eq!(size_of::<NamespaceHead>(), 16);
        assert_eq!(size_of::<(DeclId, NamespaceHead)>(), 20);
        assert_eq!(size_of::<FileRange>(), 12);
        let mut t = DeclExtents::default();
        t.set_namespace_head(row_id(2), head(1, Loc::INVALID));
        t.set_namespace_rbrace(row_id(2), l(8));
        assert_eq!(t.namespace_head(row_id(2)), None, "off");
        t.set_on(true);
        let before = t.mem_row().map(|r| r.live_bytes);
        // `namespace a::inline b {` (2, 3) and a later `namespace n {`
        // (5), recorded out of order (an importer may), kept in order.
        t.set_namespace_head(row_id(5), head(9, Loc::INVALID));
        t.set_namespace_head(row_id(2), head(1, Loc::INVALID));
        t.set_namespace_head(row_id(3), head(1, l(4)));
        t.set_namespace_rbrace(row_id(2), l(8));
        t.set_namespace_rbrace(row_id(3), l(8));
        t.set_namespace_rbrace(row_id(5), l(12));
        assert_eq!(t.written_inline(row_id(3)), Some(l(4)));
        assert_eq!(t.written_inline(row_id(2)), None);
        assert_eq!(t.namespace_head(row_id(2)).and_then(|h| h.rbrace()), Some(l(8)));
        assert_eq!(t.namespace_head(row_id(5)).and_then(|h| h.rbrace()), Some(l(12)));
        let of = |d| t.namespace_openings(row_id(d)).map(DeclId::index).collect::<Vec<_>>();
        assert_eq!(of(2), [2, 3]);
        assert_eq!(of(3), [2, 3]);
        assert_eq!(of(5), [5]);
        assert!(of(4).is_empty());
        assert_eq!(t.mem_row().map(|r| r.live_bytes), before.map(|b| b + 3 * 20));
        assert_eq!(t.check_restored(5), Ok(()));
        assert!(t.check_restored(4).is_err());
        let h = NamespaceHead { flags: NamespaceHead::HAS_ATTRS, ..head(1, Loc::INVALID) };
        assert!(h.has_attrs() && !h.not_spelled());
    }

    #[test]
    fn imported_file_ranges_preserve_verdicts_and_rollback() {
        let sm = SourceManager::new();
        let file =
            sm.add_virtual("m.cppm", "export module m;\nexport int x;\n".to_owned()).unwrap();
        let ok_range = FileRange { file, start: 17, end: 30 };
        let mut table = DeclExtents::default();
        table.set_imported_file_range(row_id(2), Err(FileRangeError::SpansFiles));
        assert!(table.imported_ranges.is_empty());
        assert_eq!(table.imported_ranges.capacity(), 0);

        table.set_on(true);
        let (decl_a, decl_b, alias) = (row_id(2), row_id(3), row_id(4));
        table.set(decl_a, row(1, 2));
        table.set_imported_file_range(decl_a, Err(FileRangeError::SpansFiles));
        table.set(decl_b, row(3, 4));
        table.set_imported_file_range(decl_b, Ok(ok_range));
        table.share(alias, decl_b);

        // Stored verdicts are returned directly without consulting `sm`.
        assert_eq!(table.decl_file_range(decl_a, &sm), Err(FileRangeError::SpansFiles));
        assert_eq!(table.decl_file_range(decl_b, &sm), Ok(ok_range));
        assert_eq!(table.decl_file_range(alias, &sm), Ok(ok_range));
        assert_eq!(table.imported_file_range_at(alias, 0), Some(Ok(ok_range)));

        // Redeclaring adds a new row with its own verdict (or none).
        let mark = table.mark();
        table.redeclare(decl_a);
        table.set(decl_a, row(5, 6));
        table.set_imported_file_range(decl_a, Err(FileRangeError::MacroSpansFiles));
        assert_eq!(table.decl_row_file_range(decl_a, 0, &sm), Err(FileRangeError::SpansFiles));
        assert_eq!(table.decl_row_file_range(decl_a, 1, &sm), Err(FileRangeError::MacroSpansFiles));
        assert_eq!(table.decl_file_range(decl_a, &sm), Err(FileRangeError::MacroSpansFiles));
        assert_eq!(table.check_restored(4), Ok(()));

        // Rollback drops the later row's verdict while keeping the first.
        table.truncate(mark);
        assert_eq!(table.decl_file_range(decl_a, &sm), Err(FileRangeError::SpansFiles));
        assert_eq!(table.imported_ranges.len(), 2);

        // Overwriting a row via `set` clears any stale imported verdict.
        table.set(decl_a, row(1, 2));
        assert_eq!(table.imported_file_range_at(decl_a, 0), None);
        table.shrink_to_fit();
        let mem = table.mem_row().map(|r| (r.live_bytes, r.reserved_bytes));
        assert!(mem.is_some_and(|(live, res)| live == res), "{mem:?}");
    }

    #[test]
    fn mutating_imported_row_clears_stored_verdict() {
        let mut table = DeclExtents::default();
        table.set_on(true);
        let d = row_id(2);
        table.set(d, row(1, 2));

        table.set_imported_file_range(d, Err(FileRangeError::SpansFiles));
        let _ = table.get_mut(d);
        assert_eq!(table.imported_file_range_at(d, 0), None, "get_mut must clear verdict");

        table.set_imported_file_range(d, Err(FileRangeError::SpansFiles));
        let _ = table.entry(d);
        assert_eq!(table.imported_file_range_at(d, 0), None, "entry must clear verdict");

        table.set_imported_file_range(d, Err(FileRangeError::SpansFiles));
        table.add_attr(
            d,
            WrittenAttr {
                kind: crate::attr::AttrKind(0),
                syntax: crate::attr::AttrSyntax::Cxx11,
                span: Span::new(Loc::from_raw(1), Loc::from_raw(2)),
            },
        );
        assert_eq!(table.imported_file_range_at(d, 0), None, "add_attr must clear verdict");

        table.set_imported_file_range(d, Err(FileRangeError::SpansFiles));
        table.set_namespace_head(
            d,
            NamespaceHead {
                namespace_kw: Loc::from_raw(1),
                inline_kw: Loc::INVALID,
                rbrace: Loc::INVALID,
                flags: 0,
            },
        );
        assert_eq!(
            table.imported_file_range_at(d, 0),
            None,
            "set_namespace_head must clear verdict"
        );

        table.set_imported_file_range(d, Err(FileRangeError::SpansFiles));
        table.set_namespace_rbrace(d, Loc::from_raw(2));
        assert_eq!(
            table.imported_file_range_at(d, 0),
            None,
            "set_namespace_rbrace must clear verdict"
        );
    }

    #[test]
    fn imported_range_snapshot_round_trip_and_file_bounds() {
        let sm = SourceManager::new();
        let file = sm.add_virtual("m.cppm", "int x;\n".to_owned()).unwrap();
        let mut table = DeclExtents::default();
        table.set_on(true);
        let (a, b) = (row_id(2), row_id(3));
        table.set(a, row(1, 2));
        table.set_imported_file_range(a, Ok(FileRange { file, start: 0, end: 6 }));
        table.set(b, row(3, 4));
        table.set_imported_file_range(b, Err(FileRangeError::SpansFiles));

        let mut w = kiln_snap::Writer::canonical();
        w.put(&table);
        let bytes = w.into_bytes();
        let mut r = kiln_snap::Reader::new(&bytes);
        let restored: DeclExtents = r.get().expect("round-trip DeclExtents");
        r.finish().expect("no trailing bytes");
        assert_eq!(restored.check_restored(3), Ok(()));
        assert_eq!(restored.check_restored_files(&sm), Ok(()));
        assert_eq!(
            restored.imported_file_range_at(a, 0),
            Some(Ok(FileRange { file, start: 0, end: 6 }))
        );
        assert_eq!(restored.imported_file_range_at(b, 0), Some(Err(FileRangeError::SpansFiles)));

        // Out-of-bounds FileId and end > file_len must be rejected.
        let sm2 = SourceManager::new();
        let _ = sm2.add_virtual("a.cpp", String::new()).unwrap();
        let oob_file = sm2.add_virtual("b.cpp", String::new()).unwrap();
        let mut bad_file = table.clone();
        bad_file.set_imported_file_range(a, Ok(FileRange { file: oob_file, start: 0, end: 1 }));
        assert!(bad_file.check_restored_files(&sm).is_err(), "out-of-bounds FileId must fail");

        let mut bad_end = table.clone();
        bad_end.set_imported_file_range(a, Ok(FileRange { file, start: 0, end: 99 }));
        assert!(bad_end.check_restored_files(&sm).is_err(), "end > file_len must fail");

        let mut bad_order = table.clone();
        bad_order.set_imported_file_range(a, Ok(FileRange { file, start: 5, end: 2 }));
        assert!(bad_order.check_restored(3).is_err(), "start > end must fail");
        assert!(bad_order.check_restored_files(&sm).is_err(), "start > end must fail");
    }
}
