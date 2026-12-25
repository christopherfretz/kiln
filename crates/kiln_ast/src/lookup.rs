//! `DeclContext` lookup tables (spec/ast.md §4.3).
//!
//! One global table keyed by `(primary context, name)`. An entry is a
//! single `DeclId` or an index into the overload-set pool; sets hold raw
//! decl ids with [`LookupFlags`] in the top bits: entries visible only
//! through an inline namespace (`VIA_INLINE`, [namespace.def]/7) and
//! hidden friends visible only to argument-dependent lookup (`ADL_ONLY`,
//! [namespace.memdef]/3, spec/sema-overload.md §2.2). The *rules*
//! (hiding, using-directives, ADL, two-phase lookup) are sema's; this
//! module stores what each context declares and answers
//! [`LookupTables::lookup_local`].
#![warn(missing_docs)]

use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Ast;
use crate::decl::{Access, BaseSpec, DeclFlags, DeclKind, DefinitionBits, FnStorage, TagKind};
use crate::ids::{DeclId, QualType};
use crate::journal::Journal;
use crate::mem::{HeapSize, MemReport, MemRow};
use crate::names::DeclName;

const SET_BIT: u32 = 1 << 31;
const VIA_INLINE: u32 = LookupFlags::VIA_INLINE.0;
const FLAG_MASK: u32 = LookupFlags::VIA_INLINE.0 | LookupFlags::ADL_ONLY.0;

/// Per-entry flags of a lookup-table entry.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug, kiln_snap::Snap)]
pub struct LookupFlags(u32);

impl LookupFlags {
    /// No flags: visible to every lookup.
    pub const NONE: LookupFlags = LookupFlags(0);
    /// Entered in an enclosing namespace of an inline namespace.
    pub const VIA_INLINE: LookupFlags = LookupFlags(1 << 31);
    /// Visible only to argument-dependent lookup: a friend function first
    /// declared in a class ([namespace.memdef]/3, [class.friend]/7).
    /// Ordinary lookup skips it; a later declaration of the same entity
    /// without the flag replaces the entry and makes it visible.
    pub const ADL_ONLY: LookupFlags = LookupFlags(1 << 30);

    /// The raw bits.
    pub const fn bits(self) -> u32 {
        self.0
    }
    /// True if every flag of `f` is set.
    pub const fn contains(self, f: LookupFlags) -> bool {
        self.0 & f.0 == f.0
    }
    /// The union.
    #[must_use]
    pub const fn with(self, f: LookupFlags) -> Self {
        LookupFlags(self.0 | f.0)
    }
    /// True if no flag is set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// A table entry: top bit clear = one `DeclId`, set = an overload-set
/// index.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
pub struct LookupEntry(u32);

/// The tables.
#[derive(Debug, Default, kiln_snap::Snap)]
pub struct LookupTables {
    map: FxHashMap<(DeclId, DeclName), LookupEntry>,
    sets: Vec<Vec<u32>>,
    /// The summed lengths and capacities of `sets`, kept as the sets
    /// grow: the memory meter reads them at every instantiation frame
    /// (WP-313), so summing the sets there was quadratic.
    set_words: usize,
    set_cap: usize,
    inline_children: FxHashMap<DeclId, Vec<DeclId>>,
    /// The namespaces nominated by the using-directives of a namespace or
    /// the translation unit (primary context), in declaration order
    /// ([namespace.udir]; spec/sema.md §3.1).
    using_dirs: FxHashMap<DeclId, Vec<DeclId>>,
    /// Bumped by every insertion (see [`LookupTables::generation`]).
    generation: u64,
    /// `(set, position)` of every set slot replaced in place, and
    /// `(set, u32::MAX)` for a set an entry was removed from (its later
    /// positions moved): what sema's redeclaration index re-reads
    /// (WP-658; see [`Journal`]).
    pub journal: Journal<(u32, u32)>,
}

/// The declarations found by [`LookupTables::lookup_local`], in order of
/// first declaration; each is the latest declaration of its entity.
#[derive(Clone, Copy, Debug)]
pub enum LookupResult<'a> {
    /// Nothing.
    Empty,
    /// One declaration (not via an inline namespace).
    One(DeclId),
    /// Several, or ones with [`LookupFlags`] (raw words: decl id with the
    /// flag bits on top).
    Many(&'a [u32]),
}

impl<'a> LookupResult<'a> {
    /// The number of declarations found.
    pub fn len(&self) -> usize {
        match self {
            LookupResult::Empty => 0,
            LookupResult::One(_) => 1,
            LookupResult::Many(s) => s.len(),
        }
    }

    /// True if nothing was found.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The `i`-th declaration and whether it was found via an inline
    /// namespace.
    pub fn get(&self, i: usize) -> Option<(DeclId, bool)> {
        match self {
            LookupResult::Empty => None,
            LookupResult::One(d) => (i == 0).then_some((*d, false)),
            LookupResult::Many(s) => {
                s.get(i).map(|&w| (DeclId::new(w & !FLAG_MASK), w & VIA_INLINE != 0))
            }
        }
    }

    /// The `i`-th declaration and its flags.
    pub fn get_with_flags(&self, i: usize) -> Option<(DeclId, LookupFlags)> {
        match self {
            LookupResult::Empty => None,
            LookupResult::One(d) => (i == 0).then_some((*d, LookupFlags::NONE)),
            LookupResult::Many(s) => {
                s.get(i).map(|&w| (DeclId::new(w & !FLAG_MASK), LookupFlags(w & FLAG_MASK)))
            }
        }
    }

    /// The declarations with their flags.
    pub fn iter_with_flags(&self) -> impl ExactSizeIterator<Item = (DeclId, LookupFlags)> + 'a {
        let this = *self;
        (0..this.len())
            .map(move |i| this.get_with_flags(i).expect("invariant: the index is below len()"))
    }

    /// The declarations visible to ordinary (non-ADL) lookup: all but
    /// [`LookupFlags::ADL_ONLY`] entries.
    pub fn iter_ordinary(&self) -> impl Iterator<Item = DeclId> + 'a {
        self.iter_with_flags().filter(|(_, f)| !f.contains(LookupFlags::ADL_ONLY)).map(|(d, _)| d)
    }

    /// The single declaration, if exactly one was found.
    pub fn single(&self) -> Option<DeclId> {
        if self.len() == 1 { self.get(0).map(|(d, _)| d) } else { None }
    }

    /// The declarations.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = DeclId> + 'a {
        let this = *self;
        (0..this.len())
            .map(move |i| this.get(i).map(|(d, _)| d).expect("invariant: the index is below len()"))
    }

    /// The declarations with their `via_inline` flag.
    pub fn iter_with_inline(&self) -> impl ExactSizeIterator<Item = (DeclId, bool)> + 'a {
        let this = *self;
        (0..this.len()).map(move |i| this.get(i).expect("invariant: the index is below len()"))
    }

    /// The declarations, collected.
    pub fn to_vec(&self) -> Vec<DeclId> {
        self.iter().collect()
    }
}

impl LookupTables {
    /// Empty tables.
    pub fn new() -> Self {
        Self::default()
    }

