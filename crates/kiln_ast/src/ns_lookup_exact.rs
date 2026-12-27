//! Namespace spelling and lookup at the point of a written reference.

use std::cell::{Cell, OnceCell, RefCell, RefMut};
use std::collections::{HashMap, HashSet};

use kiln_source::symbol::Symbol;
use kiln_source::{Loc, SourceManager};

use super::{
    CHAIN_BOUND, ClosureOrder, ConflictClass, Forwarded, Friends, NsCounterfactual, NsHeld, NsRef,
    NsUsingSet, NsViewError, SyntheticUsing, View, Written, is_friend_decl, semantic_namespace,
    walk_closure,
};
use crate::Ast;
use crate::decl::{Access, DeclFlags, DeclKind, DefinitionBits, FriendKind};
use crate::exact_map::{ExactTuPosition, is_before_in_tu};
use crate::ids::{DeclId, StmtId};
use crate::lookup::{
    BasePath, ClassLookupOptions, LookupEdgeProvider, LookupFlags, LookupKind, NsLookupEntry,
    NsLookupResult, is_tag_kind, scope_for_hiding,
};
use crate::modules::ModuleVisibility;
use crate::names::DeclName;
use crate::stmt::StmtKind;
use crate::templates::SpecKind;
use crate::types::Nns;
use crate::written_refs::{ElaboratedOutcome, ElaboratedUse, NsLayout};

#[path = "ns_lookup_split.rs"]
mod split;
use split::OpeningSplit;
#[path = "ns_lookup_synthetic.rs"]
mod synthetic;
pub use split::{
    BoundarySide, SplitDirectiveId, SplitDirectivePair, SplitDirectivePairConflict,
    SplitDirectiveRespelling, SplitDirectiveRespellingConflict, SplitGuardedImport,
    SplitNomination, SplitNomineeEmptiness, SplitOpeningIndependence, SplitRedeclaration,
    SplitRedeclarations, SplitRetainedStub, SplitRetainedStubRefusal, SplitSegment, SplitSide,
    SplitUsingDirective, SplitWatchedHead, SplitWatchedQuery, is_split_instantiation_backing,
    split_decl_file_spans, split_directive_inputs_in_tu_order,
};
use synthetic::{Installed, SyntheticOverlay, inserted_before_site};

/// A namespace's identity and structure in a checked lookup projection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectedNamespace {
    /// Canonical namespace in this projection, after resolving aliases and merges.
    pub namespace: NsRef,
    /// Immediate enclosing namespace. Only the translation unit has no parent.
    pub parent: Option<NsRef>,
    /// The projected name. The translation unit and unnamed namespaces have none.
    pub name: Option<Symbol>,
    /// Whether the namespace itself is inline in this projection.
    pub inline: bool,
    /// Whether the namespace itself is unnamed. This is false for the translation unit.
    pub anonymous: bool,
}

/// One component of an exact namespace lookup in an opening split.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitNamespaceBinding {
    /// Namespace in which lookup stopped. Absent if lookup found nothing.
    pub scope: Option<NsRef>,
    /// Each distinct namespace named by this component, or holding a
    /// declaration matched by an unqualified member lookup.
    pub nominees: Vec<NsRef>,
    /// Whether lookup found conflicting candidates.
    pub ambiguous: bool,
    /// Directive edges on paths to the candidates in the winning scope.
    pub nominations: Vec<SplitNomination>,
}

/// One candidate matched during [`NamespaceLookupAt::probe_qualified_lookup`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LookupProbeCandidate {
    /// A canonical real or synthesized namespace (`NsRef::Real` or `NsRef::New`).
    Namespace(NsRef),
    /// A canonical non-namespace declaration (or entity) found by lookup.
    Decl(DeclId),
}

/// Outcome of one qualifier component in [`QualifiedLookupProbe`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QualifierStepProbe {
    /// The qualifier component resolved unambiguously to one namespace.
    Resolved(NsRef),
    /// The qualifier component matched multiple conflicting candidates.
    Ambiguous(Vec<LookupProbeCandidate>),
    /// The qualifier component matched no declaration or namespace.
    NotFound,
    /// The qualifier component resolved unambiguously to a non-namespace
    /// declaration (hiding any outer namespace of the same name).
    NotNamespace(DeclId),
}

/// Outcome of the terminal lookup in [`QualifiedLookupProbe`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalStepProbe {
    /// Namespace searched for the terminal name.
    pub namespace: NsRef,
    /// Whether terminal lookup reported an ambiguity.
    pub ambiguous: bool,
    /// Distinct candidates matched by terminal lookup.
    pub candidates: Vec<LookupProbeCandidate>,
}

/// Step-by-step post-edit probe of a qualified (or rooted) lookup for witness
/// construction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QualifiedLookupProbe {
    /// One entry per qualifier component walked, stopping at the first
    /// non-`Resolved` step.
    pub qualifier_steps: Vec<(Symbol, QualifierStepProbe)>,
    /// Terminal lookup in the resolved qualifier namespace when every
    /// qualifier component resolved unambiguously (or when `qualifier` was
    /// empty and `rooted` was true). `None` if a qualifier component stopped
    /// early.
    pub terminal: Option<TerminalStepProbe>,
}

/// Why changing an elaborated type-specifier to a qualified name is unsafe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequalTag {
    /// This spelling introduced a tag.
    DeclaresTag,
    /// This spelling found a tag declared only by elaborated specifiers that move.
    FindsMovedTag,
}

/// Syntactic context of a name that declares or specializes an entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclarativeSpelling {
    /// An ordinary declaration or an explicit instantiation.
    Ordinary,
    /// An ordinary function definition. A qualified function template
    /// definition must name the namespace that directly owns the template.
    OrdinaryFunctionDefinition,
    /// A non-defining primary function template redeclaration. A qualifier
    /// in the lexical namespace or its inline set must directly own it.
    FunctionTemplateRedeclaration,
    /// A primary variable template redeclaration, including a definition.
    /// Its qualifier must name the namespace that directly owns the template.
    VariableTemplateRedeclaration,
    /// A friend declaration.
    Friend,
    /// A friend function template declaration. Its qualifier must name
    /// its template's own namespace.
    FriendFunctionTemplate,
    /// Keep an unqualified specialization or explicit instantiation as written.
    KeepUnqualifiedSpecialization,
    /// A full or partial specialization with a proposed namespace qualifier.
    QualifiedSpecialization {
        /// The qualifier begins with `::`.
        rooted: bool,
    },
    /// An explicit instantiation with a proposed namespace qualifier.
    QualifiedInstantiation,
}

impl DeclarativeSpelling {
    fn accepts_inline_member(self, qualified: bool) -> bool {
        match self {
            Self::KeepUnqualifiedSpecialization => !qualified,
            _ => qualified,
        }
    }
}

/// Whether a namespace can own the proposed declarative spelling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclarativeOwnership {
    /// Lookup and the lexical namespace both support the declaration.
    Owned,
    /// A qualified template name belongs to the named namespace's inline
    /// set. The spelling requires direct ownership, or the lexical
    /// namespace encloses the template's own namespace but fails to
    /// enclose the qualifier's namespace.
    SemanticNamespaceOnly,
    /// The declaration would not be owned here.
    Unowned,
}

/// The namespace denoted by the qualifier and the terminal lookup result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PositionedLookup {
    /// The qualifier's namespace, with aliases resolved. An unqualified
    /// spelling has no qualifier namespace.
    pub namespace: Option<NsRef>,
    /// The declarations found, retaining using-shadows and namespace aliases.
    pub found: NsLookupResult,
    /// Projected namespaces (`NsRef::New`) found by the terminal lookup
    /// alongside or in place of `found`.
    pub new_namespaces: Vec<NsRef>,
    /// Found entries reached only through a synthetic using-declaration.
    pub forwarded: Vec<Forwarded>,
}

/// The declaration order constraint on a lookup. A declaration limit is
/// used during using-declaration recomputation, a decl-index ceiling for
/// kept elaborated uses, and a site limit for a rewrite.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LookupLimit {
    Decl(DeclId),
    BeforeDeclIndex(u32),
    Site(ExactSite),
    EndOfTu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ExactSite {
    at: Loc,
    written: Loc,
    moved: Option<DeclId>,
    pub(super) member_owner: Option<DeclId>,
    before_boundary: bool,
}

impl ExactSite {
    pub(super) fn moved_at(paste: Loc, written: Loc, moved: DeclId) -> Self {
        Self { at: paste, written, moved: Some(moved), member_owner: None, before_boundary: false }
    }

    pub(super) fn kept_at(at: Loc) -> Self {
        Self { at, written: at, moved: None, member_owner: None, before_boundary: false }
    }

    #[cfg(test)]
    pub(super) fn test_site(at: Loc) -> Self {
        Self::kept_at(at)
    }
}

type BlockDirectiveMap = HashMap<DeclId, (Loc, Loc)>;

pub(super) struct ExactPositions<'a> {
    pub(super) sm: &'a SourceManager,
    added: HashMap<DeclId, usize>,
    placements: HashMap<DeclId, Loc>,
    openings: RefCell<HashMap<NsRef, Option<Loc>>>,
    front: OnceCell<Option<Loc>>,
    module_visibility: ModuleVisibility,
    source_index: OnceCell<SourceIndex>,
    namespace_openings: RefCell<HashMap<DeclId, Option<NamespaceOpenings>>>,
    last_source_order: RefCell<SiteSourceOrder>,
    block_directives: RefCell<HashMap<DeclId, Option<BlockDirectiveMap>>>,
    verified_written: RefCell<HashMap<(DeclId, Option<NsRef>), bool>>,
    verifying_written: RefCell<HashSet<(DeclId, Option<NsRef>)>>,
    synthetic: Option<Box<SyntheticOverlay>>,
}

impl ExactPositions<'_> {
    pub(super) fn placement(&self, d: DeclId) -> Option<Loc> {
        self.placements.get(&d).copied()
    }

    fn source_index(&self, ast: &Ast) -> &SourceIndex {
        self.source_index.get_or_init(|| SourceIndex::build(ast))
    }

    fn source_order_at(&self, at: Loc) -> RefMut<'_, SiteSourceOrder> {
        let mut order = self.last_source_order.borrow_mut();
        if order.at != at {
            order.at = at;
            order.position = ExactTuPosition::new(self.sm, at);
            order.before.clear();
        }
        order
    }

    fn block_directive_bounds(
        &self,
        ast: &Ast,
        func: DeclId,
        directive: DeclId,
    ) -> Option<(Loc, Loc)> {
        let mut cache = self.block_directives.borrow_mut();
        let map = cache.entry(func).or_insert_with(|| collect_block_directives(ast, func));
        map.as_ref()?.get(&directive).copied()
    }
}

/// Source comparisons shared by the reads at the current exact site.
/// Only comparisons with known declaration source are cached, so an
/// unavailable source location still produces a refusal on every read.
#[derive(Default)]
struct SiteSourceOrder {
    at: Loc,
    position: Option<ExactTuPosition>,
    before: HashMap<DeclId, bool>,
}

#[cfg(test)]
impl<'a> ExactPositions<'a> {
    pub(super) fn new_for_test(sm: &'a SourceManager, ast: &Ast) -> Self {
        Self {
            sm,
            added: HashMap::new(),
            placements: HashMap::new(),
            openings: RefCell::new(HashMap::new()),
            front: OnceCell::new(),
            module_visibility: ast.module_visibility(),
            source_index: OnceCell::new(),
            namespace_openings: RefCell::new(HashMap::new()),
            last_source_order: RefCell::default(),
            block_directives: RefCell::new(HashMap::new()),
            verified_written: RefCell::new(HashMap::new()),
            verifying_written: RefCell::new(HashSet::new()),
            synthetic: None,
        }
    }
}

/// Namespace lookups for rewrites with a known source position.
///
/// The namespace view supplies added, cut and re-homed declarations.
/// Original declarations and directives are read at the use's real
/// translation-unit position. An edit with an unknown position is refused
/// when it affects the lookup.
pub struct NamespaceLookupAt<'a, 'c> {
    view: View<'a, 'c>,
    split: Option<Box<OpeningSplit>>,
    cuts: OnceCell<CutIndex>,
    last_site: Cell<Option<CachedSite>>,
    added_conflicts: OnceCell<Result<(), NsViewError>>,
    // Temporary admission lookup. Only its function entries can span a split.
    reading_forwarder: Cell<bool>,
    // Guard recursive checks of real using-declarations in the nominated namespace.
    verifying_forwarder_usings: RefCell<HashSet<DeclId>>,
}

/// The portions of the original file buffers cut by the view. The running
/// maximum lets a point query check overlapping extents as well as disjoint
/// ones, without scanning all the cuts in the common disjoint case.
#[derive(Default)]
struct CutIndex {
    intervals: Vec<(Loc, Loc, DeclId)>,
    max_end: Vec<Loc>,
}

impl CutIndex {
    fn build(view: &View<'_, '_>) -> Self {
        let Some(table) = view.layout_evidence() else { return Self::default() };
        let mut intervals: Vec<_> = view
            .cf
            .remove
            .iter()
            .filter_map(|&(_, removed)| {
                let text = view.using_of(removed).unwrap_or(removed);
                let extent = table.plain_run(view.ast.decl_extent(text)?.full)?;
                Some((extent.lo, extent.hi, removed))
            })
            .collect();
        intervals.sort_unstable();
        let mut end = Loc::INVALID;
        let max_end = intervals
            .iter()
            .map(|&(_, hi, _)| {
                end = end.max(hi);
                end
            })
            .collect();
        Self { intervals, max_end }
    }

    fn containing(&self, at: Loc) -> Result<Option<DeclId>, NsViewError> {
        let upper = self.intervals.partition_point(|&(lo, _, _)| lo <= at);
        let lower = self.max_end[..upper].partition_point(|&hi| hi <= at);
        let mut contains = None;
        for &(_, hi, decl) in &self.intervals[lower..upper] {
            if at < hi {
                if contains.is_some_and(|previous| previous != decl) {
                    return Err(NsViewError::Unanswerable(decl));
                }
                contains = Some(decl);
            }
        }
        Ok(contains)
    }
}

#[derive(Clone, Copy)]
struct CachedSite {
    key: (Loc, DeclId),
    outcome: Result<(NsRef, ExactSite), NsViewError>,
}

#[derive(Default)]
struct SourceIndex {
    locals: HashMap<DeclId, Vec<DeclId>>,
    shadows: HashMap<(DeclId, DeclName), Vec<DeclId>>,
}

/// The winning redeclaration after each opening position, in TU order.
/// A redeclaration chain is latest-first, which need not be source order.
/// Each prefix therefore keeps the lowest chain index it contains.
struct NamespaceOpenings(Vec<(ExactTuPosition, DeclId)>);

struct ExactMatch {
    found: NsLookupResult,
    new: Vec<NsRef>,
    forwarded: Vec<Forwarded>,
}

impl ExactMatch {
    fn is_empty(&self) -> bool {
        self.found.is_not_found() && self.new.is_empty()
    }

    fn positioned(self, namespace: Option<NsRef>) -> PositionedLookup {
        PositionedLookup {
            namespace,
            found: self.found,
            new_namespaces: self.new,
            forwarded: self.forwarded,
        }
    }
}

#[derive(Default)]
struct ExactCandidates {
    raw: Vec<DeclId>,
    new: Vec<NsRef>,
    via: Vec<Forwarded>,
}

impl ExactCandidates {
    fn extend(&mut self, other: Self) {
        self.raw.extend(other.raw);
        self.new.extend(other.new);
        self.via.extend(other.via);
    }

    fn is_empty(&self) -> bool {
        self.raw.is_empty() && self.new.is_empty() && self.via.is_empty()
    }
}

#[derive(Default)]
struct SplitLookupTrace {
    scope: Option<NsRef>,
    hits: Vec<NsRef>,
    walked: Vec<(usize, NsRef, SplitNomination)>,
    winning_scope: usize,
}

impl SplitLookupTrace {
    fn record_hit(&mut self, holder: NsRef, own: &ExactCandidates) {
        if !own.is_empty() {
            self.hits.push(holder);
        }
    }

    fn nominations(self) -> Vec<SplitNomination> {
        let mut incoming: HashMap<_, Vec<_>> = HashMap::new();
        for (index, from, edge) in self.walked {
            if index <= self.winning_scope {
                incoming.entry(edge.target).or_default().push((from, edge));
            }
        }
        let mut found = HashSet::new();
        let mut visited = HashSet::new();
        let mut pending = self.hits;
        while let Some(target) = pending.pop() {
            if !visited.insert(target) {
                continue;
            }
            if let Some(edges) = incoming.remove(&target) {
                for (from, edge) in edges {
                    found.insert(edge);
                    pending.push(from);
                }
            }
        }
        let mut found: Vec<_> = found.into_iter().collect();
        found.sort_unstable();
        found
    }
}

impl SourceIndex {
    fn build(ast: &Ast) -> Self {
        let mut index = Self::default();
        let local = |c| {
            let kind = ast.decls.get(c).kind();
            kind.is_function()
                || matches!(kind, DeclKind::RequiresExprBody | DeclKind::ConstevalBlock)
        };
        for d in ast.decls.ids() {
            let row = ast.decls.get(d);
            if row.name().is_empty() && row.kind() != DeclKind::UsingDirective {
                continue;
            }
            let semantic = row.ctx();
            let lexical = ast.decls.lexical_ctx(d);
            if let Some(c) = semantic.filter(|&c| local(c)) {
                index.locals.entry(c).or_default().push(d);
            }
            if let Some(c) = lexical.filter(|&c| Some(c) != semantic && local(c)) {
                index.locals.entry(c).or_default().push(d);
            }
            if row.kind() == DeclKind::UsingShadow {
                let ctx = semantic_namespace(ast, d);
                if matches!(
                    ast.decls.get(ctx).kind(),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                ) {
                    index.shadows.entry((ctx, row.name())).or_default().push(d);
                }
            }
        }
        index
    }
}

impl<'a, 'c> NamespaceLookupAt<'a, 'c> {
    /// Builds a view for exact-site lookup. The caller checks macro state
    /// at each actual edit site.
    ///
    /// # Errors
    /// The counterfactual is invalid or lacks source evidence.
    pub fn new(
        ast: &'a Ast,
        sm: &'a SourceManager,
        cf: &'c NsCounterfactual<'c>,
    ) -> Result<Self, NsViewError> {
        Self::with_placements(ast, sm, cf, &[])
    }

    /// Builds an exact-site view with known paste locations for added
    /// declarations. Each location is in the original translation unit
    /// and must already have been certified as a placement by the caller.
    ///
    /// # Errors
    /// The counterfactual or placement is invalid or lacks source evidence.
    pub fn with_placements(
        ast: &'a Ast,
        sm: &'a SourceManager,
        cf: &'c NsCounterfactual<'c>,
        placements: &[(DeclId, Loc)],
    ) -> Result<Self, NsViewError> {
        Self::before_synthetic_usings(ast, sm, cf, placements)?.with_synthetic_usings(cf.synthetic)
    }

    /// Builds the view before installing the using-declarations. A certifying
    /// caller uses this view to admit the statements in order.
    ///
    /// # Errors
    /// The structural edits or the placement evidence are invalid.
    pub fn before_synthetic_usings(
        ast: &'a Ast,
        sm: &'a SourceManager,
        cf: &'c NsCounterfactual<'c>,
        placements: &[(DeclId, Loc)],
    ) -> Result<Self, NsViewError> {
        super::require_layout(ast)?;
        let mut added = HashMap::new();
        for &(_, d) in cf.add {
            *added.entry(d).or_insert(0) += 1;
        }
        let mut by_decl = HashMap::new();
        for &(d, at) in placements {
            if added.get(&d) != Some(&1)
                || by_decl.insert(d, at).is_some()
                || !at.is_file()
                || sm.offset_of(at).is_none()
            {
                return Err(NsViewError::Unanswerable(d));
            }
        }
        let exact = Box::new(ExactPositions {
            sm,
            added,
            placements: by_decl,
            openings: RefCell::new(HashMap::new()),
            front: OnceCell::new(),
            module_visibility: ast.module_visibility(),
            source_index: OnceCell::new(),
            namespace_openings: RefCell::new(HashMap::new()),
            last_source_order: RefCell::default(),
            block_directives: RefCell::new(HashMap::new()),
            verified_written: RefCell::new(HashMap::new()),
            verifying_written: RefCell::new(HashSet::new()),
            synthetic: None,
        });
        let view = View::new_with_positions(ast, cf, Some(exact))?;
        Ok(Self {
            view,
            split: None,
            cuts: OnceCell::new(),
            last_site: Cell::new(None),
            added_conflicts: OnceCell::new(),
            reading_forwarder: Cell::new(false),
            verifying_forwarder_usings: RefCell::new(HashSet::new()),
        })
    }

    fn source_manager(&self) -> &SourceManager {
        self.view.exact.as_ref().expect("exact positions").sm
    }