    /// The declarations named `name` in (primary) context `ctx`.
    pub fn lookup_local(&self, ctx: DeclId, name: DeclName) -> LookupResult<'_> {
        match self.map.get(&(ctx, name)) {
            None => LookupResult::Empty,
            Some(&LookupEntry(w)) if w & SET_BIT == 0 => LookupResult::One(DeclId::new(w)),
            Some(&LookupEntry(w)) => LookupResult::Many(&self.sets[(w & !SET_BIT) as usize]),
        }
    }

    /// Enters `d` under `(ctx, name)`. If `replaces` (the previous
    /// declaration of the same entity) is in the entry, `d` takes its place
    /// (keeping overload-set order = order of first declaration);
    /// otherwise `d` is appended. `via_inline` marks an entry made in an
    /// enclosing namespace of an inline namespace.
    pub fn insert(
        &mut self,
        ctx: DeclId,
        name: DeclName,
        d: DeclId,
        replaces: Option<DeclId>,
        via_inline: bool,
    ) {
        let flags = if via_inline { LookupFlags::VIA_INLINE } else { LookupFlags::NONE };
        self.insert_with_flags(ctx, name, d, replaces, flags);
    }

    /// [`LookupTables::insert`] with explicit [`LookupFlags`]. Replacing an
    /// entry keeps its `VIA_INLINE` and takes `ADL_ONLY` from `flags` (a
    /// visible redeclaration of a hidden friend makes it visible).
    ///
    /// # Panics
    /// If `d`'s index does not fit below the flag bits.
    pub fn insert_with_flags(
        &mut self,
        ctx: DeclId,
        name: DeclName,
        d: DeclId,
        replaces: Option<DeclId>,
        flags: LookupFlags,
    ) {
        assert!(d.index() & FLAG_MASK == 0, "DeclId collides with lookup flag bits");
        self.generation += 1;
        let word = d.index() | flags.0;
        let plain = flags.is_empty();
        let key = (ctx, name);
        let Some(&LookupEntry(w)) = self.map.get(&key) else {
            let e = if plain { LookupEntry(d.index()) } else { self.new_set(vec![word]) };
            self.map.insert(key, e);
            return;
        };
        if w & SET_BIT == 0 {
            if w == d.index() && plain {
                return;
            }
            if replaces.is_some_and(|p| p.index() == w) && plain {
                self.map.insert(key, LookupEntry(d.index()));
                return;
            }
            let e = self.new_set(vec![w]);
            self.map.insert(key, e);
        }
        let LookupEntry(w) = self.map[&key];
        let set = &mut self.sets[(w & !SET_BIT) as usize];
        if let Some(p) = replaces
            && let Some(pos) = set.iter().position(|s| *s & !FLAG_MASK == p.index())
        {
            let slot = &mut set[pos];
            *slot = (*slot & VIA_INLINE) | (word & LookupFlags::ADL_ONLY.0) | d.index();
            self.journal.push((w & !SET_BIT, pos as u32));
            return;
        }
        if !set.iter().any(|s| *s & !FLAG_MASK == d.index()) {
            let cap = set.capacity();
            set.push(word);
            self.set_words += 1;
            self.set_cap += set.capacity() - cap;
        }
    }

    /// Removes `d` from `(ctx, name)`'s entry, if it is there: sema's
    /// recovery from a class or enumeration redefinition, which is not
    /// visible to later lookups (clang makes it anonymous; spec/sema.md
    /// §4.4).
    pub fn remove(&mut self, ctx: DeclId, name: DeclName, d: DeclId) {
        let key = (ctx, name);
        let Some(&LookupEntry(w)) = self.map.get(&key) else {
            return;
        };
        self.generation += 1;
        if w & SET_BIT == 0 {
            if w == d.index() {
                self.map.remove(&key);
            }
            return;
        }
        let set = &mut self.sets[(w & !SET_BIT) as usize];
        let before = set.len();
        set.retain(|s| *s & !FLAG_MASK != d.index());
        if set.len() != before {
            self.journal.push((w & !SET_BIT, u32::MAX));
        }
        self.set_words -= before - set.len();
    }

    /// The overload set `(ctx, name)` names, if its entry is a set (see
    /// [`LookupTables::set_entry`]); a set keeps its id for good.
    pub fn set_id(&self, ctx: DeclId, name: DeclName) -> Option<u32> {
        match self.map.get(&(ctx, name)) {
            Some(&LookupEntry(w)) if w & SET_BIT != 0 => Some(w & !SET_BIT),
            _ => None,
        }
    }

    /// The length of overload set `set`.
    pub fn set_len(&self, set: u32) -> usize {
        self.sets[set as usize].len()
    }

    /// The declaration at position `pos` of overload set `set`, and its
    /// flags.
    pub fn set_entry(&self, set: u32, pos: usize) -> Option<(DeclId, LookupFlags)> {
        self.sets[set as usize]
            .get(pos)
            .map(|&w| (DeclId::new(w & !FLAG_MASK), LookupFlags(w & FLAG_MASK)))
    }

    fn new_set(&mut self, v: Vec<u32>) -> LookupEntry {
        let i = self.sets.len() as u32;
        assert!(i < SET_BIT, "lookup overload-set space exhausted");
        self.set_words += v.len();
        self.set_cap += v.capacity();
        self.sets.push(v);
        LookupEntry(SET_BIT | i)
    }

    /// Records inline namespace `child` (primary) of namespace `parent`
    /// (primary), for ADL's associated namespaces.
    pub fn add_inline_child(&mut self, parent: DeclId, child: DeclId) {
        self.generation += 1;
        let v = self.inline_children.entry(parent).or_default();
        if !v.contains(&child) {
            v.push(child);
        }
    }

    /// The inline namespaces directly nested in `parent` (primary).
    pub fn inline_children(&self, parent: DeclId) -> &[DeclId] {
        self.inline_children.get(&parent).map_or(&[], Vec::as_slice)
    }

    /// Records that namespace (or translation unit) `ctx` (primary)
    /// contains a using-directive nominating namespace `nominated`
    /// (primary). A repeated directive is recorded once.
    pub fn add_using_directive(&mut self, ctx: DeclId, nominated: DeclId) {
        self.generation += 1;
        let v = self.using_dirs.entry(ctx).or_default();
        if !v.contains(&nominated) {
            v.push(nominated);
        }
    }

    /// The namespaces nominated by the using-directives of `ctx`
    /// (primary), in declaration order. Those of `ctx`'s inline
    /// namespaces are not included.
    pub fn using_directives(&self, ctx: DeclId) -> &[DeclId] {
        self.using_dirs.get(&ctx).map_or(&[], Vec::as_slice)
    }

    /// True if no namespace-scope using-directive has been recorded.
    pub fn has_no_using_directives(&self) -> bool {
        self.using_dirs.is_empty()
    }

    /// A counter that changes whenever an entry may have changed: two
    /// equal values bracket a span in which every lookup through these
    /// tables gives the same answer (the parser's template-argument scan
    /// memo, spec/parse.md §2.5).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Every `(context, name)` key, in no particular order (a scan of
    /// every entry).
    pub fn keys(&self) -> impl Iterator<Item = (DeclId, DeclName)> + '_ {
        self.map.keys().copied()
    }

    /// The number of `(context, name)` entries.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// True if there are no entries.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    fn set_row(&self) -> MemRow {
        let (words, cap) = (self.set_words, self.set_cap);
        let outer = MemRow::of_vec("sets", &self.sets);
        MemRow::new(
            "sets",
            self.sets.len() as u64,
            outer.live_bytes + words as u64 * 4,
            outer.reserved_bytes + cap as u64 * 4,
        )
    }

    pub(crate) fn live_bytes(&self) -> u64 {
        let sets = crate::mem::VecDims::of("sets", &self.sets).live_bytes();
        crate::mem::map_live_bytes(&self.map) + sets + self.set_words as u64 * 4
    }
}

impl HeapSize for LookupTables {
    fn heap_bytes(&self) -> MemReport {
        let mut r = MemReport::new();
        r.push(MemRow::of_map("table", &self.map));
        r.push(self.set_row());
        let kids: usize = self.inline_children.values().map(Vec::capacity).sum();
        let m = MemRow::of_map("inline_children", &self.inline_children);
        r.push(MemRow::new(
            "inline_children",
            m.count,
            m.live_bytes + kids as u64 * 4,
            m.reserved_bytes + kids as u64 * 4,
        ));
        let dirs: usize = self.using_dirs.values().map(Vec::capacity).sum();
        let m = MemRow::of_map("using_dirs", &self.using_dirs);
        r.push(MemRow::new(
            "using_dirs",
            m.count,
            m.live_bytes + dirs as u64 * 4,
            m.reserved_bytes + dirs as u64 * 4,
        ));
        r
    }
}

// ---------------------------------------------------------------------------
// Unified namespace-qualified lookup core & ambiguity classification
// (spec/ast.md §4.3.2)
// ---------------------------------------------------------------------------

/// What a lookup is for: which declarations it may find.
///
/// Shared by `Sema` and read-only lookups on a finished [`Ast`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LookupKind {
    /// Ordinary lookup: anything; non-tags hide tags of the same scope.
    Ordinary,
    /// Tags only: the class or enumeration a tag declaration, definition or
    /// friend redeclares, and the one an elaborated-type-specifier means
    /// when [`LookupKind::Elaborated`] allows it.
    Tag,
    /// The name of an elaborated-type-specifier (`struct S *p;`,
    /// `[basic.lookup.elab]`): only non-type names are ignored. A
    /// typedef-name or a type template is found, beside a tag or instead of
    /// one of a farther scope, and makes the reference ill-formed
    /// (`[dcl.type.elab]/2`). A typedef-name found beside the tag it
    /// designates is ignored (`typedef struct S S;`).
    Elaborated,
    /// The name before `::` (`[basic.lookup.qual]/1`): namespaces, types,
    /// enumerations, and type templates.
    Nested,
    /// A using-declarator's target (`[namespace.udecl]/1`): everything,
    /// tags and non-tags alike (no hiding).
    All,
    /// A type-only lookup (`[basic.lookup.general]/4`): types and type
    /// templates; namespaces and non-types are skipped (the class-name of
    /// a base-specifier, `[class.derived.general]/2`).
    Type,
    /// A namespace-name (`[basic.lookup.udir]`): namespaces and namespace
    /// aliases only, so a type or function of the same name in an inner
    /// scope does not stop the lookup.
    Namespace,
}

/// True if `k` declares a type.
#[inline]
pub fn is_type_kind(k: DeclKind) -> bool {
    matches!(
        k,
        DeclKind::CXXRecord
            | DeclKind::Enum
            | DeclKind::Typedef
            | DeclKind::TypeAlias
            | DeclKind::TemplateTypeParm
            | DeclKind::UnresolvedUsingTypename
    )
}

/// True if `k` is a tag (class or enumeration).
#[inline]
pub fn is_tag_kind(k: DeclKind) -> bool {
    matches!(k, DeclKind::CXXRecord | DeclKind::Enum)
}

/// True if `d` is a typedef or alias-declaration diagnosed as invalid.
#[inline]
pub fn is_invalid_typedef_name(ast: &Ast, d: DeclId) -> bool {
    let n = ast.decls.get(d);
    matches!(n.kind(), DeclKind::Typedef | DeclKind::TypeAlias) && n.has(DeclFlags::INVALID)
}

/// True if `d` is an alias template diagnosed as invalid (its alias is).
fn is_invalid_alias_template(ast: &Ast, d: DeclId) -> bool {
    ast.decls.get(d).kind() == DeclKind::TypeAliasTemplate
        && ast
            .template_info(d)
            .and_then(|t| t.pattern)
            .is_some_and(|p| ast.decls.get(p).has(DeclFlags::INVALID))
}

/// The scope used by `[basic.scope.hiding]/2` (`clang::getContextForScopeMatching`):
/// the first non-transparent semantic context of `raw`, canonicalized to its
/// first declaration.
#[inline]
pub fn scope_for_hiding(ast: &Ast, raw: DeclId) -> Option<DeclId> {
    let mut c = ast.decls.get(raw).ctx()?;
    for _ in 0..64 {
        if !ast.is_transparent(c) {
            break;
        }
        c = ast.decls.get(c).ctx()?;
    }
    Some(ast.first(c))
}

/// Edge provider for the unified namespace-qualified lookup walk
/// ([`Ast::walk_ns_qualified`], spec/ast.md §4.3.2).
///
/// [`Ast`] implements this directly against its [`LookupTables`]; overlaid or
/// counterfactual lookup views can implement it to supply modified local
/// entries and using-directives while reusing the exact same walk, filtering,
/// hiding, and ambiguity rules.
pub trait LookupEdgeProvider {
    /// Ordinary (non-`ADL_ONLY`) entries for `name` directly in primary
    /// context `ctx` (its inline namespaces included).
    fn local_ordinary(&self, ctx: DeclId, name: DeclName) -> impl Iterator<Item = DeclId> + '_;

    /// Namespaces (primary contexts) nominated by using-directives in primary
    /// context `ctx`, in declaration order.
    fn using_directives(&self, ctx: DeclId) -> impl DoubleEndedIterator<Item = DeclId> + '_;

    /// Fast path: true if no namespace-scope using-directives exist in this
    /// edge provider.
    fn has_no_using_directives(&self) -> bool;
}

impl LookupEdgeProvider for Ast {
    #[inline]
    fn local_ordinary(&self, ctx: DeclId, name: DeclName) -> impl Iterator<Item = DeclId> + '_ {
        let res = self.lookup_local(ctx, name);
        (0..res.len()).filter_map(move |i| {
            let (d, f) = res.get_with_flags(i)?;
            (!f.contains(LookupFlags::ADL_ONLY)).then_some(d)
        })
    }

    #[inline]
    fn using_directives(&self, ctx: DeclId) -> impl DoubleEndedIterator<Item = DeclId> + '_ {
        self.lookup.using_directives(ctx).iter().copied()
    }

    #[inline]
    fn has_no_using_directives(&self) -> bool {
        self.lookup.has_no_using_directives()
    }
}

/// Filtered result of a single scope or namespace walk: parallel `decls`
/// (with `UsingShadow` stripped) and `found` (the declaration lookup actually
/// hit, keeping any `UsingShadow`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilteredLookup {
    /// Resolved declarations (latest redeclaration per entity, shadow stripped).
    pub decls: Vec<DeclId>,
    /// Parallel to `decls`: the declaration actually hit (`UsingShadow` when
    /// found through a using-declaration, else equal to `decls[i]`).
    pub found: Vec<DeclId>,
}

impl FilteredLookup {
    /// True if nothing was found.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.decls.is_empty()
    }
}

/// One declaration found by plain namespace-qualified lookup on an [`Ast`]
/// (`[namespace.qual]`, spec/ast.md §4.3.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NsLookupEntry {
    /// The resolved declaration (latest declaration of the entity, with any
    /// `UsingShadow` stripped).
    pub decl: DeclId,
    /// The declaration lookup actually found (the `UsingShadow` when found
    /// through a using-declaration, else equal to `decl`).
    pub found: DeclId,
}

/// The structured answer of plain namespace-qualified lookup
/// ([`Ast::lookup_ns_qualified`], spec/ast.md §4.3.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NsLookupResult {
    /// No matching declaration was found.
    NotFound,
    /// Unambiguous result: a single entity, a valid overload set, equivalent
    /// type/namespace aliases designating one entity, or (for
    /// [`LookupKind::All`]) a same-scope tag + non-tag pair.
    Found(Vec<NsLookupEntry>),
    /// Ambiguous lookup result: multiple conflicting entities were found.
    Ambiguous(Vec<NsLookupEntry>),
}

impl NsLookupResult {
    /// True if nothing was found.
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::NotFound)
    }

    /// True if lookup succeeded unambiguously.
    pub fn is_found(&self) -> bool {
        matches!(self, Self::Found(_))
    }

    /// True if lookup was ambiguous.
    pub fn is_ambiguous(&self) -> bool {
        matches!(self, Self::Ambiguous(_))
    }

    /// The returned entries (empty for [`Self::NotFound`]).
    pub fn entries(&self) -> &[NsLookupEntry] {
        match self {
            Self::NotFound => &[],
            Self::Found(v) | Self::Ambiguous(v) => v,
        }
    }

    /// The single resolved declaration, if lookup found exactly one entry
    /// unambiguously.
    pub fn single(&self) -> Option<DeclId> {
        match self {
            Self::Found(v) if v.len() == 1 => Some(v[0].decl),
            _ => None,
        }
    }
}

fn all_namespaces(ast: &Ast, decls: &[DeclId]) -> bool {
    decls.iter().all(|&d| {
        matches!(
            ast.decls.get(ast.strip_shadow(d)).kind(),
            DeclKind::Namespace | DeclKind::NamespaceAlias
        )
    })
}

impl LookupKind {
    /// The kind that unites the results of the namespaces a qualifying
    /// namespace nominates ([namespace.qual]/2). A typedef-name of one
    /// namespace for the tag of another one makes `struct Q::S` ill-formed
    /// (clang `AmbiguousTagHiding`), so [`LookupKind::Elaborated`] prefers
    /// the tag only within each namespace.
    pub(crate) fn of_nominated(self) -> Self {
        if self == Self::Elaborated { Self::Type } else { self }
    }
}

impl Ast {
    /// True if declaration `d` is accepted by a lookup of `kind` under
    /// language mode `is_c`.
    #[inline]
    pub fn accept_lookup(&self, d: DeclId, kind: LookupKind, is_c: bool) -> bool {
        let k = self.decls.get(d).kind();
        // C17 6.2.3p1: tags are a name space of their own.
        if is_c && is_tag_kind(k) && !matches!(kind, LookupKind::Tag | LookupKind::Elaborated) {
            return false;
        }
        match kind {
            LookupKind::Elaborated if is_c => is_tag_kind(k),
            LookupKind::Ordinary | LookupKind::All => true,
            LookupKind::Tag => is_tag_kind(k),
            LookupKind::Nested => {
                is_type_kind(k)
                    || matches!(
                        k,
                        DeclKind::Namespace
                            | DeclKind::NamespaceAlias
                            | DeclKind::ClassTemplate
                            | DeclKind::TypeAliasTemplate
                            | DeclKind::TemplateTemplateParm
                    )
            }
            LookupKind::Type | LookupKind::Elaborated => {
                is_type_kind(k)
                    || matches!(
                        k,
                        DeclKind::ClassTemplate
                            | DeclKind::TypeAliasTemplate
                            | DeclKind::TemplateTemplateParm
                    )
            }
            LookupKind::Namespace => matches!(k, DeclKind::Namespace | DeclKind::NamespaceAlias),
        }
    }

    /// Filters the raw lookup results of one scope (spec/ast.md §4.3.2):
    /// skips hidden class shadows, applies `visible` (module visibility),
    /// looks through using-shadows (`[namespace.udecl]/1`), applies `accept`,
    /// collapses duplicate entities by [`Ast::first`] (keeping the later
    /// path), suppresses invalid typedef-names when a tag is present, applies
    /// `[basic.scope.hiding]/2` same-scope tag hiding for `Ordinary`, and
    /// drops unresolved `using_if_exists` targets when anything else is found.
    #[inline]
    pub fn filter_lookup(
        &self,
        v: impl IntoIterator<Item = DeclId>,
        kind: LookupKind,
        accept: &mut impl FnMut(DeclId) -> bool,
        visible: &mut impl FnMut(DeclId) -> Option<DeclId>,
    ) -> FilteredLookup {
        self.filter_lookup_with_scope(v, kind, accept, visible, |d| scope_for_hiding(self, d))
    }

    #[inline]
    pub(crate) fn filter_lookup_with_scope<S: Eq>(
        &self,
        v: impl IntoIterator<Item = DeclId>,
        kind: LookupKind,
        accept: &mut impl FnMut(DeclId) -> bool,
        visible: &mut impl FnMut(DeclId) -> Option<DeclId>,
        scope: impl Fn(DeclId) -> S,
    ) -> FilteredLookup {
        self.filter_lookup_record(v, kind, accept, visible, scope, |_, _| {})
    }