    /// Appends synthetic using-declarations in slice order.
    ///
    /// The view resolves each brought set at the statement's insertion point,
    /// with earlier statements installed. The caller certifies placement and
    /// C++ validity beyond the evidence needed to perform that lookup.
    ///
    /// # Errors
    /// [`NsViewError::InvalidSynthetic`] identifies the first statement whose
    /// position, scope, spelling or function set cannot be established.
    pub fn with_synthetic_usings(
        mut self,
        synthetic: &[SyntheticUsing<'_>],
    ) -> Result<Self, NsViewError> {
        for statement in synthetic {
            let index = self.view.synthetic_overlay().map_or(0, SyntheticOverlay::len);
            let installed =
                Installed::build(&self, statement).ok_or(NsViewError::InvalidSynthetic(index))?;
            let mut exact = self.view.exact.take().expect("exact positions");
            exact.synthetic.get_or_insert_with(Box::default).push(installed);
            exact.front.take();
            exact.verified_written.get_mut().clear();
            exact.verifying_written.get_mut().clear();
            self.view = View::init(self.view.ast, self.view.cf, Some(exact))?;
            self.last_site.set(None);
            self.added_conflicts.take();
            if let Some(split) = self.split.as_mut() {
                split.clear_lookup_memos();
            }
        }
        Ok(self)
    }

    /// The frozen function declarations brought by `forwarder`, or an empty
    /// slice for an index outside this view.
    pub fn synthetic_brought(&self, forwarder: u32) -> &[DeclId] {
        self.view
            .synthetic_overlay()
            .and_then(|overlay| overlay.get(forwarder))
            .map_or(&[], |item| &item.brought)
    }

    /// Reads the namespace's own set at a location, including inline
    /// namespaces and excluding the using-directive search.
    ///
    /// # Errors
    /// The namespace, source position, or an own-set entry is uncertain.
    pub fn namespace_own_at(
        &self,
        at: Loc,
        ns: NsRef,
        name: DeclName,
        kind: LookupKind,
    ) -> Result<PositionedLookup, NsViewError> {
        self.view.take_fail();
        let ns = self.namespace(ns)?;
        let edges = ExactEdges::for_lookup(self, kind, LookupLimit::Site(ExactSite::kept_at(at)));
        self.view.finish(edges.classify(edges.own(ns, name))).map(|set| set.positioned(Some(ns)))
    }

    /// Returns the transitive inline namespace children, excluding the input.
    ///
    /// # Errors
    /// The input namespace cannot be resolved in the view.
    pub fn inline_namespace_children(&self, ns: NsRef) -> Result<Vec<NsRef>, NsViewError> {
        let ns = self.namespace(ns)?;
        Ok(self
            .split
            .as_ref()
            .map_or_else(|| self.view.inline_set(ns), |split| split.inline_set(self.view.ast, ns)))
    }

    /// Namespace contributed by a particular declaration's placement.
    /// Unlike projected entity ownership, other redeclarations may contribute
    /// to different namespaces.
    ///
    /// # Errors
    /// The declaration or its placement is uncertain.
    pub fn namespace_of_declaration(&self, decl: DeclId) -> Result<Option<NsRef>, NsViewError> {
        self.view.check_decl(decl)?;
        let ast = self.view.ast;
        let scope = ast.enclosing_namespace_by_ctx(decl);
        if let Some(split) = &self.split {
            let found = split.decl_scope(ast, self.source_manager(), decl)?;
            return Ok(if split.original(found) == scope {
                Some(split.canonical(found))
            } else if ast.is_block_scope_extern(decl) {
                Some(split.canonical(NsRef::Real(scope)))
            } else {
                None
            });
        }
        let additions = self.view.add_namespaces_of(decl);
        if additions.len() > 1 {
            return Err(NsViewError::Unanswerable(decl));
        }
        if let Some(&added) = additions.first() {
            return self.namespace(added).map(Some);
        }
        if self.view.in_remove(decl) {
            return Ok(None);
        }
        self.namespace(NsRef::Real(scope)).map(Some)
    }

    /// Looks up `name` in `ns` with every opening and synthetic statement visible.
    ///
    /// # Errors
    /// The namespace is invalid or the exact lookup is unanswerable in the view.
    pub fn lookup_at_end(
        &self,
        ns: NsRef,
        name: DeclName,
        kind: LookupKind,
    ) -> Result<PositionedLookup, NsViewError> {
        self.view.take_fail();
        let ns = self.namespace(ns)?;
        let matched = self.qualified(ns, name, kind, LookupLimit::EndOfTu);
        self.view.moved_block_externs(name);
        self.view.finish(matched.positioned(Some(ns)))
    }

    /// Looks up `name` in `ns` with every opening visible using the complete
    /// namespace view. Use [`Self::lookup_at_end`] for synthetic using-declarations.
    ///
    /// # Errors
    /// The namespace is invalid or the lookup is unanswerable in the view.
    pub fn lookup_in_namespace(
        &self,
        ns: NsRef,
        name: DeclName,
    ) -> Result<super::NsLookup, NsViewError> {
        if let Some(index) =
            self.view.synthetic_overlay().and_then(|overlay| overlay.first_named(name))
        {
            return Err(NsViewError::Forwarder(index));
        }
        super::lookup_complete(&self.view, ns, name)
    }

    /// Resolves the components of `path` from `from` at the end of the unit.
    ///
    /// # Errors
    /// The starting namespace is invalid or the path is unanswerable in the view.
    pub fn resolve_ns_path(
        &self,
        from: NsRef,
        path: &[Symbol],
    ) -> Result<Option<NsRef>, NsViewError> {
        super::resolve_complete(&self.view, from, path)
    }

    /// Returns the end-of-unit using-directive closure of `ns` and its paths.
    ///
    /// # Errors
    /// The namespace is invalid or the closure is unanswerable in the view.
    pub fn ns_closure(&self, ns: NsRef) -> Result<Vec<(NsRef, Vec<NsRef>)>, NsViewError> {
        super::closure_complete(&self.view, ns)
    }

    /// Returns the merged namespace scopes produced by the in-place renames
    /// in this view.
    #[must_use]
    pub fn rename_merges(&self) -> Vec<super::NsMerge> {
        self.view.rename_merges()
    }

    /// Projects an in-place split with destination root `new_root` and directive
    /// insertions. The root is new, or reopens the namespace of that name in the
    /// enclosing scope.
    /// The caller certifies each opening and insertion boundary in file text.
    ///
    /// # Errors
    /// The lexical partition or a directive's namespace binding is uncertain.
    pub fn with_opening_split(
        ast: &'a Ast,
        sm: &'a SourceManager,
        openings: &HashSet<DeclId>,
        new_root: Symbol,
        directives: &[SplitUsingDirective<'_>],
    ) -> Result<Self, NsViewError> {
        let mut lookup = Self::new(ast, sm, &NsCounterfactual::NONE)?;
        lookup.split = Some(Box::new(OpeningSplit::new(ast, sm, openings, new_root)?));
        lookup.add_split_directives(sm, directives)?;
        Ok(lookup)
    }

    /// Projects an in-place split partitioned into ordered wrap segments per
    /// lexical opening, with a destination root and directive insertions as in
    /// [`Self::with_opening_split`].
    /// The caller certifies every cut boundary and insertion boundary in file text.
    ///
    /// # Errors
    /// The segment partition or a directive's namespace binding is uncertain.
    pub fn with_split_segments(
        ast: &'a Ast,
        sm: &'a SourceManager,
        segments: &[SplitSegment],
        new_root: Symbol,
        directives: &[SplitUsingDirective<'_>],
    ) -> Result<Self, NsViewError> {
        Self::with_rooted_split_segments(ast, sm, None, segments, new_root, directives)
    }

    /// [`Self::with_split_segments`] for a renamed namespace `root` at any
    /// depth: the destination root is a new member, named `new_root`, of the
    /// namespace that encloses `root`. `None` takes the outermost namespace
    /// of the segments' openings.
    ///
    /// # Errors
    /// The segment partition, root namespace, or a directive's namespace
    /// binding is uncertain.
    pub fn with_rooted_split_segments(
        ast: &'a Ast,
        sm: &'a SourceManager,
        root: Option<DeclId>,
        segments: &[SplitSegment],
        new_root: Symbol,
        directives: &[SplitUsingDirective<'_>],
    ) -> Result<Self, NsViewError> {
        Self::with_respelled_split_segments(ast, sm, root, segments, new_root, directives, &[])
    }

    /// [`Self::with_rooted_split_segments`] with client respellings of
    /// written using-directives (WP-5432). Each listed directive's
    /// nomination is read as its respelling everywhere in the projection:
    /// every lookup that reaches the directive, at any later point of the
    /// unit, sees the respelled nomination, and lookups before the directive
    /// do not see it. Kiln resolves the respelling at the directive itself:
    /// `target` must find, by its rooted path, a namespace with that
    /// canonical path that is the retained or moved part of the directive's
    /// original nominee, and `written` must find exactly that namespace.
    /// Directives not listed keep their reading by text or by an inferred
    /// respelling.
    ///
    /// # Errors
    /// As [`Self::with_rooted_split_segments`]. A respelling that cannot be
    /// installed or resolved gives
    /// [`NsViewError::InvalidDirectiveRespelling`] naming the directive:
    /// not a written using-directive (an alias or an implicit directive),
    /// written in a macro expansion, listed twice, the retained directive of
    /// a pair, read by an inferred respelling, another inclusion of the same
    /// text respelled differently or not at all, a target that is not a part
    /// of the original nominee, or a nomination that does not find the
    /// target at the directive.
    pub fn with_respelled_split_segments(
        ast: &'a Ast,
        sm: &'a SourceManager,
        root: Option<DeclId>,
        segments: &[SplitSegment],
        new_root: Symbol,
        directives: &[SplitUsingDirective<'_>],
        respellings: &[SplitDirectiveRespelling<'_>],
    ) -> Result<Self, NsViewError> {
        let mut lookup = Self::new(ast, sm, &NsCounterfactual::NONE)?;
        for respelling in respellings {
            lookup.view.check_decl(respelling.directive)?;
        }
        let mut split = OpeningSplit::with_segments(ast, sm, root, segments, new_root)?;
        split.set_respellings(ast, sm, respellings)?;
        lookup.split = Some(Box::new(split));
        lookup.add_split_directives(sm, directives)?;
        Ok(lookup)
    }

    /// Projects a complete segment split with a rooted retained directive
    /// and its optional guarded stub and import. The caller certifies the
    /// split boundaries, the file-scope stub site, and the written tokens.
    ///
    /// # Errors
    /// A split, insertion, or nomination cannot be validated.
    pub fn with_split_directive_pair(
        ast: &'a Ast,
        sm: &'a SourceManager,
        segments: &[SplitSegment],
        new_root: Symbol,
        directives: &[SplitUsingDirective<'_>],
        pair: SplitDirectivePair<'_>,
    ) -> Result<Self, NsViewError> {
        Self::with_split_directive_pairs_inner(
            ast,
            sm,
            segments,
            new_root,
            directives,
            (&[pair], &[], &[]),
            false,
        )
    }

    /// Projects a complete segment split with several rooted retained
    /// directives and their optional guarded stubs and imports (WP-5398).
    /// Each pair must come from the same file opening and lexical scope, name
    /// a distinct non-overlapping nominee in the split root tree (including
    /// the split root itself), and carry distinct guard identifiers.
    ///
    /// # Errors
    /// A split, insertion, directive-pair set, or nomination cannot be
    /// validated.
    pub fn with_split_directive_pairs(
        ast: &'a Ast,
        sm: &'a SourceManager,
        segments: &[SplitSegment],
        new_root: Symbol,
        directives: &[SplitUsingDirective<'_>],
        pairs: &[SplitDirectivePair<'_>],
    ) -> Result<Self, NsViewError> {
        Self::with_split_directive_pairs_inner(
            ast,
            sm,
            segments,
            new_root,
            directives,
            (pairs, &[], &[]),
            true,
        )
    }

    /// [`Self::with_split_directive_pairs`] with retained-nominee stubs
    /// (WP-5433): each stub inserts an empty opening chain of its pair's
    /// original nominee at a file-scope site before the outermost opening
    /// that encloses the pair's directive, so the rooted retained leg
    /// nominates that nominee even when every earlier opening of it moves.
    /// The stub declares the same namespaces as every other opening of the
    /// chain, later retained ones included. The caller certifies the site
    /// as a declaration boundary in file text; kiln checks the rest itself.
    ///
    /// # Errors
    /// As [`Self::with_split_directive_pairs`], and
    /// [`NsViewError::InvalidDirectivePairs`] with
    /// [`SplitDirectivePairConflict::RetainedStub`] naming the directive and
    /// a [`SplitRetainedStubRefusal`] when a stub is refused.
    pub fn with_split_directive_pairs_and_stubs(
        ast: &'a Ast,
        sm: &'a SourceManager,
        segments: &[SplitSegment],
        new_root: Symbol,
        directives: &[SplitUsingDirective<'_>],
        pairs: &[SplitDirectivePair<'_>],
        stubs: &[SplitRetainedStub<'_>],
    ) -> Result<Self, NsViewError> {
        Self::with_split_directive_pairs_inner(
            ast,
            sm,
            segments,
            new_root,
            directives,
            (pairs, stubs, &[]),
            true,
        )
    }

    /// [`Self::with_split_directive_pairs`] with client respellings of
    /// written using-directives, read as for
    /// [`Self::with_respelled_split_segments`] (WP-5432). A pair's retained
    /// directive cannot also be respelled.
    ///
    /// # Errors
    /// As [`Self::with_split_directive_pairs`] and
    /// [`Self::with_respelled_split_segments`].
    pub fn with_respelled_split_directive_pairs(
        ast: &'a Ast,
        sm: &'a SourceManager,
        segments: &[SplitSegment],
        new_root: Symbol,
        directives: &[SplitUsingDirective<'_>],
        pairs: &[SplitDirectivePair<'_>],
        respellings: &[SplitDirectiveRespelling<'_>],
    ) -> Result<Self, NsViewError> {
        Self::with_split_directive_pairs_inner(
            ast,
            sm,
            segments,
            new_root,
            directives,
            (pairs, &[], respellings),
            true,
        )
    }

    /// [`Self::with_split_directive_pairs`] with retained-nominee stubs
    /// ([`Self::with_split_directive_pairs_and_stubs`], WP-5433) and client
    /// respellings of written using-directives
    /// ([`Self::with_respelled_split_directive_pairs`], WP-5432) in one
    /// projection (WP-5435). Every stub and respelling is installed before
    /// the first nomination is read, so each respelling is resolved at its
    /// directive with the stubs that precede it, and each pair's retained
    /// leg with the respellings that precede it. Either slice may be empty:
    /// the projection is then exactly the one the other constructor builds.
    /// Stubs and respellings are taken in translation-unit order of their
    /// directives, not in slice order, so the answer, a refusal included,
    /// does not depend on how the caller lists them. A pair's retained
    /// directive, which every stub serves, cannot also be respelled.
    ///
    /// # Errors
    /// As [`Self::with_split_directive_pairs_and_stubs`] and
    /// [`Self::with_respelled_split_directive_pairs`]. Stubs are checked
    /// before respellings. A directive that is both stubbed and respelled is
    /// refused with [`NsViewError::InvalidDirectiveRespelling`] and
    /// [`SplitDirectiveRespellingConflict::PairDirective`] naming it.
    #[allow(clippy::too_many_arguments)]
    pub fn with_respelled_split_directive_pairs_and_stubs(
        ast: &'a Ast,
        sm: &'a SourceManager,
        segments: &[SplitSegment],
        new_root: Symbol,
        directives: &[SplitUsingDirective<'_>],
        pairs: &[SplitDirectivePair<'_>],
        stubs: &[SplitRetainedStub<'_>],
        respellings: &[SplitDirectiveRespelling<'_>],
    ) -> Result<Self, NsViewError> {
        Self::with_split_directive_pairs_inner(
            ast,
            sm,
            segments,
            new_root,
            directives,
            (pairs, stubs, respellings),
            true,
        )
    }

    fn with_split_directive_pairs_inner(
        ast: &'a Ast,
        sm: &'a SourceManager,
        segments: &[SplitSegment],
        new_root: Symbol,
        directives: &[SplitUsingDirective<'_>],
        (pairs, stubs, respellings): (
            &[SplitDirectivePair<'_>],
            &[SplitRetainedStub<'_>],
            &[SplitDirectiveRespelling<'_>],
        ),
        allow_root_and_empty_dest: bool,
    ) -> Result<Self, NsViewError> {
        super::require_layout(ast)?;
        if pairs.is_empty() {
            return Err(NsViewError::InvalidDirectivePairs(SplitDirectivePairConflict::Empty));
        }
        let mut lookup = Self::new(ast, sm, &NsCounterfactual::NONE)?;
        for pair in pairs {
            lookup.view.check_decl(pair.retained_directive)?;
        }
        for respelling in respellings {
            lookup.view.check_decl(respelling.directive)?;
        }
        let mut split = OpeningSplit::with_segments(ast, sm, None, segments, new_root)?;
        let canonical = split.set_pairs(ast, sm, directives, pairs, allow_root_and_empty_dest)?;
        split.set_retained_stubs(ast, sm, &canonical, stubs)?;
        split.set_respellings(ast, sm, respellings)?;
        lookup.split = Some(Box::new(split));
        lookup.split.as_ref().expect("split lookup").check_retained_stubs(&lookup)?;
        for pair in &canonical {
            if let Some(guard) = pair.guard {
                lookup.split.as_ref().expect("split lookup").check_guard_stub(&lookup, guard)?;
            }
        }
        let guards: Vec<_> = canonical.iter().filter_map(|pair| pair.guard).collect();
        lookup.add_split_directives_and_guards(sm, directives, &guards)?;
        for pair in &canonical {
            lookup.split_directive_nominee(pair.retained_directive)?;
        }
        Ok(lookup)
    }

    /// The canonical namespace of `target`, resolving namespace aliases.
    ///
    /// # Errors
    /// The target is outside the view or its alias binding is uncertain.
    pub fn namespace(&self, target: NsRef) -> Result<NsRef, NsViewError> {
        if let Some(split) = &self.split {
            return split.namespace(self, target);
        }
        self.view.check_ns(target)
    }

    /// Returns the original primary namespace `DeclId` projected onto `ns`
    /// when this view is an in-place split projection and `ns` is one of its
    /// destination `NsRef::New` namespaces, or `None` otherwise.
    #[must_use]
    pub fn split_original_namespace(&self, ns: NsRef) -> Option<DeclId> {
        let split = self.split.as_ref()?;
        let NsRef::New(i) = ns else { return None };
        split.original_for_new(i)
    }

    /// Whether namespace `primary` of this unit is `ns` in a split projection,
    /// or one of the two namespaces that `ns` joins there: the renamed one and
    /// the one it reopens.
    #[must_use]
    pub fn split_namespace_contains(&self, ns: NsRef, primary: DeclId) -> bool {
        self.split.as_ref().is_some_and(|split| {
            split.namespace(self, ns).is_ok_and(|ns| split.is_part(ns, primary))
        })
    }

    /// The primaries of the namespaces of this unit that the destinations of a
    /// split projection reopen. Empty in any other view, and where the
    /// destination root is new.
    pub fn split_reopened_namespaces(&self) -> impl Iterator<Item = DeclId> + '_ {
        self.split.iter().flat_map(|split| split.reopened())
    }

    /// Returns the unique projected namespace (`NsRef::Real` or `NsRef::New`)
    /// corresponding to namespace or namespace-alias declaration `decl` in
    /// this view.
    ///
    /// # Errors
    /// Returns [`NsViewError::NoSuchDecl`] or [`NsViewError::NotANamespace`]
    /// when `decl` is invalid or not a namespace/alias,
    /// [`NsViewError::SplitRedeclaration`] when a split projection keeps `decl`
    /// on both `Retained` and `Moved` sides, or [`NsViewError::Unanswerable`]
    /// when the namespace or alias binding is uncertain.
    pub fn projected_namespace_target(&self, decl: DeclId) -> Result<NsRef, NsViewError> {
        self.view.check_decl(decl)?;
        let ast = self.view.ast;
        match ast.decls.get(decl).kind() {
            DeclKind::Namespace => {
                let primary = ast.primary_context(decl);
                match &self.split {
                    Some(split) => split.projected_namespace_target(decl, primary),
                    None => self.view.check_ns(NsRef::Real(primary)),
                }
            }
            DeclKind::NamespaceAlias => self.namespace(NsRef::Real(decl)),
            _ => Err(NsViewError::NotANamespace(decl)),
        }
    }

    /// Returns the canonical namespace's immediate parent, name and flags in the view.
    /// Query successive parents to walk the projected namespace chain.
    ///
    /// # Errors
    /// The target or its parent is outside the view, or its alias binding is uncertain.
    pub fn projected_namespace(&self, target: NsRef) -> Result<ProjectedNamespace, NsViewError> {
        let namespace = self.namespace(target)?;
        let parent = self.parent(namespace);
        let ast = self.view.ast;
        if parent.is_none() && namespace != NsRef::Real(ast.tu) {
            return Err(NsViewError::Unanswerable(self.view.real_above(namespace)));
        }
        let (inline, anonymous) = if let Some(split) = &self.split {
            (split.is_inline(ast, namespace), ast.is_anonymous_namespace(split.original(namespace)))
        } else {
            let anonymous = matches!(namespace, NsRef::Real(d) if ast.is_anonymous_namespace(d));
            (self.view.is_inline(namespace), anonymous)
        };
        Ok(ProjectedNamespace {
            namespace,
            parent,
            name: self.namespace_name(namespace),
            inline,
            anonymous,
        })
    }

    /// Whether `scope` is `owner` or lexically encloses it in this view.
    ///
    /// # Errors
    /// A namespace is outside the view or its alias binding is uncertain.
    pub fn namespace_encloses(&self, scope: NsRef, owner: NsRef) -> Result<bool, NsViewError> {
        Ok(self.encloses(self.namespace(scope)?, self.namespace(owner)?))
    }

    /// The nearest existing namespace in which a paste creates `target`.
    /// For an existing target, returns that target itself.
    ///
    /// # Errors
    /// The target is outside the view or its alias binding is uncertain.
    pub fn placement_namespace(&self, target: NsRef) -> Result<NsRef, NsViewError> {
        self.namespace(target).map(|ns| NsRef::Real(self.view.real_above(ns)))
    }

    /// The original position for a kept row, or the certified paste position
    /// of the enclosing declaration for a moved row.
    ///
    /// # Errors
    /// The row is missing source evidence or its paste position is unknown.
    pub fn edit_site(&self, at: Loc, enclosing: DeclId) -> Result<Loc, NsViewError> {
        self.edit_scope(at, enclosing).map(|(_, site)| site.at)
    }

    /// The lexical namespace of the edited name, including at a known paste.
    ///
    /// # Errors
    /// The row is missing source evidence or its paste position is unknown.
    pub fn edit_namespace(&self, at: Loc, enclosing: DeclId) -> Result<NsRef, NsViewError> {
        self.edit_scope(at, enclosing).map(|(namespace, _)| namespace)
    }

    /// Whether a declaration is lexically within a renamed opening or moved segment.
    ///
    /// # Errors
    /// The declaration does not exist in this unit or its segment is uncertain.
    pub fn in_renamed_opening(&self, decl: DeclId) -> Result<bool, NsViewError> {
        self.view.check_decl(decl)?;
        let Some(split) = &self.split else { return Ok(false) };
        let exact = self.view.exact.as_ref().ok_or(NsViewError::Unanswerable(decl))?;
        Ok(matches!(split.decl_scope(self.view.ast, exact.sm, decl)?, NsRef::New(_)))
    }

    /// True when kept declaration `decl` precedes the view's edit front (by
    /// declaration order, or by exact cut/paste positions when available).
    pub fn before_edit_front(&self, decl: DeclId) -> bool {
        self.view.before_edit_front(decl)
    }

    /// True when kept source location `end` is at or before the view's exact
    /// edit front (every edit has a known placement and none precedes `end`).
    pub fn ends_before_edit_front(&self, end: Loc) -> bool {
        let Some(exact) = self.view.exact.as_ref() else { return false };
        let Some(front) = self.view.exact_edit_front() else { return false };
        end.is_file()
            && exact.sm.entry_bounds(end).is_some()
            && (end == front || is_before_in_tu(exact.sm, end, front))
    }

    /// True when declaration `decl` is stable where it stands in the view
    /// without leaving a refusal pending on the lookup view.
    pub fn decl_stable(&self, decl: DeclId) -> bool {
        let saved = self.view.fail.take();
        let ok = self.view.place_of(decl).is_some_and(|place| self.view.stable(decl, place));
        let failed = self.view.fail.replace(saved).is_some();
        ok && !failed
    }

    /// True when `name` is in the view's `ΔNames`, or `ΔNames` is unknown
    /// (e.g. a using-directive, namespace alias, new namespace, or re-homed
    /// namespace edit).
    pub fn name_in_delta(&self, name: DeclName) -> bool {
        self.view.delta_names().is_none_or(|delta| delta.contains(&name))
    }

    /// True when tag lookup for `name` is stable under the view, without
    /// leaving a refusal pending on the lookup view.
    pub fn tag_name_stable(&self, name: DeclName) -> bool {
        let saved = self.view.fail.take();
        let ok = self.view.tag_name_stable(name).is_ok();
        let failed = self.view.fail.replace(saved).is_some();
        ok && !failed
    }

    /// True when declaration `decl` (or the namespace-member anchor around it)
    /// is moved by the view.
    pub fn is_decl_moved(&self, decl: DeclId) -> bool {
        self.view.is_moved(decl)
    }

    /// Checks every added declaration and carried friend in this view for
    /// destination conflicts across the entire translation unit, memoized once
    /// per view (WP-4726).
    ///
    /// # Errors
    /// An added declaration or carried friend conflicts with a kept or added
    /// declaration in its destination namespace.
    pub fn check_added_conflicts(&self) -> Result<(), NsViewError> {
        *self.added_conflicts.get_or_init(|| self.view.check_added_conflicts())
    }

    /// True when lookup entry `(decl, found)` (reported in `namespace`) is an
    /// added function or function template that cannot match namespace function
    /// declarator `declarator` (`[dcl.meaning.general]`, `[over.load]`,
    /// `[temp.fct]`; WP-4726).
    pub fn added_cannot_match_fn_declarator(
        &self,
        decl: DeclId,
        found: DeclId,
        namespace: Option<NsRef>,
        declarator: DeclId,
    ) -> bool {
        let ast = self.view.ast;
        if ast.shadow_using(found).is_some()
            || ast.shadow_using(decl).is_some()
            || ast.decls.get(declarator).misc().friend() != FriendKind::None
            || ast.spec_info(declarator).is_some()
            || ast.is_extern_c(declarator)
        {
            return false;
        }
        let decl_kind = ast.decls.get(declarator).kind();
        let decl_is_template =
            decl_kind == DeclKind::FunctionTemplate || ast.described_template(declarator).is_some();
        if !decl_is_template && decl_kind != DeclKind::Function {
            return false;
        }
        let Some(ns) = namespace else { return false };
        let ns = self.view.norm(ns);
        let added_dest = self
            .view
            .add_namespaces_of(found)
            .iter()
            .copied()
            .find(|&dest| self.view.holds(dest, ns).is_some());
        let Some(dest) = added_dest else {
            return false;
        };
        if ast.first(decl) != ast.first(found) {
            return false;
        }
        match ast.decls.get(found).kind() {
            DeclKind::FunctionTemplate => !decl_is_template,
            DeclKind::Function => {
                if ast.is_extern_c(found)
                    || ast.described_template(found).is_some()
                    || ast.spec_info(found).is_some()
                {
                    return false;
                }
                let saved = self.view.fail.take();
                let cc =
                    self.view.conflict_class_at(found, Some(dest), false, false, Friends::Attached);
                let failed = self.view.fail.replace(saved).is_some();
                if failed {
                    return false;
                }
                let ConflictClass::Plain(av, ap) = cc else {
                    return false;
                };
                if decl_is_template {
                    true
                } else {
                    self.view.fn_key(declarator).is_some_and(|(dv, dp)| (av, ap) != (dv, dp))
                }
            }
            _ => false,
        }
    }

    /// Returns the projected semantic namespace (`NsRef::Real` or `NsRef::New`)
    /// that uniquely owns `decl` as a namespace member in this view, or
    /// `Ok(None)` when `decl` is not a namespace-lookupable member (for example,
    /// a class member, local declaration, hidden friend without an ordinary
    /// namespace declaration, or a declaration removed from all namespaces).
    ///
    /// The returned `NsRef` is read directly from this view's checked
    /// projection and is scoped to this view.
    ///
    /// # Errors
    /// Returns [`NsViewError::NoSuchDecl`] if `decl` does not exist in this
    /// unit, [`NsViewError::SplitRedeclaration`] if declarations of the entity
    /// project to more than one namespace (or a namespace is split across sides),
    /// or [`NsViewError::Unanswerable`] if projection evidence is incomplete.
    pub fn projected_owner(&self, decl: DeclId) -> Result<Option<NsRef>, NsViewError> {
        self.projected_owner_inner(decl, 0)
    }

    fn projected_owner_inner(
        &self,
        decl: DeclId,
        depth: usize,
    ) -> Result<Option<NsRef>, NsViewError> {
        if depth >= CHAIN_BOUND {
            return Err(NsViewError::Unanswerable(decl));
        }
        self.view.check_decl(decl)?;
        let ast = self.view.ast;
        match ast.decls.get(decl).kind() {
            DeclKind::TranslationUnit
            | DeclKind::LinkageSpec
            | DeclKind::Export
            | DeclKind::UsingDirective
            | DeclKind::StaticAssert
            | DeclKind::Empty
            | DeclKind::FileScopeAsm
            | DeclKind::AccessSpec
            | DeclKind::Friend
            | DeclKind::FriendTemplate
            | DeclKind::ParmVar
            | DeclKind::ImplicitParam
            | DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm
            | DeclKind::TemplateParamObject
            | DeclKind::LifetimeExtendedTemporary
            | DeclKind::RequiresExprBody
            | DeclKind::Label
            | DeclKind::ContractResultName
            | DeclKind::ConstevalBlock => Ok(None),
            DeclKind::Field => match namespace_anon_union_indirect(ast, decl) {
                Some(ind) => self.projected_owner_inner(ind, depth + 1),
                None => Ok(None),
            },
            DeclKind::UnresolvedUsingValue
            | DeclKind::UnresolvedUsingTypename
            | DeclKind::UnresolvedUsingIfExists
            | DeclKind::UsingPack => Err(NsViewError::Unanswerable(decl)),
            DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow | DeclKind::UsingEnum => {
                let target = ast.using_target(decl).ok_or(NsViewError::Unanswerable(decl))?;
                self.projected_owner_inner(target, depth + 1)
            }
            DeclKind::Using => self.projected_using_owner(decl, depth),
            DeclKind::Namespace => {
                let primary = ast.primary_context(decl);
                match &self.split {
                    Some(split) => split.projected_namespace_owner(ast, decl, primary),
                    None => Ok(self.view.parent(NsRef::Real(primary))),
                }
            }
            _ => {
                let entity = if let Some((_, spec)) = ast.spec_info(decl)
                    && matches!(spec.kind, SpecKind::ImplicitInstantiation | SpecKind::Undeclared)
                {
                    spec.template
                } else {
                    ast.described_template(decl).unwrap_or(decl)
                };
                let primary_template = ast
                    .spec_info(entity)
                    .map(|(_, info)| info.template)
                    .or_else(|| ast.partial_spec_info(entity).map(|(_, info)| info.template));
                match &self.split {
                    Some(split) => split.projected_entity_owner(self, entity, primary_template),
                    None => self.projected_entity_owner_view(entity, primary_template),
                }
            }
        }
    }

    fn projected_using_owner(
        &self,
        decl: DeclId,
        depth: usize,
    ) -> Result<Option<NsRef>, NsViewError> {
        let ast = self.view.ast;
        let mut shadows = ast.using_shadows(decl);
        let Some(first) = shadows.next() else {
            let ctx = semantic_namespace(ast, decl);
            return if matches!(
                ast.decls.get(ctx).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            ) {
                Err(NsViewError::Unanswerable(decl))
            } else {
                Ok(None)
            };
        };
        let owner = self.projected_owner_inner(first, depth + 1)?;
        for shadow in shadows {
            let next = self.projected_owner_inner(shadow, depth + 1)?;
            if next != owner {
                return Err(NsViewError::SplitRedeclaration(decl));
            }
        }
        Ok(owner)
    }

    fn projected_entity_owner_view(
        &self,
        entity: DeclId,
        primary_template: Option<DeclId>,
    ) -> Result<Option<NsRef>, NsViewError> {
        let view = &self.view;
        let ast = view.ast;
        if let Some(template) = primary_template {
            let Some(template_owner) = self.projected_entity_owner_view(template, None)? else {
                return Ok(None);
            };
            for r in ast.redecls_of(entity) {
                if ast.decls.get(r).has(DeclFlags::INVALID) {
                    continue;
                }
                let r_home = semantic_namespace(ast, r);
                if !matches!(
                    ast.decls.get(r_home).kind(),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                ) {
                    return Ok(None);
                }
                let adds = view.add_namespaces_of(r);
                let removed = view.in_remove(r);
                if !adds.is_empty() {
                    if !removed && NsRef::Real(r_home) != template_owner {
                        return Err(NsViewError::SplitRedeclaration(r));
                    }
                    for &ns in adds {
                        if ns != template_owner {
                            return Err(NsViewError::SplitRedeclaration(r));
                        }
                    }
                } else if !removed
                    && ast.decls.lexical_ctx(r).is_some_and(|c| ast.members(c).any(|m| m == r))
                    && NsRef::Real(r_home) != template_owner
                {
                    return Err(NsViewError::SplitRedeclaration(r));
                }
            }
            return Ok(Some(template_owner));
        }

        let mut saw_ordinary = false;
        let mut owner: Option<NsRef> = None;
        let mut moved_redecls = Vec::new();
        let mut attached_externs: Vec<(DeclId, Option<NsRef>)> = Vec::new();
        for r in ast.redecls_of(entity) {
            let r_decl = ast.decls.get(r);
            if r_decl.has(DeclFlags::INVALID) {
                continue;
            }
            if ast.is_block_scope_extern(r) {
                self.collect_block_scope_extern_scopes(r, &mut attached_externs);
                continue;
            }
            let r_home = semantic_namespace(ast, r);
            if !matches!(
                ast.decls.get(r_home).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            ) {
                return Ok(None);
            }
            if is_friend_decl(ast, r) {
                continue;
            }
            saw_ordinary = true;
            let adds = view.add_namespaces_of(r);
            let removed = view.in_remove(r);
            if !removed {
                let ns = NsRef::Real(r_home);
                if owner.is_some_and(|prev| prev != ns) {
                    return Err(NsViewError::SplitRedeclaration(r));
                }
                owner = Some(ns);
            }
            for &ns in adds {
                if owner.is_some_and(|prev| prev != ns) {
                    return Err(NsViewError::SplitRedeclaration(r));
                }
                owner = Some(ns);
            }
            if !adds.is_empty() {
                moved_redecls.push(r);
            }
            if view.carried_apart(r) {
                return Err(NsViewError::Unanswerable(r));
            }
        }
        if !saw_ordinary {
            return Ok(None);
        }
        let Some(owner) = owner else {
            return Ok(None);
        };
        for (r, scope) in attached_externs {
            if scope != Some(owner) {
                return Err(NsViewError::SplitRedeclaration(r));
            }
        }
        for r in moved_redecls {
            if view.partial_move_excluding_block_externs(r, Friends::Attached) {
                return Err(NsViewError::Unanswerable(r));
            }
        }
        Ok(Some(owner))
    }

    /// Collects the projected enclosing namespace(s) of a block-scope function
    /// or `extern` variable declaration `r` ([basic.link]/6,
    /// [dcl.meaning.general]/3.5) under the non-split counterfactual view.
    ///
    /// Resolves `r`'s encloser chain (across template patterns, template
    /// specializations, class-template member specializations, lambda closures
    /// via [`Ast::closure_owner`], and inline friend definitions) to its
    /// top-level namespace member. Pushes `(r, None)` (forcing a fail-closed
    /// `SplitRedeclaration` / `QualifierUnstable`) whenever the encloser cannot
    /// be resolved to a top-level namespace member.
    fn collect_block_scope_extern_scopes(&self, r: DeclId, out: &mut Vec<(DeclId, Option<NsRef>)>) {
        let view = &self.view;
        let ast = view.ast;
        let r_home = ast.enclosing_namespace_by_ctx(r);
        let mut enclosing_removed = false;
        let mut enclosing_adds = Vec::new();
        let mut top_member: Option<DeclId> = None;
        let mut unmovable_member_spec = false;
        let mut reached_ns = false;

        let mut cur = ast.decls.lexical_ctx(r);
        for _ in 0..CHAIN_BOUND {
            let Some(c) = cur else { break };
            match step_extern_encloser(ast, c) {
                ExternEncloserStep::ReachedNamespace => {
                    reached_ns = true;
                    break;
                }
                ExternEncloserStep::Unresolvable => {
                    out.push((r, None));
                    return;
                }
                ExternEncloserStep::Skip(next) => {
                    cur = next;
                }
                ExternEncloserStep::Advance { next, candidate, unmovable_explicit_member } => {
                    if view.in_remove(c) {
                        enclosing_removed = true;
                    }
                    enclosing_adds.extend_from_slice(view.add_namespaces_of(c));
                    if candidate {
                        top_member = Some(c);
                    }
                    if unmovable_explicit_member {
                        unmovable_member_spec = true;
                    }
                    cur = next;
                }
            }
        }

        let Some(member) = top_member else {
            out.push((r, None));
            return;
        };
        if !reached_ns
            || !is_top_level_ns_member(ast, member)
            || semantic_namespace(ast, member) != r_home
        {
            out.push((r, None));
            return;
        }
        if unmovable_member_spec && (enclosing_removed || !enclosing_adds.is_empty()) {
            out.push((r, None));
            return;
        }
        if !enclosing_removed {
            out.push((r, Some(NsRef::Real(r_home))));
        }
        for ns in enclosing_adds {
            out.push((r, Some(ns)));
        }
    }

    /// Spells the named namespaces from the translation unit down to
    /// `target`. The translation unit itself gives an empty sequence.
    /// Returns `None` when an unnamed namespace prevents that spelling.
    ///
    /// # Errors
    /// `target` is not a namespace in this view.
    pub fn path(&self, target: NsRef) -> Result<Option<Vec<Symbol>>, NsViewError> {
        let mut ns = self.namespace(target)?;
        let ast = self.view.ast;
        let mut names = Vec::new();
        while ns != NsRef::Real(ast.tu) {
            let (Some(name), Some(parent)) = (self.namespace_name(ns), self.parent(ns)) else {
                return Ok(None);
            };
            names.push(name);
            ns = parent;
        }
        names.reverse();
        Ok(Some(names))
    }

    /// Spells the named namespaces from `target` up to the translation unit or
    /// to the first unnamed namespace on the way, outermost first: the
    /// components a relative spelling of `target` can take its trailing part
    /// from.
    ///
    /// # Errors
    /// `target` is not a namespace in this view.
    pub fn tail_path(&self, target: NsRef) -> Result<Vec<Symbol>, NsViewError> {
        let mut ns = self.namespace(target)?;
        let ast = self.view.ast;
        let mut names = Vec::new();
        while ns != NsRef::Real(ast.tu) {
            let (Some(name), Some(parent)) = (self.namespace_name(ns), self.parent(ns)) else {
                break;
            };
            names.push(name);
            ns = parent;
        }
        names.reverse();
        Ok(names)
    }

    fn namespace_name(&self, ns: NsRef) -> Option<Symbol> {
        match (ns, &self.split) {
            (NsRef::New(i), Some(split)) => split.name(i),
            _ => self.view.namespace_name(ns).as_ident(),
        }
    }

    /// Classifies an elaborated tag spelling when qualification could change
    /// whether its declaration exists.
    ///
    /// # Errors
    /// The location or the elaborated-use table is unavailable.
    pub fn tag_at(&self, at: Loc) -> Result<Option<RequalTag>, NsViewError> {
        let view = &self.view;
        let (table, site) = self.tag_evidence_at(at)?;
        let Some(row) = Self::elaborated_at(table, site, at) else { return Ok(None) };
        let ElaboratedOutcome::Found { found, .. } = row.outcome else {
            return Ok(Some(RequalTag::DeclaresTag));
        };
        let ast = view.ast;
        let entity = ast.strip_shadow(found);
        if let Some(split) = &self.split {
            let exact = view.exact.as_ref().ok_or(NsViewError::Unanswerable(entity))?;
            let mut saw_decl = false;
            let mut all_moved_elaborated = true;
            for d in ast.redecls_of(entity) {
                if ast.decls.get(d).has(DeclFlags::INVALID) {
                    continue;
                }
                let scope = split.decl_scope(ast, exact.sm, d)?;
                if is_friend_decl(ast, d) {
                    continue;
                }
                saw_decl = true;
                let moved_elab = table.by_name.get(&row.name).into_iter().flatten().any(|&index| {
                    let decl_site = &table.uses[index as usize];
                    matches!(
                        decl_site.outcome,
                        ElaboratedOutcome::Declared(declared) if declared == d
                    ) && (matches!(scope, NsRef::New(_))
                        || split.site_side(ast, exact.sm, decl_site.site, decl_site.context)
                            == Some(SplitSide::Moved))
                });
                if !moved_elab {
                    all_moved_elaborated = false;
                }
            }
            return Ok((saw_decl && all_moved_elaborated).then_some(RequalTag::FindsMovedTag));
        }
        let edits = view.tag_edits(table);
        let moved_elaborated_decl = |d: DeclId| {
            table.by_name.get(&row.name).into_iter().flatten().any(|&index| {
                let site = &table.uses[index as usize];
                matches!(site.outcome, ElaboratedOutcome::Declared(declared) if declared == d)
                    && (edits.removed.contains(&(index as usize))
                        || !view.rehomed_around(site.context).is_empty())
            })
        };
        Ok(ast.redecls_of(entity).all(moved_elaborated_decl).then_some(RequalTag::FindsMovedTag))
    }

    /// Whether this token has the recorded lookup of an elaborated
    /// type-specifier whose name would be introduced at namespace scope.
    ///
    /// # Errors
    /// The location or the elaborated-use table is unavailable.
    pub fn is_elaborated_at(&self, at: Loc) -> Result<bool, NsViewError> {
        let (table, site) = self.tag_evidence_at(at)?;
        Ok(Self::elaborated_at(table, site, at).is_some())
    }

    /// The table and the use's site: `at`, or for a token received from a
    /// macro expansion (KM-3) the file location of its outermost invocation.
    fn tag_evidence_at(&self, at: Loc) -> Result<(&NsLayout, Loc), NsViewError> {
        let site = self.view.exact.as_ref().map(|exact| (exact.sm.expansion_loc(at), exact.sm));
        let Some((site, sm)) = site else { return Err(NsViewError::MacroStateUnknown) };
        if !site.is_file() || sm.offset_of(site).is_none() {
            return Err(NsViewError::MacroStateUnknown);
        }
        let table = self.view.layout_evidence().ok_or(NsViewError::MacroStateUnknown)?;
        Ok((table, site))
    }

    fn elaborated_at(table: &NsLayout, site: Loc, token: Loc) -> Option<&ElaboratedUse> {
        let first = table.uses.partition_point(|u| u.site < site);
        table.uses[first..].iter().take_while(|u| u.site == site).find(|u| u.token == token)
    }

    /// Looks up `qualifier::name` at `at` in the enclosing declaration's
    /// lookup context. An empty qualifier with `rooted` is `::name`.
    /// Without `rooted`, an empty qualifier is an unqualified lookup.
    /// Returns `None` when a qualifier did not name one namespace.
    ///
    /// # Errors
    /// The source position, lookup context or visibility of an edit is
    /// unknown in this view.
    pub fn lookup(
        &self,
        at: Loc,
        enclosing: DeclId,
        qualifier: &[Symbol],
        rooted: bool,
        name: DeclName,
        kind: LookupKind,
    ) -> Result<Option<PositionedLookup>, NsViewError> {
        self.lookup_with_owner(at, enclosing, qualifier, rooted, (name, kind), None, false)
    }

    /// Like [`Self::lookup`], projecting enclosing block-scope
    /// `using`-directives declared before `at` into the nearest common
    /// enclosing namespace of the function's projected namespace and each
    /// projected nominee (`[namespace.udir]/2`). A directive whose enclosing
    /// block cannot be shown to enclose `at`, or any block-scope declaration
    /// of `name`, remains unanswerable.
    ///
    /// # Errors
    /// The source position, lookup context, block scope, or visibility of an
    /// edit is unknown in this view.
    pub fn lookup_with_block_directives(
        &self,
        at: Loc,
        enclosing: DeclId,
        qualifier: &[Symbol],
        rooted: bool,
        name: DeclName,
        kind: LookupKind,
    ) -> Result<Option<PositionedLookup>, NsViewError> {
        self.lookup_with_owner(at, enclosing, qualifier, rooted, (name, kind), None, true)
    }

    /// Probes a qualified (or rooted) lookup step by step in this view,
    /// recording each qualifier component's outcome and (when every qualifier
    /// component resolves to a single namespace) the terminal lookup's
    /// candidates.
    ///
    /// # Errors
    /// The source position, lookup context, or visibility of an edit is
    /// unknown in this view, or the query is neither qualified nor rooted.
    #[expect(clippy::too_many_arguments, reason = "exact-site probe matching lookup_with_owner")]
    pub fn probe_qualified_lookup(
        &self,
        at: Loc,
        enclosing: DeclId,
        qualifier: &[Symbol],
        rooted: bool,
        name: DeclName,
        kind: LookupKind,
        allow_block_directives: bool,
    ) -> Result<QualifiedLookupProbe, NsViewError> {
        if qualifier.is_empty() && !rooted {
            return Err(NsViewError::Unanswerable(enclosing));
        }
        let view = &self.view;
        let ast = view.ast;
        view.take_fail();
        let (scope, lookup_at) = self.edit_scope(at, enclosing)?;
        let limit = LookupLimit::Site(lookup_at);
        let block_mode = if allow_block_directives {
            BlockDirectiveMode::Collect
        } else {
            BlockDirectiveMode::Forbid
        };
        let mut current = rooted.then_some(NsRef::Real(ast.tu));
        let mut qualifier_steps = Vec::with_capacity(qualifier.len());
        for &part_sym in qualifier {
            let part = DeclName::ident(part_sym);
            let found = if let Some(ns) = current {
                self.qualified(ns, part, LookupKind::Nested, limit)
            } else {
                let nominees = match self.prove_no_local_shadow_with_opts(
                    enclosing,
                    at,
                    part,
                    LookupKind::Nested,
                    false,
                    block_mode,
                )? {
                    LocalScopeOutcome::Clear(nominees) => nominees,
                    LocalScopeOutcome::InjectedClass(_, inj) => {
                        qualifier_steps
                            .push((part_sym, QualifierStepProbe::NotNamespace(ast.first(inj))));
                        return Ok(QualifiedLookupProbe { qualifier_steps, terminal: None });
                    }
                };
                self.unqualified_with_block_directives(
                    scope,
                    part,
                    LookupKind::Nested,
                    limit,
                    &nominees,
                )
            };
            let matched = view.finish(found)?;
            let step = self.classify_qualifier_probe_step(&matched)?;
            let next = match &step {
                QualifierStepProbe::Resolved(ns) => Some(*ns),
                QualifierStepProbe::Ambiguous(_)
                | QualifierStepProbe::NotFound
                | QualifierStepProbe::NotNamespace(_) => None,
            };
            qualifier_steps.push((part_sym, step));
            current = next;
            if current.is_none() {
                return Ok(QualifiedLookupProbe { qualifier_steps, terminal: None });
            }
        }
        let Some(ns) = current else {
            return Ok(QualifiedLookupProbe { qualifier_steps, terminal: None });
        };
        let found = self.qualified(ns, name, kind, limit);
        view.moved_block_externs(name);
        let matched = view.finish(found)?;
        let mut candidates = Vec::new();
        for &new_ns in &matched.new {
            candidates.push(LookupProbeCandidate::Namespace(new_ns));
        }
        for entry in matched.found.entries() {
            if matches!(kind, LookupKind::Namespace | LookupKind::Nested)
                && let Ok(target_ns) = self.namespace(NsRef::Real(entry.decl))
            {
                candidates.push(LookupProbeCandidate::Namespace(target_ns));
            } else {
                candidates
                    .push(LookupProbeCandidate::Decl(ast.first(ast.strip_shadow(entry.decl))));
            }
        }
        candidates.sort_unstable();
        candidates.dedup();
        let ambiguous =
            matched.found.is_ambiguous() || (!matched.new.is_empty() && candidates.len() > 1);
        Ok(QualifiedLookupProbe {
            qualifier_steps,
            terminal: Some(TerminalStepProbe { namespace: ns, ambiguous, candidates }),
        })
    }

    fn classify_qualifier_probe_step(
        &self,
        matched: &ExactMatch,
    ) -> Result<QualifierStepProbe, NsViewError> {
        let ast = self.view.ast;
        let multi_hint = matched.found.is_ambiguous()
            || !matched.new.is_empty()
            || matched.found.entries().len() > 1;
        let mut candidates = Vec::new();
        for &new_ns in &matched.new {
            candidates.push(LookupProbeCandidate::Namespace(new_ns));
        }
        for entry in matched.found.entries() {
            match self.namespace(NsRef::Real(entry.decl)) {
                Ok(ns) => candidates.push(LookupProbeCandidate::Namespace(ns)),
                Err(NsViewError::NotANamespace(_)) => {
                    candidates
                        .push(LookupProbeCandidate::Decl(ast.first(ast.strip_shadow(entry.decl))));
                }
                Err(err) => {
                    if multi_hint {
                        candidates.push(LookupProbeCandidate::Decl(
                            ast.first(ast.strip_shadow(entry.decl)),
                        ));
                    } else {
                        return Err(err);
                    }
                }
            }
        }
        candidates.sort_unstable();
        candidates.dedup();
        if candidates.is_empty() {
            return Ok(QualifierStepProbe::NotFound);
        }
        if matched.found.is_ambiguous() || candidates.len() > 1 {
            return Ok(QualifierStepProbe::Ambiguous(candidates));
        }
        match candidates[0] {
            LookupProbeCandidate::Namespace(ns) => Ok(QualifierStepProbe::Resolved(ns)),
            LookupProbeCandidate::Decl(d) => Ok(QualifierStepProbe::NotNamespace(d)),
        }
    }

    /// Finds the namespace-scope function candidates contributed by the
    /// given associated scopes at a call. The inline namespace closure
    /// participates, independently of using-directives. Each result retains the
    /// searched namespace for default-argument checks. The caller handles
    /// hidden friends from the written call's associated classes separately.
    ///
    /// # Errors
    /// A namespace, the call site or a candidate's placement is uncertain.
    pub fn adl_candidates_at(
        &self,
        at: Loc,
        enclosing: DeclId,
        scopes: &[NsRef],
        name: DeclName,
    ) -> Result<Vec<PositionedLookup>, NsViewError> {
        let view = &self.view;
        view.take_fail();
        let (_, at) = self.edit_scope(at, enclosing)?;
        let edges = ExactEdges::for_lookup(self, LookupKind::Ordinary, LookupLimit::Site(at));
        let mut searched = HashSet::new();
        let mut results = Vec::new();
        for &scope in scopes {
            let mut root = self.namespace(scope)?;
            while self
                .split
                .as_ref()
                .map_or_else(|| view.is_inline(root), |split| split.is_inline(view.ast, root))
            {
                root = self
                    .parent(root)
                    .ok_or_else(|| NsViewError::Unanswerable(view.real_above(root)))?;
            }
            if searched.insert(root) {
                let mut candidates = edges.own(root, name);
                candidates.raw.retain(|&d| {
                    let kind = view.ast.decls.get(view.ast.strip_shadow(d)).kind();
                    kind.is_function() || kind == DeclKind::FunctionTemplate
                });
                let matches = view.finish(edges.classify(candidates))?;
                results.push(matches.positioned(Some(root)));
            }
        }
        Ok(results)
    }

    /// Unqualified non-member lookup of an operator or literal-operator name
    /// (`[over.match.oper]/3.2`, `[lex.ext]`) at `(at, enclosing)`: ignores
    /// enclosing class scopes (member functions are ignored in unqualified
    /// operator lookup and literal operators cannot be class members) while
    /// still checking enclosing block scopes for local declarations and
    /// block-scope `using`-directives.
    ///
    /// # Errors
    /// The source position, lookup context, block scope, or visibility of an
    /// edit is unknown in this view, or a declaration splits across namespaces.
    pub fn lookup_operator_unqualified(
        &self,
        at: Loc,
        enclosing: DeclId,
        name: DeclName,
    ) -> Result<PositionedLookup, NsViewError> {
        self.lookup_operator_unqualified_inner(at, enclosing, name, false)
    }

    /// Like [`Self::lookup_operator_unqualified`], projecting enclosing
    /// block-scope `using`-directives declared before `at` per
    /// `[namespace.udir]/2`.
    ///
    /// # Errors
    /// The source position, lookup context, block scope, or visibility of an
    /// edit is unknown in this view, or a declaration splits across namespaces.
    pub fn lookup_operator_unqualified_with_block_directives(
        &self,
        at: Loc,
        enclosing: DeclId,
        name: DeclName,
    ) -> Result<PositionedLookup, NsViewError> {
        self.lookup_operator_unqualified_inner(at, enclosing, name, true)
    }

    fn lookup_operator_unqualified_inner(
        &self,
        at: Loc,
        enclosing: DeclId,
        name: DeclName,
        allow_block_directives: bool,
    ) -> Result<PositionedLookup, NsViewError> {
        let view = &self.view;
        view.take_fail();
        let (scope, lookup_at) = self.edit_scope(at, enclosing)?;
        let limit = LookupLimit::Site(lookup_at);
        let block_mode = if allow_block_directives {
            BlockDirectiveMode::Collect
        } else {
            BlockDirectiveMode::Forbid
        };
        let nominees = match self.prove_no_local_shadow_with_opts(
            enclosing,
            at,
            name,
            LookupKind::Ordinary,
            true,
            block_mode,
        )? {
            LocalScopeOutcome::Clear(nominees) => nominees,
            LocalScopeOutcome::InjectedClass(class_scope, _) => {
                return Err(NsViewError::Unanswerable(class_scope));
            }
        };
        let found = self.unqualified_with_block_directives(
            scope,
            name,
            LookupKind::Ordinary,
            limit,
            &nominees,
        );
        view.moved_block_externs(name);
        let found = view.finish(found)?;
        if !found.new.is_empty() {
            return Err(NsViewError::Unanswerable(enclosing));
        }
        Ok(found.positioned(None))
    }

    /// Argument-dependent lookup of `name` in the projected associated
    /// namespaces `namespaces` (including inline parents and children, ignoring
    /// `using`-directives, `[basic.lookup.argdep]/3-4`), plus hidden friends of
    /// `associated_classes` (`[basic.lookup.argdep]/4.2`), at `(at, enclosing)`.
    ///
    /// # Errors
    /// Fails closed when C++20 modules are active, the lookup site or any
    /// namespace/friend projection is uncertain, or a declaration splits across
    /// namespaces.
    pub fn adl_lookup(
        &self,
        at: Loc,
        enclosing: DeclId,
        namespaces: &[NsRef],
        associated_classes: &[DeclId],
        name: DeclName,
    ) -> Result<Vec<NsLookupEntry>, NsViewError> {
        let view = &self.view;
        if view.ast.modules.active {
            return Err(NsViewError::Unanswerable(enclosing));
        }
        view.take_fail();
        let (_, lookup_at) = self.edit_scope(at, enclosing)?;
        self.adl_lookup_at_limit(
            LookupLimit::Site(lookup_at),
            enclosing,
            namespaces,
            associated_classes,
            name,
        )
    }

    /// Argument-dependent lookup of `name` in the projected associated
    /// namespaces `namespaces` (including inline parents and children, ignoring
    /// `using`-directives, `[basic.lookup.argdep]/3-4`), plus hidden friends of
    /// `associated_classes` (`[basic.lookup.argdep]/4.2`), with visibility
    /// limited at the end of the translation unit.
    ///
    /// # Errors
    /// Fails closed when C++20 modules are active, any namespace or friend
    /// projection is uncertain, or a declaration splits across namespaces.
    pub fn adl_lookup_at_end(
        &self,
        enclosing: DeclId,
        namespaces: &[NsRef],
        associated_classes: &[DeclId],
        name: DeclName,
    ) -> Result<Vec<NsLookupEntry>, NsViewError> {
        let view = &self.view;
        if view.ast.modules.active {
            return Err(NsViewError::Unanswerable(enclosing));
        }
        view.take_fail();
        self.adl_lookup_at_limit(
            LookupLimit::EndOfTu,
            enclosing,
            namespaces,
            associated_classes,
            name,
        )
    }

    fn adl_lookup_at_limit(
        &self,
        limit: LookupLimit,
        enclosing: DeclId,
        namespaces: &[NsRef],
        associated_classes: &[DeclId],
        name: DeclName,
    ) -> Result<Vec<NsLookupEntry>, NsViewError> {
        let view = &self.view;
        let ast = view.ast;

        let mut expanded = Vec::with_capacity(namespaces.len());
        for &ns in namespaces {
            let mut cur = self.namespace(ns)?;
            for _ in 0..CHAIN_BOUND {
                if !expanded.contains(&cur) {
                    expanded.push(cur);
                }
                let meta = self.projected_namespace(cur)?;
                if !meta.inline {
                    break;
                }
                let Some(parent) = meta.parent else { break };
                cur = parent;
            }
        }

        let edges = ExactEdges::for_lookup(self, LookupKind::Ordinary, limit);
        let mut out = Vec::new();
        for &ns in &expanded {
            let own = edges.own(ns, name);
            let classified = edges.classify(own);
            let finished = view.finish(classified)?;
            if !finished.new.is_empty() {
                return Err(NsViewError::Unanswerable(enclosing));
            }
            match finished.found {
                NsLookupResult::NotFound => {}
                NsLookupResult::Found(entries) => {
                    for entry in entries {
                        let d = ast.strip_shadow(entry.decl);
                        if matches!(
                            ast.decls.get(d).kind(),
                            DeclKind::Function | DeclKind::FunctionTemplate
                        ) {
                            out.push(entry);
                        }
                    }
                }
                NsLookupResult::Ambiguous(_) => {
                    return Err(NsViewError::Unanswerable(enclosing));
                }
            }
        }

        if !associated_classes.is_empty() {
            self.collect_adl_hidden_friends(limit, &expanded, associated_classes, name, &mut out)?;
        }
        Ok(out)
    }

    /// Direct namespace-member lookup of `name` in `ns` only (without
    /// `using`-directives or inline children), used for `[over.match.oper]/4`
    /// `operator!=` rewrite-target suppression checks.
    ///
    /// # Errors
    /// The lookup site, namespace, or visibility of an edit is unknown in this
    /// view, or a declaration splits across namespaces.
    pub fn direct_namespace_lookup(
        &self,
        at: Loc,
        enclosing: DeclId,
        ns: NsRef,
        name: DeclName,
    ) -> Result<Vec<NsLookupEntry>, NsViewError> {
        let view = &self.view;
        view.take_fail();
        let (_, lookup_at) = self.edit_scope(at, enclosing)?;
        self.direct_namespace_lookup_at_limit(LookupLimit::Site(lookup_at), enclosing, ns, name)
    }

    /// Direct namespace-member lookup of `name` in `ns` only (without
    /// `using`-directives or inline children), with visibility limited at the
    /// end of the translation unit.
    ///
    /// # Errors
    /// The namespace or visibility of an edit is unknown in this view, or a
    /// declaration splits across namespaces.
    pub fn direct_namespace_lookup_at_end(
        &self,
        enclosing: DeclId,
        ns: NsRef,
        name: DeclName,
    ) -> Result<Vec<NsLookupEntry>, NsViewError> {
        let view = &self.view;
        if view.ast.modules.active {
            return Err(NsViewError::Unanswerable(enclosing));
        }
        view.take_fail();
        self.direct_namespace_lookup_at_limit(LookupLimit::EndOfTu, enclosing, ns, name)
    }

    fn direct_namespace_lookup_at_limit(
        &self,
        limit: LookupLimit,
        enclosing: DeclId,
        ns: NsRef,
        name: DeclName,
    ) -> Result<Vec<NsLookupEntry>, NsViewError> {
        let view = &self.view;
        let target = self.namespace(ns)?;
        let edges = ExactEdges::for_lookup(self, LookupKind::Ordinary, limit);
        let own = edges.own_direct(target, name);
        let classified = edges.classify(own);
        let finished = view.finish(classified)?;
        if !finished.new.is_empty() {
            return Err(NsViewError::Unanswerable(enclosing));
        }
        match finished.found {
            NsLookupResult::NotFound => Ok(Vec::new()),
            NsLookupResult::Found(entries) => Ok(entries),
            NsLookupResult::Ambiguous(_) => Err(NsViewError::Unanswerable(enclosing)),
        }
    }

    fn collect_adl_hidden_friends(
        &self,
        limit: LookupLimit,
        expanded: &[NsRef],
        associated_classes: &[DeclId],
        name: DeclName,
        out: &mut Vec<NsLookupEntry>,
    ) -> Result<(), NsViewError> {
        let ast = self.view.ast;
        let mut orig_namespaces = Vec::new();
        for &c in associated_classes {
            let mut ns = ast.enclosing_namespace_by_ctx(c);
            for _ in 0..CHAIN_BOUND {
                if !orig_namespaces.contains(&ns) {
                    orig_namespaces.push(ns);
                }
                if ast.decls.get(ns).kind() != DeclKind::Namespace || !ast.is_inline_namespace(ns) {
                    break;
                }
                let Some(parent) = ast.decls.get(ast.first(ns)).ctx() else { break };
                ns = ast.enclosing_namespace_by_ctx(parent);
            }
        }
        let mut seen_decls = HashSet::new();
        for orig_ns in orig_namespaces {
            for (raw, flags) in ast.lookup_local(orig_ns, name).iter_with_flags() {
                if !flags.contains(LookupFlags::ADL_ONLY) {
                    continue;
                }
                let d = ast.first(ast.strip_shadow(raw));
                if !matches!(
                    ast.decls.get(d).kind(),
                    DeclKind::Function | DeclKind::FunctionTemplate
                ) || !seen_decls.insert(d)
                {
                    continue;
                }
                let decl_lex = |r: DeclId| {
                    ast.decls.lexical_ctx(r).or_else(|| {
                        ast.template_info(r)
                            .and_then(|t| t.pattern)
                            .and_then(|p| ast.decls.lexical_ctx(p))
                    })
                };
                let friend_of_assoc = ast.redecls_of(d).any(|r| {
                    !ast.decls.get(r).has(DeclFlags::INVALID)
                        && decl_lex(r).is_some_and(|c| {
                            ast.decls.record(c).is_some()
                                && associated_classes.contains(&ast.first(c))
                        })
                });
                if !friend_of_assoc {
                    continue;
                }
                let mut visible_assoc_hit = false;
                let mut proj_ns: Option<NsRef> = None;
                for r in ast.redecls_of(d) {
                    if ast.decls.get(r).has(DeclFlags::INVALID) {
                        continue;
                    }
                    if let Some(lex_cls) = decl_lex(r).filter(|&c| ast.decls.record(c).is_some()) {
                        let outer = outermost_record(ast, lex_cls);
                        let r_proj =
                            self.projected_owner(outer)?.ok_or(NsViewError::Unanswerable(r))?;
                        if proj_ns.is_some_and(|prev| prev != r_proj) {
                            return Err(NsViewError::SplitRedeclaration(r));
                        }
                        proj_ns = Some(r_proj);
                        if associated_classes.contains(&ast.first(lex_cls))
                            && self.friend_visible_before(r, lex_cls, limit)?
                        {
                            visible_assoc_hit = true;
                        }
                    } else {
                        let r_proj =
                            self.projected_owner(r)?.ok_or(NsViewError::SplitRedeclaration(r))?;
                        if proj_ns.is_some_and(|prev| prev != r_proj) {
                            return Err(NsViewError::SplitRedeclaration(r));
                        }
                        proj_ns = Some(r_proj);
                    }
                }
                if visible_assoc_hit
                    && let Some(owner_ns) = proj_ns
                    && self.ns_in_adl_scope(owner_ns, expanded)?
                {
                    out.push(NsLookupEntry { decl: d, found: raw });
                }
            }
        }
        Ok(())
    }

    fn friend_visible_before(
        &self,
        friend_decl: DeclId,
        class_decl: DeclId,
        limit: LookupLimit,
    ) -> Result<bool, NsViewError> {
        let view = &self.view;
        let ast = view.ast;
        view.take_fail();
        if self.split.is_some() {
            let loc_decl =
                ast.template_info(friend_decl).and_then(|t| t.pattern).unwrap_or(friend_decl);
            return view.finish(view.before_limit(loc_decl, limit));
        }
        let outer = outermost_record(ast, class_decl);
        let written_outer = if let Some((_, spec)) = ast.spec_info(outer)
            && matches!(spec.kind, SpecKind::ImplicitInstantiation | SpecKind::Undeclared)
        {
            ast.first(spec.template)
        } else {
            ast.described_template(outer).map_or(outer, |t| ast.first(t))
        };
        let moved = ast
            .redecls_of(written_outer)
            .any(|r| view.in_remove(r) || !view.add_namespaces_of(r).is_empty());
        if moved {
            let def = ast
                .definition(outer)
                .or_else(|| {
                    ast.template_info(written_outer)
                        .and_then(|t| t.pattern)
                        .and_then(|p| ast.definition(p))
                })
                .unwrap_or(written_outer);
            let key = ast.described_template(def).unwrap_or(def);
            let added = ast
                .redecls_of(key)
                .find(|&r| !view.add_namespaces_of(r).is_empty())
                .ok_or(NsViewError::Unanswerable(outer))?;
            return view.finish(view.added_before(added, Some(limit)));
        }
        let loc_decl =
            ast.template_info(friend_decl).and_then(|t| t.pattern).unwrap_or(friend_decl);
        view.finish(view.before_limit(loc_decl, limit))
    }

    fn ns_in_adl_scope(&self, mut ns: NsRef, expanded: &[NsRef]) -> Result<bool, NsViewError> {
        ns = self.namespace(ns)?;
        for _ in 0..CHAIN_BOUND {
            if expanded.contains(&ns) {
                return Ok(true);
            }
            let meta = self.projected_namespace(ns)?;
            if !meta.inline {
                return Ok(false);
            }
            let Some(parent) = meta.parent else { return Ok(false) };
            ns = parent;
        }
        Ok(false)
    }

    /// Resolves a namespace path `qualifier` (rooted at `::` when `rooted`)
    /// at `(at, enclosing)` in this view, returning `Ok(Some(ns))` when it
    /// unambiguously denotes one namespace (`Real` or `New`) and `Ok(None)`
    /// otherwise.
    ///
    /// # Errors
    /// The source position, lookup context or namespace binding is unknown.
    pub fn lookup_namespace_at(
        &self,
        at: Loc,
        enclosing: DeclId,
        qualifier: &[Symbol],
        rooted: bool,
    ) -> Result<Option<NsRef>, NsViewError> {
        self.lookup_namespace_path_at(at, enclosing, qualifier, rooted, LookupKind::Nested)
    }

    /// Looks up each component of a written namespace path in a complete
    /// opening split. Stops at the first missing or ambiguous component.
    /// Use `alias_target` when the final component is a namespace-name in
    /// a namespace-alias definition or a using-directive.
    ///
    /// # Errors
    /// The view is not a complete split, the site cannot be replayed, or a
    /// candidate displayed as a namespace cannot be resolved in the view.
    pub fn split_namespace_bindings_at(
        &self,
        (at, enclosing): (Loc, DeclId),
        path: &[Symbol],
        rooted: bool,
        alias_target: bool,
    ) -> Result<Vec<SplitNamespaceBinding>, NsViewError> {
        let view = &self.view;
        if path.is_empty() || self.split.as_deref().is_none_or(OpeningSplit::is_bounded) {
            return Err(NsViewError::Unanswerable(enclosing));
        }
        view.take_fail();
        let (scope, lookup_at) = self.edit_scope(at, enclosing)?;
        let limit = LookupLimit::Site(lookup_at);
        let mut current = rooted.then_some(NsRef::Real(view.ast.tu));
        let mut bindings = Vec::with_capacity(path.len());
        for (index, &component) in path.iter().enumerate() {
            let name = DeclName::ident(component);
            let kind = if alias_target && index + 1 == path.len() {
                LookupKind::Namespace
            } else {
                LookupKind::Nested
            };
            let mut trace = SplitLookupTrace::default();
            let matched = if let Some(namespace) = current {
                self.qualified_split(namespace, name, kind, limit, Some(&mut trace))
            } else {
                if let LocalScopeOutcome::InjectedClass(_, injected) =
                    self.prove_no_local_shadow(enclosing, at, name, kind)?
                {
                    return Err(NsViewError::NotANamespace(injected));
                }
                self.unqualified_split(scope, name, kind, limit, &[], Some(&mut trace))
            };
            let matched = view.finish(matched)?;
            let mut ambiguous = matched.found.is_ambiguous();
            let mut nominees = matched.new;
            let mut non_namespace = None;
            for entry in matched.found.entries() {
                match self.namespace(NsRef::Real(entry.decl)) {
                    Ok(namespace) => nominees.push(namespace),
                    Err(NsViewError::NotANamespace(decl)) => non_namespace = Some(decl),
                    Err(error) => return Err(error),
                }
            }
            nominees.sort_unstable();
            nominees.dedup();
            ambiguous |= nominees.len() > 1 || !nominees.is_empty() && non_namespace.is_some();
            if let Some(decl) = non_namespace
                && !ambiguous
            {
                return Err(NsViewError::NotANamespace(decl));
            }
            current =
                if !ambiguous && nominees.len() == 1 { nominees.first().copied() } else { None };
            bindings.push(SplitNamespaceBinding {
                scope: trace.scope,
                nominees,
                ambiguous,
                nominations: trace.nominations(),
            });
            if current.is_none() {
                break;
            }
        }
        Ok(bindings)
    }

    /// Replays an unqualified namespace member name at one written site.
    ///
    /// # Errors
    /// The exact scope, a declaration's ownership or the complete split
    /// cannot be established.
    pub fn split_unqualified_member_binding_at(
        &self,
        (at, enclosing): (Loc, DeclId),
        name: DeclName,
        kind: LookupKind,
    ) -> Result<SplitNamespaceBinding, NsViewError> {
        let view = &self.view;
        let refuse = NsViewError::Unanswerable(enclosing);
        if self.split.as_deref().is_none_or(OpeningSplit::is_bounded) {
            return Err(refuse);
        }
        view.take_fail();
        let (scope, lookup_at) = self.edit_scope(at, enclosing)?;
        if !matches!(
            self.prove_no_local_shadow(enclosing, at, name, kind)?,
            LocalScopeOutcome::Clear(_)
        ) {
            return Err(refuse);
        }
        let mut trace = SplitLookupTrace::default();
        let matched = self.unqualified_split(
            scope,
            name,
            kind,
            LookupLimit::Site(lookup_at),
            &[],
            Some(&mut trace),
        );
        let matched = view.finish(matched)?;
        let ambiguous = matched.found.is_ambiguous()
            || matched.new.len() > 1
            || !matched.new.is_empty() && !matched.found.is_not_found();
        let mut nominees = matched.new;
        for entry in matched.found.entries() {
            nominees.push(self.projected_owner(entry.found)?.ok_or(refuse)?);
        }
        nominees.sort_unstable();
        nominees.dedup();
        Ok(SplitNamespaceBinding {
            scope: trace.scope,
            ambiguous,
            nominees,
            nominations: trace.nominations(),
        })
    }

    fn lookup_namespace_path_at(
        &self,
        at: Loc,
        enclosing: DeclId,
        qualifier: &[Symbol],
        rooted: bool,
        terminal: LookupKind,
    ) -> Result<Option<NsRef>, NsViewError> {
        let view = &self.view;
        view.take_fail();
        let (scope, lookup_at) = self.edit_scope(at, enclosing)?;
        let limit = LookupLimit::Site(lookup_at);
        let mut current = rooted.then_some(NsRef::Real(view.ast.tu));
        for (i, &part) in qualifier.iter().enumerate() {
            let part = DeclName::ident(part);
            let kind = if i + 1 == qualifier.len() { terminal } else { LookupKind::Nested };
            let found = if let Some(ns) = current {
                self.qualified(ns, part, kind, limit)
            } else {
                self.prove_no_local_shadow(enclosing, at, part, kind)?;
                self.unqualified(scope, part, kind, limit)
            };
            let found = view.finish(found)?;
            current = self.qualifier_scope(found)?;
            if current.is_none() {
                return Ok(None);
            }
        }
        Ok(current)
    }

    /// Projects the written qualifier namespace of an out-of-line tag
    /// definition (`struct legacy::S {};`, `enum class legacy::E : int {};`)
    /// onto the moved side when the tag's own declarations move in a split
    /// session. Preserves direct-vs-inline attachment (e.g. `legacy::Tag` for
    /// `legacy::v1::Tag` maps to `acme`, not `acme::v1`) and refuses split
    /// redeclarations.
    ///
    /// # Errors
    /// The tag's projected ownership is split or uncertain.
    pub fn split_tag_definition_owner(
        &self,
        written: NsRef,
        entity: DeclId,
    ) -> Result<NsRef, NsViewError> {
        let Some(split) = &self.split else { return Ok(written) };
        let NsRef::Real(orig_written) = written else { return Ok(written) };
        let entity = self.view.ast.first(self.view.ast.strip_shadow(entity));
        let Some(owner) = self.projected_owner(entity)? else { return Ok(written) };
        if matches!(owner, NsRef::New(_))
            && let Some(moved_written) = split.moved_namespace(orig_written)
            && self.encloses(moved_written, owner)
        {
            return Ok(moved_written);
        }
        Ok(written)
    }

    /// Replays the first class qualifier of a written out-of-line member
    /// declarator while that class is being moved. The lookup checks
    /// partial redeclaration moves and destination conflicts while allowing
    /// separate edits to this owner's out-of-line declarators, including
    /// explicit member specializations.
    ///
    /// # Errors
    /// The declarator or its enclosing class is unavailable at this site,
    /// or exact lookup is unavailable in this view.
    pub fn lookup_member_declarator(
        &self,
        member: DeclId,
        at: Loc,
        enclosing: DeclId,
        qualifier: &[Symbol],
        rooted: bool,
        name: DeclName,
    ) -> Result<Option<PositionedLookup>, NsViewError> {
        let ast = self.view.ast;
        self.view.check_decl(member)?;
        let refuse = NsViewError::Unanswerable(member);
        let extent = ast.decl_extent(member).ok_or(refuse)?;
        let decl = ast.decls.get(member);
        // A qualifier received from a macro expansion is looked up at its
        // outermost invocation (KM-3).
        let qual =
            self.view.exact.as_ref().map_or(extent.qual, |e| e.sm.expansion_loc(extent.qual));
        if !(decl.kind().is_function()
            || matches!(decl.kind(), DeclKind::FunctionTemplate | DeclKind::Var))
            || !extent.qual.is_valid()
            || (at != extent.qual && at != qual)
        {
            return Err(refuse);
        }
        let owner = decl.ctx().filter(|&d| ast.decls.record(d).is_some());
        let mut outer = owner.ok_or(refuse)?;
        while let Some(parent) =
            ast.decls.get(outer).ctx().filter(|&d| ast.decls.record(d).is_some())
        {
            outer = parent;
        }
        let owner = ast.described_template(outer).or_else(|| {
            let (_, spec) = ast.spec_info(outer)?;
            (matches!(spec.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation)
                && spec.from_args.is_none())
            .then_some(spec.template)
        });
        self.lookup_with_owner(
            at,
            enclosing,
            qualifier,
            rooted,
            (name, LookupKind::Nested),
            Some(ast.first(owner.unwrap_or(outer))),
            false,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "exact-site lookup with owner and block-directive opt-in"
    )]
    fn lookup_with_owner(
        &self,
        at: Loc,
        enclosing: DeclId,
        qualifier: &[Symbol],
        rooted: bool,
        (name, kind): (DeclName, LookupKind),
        member_owner: Option<DeclId>,
        allow_block_directives: bool,
    ) -> Result<Option<PositionedLookup>, NsViewError> {
        let view = &self.view;
        view.take_fail();
        let (scope, mut lookup_at) = self.edit_scope(at, enclosing)?;
        lookup_at.member_owner = member_owner;
        self.lookup_from_scope(
            (at, enclosing),
            scope,
            lookup_at,
            qualifier,
            rooted,
            (name, kind),
            allow_block_directives,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "exact-site lookup from scope with block-directive opt-in"
    )]
    fn lookup_from_scope(
        &self,
        (at, enclosing): (Loc, DeclId),
        scope: NsRef,
        lookup_at: ExactSite,
        qualifier: &[Symbol],
        rooted: bool,
        (name, kind): (DeclName, LookupKind),
        allow_block_directives: bool,
    ) -> Result<Option<PositionedLookup>, NsViewError> {
        let view = &self.view;
        let limit = LookupLimit::Site(lookup_at);
        let block_mode = if allow_block_directives {
            BlockDirectiveMode::Collect
        } else {
            BlockDirectiveMode::Forbid
        };
        let mut current = rooted.then_some(NsRef::Real(view.ast.tu));
        for &part in qualifier {
            let part = DeclName::ident(part);
            let found = if let Some(ns) = current {
                self.qualified(ns, part, LookupKind::Nested, limit)
            } else {
                let nominees = match self.prove_no_local_shadow_with_opts(
                    enclosing,
                    at,
                    part,
                    LookupKind::Nested,
                    false,
                    block_mode,
                )? {
                    LocalScopeOutcome::Clear(nominees) => nominees,
                    LocalScopeOutcome::InjectedClass(class_scope, _) => {
                        return Err(NsViewError::Unanswerable(class_scope));
                    }
                };
                self.unqualified_with_block_directives(
                    scope,
                    part,
                    LookupKind::Nested,
                    limit,
                    &nominees,
                )
            };
            let found = view.finish(found)?;
            current = self.qualifier_scope(found)?;
            if current.is_none() {
                return Ok(None);
            }
        }
        let found = if let Some(ns) = current {
            self.qualified(ns, name, kind, limit)
        } else {
            match self
                .prove_no_local_shadow_with_opts(enclosing, at, name, kind, false, block_mode)?
            {
                LocalScopeOutcome::Clear(nominees) => {
                    self.unqualified_with_block_directives(scope, name, kind, limit, &nominees)
                }
                LocalScopeOutcome::InjectedClass(class_scope, inj) => {
                    if !self.injected_class_available(inj, limit) {
                        return Err(NsViewError::Unanswerable(class_scope));
                    }
                    return Ok(Some(PositionedLookup {
                        namespace: None,
                        found: NsLookupResult::Found(vec![NsLookupEntry { decl: inj, found: inj }]),
                        new_namespaces: Vec::new(),
                        forwarded: Vec::new(),
                    }));
                }
            }
        };
        view.moved_block_externs(name);
        let found = view.finish(found)?;
        Ok(Some(found.positioned(current)))
    }

    /// Unqualified lookup in a re-entered member declarator at a kept
    /// lexical site. Class and parameter shadowing must be ruled out
    /// before looking in the owning namespace of the class.
    ///
    /// # Errors
    /// The location or namespace cannot be resolved, or a local scope may
    /// affect the name.
    pub fn lookup_reentered_member_type(
        &self,
        at: Loc,
        lexical: DeclId,
        member: DeclId,
        owner_namespace: NsRef,
        name: DeclName,
    ) -> Result<NsLookupResult, NsViewError> {
        self.lookup_reentered_declarator_name(
            (at, lexical),
            (member, owner_namespace),
            &[],
            false,
            (name, LookupKind::Ordinary),
        )?
        .filter(|found| found.new_namespaces.is_empty())
        .map(|found| found.found)
        .ok_or(NsViewError::Unanswerable(member))
    }

    /// Looks up a type name or qualifier after re-entering a declarator's
    /// namespace, accounting for class and parameter scope where applicable.
    ///
    /// # Errors
    /// The edit site or owner is uncertain, or a local scope can affect lookup.
    pub fn lookup_reentered_declarator_name(
        &self,
        (at, lexical): (Loc, DeclId),
        (declaration, owner_namespace): (DeclId, NsRef),
        qualifier: &[Symbol],
        rooted: bool,
        (name, kind): (DeclName, LookupKind),
    ) -> Result<Option<PositionedLookup>, NsViewError> {
        let view = &self.view;
        view.take_fail();
        let (_, site) = self.edit_scope(at, lexical)?;
        let scope = self.namespace(owner_namespace)?;
        view.check_decl(declaration)?;
        self.lookup_from_scope(
            (at, declaration),
            scope,
            site,
            qualifier,
            rooted,
            (name, kind),
            false,
        )
    }

    /// Whether moving a class template leaves a declaration tied to its
    /// old scope. The predicate identifies declarations carried by the
    /// same edit. Out-of-line member specializations can be edited
    /// independently. Explicit instantiations still block.
    /// # Errors
    /// The declaration is unavailable in this view.
    pub fn keeps_template_move_declaration(
        &self,
        template: DeclId,
        carried: impl Fn(DeclId) -> bool,
    ) -> Result<bool, NsViewError> {
        self.view.check_decl(template)?;
        Ok(self.view.keeps_template_move_declaration(template, true, carried))
    }

    /// Prove that a trailing return type can continue lookup in the
    /// class's enclosing namespace. Reject class, parameter and local
    /// scopes that may change the lookup.
    /// # Errors
    /// The member or its lookup evidence is unavailable.
    pub fn check_member_type_scope(
        &self,
        at: Loc,
        member: DeclId,
        name: DeclName,
    ) -> Result<(), NsViewError> {
        self.check_declarator_type_scope(at, member, name, LookupKind::Ordinary)
    }

    /// Checks for class, parameter or local shadows of a leading type name.
    ///
    /// # Errors
    /// The declaration or its scope evidence is unavailable.
    pub fn check_declarator_type_scope(
        &self,
        at: Loc,
        declaration: DeclId,
        name: DeclName,
        kind: LookupKind,
    ) -> Result<(), NsViewError> {
        self.view.check_decl(declaration)?;
        match self.prove_no_local_shadow(declaration, at, name, kind)? {
            LocalScopeOutcome::Clear(_) => Ok(()),
            LocalScopeOutcome::InjectedClass(class_scope, _) => {
                Err(NsViewError::Unanswerable(class_scope))
            }
        }
    }

    /// Whether this declarative spelling's namespace owns `entity` at the
    /// location, possibly through an inline namespace for a qualified
    /// spelling. A using-directive or using-declaration can make lookup
    /// find an entity without making it a member of this namespace.
    /// An ordinary qualified declaration must appear in a namespace
    /// enclosing the named namespace. A qualified friend can name a
    /// namespace elsewhere. Unqualified specializations and explicit
    /// instantiations can be kept in the inline namespace's enclosing
    /// namespace. Other unqualified spellings require a direct member of
    /// the edit's namespace.
    ///
    /// # Errors
    /// The site, namespace or ownership of the entity is uncertain.
    pub fn owns_at(
        &self,
        at: Loc,
        enclosing: DeclId,
        namespace: Option<NsRef>,
        entity: DeclId,
        kind: LookupKind,
        spelling: DeclarativeSpelling,
    ) -> Result<bool, NsViewError> {
        self.declarative_ownership_at(at, enclosing, namespace, entity, kind, spelling)
            .map(|ownership| ownership == DeclarativeOwnership::Owned)
    }

    fn check_declarative_semantic_enclosure(
        &self,
        scope: NsRef,
        entity: DeclId,
        template: Option<DeclId>,
        enclosed: bool,
    ) -> Result<bool, NsViewError> {
        let ast = self.view.ast;
        if self.split.is_some() {
            let split_owner = if ast.all_redecls_c_language_linkage(entity)
                && !ast.c_language_linkage_entity_has_default_arg(entity)
            {
                None
            } else {
                self.projected_owner(entity)?
            };
            return Ok(enclosed || split_owner.is_some_and(|sem| self.encloses(scope, sem)));
        }
        Ok(enclosed
            || self
                .view
                .place_of(template.unwrap_or(entity))
                .is_some_and(|sem| self.view.encloses_in_view(scope, sem)))
    }

    /// Classifies ownership of a declarative spelling, including the
    /// direct ownership required by some qualified template declarations.
    ///
    /// # Errors
    /// The site, namespace or ownership of the entity is uncertain.
    pub fn declarative_ownership_at(
        &self,
        at: Loc,
        enclosing: DeclId,
        namespace: Option<NsRef>,
        entity: DeclId,
        kind: LookupKind,
        spelling: DeclarativeSpelling,
    ) -> Result<DeclarativeOwnership, NsViewError> {
        use DeclarativeOwnership::{Owned, SemanticNamespaceOnly, Unowned};
        let view = &self.view;
        let ast = view.ast;
        view.take_fail();
        view.check_decl(entity)?;
        let (scope, at) = self.edit_scope(at, enclosing)?;
        let owner = namespace.map(|ns| self.namespace(ns)).transpose()?.unwrap_or(scope);
        let enclosed = matches!(
            spelling,
            DeclarativeSpelling::Friend | DeclarativeSpelling::FriendFunctionTemplate
        ) || self.encloses(scope, owner);
        if !enclosed
            && !matches!(
                spelling,
                DeclarativeSpelling::QualifiedSpecialization { .. }
                    | DeclarativeSpelling::QualifiedInstantiation
            )
        {
            return Ok(Unowned);
        }
        let entity = ast.first(ast.strip_shadow(entity));
        let name = ast.decls.get(entity).name();
        let template = ast
            .spec_info(entity)
            .map(|(_, info)| info.template)
            .or_else(|| ast.partial_spec_info(entity).map(|(_, info)| info.template))
            .or_else(|| ast.described_template(entity))
            .map(|d| ast.first(d));
        if !self.check_declarative_semantic_enclosure(scope, entity, template, enclosed)? {
            return Ok(Unowned);
        }
        let inline = spelling.accepts_inline_member(namespace.is_some());
        let limit = LookupLimit::Site(at);
        let mut owns = false;
        let mut direct = false;
        if let Some(split) = &self.split {
            (owns, direct) = split.membership(self, owner, (name, kind), limit, inline, |raw| {
                let d = ast.first(raw);
                ast.shadow_using(raw).is_none() && (d == entity || Some(d) == template)
            });
        } else {
            view.own_set(
                owner,
                name,
                Some(limit),
                &|item| {
                    matches!(item, NsRef::Real(d) if ast.accept_lookup(d, kind, ast.lang_c)
                && (ast.first(d) == entity || Some(ast.first(d)) == template))
                },
                Friends::Attached,
                &mut |item, held| {
                    let held_directly = matches!(held, NsHeld::Own);
                    if let NsRef::Real(d) = item
                        && (held_directly || inline && matches!(held, NsHeld::Inline { .. }))
                        && view.raw_before(d, limit, self.module_visibility()).is_some()
                    {
                        owns = true;
                        direct |= held_directly;
                    }
                },
            );
        }
        let requires_direct = match spelling {
            DeclarativeSpelling::OrdinaryFunctionDefinition => {
                ast.decls.get(entity).kind() == DeclKind::FunctionTemplate || template.is_some()
            }
            DeclarativeSpelling::FunctionTemplateRedeclaration => {
                owner == scope
                    || if let Some(split) = &self.split {
                        split.inline_set(ast, scope).contains(&owner)
                    } else {
                        view.holds(owner, scope).is_some()
                    }
            }
            DeclarativeSpelling::VariableTemplateRedeclaration
            | DeclarativeSpelling::FriendFunctionTemplate => true,
            _ => false,
        };
        view.finish(if !owns {
            Unowned
        } else if enclosed && (direct || !requires_direct) {
            Owned
        } else {
            SemanticNamespaceOnly
        })
    }

    /// Checks whether keeping an unqualified C-language-linkage declaration of
    /// `entity` (named `name`, written at `(at, enclosing)`) is free of
    /// conflicts and ambiguities in this counterfactual view (`[dcl.link]/6-7`).
    ///
    /// Inspects whole-TU visibility in the edited view across `target`, every
    /// namespace holding any redeclaration of `entity`, unqualified lookup from
    /// `(at, enclosing)`'s edited namespace (both at `at` and whole-TU), and
    /// global scope (`::`) for conflicting variables (`[dcl.link]/7`).
    ///
    /// Returns `Ok(true)` iff no redeclaration of `entity` in the translation
    /// unit carries a default argument (`[dcl.fct.default]/4`,
    /// `[over.match.best.general]/4`), `target` encloses at least one edited
    /// holder of `entity`, no using-declaration naming `entity` sits in any
    /// edited holder or target scope, and no conflicting or ambiguous same-name
    /// declaration of a different entity is visible in any checked scope.
    ///
    /// # Errors
    /// The site, namespace, or lookup evidence is unavailable in this view.
    pub fn c_language_linkage_conflict_free(
        &self,
        at: Loc,
        enclosing: DeclId,
        target: NsRef,
        entity: DeclId,
        name: DeclName,
    ) -> Result<bool, NsViewError> {
        let view = &self.view;
        let ast = view.ast;
        view.take_fail();
        view.check_decl(entity)?;
        let entity = ast.first(ast.strip_shadow(entity));
        let target_ns = self.namespace(target)?;
        let (edited_lexical, exact_site) = self.edit_scope(at, enclosing)?;
        if ast.c_language_linkage_entity_has_default_arg(entity) {
            return Ok(false);
        }

        let Some(holders) = self.edited_c_linkage_holders(entity)? else {
            return Ok(false);
        };
        if holders.is_empty() || !holders.iter().any(|&h| self.encloses(target_ns, h)) {
            return Ok(false);
        }

        let check_scopes = self.expand_transparent_scopes(&holders, [target_ns, edited_lexical]);
        if self.has_using_decl_for_entity(&check_scopes, name, entity)? {
            return Ok(false);
        }
        if self.split.is_none()
            && check_scopes.iter().any(|&ns| self.has_direct_other_entity(ns, name, entity))
        {
            return Ok(false);
        }

        for &ns in &check_scopes {
            let require_found = holders.contains(&ns);
            if !self.c_linkage_only_entity(
                self.qualified(ns, name, LookupKind::Ordinary, LookupLimit::EndOfTu),
                entity,
                require_found,
            )? || !self.c_linkage_only_entity(
                self.unqualified(ns, name, LookupKind::Ordinary, LookupLimit::EndOfTu),
                entity,
                false,
            )? {
                return Ok(false);
            }
        }

        if !self.c_linkage_only_entity(
            self.unqualified(
                edited_lexical,
                name,
                LookupKind::Ordinary,
                LookupLimit::Site(exact_site),
            ),
            entity,
            false,
        )? {
            return Ok(false);
        }

        // [dcl.link]/7: a global-scope variable conflicts with a C-linkage
        // entity of the same name in any namespace.
        if !check_scopes.contains(&NsRef::Real(ast.tu))
            && !self.global_var_conflict_free(name, entity)?
        {
            return Ok(false);
        }

        Ok(true)
    }

    fn edited_c_linkage_holders(&self, entity: DeclId) -> Result<Option<Vec<NsRef>>, NsViewError> {
        let view = &self.view;
        let ast = view.ast;
        let mut holders = Vec::new();
        if let Some(split) = &self.split {
            let Some(exact) = view.exact.as_ref() else {
                return Err(NsViewError::Unanswerable(entity));
            };
            for r in ast.redecls_of(entity) {
                if ast.decls.get(r).has(DeclFlags::INVALID) {
                    return Ok(None);
                }
                let scope = split.canonical(split.decl_scope(ast, exact.sm, r)?);
                if !holders.contains(&scope) {
                    holders.push(scope);
                }
            }
        } else {
            for r in ast.redecls_of(entity) {
                if ast.decls.get(r).has(DeclFlags::INVALID) {
                    return Ok(None);
                }
                for &(dest, d) in view.cf.add {
                    if d == r {
                        let ns = self.namespace(dest)?;
                        if !holders.contains(&ns) {
                            holders.push(ns);
                        }
                    }
                }
                if !view.in_remove(r) {
                    let ns = self.namespace(NsRef::Real(semantic_namespace(ast, r)))?;
                    if !holders.contains(&ns) {
                        holders.push(ns);
                    }
                }
            }
        }
        Ok(Some(holders))
    }

    fn expand_transparent_scopes(&self, holders: &[NsRef], extra: [NsRef; 2]) -> Vec<NsRef> {
        let mut scopes = holders.to_vec();
        for ns in extra {
            if !scopes.contains(&ns) {
                scopes.push(ns);
            }
        }
        // Unnamed and inline namespaces expose their members in enclosing
        // scopes; inspect every enclosing namespace through a transparent chain.
        let mut idx = 0;
        while idx < scopes.len() {
            let ns = scopes[idx];
            idx += 1;
            if self.is_transparent_namespace(ns)
                && let Some(parent) = self.parent(ns)
                && !scopes.contains(&parent)
            {
                scopes.push(parent);
            }
        }
        scopes
    }

    fn global_var_conflict_free(
        &self,
        name: DeclName,
        entity: DeclId,
    ) -> Result<bool, NsViewError> {
        let view = &self.view;
        let ast = view.ast;
        let tu = NsRef::Real(ast.tu);
        if self.split.is_none() && self.has_direct_other_global_var(name, entity) {
            return Ok(false);
        }
        let global =
            view.finish(self.qualified(tu, name, LookupKind::Ordinary, LookupLimit::EndOfTu))?;
        Ok(!matches!(global.found, NsLookupResult::Found(ref entries) if entries.iter().any(|e| {
            let decl = ast.strip_shadow(e.decl);
            ast.first(decl) != entity && ast.decls.get(decl).kind() == DeclKind::Var
        })))
    }

    fn is_transparent_namespace(&self, ns: NsRef) -> bool {
        let ast = self.view.ast;
        if let Some(split) = &self.split {
            let orig = split.original(ns);
            return ast.is_anonymous_namespace(orig) || split.is_inline(ast, ns);
        }
        match ns {
            NsRef::Real(d) => ast.is_anonymous_namespace(d) || ast.is_inline_namespace(d),
            NsRef::New(i) => self.view.cf.new_ns.get(i as usize).is_some_and(|n| n.inline),
        }
    }

    fn has_using_decl_for_entity(
        &self,
        scopes: &[NsRef],
        name: DeclName,
        entity: DeclId,
    ) -> Result<bool, NsViewError> {
        let view = &self.view;
        let ast = view.ast;
        let shadows = &self.source_index().shadows;
        if let Some(split) = &self.split {
            let exact = view.exact.as_ref().ok_or(NsViewError::Unanswerable(entity))?;
            for &ns in scopes {
                for (holder, original) in std::iter::once(ns)
                    .chain(split.inline_set(ast, ns))
                    .flat_map(|ns| split.halves(ns))
                {
                    let Some(list) = shadows.get(&(original, name)) else { continue };
                    for &shadow in list {
                        if ast.first(ast.strip_shadow(shadow)) != entity {
                            continue;
                        }
                        let written = ast.shadow_using(shadow).unwrap_or(shadow);
                        if split.decl_scope(ast, exact.sm, written)? == holder {
                            return Ok(true);
                        }
                    }
                }
            }
            return Ok(false);
        }

        for &ns in scopes {
            for holder in std::iter::once(ns).chain(view.inline_set(ns)) {
                if let NsRef::Real(real_ns) = holder
                    && let Some(list) = shadows.get(&(real_ns, name))
                    && list
                        .iter()
                        .any(|&s| !view.removed(s) && ast.first(ast.strip_shadow(s)) == entity)
                {
                    return Ok(true);
                }
                for &(dest, d) in view.cf.add {
                    if view.norm(dest) != holder {
                        continue;
                    }
                    let kind = ast.decls.get(d).kind();
                    if kind == DeclKind::UsingShadow && ast.first(ast.strip_shadow(d)) == entity {
                        return Ok(true);
                    }
                    if kind == DeclKind::Using
                        && ast.using_shadows(d).any(|s| ast.first(ast.strip_shadow(s)) == entity)
                    {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    fn has_direct_other_entity(&self, ns: NsRef, name: DeclName, entity: DeclId) -> bool {
        let view = &self.view;
        let ast = view.ast;
        for holder in std::iter::once(ns).chain(view.inline_set(ns)) {
            if let NsRef::Real(real_ns) = holder {
                for (d, flags) in ast.lookup_local(real_ns, name).iter_with_flags() {
                    if flags.contains(LookupFlags::VIA_INLINE)
                        || flags.contains(LookupFlags::ADL_ONLY)
                    {
                        continue;
                    }
                    if !view.removed(d) && ast.first(ast.strip_shadow(d)) != entity {
                        return true;
                    }
                }
            }
            for &(dest, d) in view.cf.add {
                if view.norm(dest) == holder
                    && ast.decls.get(d).name() == name
                    && ast.first(ast.strip_shadow(d)) != entity
                {
                    return true;
                }
            }
        }
        false
    }

    fn has_direct_other_global_var(&self, name: DeclName, entity: DeclId) -> bool {
        let view = &self.view;
        let ast = view.ast;
        let tu = NsRef::Real(ast.tu);
        for holder in std::iter::once(tu).chain(view.inline_set(tu)) {
            if let NsRef::Real(real_ns) = holder {
                for (d, flags) in ast.lookup_local(real_ns, name).iter_with_flags() {
                    if flags.contains(LookupFlags::VIA_INLINE)
                        || flags.contains(LookupFlags::ADL_ONLY)
                    {
                        continue;
                    }
                    let decl = ast.strip_shadow(d);
                    if !view.removed(d)
                        && ast.first(decl) != entity
                        && ast.decls.get(decl).kind() == DeclKind::Var
                    {
                        return true;
                    }
                }
            }
            for &(dest, d) in view.cf.add {
                let decl = ast.strip_shadow(d);
                if view.norm(dest) == holder
                    && ast.decls.get(decl).name() == name
                    && ast.first(decl) != entity
                    && ast.decls.get(decl).kind() == DeclKind::Var
                {
                    return true;
                }
            }
        }
        false
    }

    fn c_linkage_only_entity(
        &self,
        matched: ExactMatch,
        entity: DeclId,
        require_found: bool,
    ) -> Result<bool, NsViewError> {
        let ast = self.view.ast;
        let matched = self.view.finish(matched)?;
        if !matched.new.is_empty() {
            return Ok(false);
        }
        Ok(match matched.found {
            NsLookupResult::Ambiguous(_) => false,
            NsLookupResult::NotFound => !require_found,
            NsLookupResult::Found(entries) => {
                (!entries.is_empty() || !require_found)
                    && entries.iter().all(|e| {
                        ast.decls.get(e.decl).kind() != DeclKind::UsingShadow
                            && ast.first(ast.strip_shadow(e.decl)) == entity
                    })
            }
        })
    }

    fn qualifier_scope(&self, matched: ExactMatch) -> Result<Option<NsRef>, NsViewError> {
        if !matched.new.is_empty() {
            return Ok(match (&matched.found, matched.new.as_slice()) {
                (NsLookupResult::NotFound, [ns]) => Some(*ns),
                _ => None,
            });
        }
        let NsLookupResult::Found(entries) = matched.found else { return Ok(None) };
        let Some(first) = entries.first() else { return Ok(None) };
        let first_ns = NsRef::Real(first.decl);
        let next = match self.namespace(first_ns) {
            Ok(ns) => ns,
            Err(NsViewError::NotANamespace(_)) => return Ok(None),
            Err(_) if self.split.is_none() => return Ok(None),
            Err(error) => return Err(error),
        };
        for entry in &entries[1..] {
            if self.namespace(NsRef::Real(entry.decl))? != next {
                return Ok(None);
            }
        }
        Ok(Some(next))
    }

    fn edit_scope(&self, at: Loc, enclosing: DeclId) -> Result<(NsRef, ExactSite), NsViewError> {
        let key = (at, enclosing);
        if let Some(cached) = self.last_site.get()
            && cached.key == key
        {
            return cached.outcome;
        }
        let outcome = self.resolve_edit_scope(at, enclosing);
        self.last_site.set(Some(CachedSite { key, outcome }));
        outcome
    }

    fn resolve_edit_scope(
        &self,
        at: Loc,
        enclosing: DeclId,
    ) -> Result<(NsRef, ExactSite), NsViewError> {
        let view = &self.view;
        view.check_decl(enclosing)?;
        let Some(exact) = view.exact.as_ref() else {
            return Err(NsViewError::Unanswerable(enclosing));
        };
        if !at.is_file()
            || exact.sm.offset_of(at).is_none()
            || !view.rehomed_around(enclosing).is_empty()
        {
            return Err(NsViewError::Unanswerable(enclosing));
        }
        if let Some(split) = &self.split {
            return Ok((
                split.site_scope(self, enclosing, at)?,
                ExactSite {
                    at,
                    written: at,
                    moved: None,
                    member_owner: None,
                    before_boundary: split.site_ends_segment(view.ast, exact.sm, enclosing, at),
                },
            ));
        }
        // A template and its pattern can supply distinct declaration IDs
        // for one written extent. Use the physical cut to decide whether
        // the token moves, even when its enclosing ID is the other one.
        if let Some(moved) = self.cuts.get_or_init(|| CutIndex::build(view)).containing(at)? {
            let [scope] = view.add_namespaces_of(moved) else {
                return Err(NsViewError::Unanswerable(moved));
            };
            let paste = exact.placement(moved).ok_or(NsViewError::Unanswerable(moved))?;
            return Ok((
                *scope,
                ExactSite {
                    at: paste,
                    written: at,
                    moved: Some(moved),
                    member_owner: None,
                    before_boundary: false,
                },
            ));
        }
        let anchor = view.anchor(enclosing);
        if view.in_remove(anchor) || view.is_moved(anchor) {
            return view
                .place_of(anchor)
                .zip(exact.placement(anchor))
                .map(|(scope, paste)| {
                    (
                        scope,
                        ExactSite {
                            at: paste,
                            written: at,
                            moved: Some(anchor),
                            member_owner: None,
                            before_boundary: false,
                        },
                    )
                })
                .ok_or(NsViewError::Unanswerable(anchor));
        }
        Ok((
            view.norm(NsRef::Real(view.ast.enclosing_namespace_by_ctx(enclosing))),
            ExactSite { at, written: at, moved: None, member_owner: None, before_boundary: false },
        ))
    }

    fn qualified(
        &self,
        ns: NsRef,
        name: DeclName,
        kind: LookupKind,
        limit: LookupLimit,
    ) -> ExactMatch {
        if self.split.is_none() {
            return self.view.qualified_exact(ns, name, kind, limit);
        }
        self.qualified_split(ns, name, kind, limit, None)
    }

    fn qualified_split(
        &self,
        ns: NsRef,
        name: DeclName,
        kind: LookupKind,
        limit: LookupLimit,
        trace: Option<&mut SplitLookupTrace>,
    ) -> ExactMatch {
        let edges = ExactEdges::for_lookup(self, kind, limit);
        let own = edges.own(ns, name);
        let classified = edges.classify(own);
        if !classified.is_empty() {
            if let Some(trace) = trace {
                trace.scope = Some(ns);
            }
            return classified;
        }
        let mut candidates = ExactCandidates::default();
        let trace = trace.map(RefCell::new);
        walk_closure(
            ns,
            ClosureOrder::DepthFirst,
            |n, out| {
                let mut slot = trace.as_ref().map(RefCell::borrow_mut);
                self.push_split_edges(
                    n,
                    limit,
                    out,
                    0,
                    slot.as_deref_mut().map(|trace| &mut **trace),
                );
            },
            |n, _| {
                let own = edges.own(n, name);
                let stopped = !own.is_empty();
                if let Some(trace) = &trace {
                    trace.borrow_mut().record_hit(n, &own);
                }
                candidates.extend(edges.nominated(own));
                stopped
            },
        );
        let matched = ExactEdges::for_lookup(self, kind.of_nominated(), limit).classify(candidates);
        if let Some(trace) = trace.map(RefCell::into_inner)
            && !matched.is_empty()
        {
            trace.scope = Some(ns);
        }
        matched
    }

    fn unqualified(
        &self,
        scope: NsRef,
        name: DeclName,
        kind: LookupKind,
        limit: LookupLimit,
    ) -> ExactMatch {
        self.unqualified_with_block_directives(scope, name, kind, limit, &[])
    }

    fn unqualified_with_block_directives(
        &self,
        scope: NsRef,
        name: DeclName,
        kind: LookupKind,
        limit: LookupLimit,
        block_nominees: &[NsRef],
    ) -> ExactMatch {
        if self.split.is_none() {
            return self.view.unqualified_exact(scope, name, kind, limit, block_nominees);
        }
        self.unqualified_split(scope, name, kind, limit, block_nominees, None)
    }

    fn unqualified_split(
        &self,
        scope: NsRef,
        name: DeclName,
        kind: LookupKind,
        limit: LookupLimit,
        block_nominees: &[NsRef],
        mut trace: Option<&mut SplitLookupTrace>,
    ) -> ExactMatch {
        let view = &self.view;
        let edges = ExactEdges::for_lookup(self, kind, limit);
        let mut scopes = Vec::new();
        let mut cur = Some(scope);
        while let Some(ns) = cur {
            scopes.push(ns);
            cur = self.parent(ns);
        }

        // [namespace.udir]/2: a nomination contributes at the nearest
        // common ancestor of the directive's scope and nominated namespace.
        // For a transitive nomination the initiating scope remains in effect.
        let mut nominated = vec![Vec::new(); scopes.len()];
        let mut seen = HashSet::new();
        for (index, &ns) in scopes.iter().enumerate() {
            let mut work = Vec::new();
            self.push_split_edges(ns, limit, &mut work, index, trace.as_deref_mut());
            if index == 0 {
                work.extend_from_slice(block_nominees);
            }
            work.reverse();
            while let Some(target) = work.pop() {
                if !seen.insert(target) {
                    continue;
                }
                let Some(ancestor) = scopes[index..].iter().position(|&s| self.encloses(s, target))
                else {
                    let original = self
                        .split
                        .as_ref()
                        .map_or_else(|| view.real_above(target), |split| split.original(target));
                    view.refuse(NsViewError::Unanswerable(original));
                    break;
                };
                nominated[index + ancestor].push(target);
                let start = work.len();
                self.push_split_edges(target, limit, &mut work, index, trace.as_deref_mut());
                work[start..].reverse();
            }
        }

        for (index, (ns, nominated)) in scopes.into_iter().zip(nominated).enumerate() {
            let mut entries = edges.own(ns, name);
            for target in nominated {
                let own = edges.own(target, name);
                if let Some(trace) = trace.as_deref_mut() {
                    trace.record_hit(target, &own);
                }
                entries.extend(own);
            }
            let matched = edges.classify(entries);
            if !matched.is_empty() {
                if let Some(trace) = trace {
                    trace.scope = Some(ns);
                    trace.winning_scope = index;
                }
                return matched;
            }
            if let Some(trace) = trace.as_deref_mut() {
                trace.hits.clear();
            }
        }
        ExactMatch { found: NsLookupResult::NotFound, new: Vec::new(), forwarded: Vec::new() }
    }

    fn parent(&self, ns: NsRef) -> Option<NsRef> {
        match &self.split {
            Some(split) => split.parent(self.view.ast, ns),
            None => self.view.parent(ns),
        }
    }

    fn encloses(&self, scope: NsRef, mut child: NsRef) -> bool {
        if self.split.is_none() {
            return self.view.encloses_in_view(scope, child);
        }
        while child != scope {
            let Some(parent) = self.parent(child) else { return false };
            child = parent;
        }
        true
    }

    fn push_split_edges(
        &self,
        ns: NsRef,
        limit: LookupLimit,
        out: &mut Vec<NsRef>,
        index: usize,
        mut trace: Option<&mut SplitLookupTrace>,
    ) {
        self.split.as_ref().expect("split lookup").edges(self, ns, limit, |edge| {
            out.push(edge.target);
            if let Some(trace) = trace.as_deref_mut() {
                trace.walked.push((index, ns, edge));
            }
        });
    }

    fn prove_no_local_shadow(
        &self,
        enclosing: DeclId,
        at: Loc,
        name: DeclName,
        kind: LookupKind,
    ) -> Result<LocalScopeOutcome, NsViewError> {
        self.prove_no_local_shadow_with_opts(
            enclosing,
            at,
            name,
            kind,
            false,
            BlockDirectiveMode::Forbid,
        )
    }

    fn prove_no_local_shadow_with_opts(
        &self,
        enclosing: DeclId,
        at: Loc,
        name: DeclName,
        kind: LookupKind,
        ignore_class_members: bool,
        block_directives: BlockDirectiveMode,
    ) -> Result<LocalScopeOutcome, NsViewError> {
        let view = &self.view;
        let ast = view.ast;
        // Walk both contexts: a friend has lexical class scope and namespace
        // membership, while an out-of-line member's class is its semantic scope.
        let mut injected: Option<(DeclId, DeclId)> = None;
        let mut active_directives: Vec<DeclId> = Vec::new();
        for lexical in [true, false] {
            let mut visited = HashSet::new();
            let mut chain = Vec::new();
            let mut cur = enclosing;
            for _ in 0..CHAIN_BOUND {
                if !visited.insert(cur) {
                    break;
                }
                match self.local_scope_check(
                    cur,
                    at,
                    name,
                    kind,
                    &chain,
                    !lexical,
                    ignore_class_members,
                    block_directives,
                    &mut active_directives,
                ) {
                    ScopeCheck::Clear => {}
                    ScopeCheck::Blocked => return Err(NsViewError::Unanswerable(cur)),
                    ScopeCheck::Injected(inj) => {
                        match injected {
                            None => injected = Some((cur, inj)),
                            Some((_, prev)) if ast.first(prev) == ast.first(inj) => {}
                            Some(_) => return Err(NsViewError::Unanswerable(cur)),
                        }
                        // Unqualified lookup stops at the class scope that
                        // found the injected-class-name ([basic.lookup.unqual]).
                        break;
                    }
                }
                chain.push(cur);
                if matches!(
                    ast.decls.get(cur).kind(),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                ) {
                    break;
                }
                let parent =
                    if lexical { ast.decls.lexical_ctx(cur) } else { ast.decls.get(cur).ctx() };
                let Some(parent) = parent else { return Err(NsViewError::Unanswerable(cur)) };
                cur = parent;
            }
        }
        if let Some((class_scope, inj)) = injected {
            return Ok(LocalScopeOutcome::InjectedClass(class_scope, inj));
        }
        let mut nominees = Vec::new();
        if !active_directives.is_empty() {
            let exact = view.exact.as_ref().ok_or(NsViewError::Unanswerable(enclosing))?;
            active_directives.sort_by(|&a, &b| {
                crate::decl_order::tu_cmp(exact.sm, ast.decls.get(a).loc(), ast.decls.get(b).loc())
                    .then_with(|| a.cmp(&b))
            });
            active_directives.dedup();
            for d in active_directives {
                let Some(target) = ast.using_target(d) else {
                    return Err(NsViewError::Unanswerable(d));
                };
                let d_loc = ast.decls.get(d).loc();
                let d_enclosing = ast.decls.lexical_ctx(d).unwrap_or(enclosing);
                let (d_scope, d_site) = self.edit_scope(d_loc, d_enclosing)?;
                let proj = if d_site.moved.is_some() || matches!(d_scope, NsRef::New(_)) {
                    if target == ast.tu {
                        NsRef::Real(ast.tu)
                    } else {
                        self.projected_namespace_target(target)?
                    }
                } else {
                    self.resolve_unmoved_block_directive(
                        d,
                        d_enclosing,
                        d_loc,
                        d_scope,
                        d_site,
                        target,
                        &nominees,
                    )?
                };
                if !nominees.contains(&proj) {
                    nominees.push(proj);
                }
            }
        }
        Ok(LocalScopeOutcome::Clear(nominees))
    }

    #[expect(clippy::too_many_arguments, reason = "exact-site resolution of one block directive")]
    fn resolve_unmoved_block_directive(
        &self,
        directive: DeclId,
        enclosing: DeclId,
        at: Loc,
        scope: NsRef,
        site: ExactSite,
        target: DeclId,
        prior_nominees: &[NsRef],
    ) -> Result<NsRef, NsViewError> {
        let view = &self.view;
        let ast = view.ast;
        let refuse = NsViewError::Unanswerable(directive);
        if let Some(split) = &self.split
            && let Some(retained_path) = split.retained_directive_path(directive)
        {
            let original = view.ns_primary(target);
            let resolved = self.resolve_split_nomination(scope, at, false, retained_path, true)?;
            return if resolved == Some(NsRef::Real(original)) {
                Ok(NsRef::Real(original))
            } else {
                Err(refuse)
            };
        }
        let Written::Known { names, global, .. } = view.directive_written(directive) else {
            return Err(refuse);
        };
        let path: Vec<Symbol> = names
            .iter()
            .rev()
            .copied()
            .map(DeclName::as_ident)
            .collect::<Option<_>>()
            .ok_or(refuse)?;
        if path.is_empty() {
            return Err(refuse);
        }
        let limit = LookupLimit::Site(site);
        let mut cur = global.then_some(NsRef::Real(ast.tu));
        for (i, &part_sym) in path.iter().enumerate() {
            let part = DeclName::ident(part_sym);
            let step_kind =
                if i + 1 == path.len() { LookupKind::Namespace } else { LookupKind::Nested };
            let found = if let Some(ns) = cur {
                self.qualified(ns, part, step_kind, limit)
            } else {
                match self.prove_no_local_shadow_with_opts(
                    enclosing,
                    at,
                    part,
                    step_kind,
                    false,
                    BlockDirectiveMode::Ignore,
                )? {
                    LocalScopeOutcome::Clear(_) => {}
                    LocalScopeOutcome::InjectedClass(_, _) => return Err(refuse),
                }
                self.unqualified_with_block_directives(
                    scope,
                    part,
                    step_kind,
                    limit,
                    prior_nominees,
                )
            };
            let matched = view.finish(found)?;
            cur = self.qualifier_scope(matched)?;
            if cur.is_none() {
                return Err(refuse);
            }
        }
        cur.ok_or(refuse)
    }

    #[expect(clippy::too_many_arguments, reason = "local scope shadow check with lookup context")]
    fn local_scope_check(
        &self,
        scope: DeclId,
        at: Loc,
        name: DeclName,
        kind: LookupKind,
        chain: &[DeclId],
        is_semantic: bool,
        ignore_class_members: bool,
        block_directives: BlockDirectiveMode,
        active_directives: &mut Vec<DeclId>,
    ) -> ScopeCheck {
        let view = &self.view;
        let ast = view.ast;
        let accept = |d| ast.accept_lookup(ast.strip_shadow(d), kind, ast.lang_c);
        let decl = ast.decls.get(scope);
        let template = ast.described_template(scope).unwrap_or(scope);
        if let Some(info) = ast.template_info(template)
            && ast
                .lists
                .iter::<DeclId>(ast.templates.param_list(info.params).params)
                .any(|d| ast.decls.get(d).name() == name && accept(d))
        {
            return ScopeCheck::Blocked;
        }
        if let Some(record) = ast.decls.record(scope) {
            if ignore_class_members {
                return ScopeCheck::Clear;
            }
            let capture = record.lambda.is_some_and(|lambda| {
                ast.exprs
                    .lambdas
                    .get(lambda)
                    .captures
                    .iter()
                    .filter_map(|c| c.var)
                    .any(|d| ast.decls.get(d).name() == name && accept(d))
            });
            if capture {
                return ScopeCheck::Blocked;
            }
            let Some(exact) = view.exact.as_ref() else { return ScopeCheck::Blocked };
            let class = ast.definition(scope).unwrap_or(scope);
            // Before a class's opening `{` (for example, in its base-clause),
            // its own body members and bases are not in scope yet; only its
            // class-name is in scope ([basic.scope.pdecl]/1,
            // [class.derived.general]/2).
            if before_class_body(ast, exact.sm, class, at) {
                return if decl.name() == name
                    && !matches!(kind, LookupKind::All | LookupKind::Namespace)
                    && (!ast.lang_c || matches!(kind, LookupKind::Tag | LookupKind::Elaborated))
                {
                    ScopeCheck::Blocked
                } else {
                    ScopeCheck::Clear
                };
            }
            let Some(def) = ast.definition(scope) else { return ScopeCheck::Blocked };
            if ast.decls.get(def).has(DeclFlags::INVALID)
                || !ast.decls.record(def).is_some_and(|r| r.defn.contains(DefinitionBits::COMPLETE))
            {
                return ScopeCheck::Blocked;
            }
            // Reuse the unified `[class.member.lookup]` walk over `def` and
            // its bases. Member lookup is keyed by class `DeclId`, independent
            // of which namespace any base moves to in a split or rename.
            let vis = &exact.module_visibility;
            let res = ast.lookup_in_class_core(
                def,
                name,
                kind,
                ClassLookupOptions {
                    is_c: ast.lang_c,
                    injected_all: false,
                    require_complete_bases: true,
                },
                &mut |raw| ast.module_visible_redecl(raw, vis),
                &mut |_| false,
            );
            if res.unknown_base || res.cut || res.ambiguity.is_some() {
                return ScopeCheck::Blocked;
            }
            if res.decls.is_empty() {
                return ScopeCheck::Clear;
            }
            if res.all_injected
                && res.decls.len() == 1
                && let Some(&inj) = res.decls.first()
                && in_class_scope_at(ast, exact.sm, def, at, chain, is_semantic)
                && ast.described_template(inj).is_none()
                && ast.spec_info(inj).is_none()
                && !ast.decls.get(inj).has(DeclFlags::DEPENDENT_CTX)
                && res.paths.iter().any(|p| is_injected_path_accessible(ast, def, p))
            {
                return ScopeCheck::Injected(inj);
            }
            return ScopeCheck::Blocked;
        }
        if !decl.kind().is_function()
            && !matches!(decl.kind(), DeclKind::RequiresExprBody | DeclKind::ConstevalBlock)
        {
            return ScopeCheck::Clear;
        }
        let locals = &self.source_index().locals;
        let Some(exact) = view.exact.as_ref() else { return ScopeCheck::Blocked };
        let Some(scope_locals) = locals.get(&scope) else { return ScopeCheck::Clear };
        check_function_locals(
            ast,
            exact,
            (scope, scope_locals, at, name, kind),
            block_directives,
            active_directives,
        )
    }

    fn injected_class_available(&self, inj: DeclId, limit: LookupLimit) -> bool {
        let view = &self.view;
        let ast = view.ast;
        if view.check_decl(inj).is_err() {
            return false;
        }
        if ast.module_visible_redecl(inj, self.module_visibility()).is_none() {
            return false;
        }
        if self.split.is_some() {
            return self.projected_owner(inj).is_ok();
        }
        let anchor = view.anchor(inj);
        if view.in_remove(anchor) && !view.is_moved(anchor) {
            return false;
        }
        if view.is_moved(anchor) {
            let Some(exact) = view.exact.as_ref() else {
                return false;
            };
            let Some(paste) = exact.placement(anchor) else {
                return false;
            };
            if let LookupLimit::Site(site) = limit
                && site.moved != Some(anchor)
                && !is_before_in_tu(exact.sm, paste, site.at)
            {
                return false;
            }
        }
        true
    }

    fn module_visibility(&self) -> &ModuleVisibility {
        &self
            .view
            .exact
            .as_ref()
            .expect("NamespaceLookupAt always has exact positions")
            .module_visibility
    }

    fn source_index(&self) -> &SourceIndex {
        self.view
            .exact
            .as_ref()
            .expect("NamespaceLookupAt always has exact positions")
            .source_index(self.view.ast)
    }
}

impl std::fmt::Debug for NamespaceLookupAt<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NamespaceLookupAt")
            .field("counterfactual", self.view.cf)
            .finish_non_exhaustive()
    }
}

struct ExactEdges<'q, 'a, 'c> {
    view: &'q View<'a, 'c>,
    split: Option<&'q NamespaceLookupAt<'a, 'c>>,
    kind: LookupKind,
    limit: LookupLimit,
}

impl<'q, 'a, 'c> ExactEdges<'q, 'a, 'c> {
    fn for_lookup(
        lookup: &'q NamespaceLookupAt<'a, 'c>,
        kind: LookupKind,
        limit: LookupLimit,
    ) -> Self {
        Self { view: &lookup.view, split: lookup.split.is_some().then_some(lookup), kind, limit }
    }

    fn for_view(view: &'q View<'a, 'c>, kind: LookupKind, limit: LookupLimit) -> Self {
        Self { view, split: None, kind, limit }
    }

    fn exact(&self) -> &'q ExactPositions<'a> {
        self.view.exact.as_ref().expect("ExactEdges requires exact positions")
    }

    fn own(&self, ns: NsRef, name: DeclName) -> ExactCandidates {
        self.own_with_inline(ns, name, true)
    }

    fn own_direct(&self, ns: NsRef, name: DeclName) -> ExactCandidates {
        self.own_with_inline(ns, name, false)
    }

    fn own_with_inline(&self, ns: NsRef, name: DeclName, inline: bool) -> ExactCandidates {
        let mut candidates = if let Some(lookup) = self.split
            && let Some(split) = &lookup.split
        {
            split.own(lookup, ns, name, self.kind, self.limit, inline)
        } else {
            self.view_own(ns, name, inline)
        };
        if matches!(self.kind, LookupKind::Ordinary | LookupKind::All)
            && let Some(overlay) = self.view.synthetic_overlay()
            && overlay.first_named(name).is_some()
        {
            self.inject_forwarders(overlay, ns, name, inline, &mut candidates);
        }
        candidates
    }

    fn view_own(&self, ns: NsRef, name: DeclName, inline: bool) -> ExactCandidates {
        let view = self.view;
        if let Err(d) = view.tag_name_stable(name) {
            view.refuse(NsViewError::Unanswerable(d));
            return ExactCandidates::default();
        }
        let ast = view.ast;
        let vis = &self.exact().module_visibility;
        let norm_ns = view.norm(ns);
        let mut entries = ExactCandidates::default();
        view.own_set(
            ns,
            name,
            Some(self.limit),
            &|entry| match entry {
                NsRef::Real(d) => ast.accept_lookup(d, self.kind, ast.lang_c),
                NsRef::New(_) => matches!(
                    self.kind,
                    LookupKind::Namespace
                        | LookupKind::Nested
                        | LookupKind::All
                        | LookupKind::Ordinary
                ),
            },
            Friends::Attached,
            &mut |entry, held| {
                if !inline {
                    match held {
                        NsHeld::Inline { .. } => return,
                        NsHeld::UsingDecl(u) if view.norm(u.at) != norm_ns => return,
                        NsHeld::Own | NsHeld::UsingDecl(_) => {}
                    }
                }
                let NsRef::Real(decl) = entry else {
                    entries.new.push(entry);
                    return;
                };
                let raw = match held {
                    NsHeld::UsingDecl(u) => {
                        let Some(shadow) = u.shadow else {
                            view.refuse(NsViewError::Unanswerable(u.using_decl.unwrap_or(decl)));
                            return;
                        };
                        if u.set == NsUsingSet::NotRecomputed {
                            view.refuse(NsViewError::Unanswerable(shadow));
                            return;
                        }
                        shadow
                    }
                    _ => decl,
                };
                if let Some(raw) = view.raw_before(raw, self.limit, vis) {
                    entries.raw.push(raw);
                }
            },
        );
        self.check_prior_shadows(ns, name, &entries.raw, inline);
        entries
    }

    fn inject_forwarders(
        &self,
        overlay: &SyntheticOverlay,
        ns: NsRef,
        name: DeclName,
        inline: bool,
        candidates: &mut ExactCandidates,
    ) {
        let view = self.view;
        let exact = self.exact();
        let ns = if self.split.is_some() { ns } else { view.norm(ns) };
        let inline_holders = if inline {
            self.split
                .and_then(|lookup| lookup.split.as_ref())
                .map_or_else(|| view.inline_set(ns), |split| split.inline_set(view.ast, ns))
        } else {
            Vec::new()
        };
        for holder in std::iter::once(ns).chain(inline_holders) {
            for index in overlay.named(holder, name) {
                let item = overlay.get(index).expect("indexed forwarder");
                match item.visible(self.limit, exact.sm) {
                    None => view.refuse(NsViewError::Forwarder(index)),
                    Some(false) => {}
                    Some(true) => {
                        for &brought in &item.brought {
                            if let Some(decl) =
                                view.raw_before(brought, self.limit, &exact.module_visibility)
                            {
                                candidates.via.push(Forwarded { decl, forwarder: index });
                            } else {
                                view.refuse(NsViewError::Forwarder(index));
                            }
                        }
                    }
                }
            }
        }
    }

    fn classify(&self, mut candidates: ExactCandidates) -> ExactMatch {
        let view = self.view;
        let ast = view.ast;
        let vis = &self.exact().module_visibility;
        candidates.new.sort_unstable();
        candidates.new.dedup();
        self.canonicalize_forwarded(&mut candidates);
        let via_decl: HashMap<_, _> = candidates.via.iter().map(|via| (via.decl, *via)).collect();
        let overlay = view.synthetic_overlay();
        let scope = |d| {
            if let Some(via) = via_decl.get(&d) {
                return overlay
                    .and_then(|overlay| overlay.get(via.forwarder))
                    .map(|item| item.scope);
            }
            if let Some(lookup) = self.split
                && let Some(split) = &lookup.split
            {
                // Declarations on different sides can share their original
                // namespace. Only the projected scope determines tag hiding.
                return match split.decl_scope(ast, self.exact().sm, d) {
                    Ok(scope) => Some(split.canonical(scope)),
                    Err(error) => {
                        view.refuse(error);
                        None
                    }
                };
            }
            scope_for_hiding(ast, d).map(|d| {
                let ns = NsRef::Real(d);
                if view.rename_layout.is_some() { view.norm(ns) } else { ns }
            })
        };
        let filtered = ast.filter_lookup_with_scope(
            candidates.raw.into_iter().chain(candidates.via.iter().map(|via| via.decl)),
            self.kind,
            &mut |d| ast.accept_lookup(d, self.kind, ast.lang_c),
            &mut |d| ast.module_visible_redecl(d, vis),
            scope,
        );
        let found = ast.classify_ns_lookup_with_scope(&filtered, self.kind, scope);
        let forwarded = found
            .entries()
            .iter()
            .filter_map(|entry| via_decl.get(&entry.found).copied())
            .collect();
        ExactMatch { found, new: candidates.new, forwarded }
    }

    /// The candidates `own` of one namespace that a qualifying namespace
    /// nominates, as they join the others' ([`LookupKind::of_nominated`]).
    fn nominated(&self, mut own: ExactCandidates) -> ExactCandidates {
        if self.kind != LookupKind::Elaborated || own.raw.len() + own.via.len() < 2 {
            return own;
        }
        let ast = self.view.ast;
        let entity = |d| ast.first(ast.strip_shadow(d));
        let kept: HashSet<DeclId> = ast
            .filter_lookup(
                own.raw.iter().copied().chain(own.via.iter().map(|via| via.decl)),
                self.kind,
                &mut |d| ast.accept_lookup(d, self.kind, ast.lang_c),
                &mut |d| ast.module_visible_redecl(d, &self.exact().module_visibility),
            )
            .decls
            .into_iter()
            .map(entity)
            .collect();
        own.raw.retain(|&d| kept.contains(&entity(d)));
        own.via.retain(|via| kept.contains(&entity(via.decl)));
        own
    }

    fn canonicalize_forwarded(&self, candidates: &mut ExactCandidates) {
        if candidates.via.is_empty() {
            return;
        }
        let ast = self.view.ast;
        let entity = |d| ast.first(ast.strip_shadow(d));
        let vis = &self.exact().module_visibility;
        let visible_direct = || {
            candidates.raw.iter().copied().filter_map(|raw| {
                if ast.decls.hidden_shadow(raw).is_some() {
                    return None;
                }
                ast.module_visible_redecl(raw, vis)
                    .filter(|&d| ast.accept_lookup(ast.strip_shadow(d), self.kind, ast.lang_c))
            })
        };
        let has_tag =
            visible_direct().any(|d| is_tag_kind(ast.decls.get(ast.strip_shadow(d)).kind()));
        let direct: HashSet<_> = visible_direct().map(entity).collect();
        let mut via_scopes = HashMap::new();
        let overlay = self.view.synthetic_overlay().expect("forwarded candidates have an overlay");
        candidates.via.sort_by_key(|via| via.forwarder);
        candidates.via.retain(|via| {
            let entity = entity(via.decl);
            if direct.contains(&entity) {
                if has_tag {
                    self.view.refuse(NsViewError::Forwarder(via.forwarder));
                }
                return false;
            }
            let scope = overlay.get(via.forwarder).expect("indexed forwarder").scope;
            match via_scopes.entry(entity) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(scope);
                    true
                }
                std::collections::hash_map::Entry::Occupied(entry) => {
                    if has_tag && *entry.get() != scope {
                        self.view.refuse(NsViewError::Forwarder(via.forwarder));
                    }
                    false
                }
            }
        });
    }

    fn check_prior_shadows(&self, ns: NsRef, name: DeclName, entries: &[DeclId], inline: bool) {
        let view = self.view;
        let ast = view.ast;
        // The finished table can replace an earlier using-shadow when a
        // later using-declaration or ordinary declaration names the same
        // entity. A name absent after timing that final table is therefore
        // insufficient evidence when an older shadow is still visible.
        let shadows = &self.exact().source_index(ast).shadows;
        let inline_holders = if inline { view.inline_set(ns) } else { Vec::new() };
        for d in std::iter::once(ns)
            .chain(inline_holders)
            .flat_map(|holder| view.physical_namespaces(holder))
        {
            let Some(shadows) = shadows.get(&(d, name)) else { continue };
            for &shadow in shadows {
                let entity = ast.strip_shadow(shadow);
                if !view.removed(shadow)
                    && ast.accept_lookup(entity, self.kind, ast.lang_c)
                    && view.before_limit(shadow, self.limit)
                    && !entries
                        .iter()
                        .any(|&raw| ast.first(ast.strip_shadow(raw)) == ast.first(entity))
                {
                    view.refuse(NsViewError::Unanswerable(shadow));
                    return;
                }
            }
        }
    }
}

fn outermost_record(ast: &Ast, mut d: DeclId) -> DeclId {
    for _ in 0..CHAIN_BOUND {
        let Some(parent) = ast.decls.get(d).ctx().filter(|&c| ast.decls.record(c).is_some()) else {
            break;
        };
        d = parent;
    }
    ast.first(d)
}

impl LookupEdgeProvider for ExactEdges<'_, '_, '_> {
    fn local_ordinary(&self, ctx: DeclId, name: DeclName) -> impl Iterator<Item = DeclId> + '_ {
        self.own(NsRef::Real(ctx), name).raw.into_iter()
    }

    fn using_directives(&self, ctx: DeclId) -> impl DoubleEndedIterator<Item = DeclId> + '_ {
        let view = self.view;
        let mut entries = Vec::new();
        view.edges(NsRef::Real(ctx), Some(self.limit), &mut |target, _| {
            if let NsRef::Real(d) = target {
                entries.push(d);
            } else {
                view.refuse(NsViewError::Unanswerable(view.real_above(target)));
            }
        });
        entries.into_iter()
    }

    fn has_no_using_directives(&self) -> bool {
        self.view.ast.lookup.has_no_using_directives() && self.view.cf.add.is_empty()
    }
}

impl View<'_, '_> {
    fn synthetic_overlay(&self) -> Option<&SyntheticOverlay> {
        self.exact.as_ref()?.synthetic.as_deref()
    }

    pub(super) fn has_synthetic_usings(&self) -> bool {
        self.synthetic_overlay().is_some()
    }

    pub(super) fn has_synthetic_named(&self, name: DeclName) -> bool {
        self.synthetic_overlay().is_some_and(|overlay| overlay.first_named(name).is_some())
    }

    pub(super) fn check_forwarder_order(
        &self,
        ns: NsRef,
        name: DeclName,
        limit: Option<DeclId>,
    ) -> Result<(), NsViewError> {
        if !self.has_synthetic_named(name) {
            return Ok(());
        }
        let bound = limit.map_or(LookupLimit::BeforeDeclIndex(u32::MAX), LookupLimit::Decl);
        self.qualified_exact(ns, name, LookupKind::All, bound);
        self.finish(())
    }

    /// A generated namespace is one opening when every declaration it
    /// receives, directly or under another generated namespace, is pasted
    /// at the same known point in its nearest existing ancestor.
    pub(super) fn new_ns_position(&self, ns: NsRef) -> Option<Loc> {
        let exact = self.exact.as_ref()?;
        if let Some(cached) = exact.openings.borrow().get(&ns).copied() {
            return cached;
        }
        let position = self.generated_opening_at(ns, exact);
        exact.openings.borrow_mut().insert(ns, position);
        position
    }

    fn generated_opening_at(&self, ns: NsRef, exact: &ExactPositions<'_>) -> Option<Loc> {
        let mut position = None;
        for &(target, decl) in self.cf.add {
            if self.encloses_in_view(ns, self.norm(target)) {
                let paste = exact.placement(decl)?;
                if position.is_some_and(|earlier| earlier != paste) {
                    return None;
                }
                position = Some(paste);
            }
        }
        position
    }

    pub(super) fn new_ns_before(&self, ns: NsRef, limit: Option<LookupLimit>) -> bool {
        let Some(LookupLimit::Site(site)) = limit else { return true };
        let (Some(exact), Some(paste)) = (self.exact.as_ref(), self.new_ns_position(ns)) else {
            self.refuse(NsViewError::Unanswerable(self.real_above(ns)));
            return false;
        };
        if paste != site.at {
            return is_before_in_tu(exact.sm, paste, site.at);
        }
        if site.moved.is_none_or(|owner| {
            self.place_of(owner).is_some_and(|dest| self.encloses_in_view(ns, dest))
        }) {
            return true;
        }
        self.refuse(NsViewError::Unanswerable(self.real_above(ns)));
        false
    }

    pub(super) fn before_limit(&self, d: DeclId, limit: LookupLimit) -> bool {
        match limit {
            LookupLimit::Decl(l) => self.precedes(d, l),
            LookupLimit::BeforeDeclIndex(max_idx) => {
                if !self.cf.rehome_ns.is_empty() && !self.rehomed_around(d).is_empty() {
                    self.refuse(NsViewError::Unanswerable(d));
                    return false;
                }
                d.index() <= max_idx
            }
            LookupLimit::Site(site) => {
                if !self.rehomed_around(d).is_empty() {
                    self.refuse(NsViewError::Unanswerable(d));
                    return false;
                }
                self.before_site(d, site.at)
            }
            LookupLimit::EndOfTu => true,
        }
    }

    fn before_site(&self, d: DeclId, at: Loc) -> bool {
        let Some(exact) = self.exact.as_ref() else { return false };
        let mut order = exact.source_order_at(at);
        if let Some(&before) = order.before.get(&d) {
            return before;
        }
        let ast = self.ast;
        let written = self.using_of(d).unwrap_or(d);
        let row = ast.decls.get(written);
        // These declarations only start contributing after their target or
        // defining type has been read. In particular, a using-directive
        // cannot make its own operand visible.
        let at_end = !row.has(DeclFlags::IMPLICIT)
            && matches!(
                row.kind(),
                DeclKind::UsingDirective
                    | DeclKind::Using
                    | DeclKind::UsingEnum
                    | DeclKind::NamespaceAlias
                    | DeclKind::TypeAlias
                    | DeclKind::TypeAliasTemplate
            );
        let loc = if at_end {
            ast.decl_extent(written).map_or(Loc::INVALID, |e| e.full.hi)
        } else {
            row.loc()
        };
        // Imported declaration source locations do not establish the point
        // where this TU gained visibility of that module.
        if !self.known_site_source(exact, d, loc) {
            self.refuse(NsViewError::Unanswerable(d));
            return false;
        }
        let before = (at_end && loc == exact.sm.expansion_loc(at))
            || order.position.as_ref().is_some_and(|at| {
                ExactTuPosition::new(exact.sm, loc).is_some_and(|position| position < *at)
            });
        order.before.insert(d, before);
        before
    }

    fn known_site_source(&self, exact: &ExactPositions<'_>, d: DeclId, loc: Loc) -> bool {
        loc.is_valid()
            && exact.sm.entry_bounds(loc).is_some()
            && self.ast.modules.owner(d).unit == 0
    }

    /// Index the source positions of namespace reopenings once per view.
    /// Each lookup still checks its own site against those positions.
    /// If a reopening lacks source evidence, keep the exact scan, whose
    /// refusal depends on whether it encounters an earlier eligible opening
    /// first. With active module visibility the two callers may also
    /// consider different sets of reopenings.
    #[expect(clippy::option_option, reason = "distinguish a missing index from no earlier opening")]
    pub(super) fn namespace_opening_before(
        &self,
        d: DeclId,
        limit: LookupLimit,
    ) -> Option<Option<DeclId>> {
        let LookupLimit::Site(site) = limit else { return None };
        let exact = self.exact.as_ref()?;
        let ast = self.ast;
        if !self.cf.is_empty()
            || exact.module_visibility.is_active()
            || ast.decls.get(d).kind() != DeclKind::Namespace
            || ast.prev(ast.latest(d)).is_none()
        {
            return None;
        }
        let mut cache = exact.namespace_openings.borrow_mut();
        let openings =
            cache.entry(d).or_insert_with(|| self.index_namespace_openings(exact, d)).as_ref()?;
        let order = exact.source_order_at(site.at);
        let found = order.position.as_ref().and_then(|at| {
            let end = openings.0.partition_point(|(position, _)| position < at);
            end.checked_sub(1).map(|last| openings.0[last].1)
        });
        Some(found)
    }

    fn index_namespace_openings(
        &self,
        exact: &ExactPositions<'_>,
        d: DeclId,
    ) -> Option<NamespaceOpenings> {
        let ast = self.ast;
        let home = semantic_namespace(ast, d);
        let mut openings = Vec::new();
        for (index, raw) in ast.redecls_of(d).enumerate() {
            if !self.ordinary_in(raw, home) {
                continue;
            }
            // A namespace starts contributing at its own declaration
            // location, including a macro-delivered opening.
            let loc = ast.decls.get(raw).loc();
            if !self.known_site_source(exact, raw, loc) {
                return None;
            }
            let position = ExactTuPosition::new(exact.sm, loc)?;
            openings.push((position, index, raw));
        }
        openings.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let mut best = (usize::MAX, d);
        let entries = openings
            .into_iter()
            .map(|(position, index, raw)| {
                if index < best.0 {
                    best = (index, raw);
                }
                (position, best.1)
            })
            .collect();
        Some(NamespaceOpenings(entries))
    }

    pub(super) fn added_before(&self, d: DeclId, limit: Option<LookupLimit>) -> bool {
        if matches!(limit, Some(LookupLimit::EndOfTu)) || (limit.is_none() && !self.unplaced.get())
        {
            return true;
        }
        if let Some(exact) = self.exact.as_ref()
            && let Some(LookupLimit::Site(site)) = limit
            && let Some(paste) = exact.placement(d)
        {
            if paste != site.at {
                return is_before_in_tu(exact.sm, paste, site.at);
            }
            match site.moved {
                // A paste at the first byte of a kept token puts the
                // added text before that token.
                None => return true,
                // An occurrence in this same paste has a known order
                // relative to its own declaration.
                Some(anchor) if d == anchor => return self.before_site(d, site.written),
                Some(_) => {}
            }
        }
        self.refuse(NsViewError::Unanswerable(d));
        false
    }

    pub(super) fn rehome_before(&self, d: DeclId, limit: Option<LookupLimit>) -> bool {
        if matches!(limit, Some(LookupLimit::Site(_))) && !self.rehomed_around(d).is_empty() {
            self.refuse(NsViewError::Unanswerable(d));
            return false;
        }
        true
    }

    fn raw_before(&self, d: DeclId, limit: LookupLimit, vis: &ModuleVisibility) -> Option<DeclId> {
        let ast = self.ast;
        let accepted = |raw| ast.module_visible_redecl(raw, vis) == Some(raw);
        if self.rename_layout.is_some() && ast.decls.get(d).kind() == DeclKind::Namespace {
            // The merged set already proved that at least one opening
            // preceded the site. Its identity can be an original namespace
            // whose own first opening was later in the unit.
            return accepted(d).then_some(d);
        }
        if self.exact.as_ref().is_some_and(|exact| exact.added.contains_key(&d)) {
            return accepted(d).then_some(d);
        }
        if let Some(opening) = self.namespace_opening_before(d, limit) {
            return opening;
        }
        let home = semantic_namespace(ast, d);
        ast.redecls_of(d).find(|&raw| {
            accepted(raw) && self.ordinary_in(raw, home) && self.before_limit(raw, limit)
        })
    }

    /// Earliest exact source location of any cut or paste in this view,
    /// when every edit in the view has a known file-text position.
    pub(super) fn exact_edit_front(&self) -> Option<Loc> {
        let exact = self.exact.as_ref()?;
        *exact.front.get_or_init(|| {
            if !self.cf.rehome_ns.is_empty() || !self.cf.rename_ns.is_empty() {
                return None;
            }
            for i in 0..self.cf.new_ns.len() {
                self.new_ns_position(NsRef::New(i as u32))?;
            }
            let mut earliest: Option<Loc> = None;
            let mut record = |loc: Loc| -> Option<()> {
                if !loc.is_file() || exact.sm.entry_bounds(loc).is_none() {
                    return None;
                }
                if earliest.is_none_or(|cur| is_before_in_tu(exact.sm, loc, cur)) {
                    earliest = Some(loc);
                }
                Some(())
            };
            for &(_, added) in self.cf.add {
                record(exact.placement(added)?)?;
            }
            for &(_, removed) in self.cf.remove {
                let text = self.using_of(removed).unwrap_or(removed);
                let extent = self.ast.decl_extent(text)?;
                record(extent.full.lo)?;
            }
            if let Some(overlay) = self.synthetic_overlay() {
                for at in overlay.positions() {
                    record(at)?;
                }
            }
            earliest
        })
    }

    /// True when kept declaration `d` (and its enclosing namespace-member
    /// anchor) ends before every exact edit in this view.
    pub(super) fn before_exact_front(&self, d: DeclId) -> bool {
        let Some(exact) = self.exact.as_ref() else { return false };
        let Some(front) = self.exact_edit_front() else { return false };
        let ast = self.ast;
        if ast.modules.owner(d).unit != 0 || self.in_remove(d) {
            return false;
        }
        let anchor = self.anchor(d);
        if self.in_remove(anchor) {
            return false;
        }
        let Some(ext) = ast.decl_extent(anchor).or_else(|| {
            ast.template_info(anchor)
                .and_then(|info| info.pattern)
                .and_then(|pat| ast.decl_extent(pat))
        }) else {
            return false;
        };
        let end = ext.full.hi;
        end.is_file()
            && exact.sm.entry_bounds(end).is_some()
            && (end == front || is_before_in_tu(exact.sm, end, front))
    }

    /// True when the written namespace or alias path `comps` (terminal first,
    /// as recorded by [`View::entry_written`]) resolves to the exact same
    /// declarations in the original unit at exact placement `paste` inside
    /// `dest`.
    pub(super) fn written_same_at(
        &self,
        comps: &[DeclId],
        global: bool,
        dest: DeclId,
        paste: Loc,
    ) -> bool {
        let ast = self.ast;
        let Some(exact) = self.exact.as_ref() else { return false };
        if comps.is_empty() {
            return global;
        }
        if !paste.is_file() || exact.sm.offset_of(paste).is_none() {
            return false;
        }
        if !global && self.has_redirected_ancestor(dest) {
            return false;
        }
        let Ok(plain) = NamespaceLookupAt::new(ast, exact.sm, &NsCounterfactual::NONE) else {
            return false;
        };
        let site = ExactSite {
            at: paste,
            written: paste,
            moved: None,
            member_owner: None,
            before_boundary: false,
        };
        let limit = LookupLimit::Site(site);
        let scope = NsRef::Real(self.ns_primary(dest));
        let mut current = global.then_some(NsRef::Real(ast.tu));
        for &c in comps.iter().rev() {
            let name = ast.decls.get(c).name();
            let matched = match current {
                Some(ns) => plain.qualified(ns, name, LookupKind::Nested, limit),
                None => plain.unqualified(scope, name, LookupKind::Nested, limit),
            };
            let Ok(matched) = plain.view.finish(matched) else { return false };
            if !matched.new.is_empty() {
                return false;
            }
            let NsLookupResult::Found(entries) = matched.found else { return false };
            if entries.is_empty() {
                return false;
            }
            let kind = ast.decls.get(c).kind();
            let same = entries.iter().all(|e| {
                ast.decls.get(e.found).kind() == kind
                    && match kind {
                        DeclKind::Namespace => self.ns_primary(e.decl) == self.ns_primary(c),
                        _ => ast.first(e.found) == ast.first(c),
                    }
            });
            if !same {
                return false;
            }
            current = Some(NsRef::Real(self.ns_primary(ast.resolve_alias(c))));
        }
        true
    }

    fn qualified_exact(
        &self,
        ns: NsRef,
        name: DeclName,
        kind: LookupKind,
        limit: LookupLimit,
    ) -> ExactMatch {
        let edges = ExactEdges::for_view(self, kind, limit);
        if let NsRef::Real(d) = ns
            && !self.cf.new_ns.iter().any(|n| DeclName::ident(n.name) == name)
            && self.rename_layout.is_none()
            && !(matches!(kind, LookupKind::Ordinary | LookupKind::All)
                && self.has_synthetic_named(name))
        {
            return ExactMatch {
                found: self.ast.lookup_ns_qualified_with_edges(&edges, d, name, kind),
                new: Vec::new(),
                forwarded: Vec::new(),
            };
        }
        // The ordinary AST edge provider is keyed by DeclIds. When a
        // synthetic namespace is visible, use the same [namespace.qual]/2
        // closure and stopping rule with the view's NsRef keys.
        let own = edges.own(ns, name);
        let classified = edges.classify(own);
        if !classified.is_empty() {
            return classified;
        }
        let mut candidates = ExactCandidates::default();
        walk_closure(
            ns,
            ClosureOrder::DepthFirst,
            |n, out| self.edges(n, Some(limit), &mut |target, _| out.push(target)),
            |n, _| {
                let own = edges.own(n, name);
                let stopped = !own.is_empty();
                candidates.extend(edges.nominated(own));
                stopped
            },
        );
        ExactEdges::for_view(self, kind.of_nominated(), limit).classify(candidates)
    }

    fn unqualified_exact(
        &self,
        scope: NsRef,
        name: DeclName,
        kind: LookupKind,
        limit: LookupLimit,
        block_nominees: &[NsRef],
    ) -> ExactMatch {
        let edges = ExactEdges::for_view(self, kind, limit);
        let mut scopes = Vec::new();
        let mut cur = Some(scope);
        while let Some(ns) = cur {
            scopes.push(ns);
            cur = self.parent(ns);
        }

        // [namespace.udir]/2: a nomination contributes at the nearest
        // common ancestor of the directive's scope and nominated namespace.
        // For a transitive nomination the initiating scope remains in effect.
        let mut nominated = vec![Vec::new(); scopes.len()];
        let mut seen = HashSet::new();
        for (index, &ns) in scopes.iter().enumerate() {
            let mut work = Vec::new();
            self.edges(ns, Some(limit), &mut |target, _| work.push(target));
            if index == 0 {
                work.extend_from_slice(block_nominees);
            }
            work.reverse();
            while let Some(target) = work.pop() {
                if !seen.insert(target) {
                    continue;
                }
                let Some(ancestor) =
                    scopes[index..].iter().position(|&s| self.encloses_in_view(s, target))
                else {
                    self.refuse(NsViewError::Unanswerable(self.real_above(target)));
                    break;
                };
                nominated[index + ancestor].push(target);
                let start = work.len();
                self.edges(target, Some(limit), &mut |t, _| work.push(t));
                work[start..].reverse();
            }
        }

        for (ns, nominated) in scopes.into_iter().zip(nominated) {
            let mut entries = edges.own(ns, name);
            for target in nominated {
                entries.extend(edges.own(target, name));
            }
            let matched = edges.classify(entries);
            if !matched.is_empty() {
                return matched;
            }
        }
        ExactMatch { found: NsLookupResult::NotFound, new: Vec::new(), forwarded: Vec::new() }
    }

    /// True while `written_verified_exact` is actively verifying `(d, added_dest)`
    /// higher on the call stack (cycle guard so transient sentinel results are
    /// never persisted into `written_cache`).
    pub(super) fn is_verifying_written(&self, d: DeclId, added_dest: Option<NsRef>) -> bool {
        self.exact
            .as_ref()
            .is_some_and(|exact| exact.verifying_written.borrow().contains(&(d, added_dest)))
    }

    /// Under an exact-site counterfactual view (`NamespaceLookupAt`, no
    /// in-place rename), verifies whether the written namespace path of
    /// `UsingDirective`, `NamespaceAlias`, or `Using` declaration `d` still
    /// unambiguously denotes its original target namespace at its exact point
    /// of declaration (or paste site when `added_dest` is `Some`) per
    /// `[namespace.udir]`/`[basic.lookup.unqual]`/`[basic.lookup.qual]`.
    /// Returns `None` when exact verification does not apply (no exact-site
    /// view `self.exact.is_none()`, in-place rename, or non-namespace
    /// qualifier), so callers fall back to the coarse name-touch check. Under
    /// an exact-site view, an unplaced added declaration makes
    /// `exact_written_site` return `None` and this method returns
    /// `Some(false)` (a fail-closed refusal matching `spec/ast.md` §4.3.1).
    pub(super) fn written_verified_exact(
        &self,
        d: DeclId,
        added_dest: Option<NsRef>,
    ) -> Option<bool> {
        let exact = self.exact.as_ref()?;
        if self.rename_layout.is_some() {
            return None;
        }
        let ast = self.ast;
        let (expected, written, terminal_kind) = match ast.decls.get(d).kind() {
            DeclKind::UsingDirective => {
                if ast.decls.get(d).flags().contains(DeclFlags::IMPLICIT) {
                    return Some(true);
                }
                let orig = ast.using_target(d)?;
                (self.norm(NsRef::Real(orig)), self.directive_written(d), LookupKind::Namespace)
            }
            DeclKind::NamespaceAlias => {
                let orig = self.ns_primary(d);
                (self.norm(NsRef::Real(orig)), self.alias_written(d), LookupKind::Namespace)
            }
            DeclKind::Using => {
                let q = ast.using_qualifier(d)?;
                let orig = match ast.types.nns_view(q) {
                    Nns::Global => return Some(true),
                    Nns::Namespace { ns, .. } | Nns::NamespaceAlias { ns, .. } => {
                        self.ns_primary(ns)
                    }
                    _ => return None,
                };
                (self.norm(NsRef::Real(orig)), self.using_written(d), LookupKind::Nested)
            }
            _ => return None,
        };
        let key = (d, added_dest);
        if let Some(&cached) = exact.verified_written.borrow().get(&key) {
            return Some(cached);
        }
        if exact.verifying_written.borrow().contains(&key) {
            return Some(false);
        }
        let Written::Known { names, global, .. } = written else {
            exact.verified_written.borrow_mut().insert(key, false);
            return Some(false);
        };
        if names.is_empty() {
            let ok = global && expected == self.norm(NsRef::Real(ast.tu));
            exact.verified_written.borrow_mut().insert(key, ok);
            return Some(ok);
        }
        let Some((scope, at, written_loc)) = self.exact_written_site(exact, d, added_dest) else {
            exact.verified_written.borrow_mut().insert(key, false);
            return Some(false);
        };
        exact.verifying_written.borrow_mut().insert(key);
        let saved_fail = self.fail.take();
        let saved_unplaced = self.unplaced.replace(false);
        let saved_seen_max = self.seen_max.get();

        let limit = LookupLimit::Site(ExactSite {
            at,
            written: written_loc,
            moved: added_dest.map(|_| d),
            member_owner: None,
            before_boundary: false,
        });
        let verified =
            self.resolve_exact_written_path(scope, &names, global, terminal_kind, limit, expected);

        self.fail.replace(saved_fail);
        self.unplaced.set(saved_unplaced);
        self.seen_max.set(saved_seen_max);
        exact.verifying_written.borrow_mut().remove(&key);
        exact.verified_written.borrow_mut().insert(key, verified);
        Some(verified)
    }

    fn exact_written_site(
        &self,
        exact: &ExactPositions<'_>,
        d: DeclId,
        added_dest: Option<NsRef>,
    ) -> Option<(NsRef, Loc, Loc)> {
        let ast = self.ast;
        let written_loc = ast.decl_extent(d)?.name.lo;
        if let Some(dest) = added_dest {
            let paste = exact.placement(d)?;
            if !paste.is_file() || exact.sm.offset_of(paste).is_none() {
                return None;
            }
            match dest {
                NsRef::Real(td) if !self.rehomed_around(ast.first(td)).is_empty() => return None,
                NsRef::New(_) if self.new_ns_position(dest).is_none() => return None,
                _ => {}
            }
            Some((dest, paste, written_loc))
        } else {
            if !self.rehomed_around(d).is_empty()
                || self.in_remove(d)
                || !written_loc.is_file()
                || exact.sm.offset_of(written_loc).is_none()
                || ast.modules.owner(d).unit != 0
            {
                return None;
            }
            let ctx = ast.enclosing_namespace_by_ctx(d);
            Some((self.norm(NsRef::Real(ctx)), written_loc, written_loc))
        }
    }

    fn resolve_exact_written_path(
        &self,
        scope: NsRef,
        names: &[DeclName],
        global: bool,
        terminal_kind: LookupKind,
        limit: LookupLimit,
        expected: NsRef,
    ) -> bool {
        let mut cur = global.then_some(NsRef::Real(self.ast.tu));
        for (i, &name) in names.iter().rev().enumerate() {
            let kind = if i + 1 == names.len() { terminal_kind } else { LookupKind::Nested };
            let matched = match cur {
                Some(ns) => self.qualified_exact(ns, name, kind, limit),
                None => self.unqualified_exact(scope, name, kind, limit, &[]),
            };
            if self.fail.borrow().is_some() {
                return false;
            }
            let Some(next) = self.resolve_exact_ns_step(matched) else {
                return false;
            };
            if self.fail.borrow().is_some() {
                return false;
            }
            cur = Some(next);
        }
        self.fail.borrow().is_none() && cur == Some(expected)
    }

    fn resolve_exact_ns_step(&self, matched: ExactMatch) -> Option<NsRef> {
        if !matched.new.is_empty() {
            return match (&matched.found, matched.new.as_slice()) {
                (NsLookupResult::NotFound, [ns]) => Some(*ns),
                _ => None,
            };
        }
        let NsLookupResult::Found(entries) = matched.found else { return None };
        let first = entries.first()?;
        let resolve = |decl: DeclId| -> Option<NsRef> {
            match self.ast.decls.get(decl).kind() {
                DeclKind::Namespace => Some(self.norm(NsRef::Real(self.ns_primary(decl)))),
                DeclKind::NamespaceAlias => {
                    if self.alias_unsafe(decl) {
                        None
                    } else {
                        Some(self.norm(NsRef::Real(self.ns_primary(decl))))
                    }
                }
                _ => None,
            }
        };
        let next = resolve(first.decl)?;
        for entry in &entries[1..] {
            if resolve(entry.decl)? != next {
                return None;
            }
        }
        Some(next)
    }

    fn has_redirected_ancestor(&self, dest: DeclId) -> bool {
        let ast = self.ast;
        let mut cur = self.ns_primary(dest);
        for _ in 0..CHAIN_BOUND {
            if cur == ast.tu {
                return false;
            }
            let Some(parent) = ast.decls.get(cur).ctx().map(|p| ast.enclosing_namespace_by_ctx(p))
            else {
                return true;
            };
            for opening in ast.redecls_of(cur) {
                let Some(def) = ast.namespace_def(opening) else {
                    return true;
                };
                if ast.enclosing_namespace_by_ctx(def.parent) != parent {
                    return true;
                }
            }
            cur = parent;
        }
        true
    }
}

enum ExternEncloserStep {
    ReachedNamespace,
    Unresolvable,
    Skip(Option<DeclId>),
    Advance { next: Option<DeclId>, candidate: bool, unmovable_explicit_member: bool },
}

fn is_lambda_closure(ast: &Ast, d: DeclId) -> bool {
    ast.closure_lambda(d).is_some()
        || ast
            .decls
            .record(ast.first(d))
            .is_some_and(|rec| rec.defn.contains(DefinitionBits::LAMBDA))
}

/// One upward step from an encloser `c` of a block-scope `extern` toward its
/// top-level namespace member.
fn step_extern_encloser(ast: &Ast, c: DeclId) -> ExternEncloserStep {
    let kind = ast.decls.get(c).kind();
    if matches!(kind, DeclKind::Namespace | DeclKind::TranslationUnit) {
        return ExternEncloserStep::ReachedNamespace;
    }
    if matches!(
        kind,
        DeclKind::LinkageSpec
            | DeclKind::Export
            | DeclKind::RequiresExprBody
            | DeclKind::Friend
            | DeclKind::FriendTemplate
    ) {
        let next = ast.decls.lexical_ctx(c).or_else(|| ast.decls.get(c).ctx());
        return ExternEncloserStep::Skip(next.filter(|&n| n != c));
    }
    if is_lambda_closure(ast, c) {
        let Some(owner) = ast.closure_owner(c) else {
            return ExternEncloserStep::Unresolvable;
        };
        if owner == c
            || matches!(
                ast.decls.get(owner).kind(),
                DeclKind::Namespace
                    | DeclKind::TranslationUnit
                    | DeclKind::LinkageSpec
                    | DeclKind::Export
            )
        {
            return ExternEncloserStep::Unresolvable;
        }
        return ExternEncloserStep::Skip(Some(owner));
    }
    if let Some(tmpl) = ast.described_template(c) {
        return if tmpl == c {
            ExternEncloserStep::Unresolvable
        } else {
            ExternEncloserStep::Advance {
                next: Some(tmpl),
                candidate: false,
                unmovable_explicit_member: false,
            }
        };
    }
    let mut unmovable_explicit_member = false;
    if let Some((_, mspec)) = ast.member_spec_info(c) {
        if mspec.kind != SpecKind::ExplicitSpecialization && mspec.instantiated_from != c {
            return ExternEncloserStep::Advance {
                next: Some(mspec.instantiated_from),
                candidate: false,
                unmovable_explicit_member: false,
            };
        }
        if mspec.kind == SpecKind::ExplicitSpecialization {
            unmovable_explicit_member = true;
        }
    }
    if let Some((_, spec)) = ast.spec_info(c)
        && spec.kind != SpecKind::ExplicitSpecialization
    {
        let target = if spec.from == c {
            spec.template
        } else {
            ast.definition(spec.from).unwrap_or(spec.from)
        };
        return if target == c {
            ExternEncloserStep::Unresolvable
        } else {
            ExternEncloserStep::Advance {
                next: Some(target),
                candidate: false,
                unmovable_explicit_member,
            }
        };
    }
    if is_friend_decl(ast, c) {
        return ExternEncloserStep::Advance {
            next: ast.decls.lexical_ctx(c).filter(|&n| n != c),
            candidate: false,
            unmovable_explicit_member,
        };
    }
    ExternEncloserStep::Advance {
        next: ast.decls.get(c).ctx().filter(|&n| n != c),
        candidate: true,
        unmovable_explicit_member,
    }
}

/// True when `d` is a concrete top-level namespace-scope declaration that can
/// be moved by [`NsCounterfactual::remove`] / [`NsCounterfactual::add`] (not a
/// lambda closure, friend, local/class member, or non-movable scope/assertion).
fn is_top_level_ns_member(ast: &Ast, d: DeclId) -> bool {
    if is_lambda_closure(ast, d) || is_friend_decl(ast, d) {
        return false;
    }
    let kind_ok = matches!(
        ast.decls.get(d).kind(),
        DeclKind::Function
            | DeclKind::FunctionTemplate
            | DeclKind::Var
            | DeclKind::VarTemplate
            | DeclKind::VarTemplateSpecialization
            | DeclKind::VarTemplatePartialSpecialization
            | DeclKind::CXXRecord
            | DeclKind::ClassTemplate
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::TypeAlias
            | DeclKind::TypeAliasTemplate
            | DeclKind::Typedef
            | DeclKind::Enum
            | DeclKind::Concept
            | DeclKind::CXXDeductionGuide
    );
    if !kind_ok {
        return false;
    }
    let home = semantic_namespace(ast, d);
    matches!(ast.decls.get(home).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
}

#[derive(Clone, PartialEq, Eq)]
enum LocalScopeOutcome {
    Clear(Vec<NsRef>),
    InjectedClass(DeclId, DeclId),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BlockDirectiveMode {
    Forbid,
    Collect,
    Ignore,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScopeCheck {
    Clear,
    Blocked,
    Injected(DeclId),
}

fn check_function_locals(
    ast: &Ast,
    exact: &ExactPositions<'_>,
    (scope, scope_locals, at, name, kind): (DeclId, &[DeclId], Loc, DeclName, LookupKind),
    block_directives: BlockDirectiveMode,
    active_directives: &mut Vec<DeclId>,
) -> ScopeCheck {
    let accept = |d| ast.accept_lookup(ast.strip_shadow(d), kind, ast.lang_c);
    for &d in scope_locals {
        let r = ast.decls.get(d);
        if r.kind() == DeclKind::UsingDirective {
            if !check_block_using_directive(
                ast,
                exact,
                scope,
                d,
                at,
                block_directives,
                active_directives,
            ) {
                return ScopeCheck::Blocked;
            }
            continue;
        }
        if r.name() == name
            && accept(d)
            && (!r.loc().is_valid() || r.loc() == at || is_before_in_tu(exact.sm, r.loc(), at))
        {
            return ScopeCheck::Blocked;
        }
    }
    ScopeCheck::Clear
}

fn check_block_using_directive(
    ast: &Ast,
    exact: &ExactPositions<'_>,
    scope: DeclId,
    d: DeclId,
    at: Loc,
    block_directives: BlockDirectiveMode,
    active_directives: &mut Vec<DeclId>,
) -> bool {
    let d_loc = ast.decls.get(d).loc();
    match block_directives {
        BlockDirectiveMode::Ignore => return true,
        BlockDirectiveMode::Forbid => {
            return d_loc.is_valid() && d_loc != at && !is_before_in_tu(exact.sm, d_loc, at);
        }
        BlockDirectiveMode::Collect => {}
    }
    if !at.is_valid() || !at.is_file() || !d_loc.is_valid() || !d_loc.is_file() {
        return false;
    }
    if is_before_in_tu(exact.sm, at, d_loc) {
        return true;
    }
    let Some((lbrace, rbrace)) = exact.block_directive_bounds(ast, scope, d) else {
        return false;
    };
    if !lbrace.is_valid() || !rbrace.is_valid() || !lbrace.is_file() || !rbrace.is_file() {
        return false;
    }
    if rbrace == at || is_before_in_tu(exact.sm, rbrace, at) {
        return true;
    }
    if is_before_in_tu(exact.sm, lbrace, at)
        && is_before_in_tu(exact.sm, at, rbrace)
        && is_before_in_tu(exact.sm, d_loc, at)
    {
        active_directives.push(d);
        return true;
    }
    false
}

/// Maps each block-scope `UsingDirective` declared directly inside a
/// `CompoundStmt` of `func`'s body to that `CompoundStmt`'s `(lbrace, rbrace)`.
/// Returns `None` when `func` has no body or exceeds the walk bound so callers
/// fail closed.
fn collect_block_directives(ast: &Ast, func: DeclId) -> Option<BlockDirectiveMap> {
    const BLOCK_STMT_CAP: usize = 1 << 16;
    let body = ast.decls.function(func)?.body?;
    let mut out = BlockDirectiveMap::new();
    let mut stack: Vec<(StmtId, Option<(Loc, Loc)>)> = vec![(body, None)];
    let mut steps = 0usize;
    while let Some((s, block)) = stack.pop() {
        steps += 1;
        if steps > BLOCK_STMT_CAP {
            return None;
        }
        let node = ast.stmts.get(s);
        match node.kind() {
            StmtKind::CompoundStmt => {
                let bounds = (node.loc(), ast.stmts.rbrace(s));
                for child in ast.lists.iter::<StmtId>(ast.stmts.compound_body(s)) {
                    stack.push((child, Some(bounds)));
                }
            }
            StmtKind::DeclStmt => {
                if let Some(bounds) = block {
                    for decl in ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(s)) {
                        if ast.decls.get(decl).kind() == DeclKind::UsingDirective {
                            out.insert(decl, bounds);
                        }
                    }
                }
            }
            StmtKind::IfStmt => {
                let d = ast.stmts.if_data(s);
                stack.extend([d.init, d.then, d.els].into_iter().flatten().map(|c| (c, None)));
            }
            StmtKind::SwitchStmt => {
                let d = ast.stmts.switch_data(s);
                if let Some(init) = d.init {
                    stack.push((init, None));
                }
                stack.push((d.body, None));
            }
            StmtKind::CaseStmt => stack.push((ast.stmts.case_data(s).sub, block)),
            StmtKind::DefaultStmt => stack.push((ast.stmts.default_sub(s), block)),
            StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => {
                let d = ast.stmts.loop_data(s);
                stack.extend([d.init, d.body].into_iter().flatten().map(|c| (c, None)));
            }
            StmtKind::LabelStmt | StmtKind::AttributedStmt => {
                stack.push((ast.stmts.sub_stmt(s), block));
            }
            StmtKind::CXXForRangeStmt => {
                let d = ast.stmts.range_for_data(s);
                if let Some(init) = d.init {
                    stack.push((init, None));
                }
                stack.push((d.body, None));
            }
            StmtKind::CXXExpansionStmt => {
                let d = ast.stmts.expansion_data(s);
                if let Some(init) = d.init {
                    stack.push((init, None));
                }
                stack.push((d.body, None));
                for st in ast
                    .lists
                    .iter::<StmtId>(d.prelude)
                    .chain(ast.lists.iter::<StmtId>(d.expansions))
                {
                    stack.push((st, None));
                }
            }
            StmtKind::CXXTryStmt => {
                stack.push((ast.stmts.try_block(s), None));
                for handler in ast.lists.iter::<StmtId>(ast.stmts.try_handlers(s)) {
                    stack.push((handler, None));
                }
            }
            StmtKind::CXXCatchStmt => stack.push((ast.stmts.catch_block(s), None)),
            StmtKind::CoroutineBodyStmt => stack.push((ast.stmts.coroutine_body(s).body, None)),
            StmtKind::ExprStmt
            | StmtKind::NullStmt
            | StmtKind::BreakStmt
            | StmtKind::ContinueStmt
            | StmtKind::ReturnStmt
            | StmtKind::GotoStmt
            | StmtKind::IndirectGotoStmt
            | StmtKind::CoreturnStmt
            | StmtKind::GCCAsmStmt
            | StmtKind::ContractAssertStmt => {}
        }
    }
    Some(out)
}

/// True when `at` lies strictly before `class`'s opening `{` (for example, in
/// `class`'s base-clause, attributes, or template-head), where `class`'s body
/// members and bases are not yet in scope (`[basic.scope.class]/1`,
/// `[class.derived.general]/2`).
fn before_class_body(ast: &Ast, sm: &SourceManager, class: DeclId, at: Loc) -> bool {
    let Some(extent) = ast.decl_extent(class) else {
        return false;
    };
    if !extent.body.is_valid() {
        return false;
    }
    let body_lo = sm.expansion_loc(extent.body.lo);
    body_lo.is_file() && is_before_in_tu(sm, at, body_lo)
}

/// True when `at` is proven to lie inside `def`'s class scope
/// (`[basic.scope.class]`, `[basic.lookup.unqual]`, `[class.mfct]`,
/// `[class.static.data]`): either physically inside `def`'s `{ ... }` body, or
/// (on the semantic context chain) strictly after the qualified declarator-id
/// of an out-of-line member or nested tag of `def` (and still within that
/// declaration's extent). Fails closed when extents are missing or macro-based.
fn in_class_scope_at(
    ast: &Ast,
    sm: &SourceManager,
    def: DeclId,
    at: Loc,
    chain: &[DeclId],
    is_semantic: bool,
) -> bool {
    if !at.is_file() {
        return false;
    }
    if in_class_body(ast, sm, def, at) {
        return true;
    }
    is_semantic && chain.iter().any(|&member| after_ool_member_declarator_id(ast, sm, member, at))
}

fn in_class_body(ast: &Ast, sm: &SourceManager, def: DeclId, at: Loc) -> bool {
    let Some(extent) = ast.decl_extent(def) else {
        return false;
    };
    extent.body.is_valid()
        && extent.body.lo.is_file()
        && extent.body.hi.is_file()
        && is_before_in_tu(sm, extent.body.lo, at)
        && is_before_in_tu(sm, at, extent.body.hi)
}

fn after_ool_member_declarator_id(ast: &Ast, sm: &SourceManager, member: DeclId, at: Loc) -> bool {
    if is_friend_decl(ast, member) {
        return false;
    }
    let kind = ast.decls.get(member).kind();
    if !(kind.is_function()
        || matches!(
            kind,
            DeclKind::FunctionTemplate
                | DeclKind::Var
                | DeclKind::VarTemplate
                | DeclKind::VarTemplateSpecialization
                | DeclKind::VarTemplatePartialSpecialization
                | DeclKind::CXXRecord
                | DeclKind::ClassTemplate
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization
                | DeclKind::Enum
        ))
    {
        return false;
    }
    ast.decl_extents.rows_of(member).any(|e| {
        if !e.qual.is_valid()
            || !e.name.is_valid()
            || !e.full.is_valid()
            || !e.name.hi.is_file()
            || !e.full.hi.is_file()
        {
            return false;
        }
        if !is_before_in_tu(sm, e.name.hi, at) || !is_before_in_tu(sm, at, e.full.hi) {
            return false;
        }
        if e.own.is_valid() && e.own.hi.is_file() {
            at == e.own.hi || is_before_in_tu(sm, at, e.own.hi)
        } else {
            true
        }
    })
}

/// True when an injected-class-name reached from `naming` along `path` is
/// accessible inside `naming` (including its members, nested classes, and
/// friends, `[class.pre]/2`, `[class.access.base]/5`, `[class.access.nest]/1`).
///
/// The first step (a direct base of `naming`) is always accessible inside
/// `naming`; every subsequent base-specifier along `path` must be `public` or
/// `protected` (never `private`, accounting for `class` defaulting to `private`).
fn is_injected_path_accessible(ast: &Ast, naming: DeclId, path: &BasePath) -> bool {
    for (j, &spec_idx) in path.specs.iter().enumerate() {
        if j == 0 {
            continue;
        }
        let deriving = path.classes[j - 1];
        let spec = ast.decls.base_spec(spec_idx);
        if ast.effective_base_access(deriving, spec.access) == Access::Private {
            return false;
        }
    }
    let _ = naming;
    true
}

/// If `field` is a named non-static data member of a namespace-scope or
/// translation-unit-scope anonymous union (including nested anonymous records
/// inside one, `[class.union.anon]/1`), returns the injected `IndirectField`
/// in its enclosing namespace or translation unit. Returns `None` for
/// class-scope or block-scope fields (including class-scope and block-scope
/// anonymous unions).
fn namespace_anon_union_indirect(ast: &Ast, field: DeclId) -> Option<DeclId> {
    if ast.decls.get(field).kind() != DeclKind::Field {
        return None;
    }
    let name = ast.decls.get(field).name();
    if name == DeclName::EMPTY {
        return None;
    }
    let mut cur = ast.decls.get(field).ctx()?;
    if !ast.is_anonymous_record(cur) {
        return None;
    }
    for _ in 0..CHAIN_BOUND {
        if ast.is_anonymous_record(cur) || ast.is_transparent(cur) {
            cur = ast.decls.get(cur).ctx()?;
            continue;
        }
        if matches!(ast.decls.get(cur).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
            let ns = ast.primary_context(cur);
            return ast.lookup_local(ns, name).iter_with_flags().find_map(|(d, flags)| {
                (!flags.contains(LookupFlags::VIA_INLINE)
                    && ast.decls.get(d).kind() == DeclKind::IndirectField
                    && ast.indirect_field_leaf(d) == Some(field))
                .then_some(d)
            });
        }
        return None;
    }
    None
}