    #[inline]
    fn filter_lookup_record<S: Eq>(
        &self,
        v: impl IntoIterator<Item = DeclId>,
        kind: LookupKind,
        accept: &mut impl FnMut(DeclId) -> bool,
        visible: &mut impl FnMut(DeclId) -> Option<DeclId>,
        scope: impl Fn(DeclId) -> S,
        mut record: impl FnMut(DeclId, DeclId),
    ) -> FilteredLookup {
        let mut out = FilteredLookup::default();
        // The `first` of each kept result, by index (WP-655): one `first`
        // per result instead of one per pair. Inline for the usual few.
        let mut firsts = [self.tu; 8];
        let mut firsts_spill: Vec<DeclId> = Vec::new();
        for raw in v {
            if self.decls.hidden_shadow(raw).is_some() {
                continue;
            }
            let Some(raw) = visible(raw) else { continue };
            let d = self.strip_shadow(raw);
            if !accept(d) {
                continue;
            }
            let f = self.first(d);
            record(raw, f);
            let n = out.decls.len();
            let first_of = |i: usize| {
                if i < firsts.len() { firsts[i] } else { firsts_spill[i - firsts.len()] }
            };
            if let Some(i) = (0..n).find(|&i| first_of(i) == f) {
                out.decls[i] = d;
                out.found[i] = raw;
            } else {
                if n < firsts.len() {
                    firsts[n] = f;
                } else {
                    firsts_spill.push(f);
                }
                out.decls.push(d);
                out.found.push(raw);
            }
        }
        let keep = |out: &mut FilteredLookup, pred: &dyn Fn(DeclId) -> bool| {
            let mut i = 0;
            while i < out.decls.len() {
                if pred(out.decls[i]) {
                    i += 1;
                } else {
                    out.decls.remove(i);
                    out.found.remove(i);
                }
            }
        };
        // clang `LookupResult::resolveKind` ignores an invalid declaration
        // unless it is the only one left: a typedef-name diagnosed as
        // redefining a class or enumeration of its scope (`struct t1 {};
        // typedef long t1;`) leaves the name denoting the class. For an
        // elaborated-type-specifier an alias template is treated alike.
        if out.decls.len() > 1 && out.decls.iter().any(|&d| is_tag_kind(self.decls.get(d).kind())) {
            keep(&mut out, &|d| {
                !(is_invalid_typedef_name(self, d)
                    || kind == LookupKind::Elaborated && is_invalid_alias_template(self, d))
            });
        }
        if kind == LookupKind::Elaborated && out.decls.len() > 1 {
            // Two names for one type are one result, for which clang's
            // `isPreferredLookupResult` takes the tag.
            let tags: Vec<QualType> = out
                .decls
                .iter()
                .filter(|&&d| is_tag_kind(self.decls.get(d).kind()))
                .filter_map(|&d| self.designated_type(d))
                .collect();
            if !tags.is_empty() {
                keep(&mut out, &|d| {
                    is_tag_kind(self.decls.get(d).kind())
                        || !self.designated_type(d).is_some_and(|t| tags.contains(&t))
                });
            }
        }
        if kind == LookupKind::Ordinary
            && out.decls.iter().any(|&d| !is_tag_kind(self.decls.get(d).kind()))
        {
            // [basic.scope.hiding]/2 as clang applies it
            // (`LookupResult::resolveKind`): a unique tag is hidden by a
            // name declared in the same scope; a tag of another scope (a
            // namespace nominated by a different using-directive) makes
            // the lookup ambiguous instead ([basic.lookup.general]/1).
            let mut unique_tag: Option<usize> = None;
            let mut multiple_tags = false;
            for (i, &d) in out.decls.iter().enumerate() {
                if is_tag_kind(self.decls.get(d).kind()) {
                    if unique_tag.is_some() {
                        multiple_tags = true;
                        break;
                    }
                    unique_tag = Some(i);
                }
            }
            let hide = if !multiple_tags && let Some(t) = unique_tag {
                let other = if t == 0 { out.decls.len() - 1 } else { 0 };
                scope(out.found[t]) == scope(out.found[other])
            } else {
                false
            };
            if hide {
                keep(&mut out, &|d| !is_tag_kind(self.decls.get(d).kind()));
            }
        }
        let unresolved = |d: DeclId| self.decls.get(d).kind() == DeclKind::UnresolvedUsingIfExists;
        if out.decls.iter().any(|&d| !unresolved(d)) {
            keep(&mut out, &|d| !unresolved(d));
        }
        out
    }

    /// Filter one scope, optionally retaining all visible origins of every
    /// surviving entity alongside the usual coalesced lookup result.
    #[inline]
    pub fn filter_lookup_origins(
        &self,
        v: impl IntoIterator<Item = DeclId>,
        kind: LookupKind,
        accept: &mut impl FnMut(DeclId) -> bool,
        visible: &mut impl FnMut(DeclId) -> Option<DeclId>,
        origins: Option<&mut Vec<DeclId>>,
    ) -> FilteredLookup {
        let Some(origins) = origins else { return self.filter_lookup(v, kind, accept, visible) };
        let mut accepted = Vec::new();
        let found = self.filter_lookup_record(
            v,
            kind,
            accept,
            visible,
            |d| scope_for_hiding(self, d),
            |raw, key| accepted.push((raw, key)),
        );
        origins.extend(accepted.into_iter().filter_map(|(raw, key)| {
            found.decls.iter().any(|&d| self.first(d) == key).then_some(raw)
        }));
        found
    }

    /// Unified core namespace-qualified lookup walk (`[namespace.qual]/2`,
    /// spec/ast.md §4.3.2), shared by `Sema::lookup_qualified_walk` and
    /// read-only lookups on a finished [`Ast`] (and counterfactual edge
    /// providers).
    ///
    /// Searches `ctx`'s primary context (inline namespaces included) via
    /// `edges.local_ordinary`. When nothing acceptable is found and
    /// using-directives exist, performs a depth-first walk of nominated
    /// namespaces in declaration order (visiting each namespace once,
    /// stopping along any branch that yields an acceptable declaration),
    /// notifying `on_arrive(nominated, via)` upon entering each nominated
    /// namespace (before collecting local entries), reporting each contributed
    /// raw entry to `on_udir_hit(decl, nominated, via)`, and uniting the
    /// results through [`Ast::filter_lookup`].
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn walk_ns_qualified<E: LookupEdgeProvider>(
        &self,
        edges: &E,
        ctx: DeclId,
        name: DeclName,
        kind: LookupKind,
        accept: &mut impl FnMut(DeclId) -> bool,
        visible: &mut impl FnMut(DeclId) -> Option<DeclId>,
        on_arrive: &mut impl FnMut(DeclId, DeclId),
        on_udir_hit: &mut impl FnMut(DeclId, DeclId, DeclId),
    ) -> FilteredLookup {
        self.walk_ns_qualified_origins(
            edges,
            ctx,
            name,
            kind,
            accept,
            visible,
            on_arrive,
            on_udir_hit,
            None,
        )
    }

    /// [`Ast::walk_ns_qualified`] with an optional list of every visible raw
    /// origin of the winning declarations, before entity coalescing.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn walk_ns_qualified_origins<E: LookupEdgeProvider>(
        &self,
        edges: &E,
        ctx: DeclId,
        name: DeclName,
        kind: LookupKind,
        accept: &mut impl FnMut(DeclId) -> bool,
        visible: &mut impl FnMut(DeclId) -> Option<DeclId>,
        on_arrive: &mut impl FnMut(DeclId, DeclId),
        on_udir_hit: &mut impl FnMut(DeclId, DeclId, DeclId),
        mut origins: Option<&mut Vec<DeclId>>,
    ) -> FilteredLookup {
        let holder = self.primary_context(ctx);
        let found = self.filter_lookup_origins(
            edges.local_ordinary(holder, name),
            kind,
            accept,
            &mut |raw| {
                visible(raw).or_else(|| {
                    self.is_exported_unscoped_enumerator_in_edges(edges, holder, raw, visible)
                        .then_some(raw)
                })
            },
            origins.as_deref_mut(),
        );
        if !found.is_empty() || edges.has_no_using_directives() {
            return found;
        }
        // [namespace.qual]/2: when `ctx` (with its inline namespace set)
        // declares nothing acceptable, the namespaces nominated by its
        // using-directives are searched, each in the same way, and the
        // results are united. Every namespace is searched once (depth-first
        // in declaration order), sharing the single closure walker with
        // `kiln_ast::ns_lookup` (§4.3.1).
        let mut v = Vec::new();
        crate::ns_lookup::walk_closure(
            holder,
            crate::ns_lookup::ClosureOrder::DepthFirst,
            |n, out| {
                out.extend(
                    edges.using_directives(n).map(|m| self.primary_context(self.redecl_context(m))),
                );
            },
            |n, via| {
                on_arrive(n, via);
                let mut here: Vec<DeclId> = edges.local_ordinary(n, name).collect();
                let mut vis_in_n = |raw: DeclId| {
                    visible(raw).or_else(|| {
                        self.is_exported_unscoped_enumerator_in_edges(edges, n, raw, visible)
                            .then_some(raw)
                    })
                };
                let own = self.filter_lookup_origins(
                    here.iter().copied(),
                    kind,
                    accept,
                    &mut vis_in_n,
                    origins.as_deref_mut(),
                );
                if own.is_empty() {
                    return false;
                }
                for &decl in &here {
                    on_udir_hit(decl, n, via);
                }
                if kind == LookupKind::Elaborated {
                    here = own.found;
                }
                for decl in here {
                    if self.decls.hidden_shadow(decl).is_none()
                        && let Some(resolved) = vis_in_n(decl)
                    {
                        v.push(resolved);
                    }
                }
                true
            },
        );
        let found = self.filter_lookup(v, kind.of_nominated(), accept, &mut Some);
        if let Some(origins) = origins {
            origins.retain(|&raw| {
                let key = self.first(self.strip_shadow(raw));
                found.decls.iter().any(|&d| self.first(d) == key)
            });
        }
        found
    }

    /// Whether `td` is a typedef-name for a class or enumeration of its own
    /// name and scope (`typedef struct S S;`), which an
    /// elaborated-type-specifier looks through, as clang's `ActOnTag` does.
    pub fn typedef_names_own_tag(&self, td: DeclId) -> bool {
        let Some(underlying) = self.decls.typedef(td).map(|t| t.underlying) else { return false };
        let ty = self.types.canonical(underlying);
        let Some(tag) = self.types.as_record(ty).or_else(|| self.types.as_enum(ty)) else {
            return false;
        };
        let scope = |d: DeclId| {
            self.decls.get(d).ctx().map(|c| self.primary_context(self.redecl_context(c)))
        };
        self.decls.get(tag).name() == self.decls.get(td).name() && scope(tag) == scope(td)
    }

    /// The type of tag `d` (shared by all its redeclarations).
    #[inline]
    pub fn tag_type(&self, d: DeclId) -> QualType {
        self.decls.get(self.first(d)).ty().unwrap_or(QualType::ERROR)
    }

    /// The canonical type a type declaration `d` designates (a typedef's
    /// underlying type, a class's type), the identity of a type name for
    /// lookup (`[class.member.lookup]/3`, `[dcl.typedef]/3`); `None` for a
    /// non-type or a dependent using-declaration.
    #[inline]
    pub fn designated_type(&self, d: DeclId) -> Option<QualType> {
        let k = self.decls.get(d).kind();
        if !is_type_kind(k) || k == DeclKind::UnresolvedUsingTypename {
            return None;
        }
        let ty =
            if matches!(k, DeclKind::Typedef | DeclKind::TypeAlias | DeclKind::TemplateTypeParm) {
                self.decls.get(d).ty()?
            } else {
                self.tag_type(d)
            };
        Some(self.types.canonical(ty))
    }

    /// True if `decls`, the declarations of an ordinary lookup, are ambiguous
    /// (`[basic.lookup.general]/1`, `[namespace.udir]/6`, `[namespace.udecl]`,
    /// `[class.member.lookup]`): distinct entities that are not one overload
    /// set (type names designating the same canonical type are not ambiguous;
    /// invalid declarations are ignored; `UnresolvedUsingValue` is overloadable
    /// with functions and other `UnresolvedUsingValue` declarations, whereas
    /// `UnresolvedUsingTypename` is not; `UnresolvedUsingIfExists` defers to
    /// use).
    #[inline]
    pub fn is_ambiguous_ordinary_lookup(&self, decls: &[DeclId]) -> bool {
        let mut types: Vec<QualType> = Vec::new();
        let mut entities: Vec<DeclId> = Vec::new();
        for &x in decls {
            let d = self.strip_shadow(x);
            if self.decls.get(d).has(DeclFlags::INVALID) {
                continue;
            }
            if let Some(c) = self.designated_type(d) {
                if !types.contains(&c) {
                    types.push(c);
                }
            } else if !entities.contains(&self.first(d)) {
                entities.push(self.first(d));
            }
        }
        types.len() + entities.len() > 1
            && !decls.iter().any(|&x| {
                self.decls.get(self.strip_shadow(x)).kind() == DeclKind::UnresolvedUsingIfExists
            })
            && !decls.iter().all(|&x| {
                let d = self.strip_shadow(x);
                if self.decls.get(d).has(DeclFlags::INVALID) {
                    return true;
                }
                let k = self.decls.get(d).kind();
                k.is_function()
                    || k == DeclKind::FunctionTemplate
                    || k == DeclKind::UnresolvedUsingValue
            })
    }

    /// True if `decls`, a lookup for a nested-name-specifier, namespace-name,
    /// type-name, or template-name, holds distinct entities that are all
    /// members of namespaces (`[basic.lookup.general]/1`): two namespaces
    /// (a namespace alias counting as the namespace it names), two types (a
    /// typedef-name counting as its canonical type), or two templates.
    #[inline]
    pub fn is_ambiguous_namespace_scope_lookup(&self, decls: &[DeclId]) -> bool {
        #[derive(PartialEq)]
        enum Key {
            Namespace(DeclId),
            Type(QualType),
            Other(DeclId),
        }
        if decls.len() < 2 {
            return false;
        }
        let mut keys: Vec<Key> = Vec::new();
        for &x in decls {
            let d = self.strip_shadow(x);
            let in_namespace = self.decls.get(d).ctx().is_some_and(|c| {
                matches!(
                    self.decls.get(self.redecl_context(c)).kind(),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                )
            });
            if !in_namespace || self.decls.get(d).has(DeclFlags::INVALID) {
                return false;
            }
            let key = match self.decls.get(d).kind() {
                DeclKind::Namespace => Key::Namespace(self.first(d)),
                DeclKind::NamespaceAlias => Key::Namespace(self.first(self.resolve_alias(d))),
                DeclKind::UnresolvedUsingTypename | DeclKind::UnresolvedUsingIfExists => {
                    return false;
                }
                _ => match self.designated_type(d) {
                    Some(t) => Key::Type(t),
                    None => Key::Other(self.first(d)),
                },
            };
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        keys.len() > 1
    }

    /// Classifies a filtered namespace-qualified lookup result into
    /// [`NsLookupResult::NotFound`], [`NsLookupResult::Found`], or
    /// [`NsLookupResult::Ambiguous`] according to `kind` (spec/ast.md §4.3.2).
    ///
    /// Owns the dispatch from [`LookupKind`] to the unified ambiguity
    /// predicates ([`Ast::is_ambiguous_ordinary_lookup`],
    /// [`Ast::is_ambiguous_namespace_scope_lookup`], and the
    /// [`LookupKind::All`] same-scope tag + non-tag rule).
    pub fn classify_ns_lookup(
        &self,
        filtered: &FilteredLookup,
        kind: LookupKind,
    ) -> NsLookupResult {
        self.classify_ns_lookup_with_scope(filtered, kind, |d| scope_for_hiding(self, d))
    }

    pub(crate) fn classify_ns_lookup_with_scope<S: Eq>(
        &self,
        filtered: &FilteredLookup,
        kind: LookupKind,
        scope: impl Fn(DeclId) -> S,
    ) -> NsLookupResult {
        let entries: Vec<NsLookupEntry> = filtered
            .decls
            .iter()
            .copied()
            .zip(filtered.found.iter().copied())
            .map(|(decl, found)| NsLookupEntry { decl, found })
            .collect();
        match entries.len() {
            0 => NsLookupResult::NotFound,
            1 => NsLookupResult::Found(entries),
            _ => {
                let ambiguous = match kind {
                    LookupKind::Namespace
                    | LookupKind::Nested
                    | LookupKind::Type
                    | LookupKind::Elaborated
                    | LookupKind::Tag => self.is_ambiguous_namespace_scope_lookup(&filtered.decls),
                    LookupKind::Ordinary => {
                        if all_namespaces(self, &filtered.decls) {
                            self.is_ambiguous_namespace_scope_lookup(&filtered.decls)
                        } else {
                            self.is_ambiguous_ordinary_lookup(&filtered.decls)
                        }
                    }
                    LookupKind::All => {
                        if all_namespaces(self, &filtered.decls) {
                            self.is_ambiguous_namespace_scope_lookup(&filtered.decls)
                        } else if !self.is_ambiguous_ordinary_lookup(&filtered.decls) {
                            false
                        } else {
                            let first_scope = scope(filtered.found[0]);
                            let same_scope =
                                filtered.found.iter().all(|&f| scope(f) == first_scope);
                            let tags: Vec<DeclId> = filtered
                                .decls
                                .iter()
                                .copied()
                                .filter(|&d| is_tag_kind(self.decls.get(d).kind()))
                                .collect();
                            let non_tags: Vec<DeclId> = filtered
                                .decls
                                .iter()
                                .copied()
                                .filter(|&d| !is_tag_kind(self.decls.get(d).kind()))
                                .collect();
                            let tags_ok = !self.is_ambiguous_ordinary_lookup(&tags);
                            let non_tags_ok = !self.is_ambiguous_ordinary_lookup(&non_tags);
                            !(same_scope && tags_ok && non_tags_ok)
                        }
                    }
                };
                if ambiguous {
                    NsLookupResult::Ambiguous(entries)
                } else {
                    NsLookupResult::Found(entries)
                }
            }
        }
    }

    /// Plain namespace-qualified lookup of `name` in namespace (or translation
    /// unit) `ns` (`[namespace.qual]`, spec/ast.md §4.3.2), delegating to the
    /// unified [`Ast::walk_ns_qualified`] core, module-visibility rules, and
    /// [`Ast::classify_ns_lookup`].
    ///
    /// Resolves `NamespaceAlias`es, searches `ns`'s own table (including its
    /// inline namespaces, skipping `ADL_ONLY` hidden friends and non-visible
    /// module declarations), and if nothing acceptable is found searches
    /// namespaces nominated by `ns`'s using-directives transitively (each
    /// visited at most once, stopping along any branch that yields a match).
    /// Deterministic and read-only.
    pub fn lookup_ns_qualified(
        &self,
        ns: DeclId,
        name: DeclName,
        kind: LookupKind,
    ) -> NsLookupResult {
        self.lookup_ns_qualified_with_edges(self, ns, name, kind)
    }

    /// Plain namespace-qualified lookup over an arbitrary
    /// [`LookupEdgeProvider`] (for overlaid or counterfactual lookup views
    /// sharing the same core walk, module visibility, and ambiguity rules).
    pub fn lookup_ns_qualified_with_edges<E: LookupEdgeProvider>(
        &self,
        edges: &E,
        ns: DeclId,
        name: DeclName,
        kind: LookupKind,
    ) -> NsLookupResult {
        let resolved = self.resolve_alias(ns);
        let k = self.decls.get(resolved).kind();
        if !matches!(k, DeclKind::TranslationUnit | DeclKind::Namespace) {
            return NsLookupResult::NotFound;
        }
        let holder = self.primary_context(self.redecl_context(resolved));
        let vis = self.module_visibility();
        let filtered = self.walk_ns_qualified(
            edges,
            holder,
            name,
            kind,
            &mut |d| self.accept_lookup(d, kind, self.lang_c),
            &mut |raw| self.module_visible_redecl(raw, &vis),
            &mut |_, _| {},
            &mut |_, _, _| {},
        );
        self.classify_ns_lookup(&filtered, kind)
    }

    /// Plain namespace-qualified lookup of identifier `name` in namespace (or
    /// translation unit) `ns`. Returns [`NsLookupResult::NotFound`] without
    /// mutating the interner if `name` was never interned.
    pub fn lookup_ns_qualified_name(
        &self,
        ns: DeclId,
        name: &str,
        kind: LookupKind,
    ) -> NsLookupResult {
        let Some(sym) = self.symbols().get(name) else {
            return NsLookupResult::NotFound;
        };
        self.lookup_ns_qualified(ns, DeclName::ident(sym), kind)
    }

    /// Resolves a namespace path `ns_path` starting from `::` (`self.tu`) and
    /// performs plain namespace-qualified lookup of identifier `name` in it.
    pub fn lookup_ns_path(&self, ns_path: &[&str], name: &str, kind: LookupKind) -> NsLookupResult {
        let mut cur = self.tu;
        for &seg in ns_path {
            match self.lookup_ns_qualified_name(cur, seg, LookupKind::Namespace) {
                NsLookupResult::Found(v) if !v.is_empty() => {
                    cur = self.resolve_alias(v[0].decl);
                }
                NsLookupResult::Ambiguous(v) => return NsLookupResult::Ambiguous(v),
                _ => return NsLookupResult::NotFound,
            }
        }
        self.lookup_ns_qualified_name(cur, name, kind)
    }

    /// Effective base-specifier access when written access may be defaulted
    /// (`Access::None` defaults to `Private` for `class` and `Public` for
    /// `struct`/`union`, `[class.access.base]/2`).
    #[inline]
    pub fn effective_base_access(&self, deriving: DeclId, written: Access) -> Access {
        match written {
            Access::None => {
                let def = self.definition(deriving).unwrap_or(deriving);
                if self.decls.record(def).is_some_and(|x| x.tag == TagKind::Class) {
                    Access::Private
                } else {
                    Access::Public
                }
            }
            a => a,
        }
    }

    /// True if `class` has `v` as a (direct or indirect) virtual base
    /// (clang `isVirtuallyDerivedFrom`). Each class is walked once (WP-400).
    pub fn has_virtual_base(&self, class: DeclId, v: DeclId) -> bool {
        let v = self.first(v);
        let mut work = vec![class];
        let mut walked: FxHashSet<DeclId> = FxHashSet::default();
        while let Some(c) = work.pop() {
            let Some(def) = self.definition(c) else { continue };
            if !walked.insert(def) || walked.len() > 4096 {
                continue;
            }
            for s in self.decls.bases(def, &self.lists) {
                let Some(b) = self.types.as_record(s.ty) else { continue };
                if s.is_virtual && self.first(b) == v {
                    return true;
                }
                work.push(b);
            }
        }
        false
    }

    /// clang's `HasOnlyStaticMembers` test for one declaration: a static data
    /// member, a static member function, a static member variable or function
    /// template, a nested type or type template, or an enumerator
    /// (`[class.member.lookup]/6`).
    pub fn is_static_member_kind(&self, d: DeclId) -> bool {
        let d = self.strip_shadow(d);
        match self.decls.get(d).kind() {
            DeclKind::Var
            | DeclKind::VarTemplate
            | DeclKind::EnumConstant
            | DeclKind::ClassTemplate
            | DeclKind::TypeAliasTemplate => true,
            k if is_type_kind(k) => true,
            DeclKind::CXXMethod => {
                self.decls.function(d).is_some_and(|f| f.spec.storage() == FnStorage::Static)
            }
            DeclKind::FunctionTemplate => self
                .template_info(d)
                .and_then(|t| t.pattern)
                .is_some_and(|p| self.is_static_member_kind(p)),
            _ => false,
        }
    }

    /// Unified core class member lookup (`[class.member.lookup]`, spec/ast.md
    /// §4.3.2), shared by `Sema::lookup_in_class_with` and read-only lookups
    /// on a finished [`Ast`] (including `NamespaceLookupAt`).
    ///
    /// Searches `c`'s own members (including its injected-class-name when
    /// applicable, `[class.pre]/2`), else merges the results of its direct and
    /// indirect bases with virtual-base dominance (`[class.member.lookup]/6`)
    /// and subobject/type ambiguity detection.
    pub fn lookup_in_class_core(
        &self,
        c: DeclId,
        name: DeclName,
        kind: LookupKind,
        opts: ClassLookupOptions,
        visible: &mut impl FnMut(DeclId) -> Option<DeclId>,
        skip_base: &mut impl FnMut(DeclId) -> bool,
    ) -> ClassLookupResult {
        let def = self.definition(c).unwrap_or(c);
        let mut st = ClassLeafWalk { opts, ..ClassLeafWalk::default() };
        let hit = self.class_hit_core(def, name, kind, &mut st, visible, skip_base);
        let Some(hit) = hit else {
            return ClassLookupResult {
                naming: Some(def),
                unknown_base: st.unknown_base,
                cut: st.cut,
                through: st.through,
                visits: st.visits,
                ..ClassLookupResult::default()
            };
        };
        let mut ambiguity = None;
        if hit.mixed {
            ambiguity = Some(MemberAmbiguity::Types(hit.ambig_decls));
        } else {
            let mut keys: Vec<(Option<DeclId>, Vec<u32>)> = Vec::new();
            for p in &hit.paths {
                let k = p.subobject_key(self);
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
            if keys.len() > 1
                && !hit.found.decls.iter().all(|&d| self.is_static_member_kind(d))
                && let Some(&decl) = hit
                    .found
                    .decls
                    .iter()
                    .find(|&&d| {
                        self.decls.get(d).kind() == DeclKind::FunctionTemplate
                            || !self.is_static_member_kind(d)
                    })
                    .or_else(|| hit.found.decls.first())
            {
                ambiguity = Some(MemberAmbiguity::Subobjects { decl, paths: hit.paths.clone() });
            }
        }
        ClassLookupResult {
            naming: Some(def),
            decls: hit.found.decls,
            found: hit.found.found,
            ambiguity,
            paths: hit.paths,
            all_injected: hit.all_injected,
            unknown_base: st.unknown_base,
            cut: st.cut,
            through: st.through,
            visits: st.visits,
        }
    }

    fn class_hit_core(
        &self,
        def: DeclId,
        name: DeclName,
        kind: LookupKind,
        st: &mut ClassLeafWalk,
        visible: &mut impl FnMut(DeclId) -> Option<DeclId>,
        skip_base: &mut impl FnMut(DeclId) -> bool,
    ) -> Option<ClassHitCore> {
        let mut leaves = self.class_leaves_core(def, name, kind, 0, st, visible, skip_base);
        self.remove_dominated_leaves(&mut leaves);
        let mut it = leaves.into_iter();
        let first_leaf = it.next()?;
        let ambig_decls: Vec<DeclId> =
            first_leaf.found.decls.first().copied().into_iter().collect();
        let mut acc = ClassHitCore {
            found: first_leaf.found,
            paths: vec![first_leaf.path],
            ambig_decls,
            mixed: false,
            all_injected: first_leaf.injected,
        };
        // [class.member.lookup]/3: a type declaration stands for the type
        // it designates (clang `HasSameDeclarations`), so typedefs of one
        // type found in different bases name the same member.
        let keys = |f: &FilteredLookup| -> Vec<Result<QualType, DeclId>> {
            let mut v = Vec::new();
            for &d in &f.decls {
                let k = self.designated_type(self.strip_shadow(d)).ok_or(self.first(d));
                if !v.contains(&k) {
                    v.push(k);
                }
            }
            v
        };
        let same = |a: &FilteredLookup, b: &FilteredLookup| {
            let (x, y) = (keys(a), keys(b));
            x.len() == y.len() && x.iter().all(|k| y.contains(k))
        };
        for leaf in it {
            acc.all_injected &= leaf.injected;
            if let Some(&d) = leaf.found.decls.first() {
                let f = self.first(d);
                if !acc.ambig_decls.iter().any(|&o| self.first(o) == f) {
                    acc.ambig_decls.push(d);
                }
            }
            if acc.mixed || !same(&acc.found, &leaf.found) {
                acc.mixed = true;
                for (j, &d) in leaf.found.decls.iter().enumerate() {
                    let f = self.first(d);
                    if !acc.found.decls.iter().any(|&o| self.first(o) == f) {
                        acc.found.decls.push(d);
                        acc.found.found.push(leaf.found.found[j]);
                    }
                }
            }
            acc.paths.push(leaf.path);
        }
        Some(acc)
    }

    fn class_own_leaf(
        &self,
        def: DeclId,
        name: DeclName,
        kind: LookupKind,
        opts: ClassLookupOptions,
        visible: &mut impl FnMut(DeclId) -> Option<DeclId>,
    ) -> Option<ClassLeaf> {
        let mut own = self.filter_lookup(
            self.lookup_local(def, name).iter_ordinary(),
            kind,
            &mut |d| self.accept_lookup(d, kind, opts.is_c),
            visible,
        );
        let mut injected = false;
        if own.is_empty()
            && self.decls.get(def).name() == name
            && (!matches!(kind, LookupKind::All | LookupKind::Namespace)
                || kind == LookupKind::All && opts.injected_all)
            // C has no injected-class-name: inside `struct S { ... }` an
            // ordinary `S` is a typedef or object of an enclosing scope
            // (C17 6.2.3p1), only `struct S` the tag.
            && (!opts.is_c || matches!(kind, LookupKind::Tag | LookupKind::Elaborated))
        {
            // The injected-class-name ([class.pre]/2).
            own.decls.push(def);
            own.found.push(def);
            injected = true;
        }
        (!own.is_empty()).then(|| {
            let empty = BasePath {
                specs: Vec::new(),
                classes: Vec::new(),
                written: Vec::new(),
                last_virtual: None,
                first_virtual: None,
            };
            ClassLeaf { found: own, path: empty, virtuals: Vec::new(), injected }
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn class_leaves_core(
        &self,
        def: DeclId,
        name: DeclName,
        kind: LookupKind,
        depth: usize,
        st: &mut ClassLeafWalk,
        visible: &mut impl FnMut(DeclId) -> Option<DeclId>,
        skip_base: &mut impl FnMut(DeclId) -> bool,
    ) -> Vec<ClassLeaf> {
        if depth > 256 {
            st.cut = true;
            return Vec::new();
        }
        if st.barren.get(&def).is_some_and(|&d| d <= depth) {
            return Vec::new();
        }
        st.visits += 1;
        if let Some(leaf) = self.class_own_leaf(def, name, kind, st.opts, visible) {
            return vec![leaf];
        }
        let Some(rec) = self.decls.record(def) else { return Vec::new() };
        let idx: Vec<u32> = self.lists.get(rec.bases).to_vec();
        if !idx.is_empty() {
            st.through.push(def);
        }
        let specs: Vec<BaseSpec> = self.decls.bases(def, &self.lists).copied().collect();
        let cut_above = std::mem::replace(&mut st.cut, false);
        let mut out = Vec::new();
        for (&i, spec) in idx.iter().zip(specs) {
            if spec.pack_expansion {
                st.unknown_base = true;
                continue;
            }
            let Some(b) = self.types.as_record(spec.ty) else {
                st.unknown_base = true;
                continue;
            };
            let dep_base =
                self.types.is_dependent(spec.ty) || self.decls.get(b).has(DeclFlags::DEPENDENT_CTX);
            if dep_base {
                st.unknown_base = true;
            }
            if skip_base(b) {
                continue;
            }
            let Some(bdef) = self.definition(b) else {
                st.unknown_base = true;
                continue;
            };
            if st.opts.require_complete_bases
                && (dep_base
                    || self.decls.get(bdef).has(DeclFlags::INVALID)
                    || !self
                        .decls
                        .record(bdef)
                        .is_some_and(|r| r.defn.contains(DefinitionBits::COMPLETE)))
            {
                st.unknown_base = true;
                continue;
            }
            if spec.is_virtual && st.virtuals.get(&bdef).is_some_and(|&d| d <= depth + 1) {
                // This virtual base subobject was searched already.
                continue;
            }
            let cut_before = std::mem::replace(&mut st.cut, false);
            let leaves =
                self.class_leaves_core(bdef, name, kind, depth + 1, st, visible, skip_base);
            if spec.is_virtual {
                // Searched for good unless the limit cut it.
                st.virtuals.insert(bdef, if st.cut { depth + 1 } else { 0 });
            }
            st.cut |= cut_before;
            for mut leaf in leaves {
                leaf.path.specs.insert(0, i);
                leaf.path.classes.insert(0, b);
                leaf.path.written.insert(0, spec.ty);
                if spec.is_virtual {
                    leaf.path.first_virtual = Some(b);
                    leaf.path.last_virtual = leaf.path.last_virtual.or(Some(b));
                    leaf.virtuals.push(b);
                }
                out.push(leaf);
                if out.len() > 4096 {
                    st.cut = true;
                    return out;
                }
            }
        }
        if out.is_empty() {
            // Barren at any depth unless the limit cut it.
            st.barren.insert(def, if st.cut { depth } else { 0 });
        }
        st.cut |= cut_above;
        out
    }

    /// `[class.member.lookup]/6` dominance (clang `lookupInBases`): a result
    /// found through a virtual base `V` is hidden when another result is found
    /// in a class that has `V` as a virtual base.
    fn remove_dominated_leaves(&self, leaves: &mut Vec<ClassLeaf>) {
        if leaves.len() < 2 || leaves.iter().all(|l| l.virtuals.is_empty()) {
            return;
        }
        let ends: Vec<DeclId> =
            leaves.iter().filter_map(|l| l.path.classes.last().copied()).collect();
        let keep: Vec<bool> = leaves
            .iter()
            .map(|l| !l.virtuals.iter().any(|&v| ends.iter().any(|&h| self.has_virtual_base(h, v))))
            .collect();
        let mut k = keep.into_iter();
        leaves.retain(|_| k.next().unwrap_or(true));
    }
}

/// One way from a derived class to a base class subobject.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BasePath {
    /// The base-specifier indices walked, derived first.
    pub specs: Vec<u32>,
    /// The classes visited after the derived class, ending with the base.
    pub classes: Vec<DeclId>,
    /// The base-specifier types as written, parallel to `classes`.
    pub written: Vec<QualType>,
    /// The last class reached through a `virtual` base-specifier, if any.
    pub last_virtual: Option<DeclId>,
    /// The first class reached through a `virtual` base-specifier, if any
    /// (clang's "detected virtual" base, named in diagnostics).
    pub first_virtual: Option<DeclId>,
}

impl BasePath {
    /// The subobject a path designates: paths through the same virtual base
    /// share their prefix up to it.
    pub fn subobject_key(&self, ast: &Ast) -> (Option<DeclId>, Vec<u32>) {
        match self.last_virtual {
            Some(v) => {
                let vf = ast.first(v);
                let at = self.classes.iter().rposition(|&c| ast.first(c) == vf).unwrap_or(0);
                (Some(vf), self.specs[at + 1..].to_vec())
            }
            None => (None, self.specs.clone()),
        }
    }
}

/// Why a class member lookup is ambiguous (`[class.member.lookup]/6`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MemberAmbiguity {
    /// Different declaration sets were found in different base classes
    /// (clang `AmbiguousBaseSubobjectTypes`): every declaration found.
    Types(Vec<DeclId>),
    /// The same non-static member was found in distinct base class subobjects
    /// (clang `AmbiguousBaseSubobjects`): the member and the paths from the
    /// naming class to each subobject.
    Subobjects {
        /// The member found.
        decl: DeclId,
        /// The paths to the subobjects it was found in.
        paths: Vec<BasePath>,
    },
}

/// Options controlling [`Ast::lookup_in_class_core`].
#[derive(Clone, Copy, Debug, Default)]
pub struct ClassLookupOptions {
    /// Language mode: in C, classes have no injected-class-name except for
    /// [`LookupKind::Tag`] (C17 6.2.3p1).
    pub is_c: bool,
    /// A [`LookupKind::All`] search that also finds injected-class-names
    /// (using-declarator target lookup, `[namespace.udecl]/1`).
    pub injected_all: bool,
    /// Require each searched base to be complete and non-dependent, skipping
    /// unknown bases and marking [`ClassLookupResult::unknown_base`].
    pub require_complete_bases: bool,
}

/// The structured result of [`Ast::lookup_in_class_core`]
/// (`[class.member.lookup]`).
#[derive(Clone, Debug, Default)]
pub struct ClassLookupResult {
    /// The naming class definition searched.
    pub naming: Option<DeclId>,
    /// Filtered declarations found (latest redeclaration per entity, shadow
    /// stripped).
    pub decls: Vec<DeclId>,
    /// Parallel to `decls`: raw declarations hit (`UsingShadow` kept).
    pub found: Vec<DeclId>,
    /// Non-`None` when class member lookup is ambiguous
    /// (`[class.member.lookup]/6`).
    pub ambiguity: Option<MemberAmbiguity>,
    /// Paths from `naming` to each surviving leaf (empty path when found
    /// directly in `naming`).
    pub paths: Vec<BasePath>,
    /// True when every surviving leaf hit only an injected-class-name
    /// (`[class.pre]/2`), never an ordinary member declaration.
    pub all_injected: bool,
    /// True when the search encountered a dependent, pack-expansion,
    /// non-record, or incomplete base class whose member set is unknown.
    pub unknown_base: bool,
    /// True when the depth limit or leaf limit truncated the search.
    pub cut: bool,
    /// Classes whose own scope did not declare the name and whose
    /// base-specifiers were entered.
    pub through: Vec<DeclId>,
    /// Number of classes searched (for complexity bound verification).
    pub visits: usize,
}

struct ClassLeaf {
    found: FilteredLookup,
    path: BasePath,
    virtuals: Vec<DeclId>,
    injected: bool,
}

#[derive(Default)]
struct ClassLeafWalk {
    barren: FxHashMap<DeclId, usize>,
    virtuals: FxHashMap<DeclId, usize>,
    cut: bool,
    unknown_base: bool,
    visits: usize,
    through: Vec<DeclId>,
    opts: ClassLookupOptions,
}

struct ClassHitCore {
    found: FilteredLookup,
    paths: Vec<BasePath>,
    ambig_decls: Vec<DeclId>,
    mixed: bool,
    all_injected: bool,
}

#[cfg(test)]
mod tests {
    use super::{LookupEdgeProvider, LookupFlags, LookupKind, LookupTables};
    use crate::Ast;
    use crate::builder::{AstBuilder, DeclHead};
    use crate::decl::DeclKind;
    use crate::ids::DeclId;
    use crate::mem::HeapSize;
    use crate::names::DeclName;
    use kiln_source::Loc;
    use kiln_source::symbol::Interner;

    /// Custom [`LookupEdgeProvider`] demonstrating counterfactual lookup edges
    /// over the unified [`Ast::walk_ns_qualified`] core.
    struct CounterfactualEdges<'a> {
        base: &'a Ast,
        extra_dir: (DeclId, DeclId),
        hidden_local: Option<(DeclId, DeclName)>,
    }

    impl LookupEdgeProvider for CounterfactualEdges<'_> {
        fn local_ordinary(&self, ctx: DeclId, name: DeclName) -> impl Iterator<Item = DeclId> + '_ {
            let hide = self.hidden_local == Some((ctx, name));
            let base_iter = self.base.local_ordinary(ctx, name);
            base_iter.filter(move |_| !hide)
        }

        fn using_directives(&self, ctx: DeclId) -> impl DoubleEndedIterator<Item = DeclId> + '_ {
            let extra = (ctx == self.extra_dir.0).then_some(self.extra_dir.1);
            self.base.using_directives(ctx).chain(extra)
        }

        fn has_no_using_directives(&self) -> bool {
            false
        }
    }

    #[test]
    fn custom_edge_provider_reuses_unified_walk() {
        let mut ast =
            Ast::new(std::sync::Arc::new(Interner::new()), crate::types::TypeContext::default());
        let sym_a = ast.symbols().intern("A");
        let sym_b = ast.symbols().intern("B");
        let sym_x = ast.symbols().intern("x");
        let ns_a;
        let ns_b;
        let var_a;
        let var_b;
        {
            let mut b = AstBuilder::new(&mut ast);
            let tu = b.ast().tu;
            ns_a =
                b.namespace(DeclHead::new(tu, DeclName::ident(sym_a), Loc::INVALID), false, None);
            ns_b =
                b.namespace(DeclHead::new(tu, DeclName::ident(sym_b), Loc::INVALID), false, None);
            let int_ty = crate::ids::QualType::unqual(crate::ids::TypeId::INT);
            var_a = b.var(
                DeclHead::new(ns_a, DeclName::ident(sym_x), Loc::INVALID),
                int_ty,
                crate::decl::VarSpec::default(),
                None,
            );
            var_b = b.var(
                DeclHead::new(ns_b, DeclName::ident(sym_x), Loc::INVALID),
                int_ty,
                crate::decl::VarSpec::default(),
                None,
            );
            b.ast_mut().lookup.insert(ns_a, DeclName::ident(sym_x), var_a, None, false);
            b.ast_mut().lookup.insert(ns_b, DeclName::ident(sym_x), var_b, None, false);
        }
        let name_x = DeclName::ident(sym_x);
        // Plain AST finds A::x.
        assert_eq!(
            ast.lookup_ns_qualified(ns_a, name_x, LookupKind::Ordinary).single(),
            Some(var_a)
        );
        // Counterfactual edges hide A::x and inject `using namespace B;` into A -> finds B::x.
        let cf = CounterfactualEdges {
            base: &ast,
            extra_dir: (ns_a, ns_b),
            hidden_local: Some((ns_a, name_x)),
        };
        assert_eq!(
            ast.lookup_ns_qualified_with_edges(&cf, ns_a, name_x, LookupKind::Ordinary).single(),
            Some(var_b)
        );
        assert_eq!(ast.decls.get(var_b).kind(), DeclKind::Var);
    }

    #[test]
    fn classify_ns_lookup_dispatches_all_kinds() {
        use super::FilteredLookup;
        let mut ast =
            Ast::new(std::sync::Arc::new(Interner::new()), crate::types::TypeContext::default());
        let sym_a = ast.symbols().intern("A");
        let sym_b = ast.symbols().intern("B");
        let sym_t = ast.symbols().intern("Thing");
        let (ns_a, ns_b, tag_a, var_a, var_b);
        {
            let mut b = AstBuilder::new(&mut ast);
            let tu = b.ast().tu;
            ns_a =
                b.namespace(DeclHead::new(tu, DeclName::ident(sym_a), Loc::INVALID), false, None);
            ns_b =
                b.namespace(DeclHead::new(tu, DeclName::ident(sym_b), Loc::INVALID), false, None);
            let int_ty = crate::ids::QualType::unqual(crate::ids::TypeId::INT);
            tag_a = b.record(
                DeclHead::new(ns_a, DeclName::ident(sym_t), Loc::INVALID),
                crate::decl::TagKind::Struct,
                None,
            );
            var_a = b.var(
                DeclHead::new(ns_a, DeclName::ident(sym_t), Loc::INVALID),
                int_ty,
                crate::decl::VarSpec::default(),
                None,
            );
            var_b = b.var(
                DeclHead::new(ns_b, DeclName::ident(sym_t), Loc::INVALID),
                int_ty,
                crate::decl::VarSpec::default(),
                None,
            );
        }
        // Same-scope tag + non-tag is Found under LookupKind::All.
        let same_scope = FilteredLookup { decls: vec![tag_a, var_a], found: vec![tag_a, var_a] };
        assert!(ast.classify_ns_lookup(&same_scope, LookupKind::All).is_found());
        // Cross-scope tag + non-tag is Ambiguous under LookupKind::All.
        let cross_scope = FilteredLookup { decls: vec![tag_a, var_b], found: vec![tag_a, var_b] };
        assert!(ast.classify_ns_lookup(&cross_scope, LookupKind::All).is_ambiguous());
        // Empty filtered set is NotFound.
        assert!(
            ast.classify_ns_lookup(&FilteredLookup::default(), LookupKind::Ordinary).is_not_found()
        );
    }

    /// The kept sums (WP-313) equal the sums over the sets after
    /// singleton entries, set creation, appends, replacements and
    /// duplicates.
    #[test]
    fn set_meter_tracks_the_sets() {
        let i = Interner::new();
        let mut t = LookupTables::new();
        let ctx = DeclId::new(1);
        for n in 0..40u32 {
            let name = DeclName::ident(i.intern(&format!("f{}", n % 7)));
            let d = DeclId::new(2 + n);
            t.insert(ctx, name, d, None, n % 3 == 0);
            t.insert(ctx, name, d, None, false);
            if n % 5 == 0 {
                t.insert(ctx, name, DeclId::new(100 + n), Some(d), false);
            }
            t.insert_with_flags(ctx, name, DeclId::new(200 + n), None, LookupFlags::ADL_ONLY);
            let words: usize = t.sets.iter().map(Vec::len).sum();
            let cap: usize = t.sets.iter().map(Vec::capacity).sum();
            assert_eq!((t.set_words, t.set_cap), (words, cap));
            // The instantiation meter's allocation-free sum (WP-645) is
            // the report rows' live bytes (spec/ast.md §2.3).
            let rows = t.heap_bytes();
            let report =
                rows.row("table").unwrap().live_bytes + rows.row("sets").unwrap().live_bytes;
            assert_eq!(t.live_bytes(), report);
        }
    }

    #[test]
    fn lookup_in_class_core_marks_incomplete_base_unknown() {
        let mut ast =
            Ast::new(std::sync::Arc::new(Interner::new()), crate::types::TypeContext::default());
        let sym_inc = ast.symbols().intern("Inc");
        let sym_der = ast.symbols().intern("Der");
        let sym_ref = ast.symbols().intern("Ref");
        let inc;
        let der;
        {
            let mut b = AstBuilder::new(&mut ast);
            let tu = b.ast().tu;
            inc = b.record(
                DeclHead::new(tu, DeclName::ident(sym_inc), Loc::INVALID),
                crate::decl::TagKind::Struct,
                None,
            );
            der = b.record(
                DeclHead::new(tu, DeclName::ident(sym_der), Loc::INVALID),
                crate::decl::TagKind::Struct,
                None,
            );
            let inc_ty = b.ast().tag_type(inc);
            let spec = crate::decl::BaseSpec {
                ty: inc_ty,
                loc: Loc::INVALID,
                is_virtual: false,
                access: crate::decl::Access::Public,
                pack_expansion: false,
            };
            let ast_mut = b.ast_mut();
            ast_mut.decls.begin_definition(der);
            ast_mut.decls.set_bases(der, &[spec], &mut ast_mut.lists).expect("bases");
            ast_mut.decls.complete_definition(der);
        }
        let res = ast.lookup_in_class_core(
            der,
            DeclName::ident(sym_ref),
            LookupKind::Ordinary,
            super::ClassLookupOptions {
                is_c: false,
                injected_all: false,
                require_complete_bases: true,
            },
            &mut Some,
            &mut |_| false,
        );
        assert!(res.unknown_base);
        assert!(res.decls.is_empty());
    }
}
