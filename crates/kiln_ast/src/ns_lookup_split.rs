//! Exact-site lookup data for the lexical halves of an in-place namespace split.

use super::super::{CHAIN_BOUND, Written, is_friend_decl};
use super::{ExactCandidates, ExactSite, LookupLimit, NamespaceLookupAt, inserted_before_site};
use crate::attr::{AttrKind, AttrNode};
use crate::decl::{DeclFlags, DeclKind, DefinitionBits, FriendTarget, LinkageLang, NamespaceData};
use crate::decl_extents::NamespaceDef;
use crate::decl_order::tu_cmp;
use crate::exact_map::is_before_in_tu;
use crate::ids::AttrId;
use crate::lookup::{LookupFlags, LookupKind, is_tag_kind};
use crate::names::DeclName;
use crate::ns_lookup::{NsCounterfactual, NsRef, NsViewError, semantic_namespace};
use crate::templates::SpecKind;
use crate::written_refs::{ElaboratedOutcome, WrittenRefId};
use crate::{Ast, DeclId};
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, SourceManager, Span};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

#[path = "ns_lookup_split_indep.rs"]
mod indep;
pub use indep::{SplitOpeningIndependence, SplitWatchedHead, SplitWatchedQuery};

/// Which side of an in-place namespace split a lexical segment belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SplitSide {
    /// Stays in the original namespace path.
    Retained,
    /// Moves to the destination namespace path, which is new or reopens a
    /// namespace of the unit.
    Moved,
}

impl SplitSide {
    /// Returns the other side of the split.
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Retained => Self::Moved,
            Self::Moved => Self::Retained,
        }
    }
}

/// One declaration participating in a split redeclaration across sides of an
/// in-place namespace split (WP-5198).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SplitRedeclaration {
    /// The declaration (ordinary redeclaration, template specialization,
    /// partial specialization, explicit instantiation directive, unqualified
    /// friend, or block-scope `extern`).
    pub decl: DeclId,
    /// File-backed source span `[lo, hi)` of `decl`, computed with the same
    /// [`split_decl_file_spans`] rule used by `OpeningSplit::decl_scope` and
    /// the straddle scan.
    pub span: Span,
    /// Which side of the split this declaration belongs to (`Retained` or `Moved`).
    pub side: SplitSide,
}

/// Answer from querying split redeclarations on a [`NamespaceLookupAt`] view
/// or split requalification session (WP-5198).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SplitRedeclarations {
    /// The view or session is not an in-place namespace split.
    NotApplicable,
    /// The view or session is an in-place namespace split. Contains the
    /// conflicting opposite-side declaration(s) (or both sides when the
    /// queried site or declaration lies outside the split namespace tree),
    /// ordered deterministically in translation-unit order. Empty when the
    /// queried entity or reference is not split across sides.
    Opposite(Vec<SplitRedeclaration>),
}

impl SplitRedeclarations {
    /// Returns the reported declarations when queried on a split view or
    /// session, or `None` when [`Self::NotApplicable`].
    #[must_use]
    pub fn as_slice(&self) -> Option<&[SplitRedeclaration]> {
        match self {
            Self::NotApplicable => None,
            Self::Opposite(decls) => Some(decls),
        }
    }
}

/// Which side of a segment boundary an inserted using-directive belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoundarySide {
    /// Resolves in the segment ending at this boundary, before the close/reopen.
    EndsSegment,
    /// Resolves in the segment starting at this boundary, after the close/reopen.
    StartsSegment,
}

/// One validated contiguous segment of a lexical namespace opening.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SplitSegment {
    /// Physical lexical namespace opening.
    pub opening: DeclId,
    /// Start of the segment (`None` = opening's `{`, `Some(loc)` = close/reopen boundary).
    pub start: Option<Loc>,
    /// End of the segment (`None` = opening's `}`, `Some(loc)` = close/reopen boundary).
    pub end: Option<Loc>,
    /// Which side of the split this segment belongs to.
    pub side: SplitSide,
}

/// One namespace-scope using-directive inserted in an opening split.
#[derive(Clone, Copy, Debug)]
pub struct SplitUsingDirective<'a> {
    /// Insertion before the original token at this location.
    pub at: Loc,
    /// Lexical namespace opening or translation unit at the insertion point.
    pub opening: DeclId,
    /// Components of the written nomination, in source order.
    pub written: &'a [Symbol],
    /// The written nomination starts with `::`.
    pub rooted: bool,
    /// Namespace intended by the nomination, as a path from global scope.
    pub target: &'a [Symbol],
    /// Disambiguates an insertion point that coincides with a segment boundary.
    pub at_boundary: Option<BoundarySide>,
}

/// Identity of a directive contributing to an exact split lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SplitDirectiveId {
    /// A written directive, including the implicit directive of an unnamed namespace.
    Written(DeclId),
    /// Ordinal of an ordinary inserted directive in the supplied split plan.
    Inserted(usize),
    /// Caller-supplied identity of the guarded directive across observing parses.
    Guarded(u64),
}

/// One nomination used by namespace lookup in a split projection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SplitNomination {
    /// Namespace containing the directive.
    pub scope: NsRef,
    /// Directive that supplies this edge.
    pub directive: SplitDirectiveId,
    /// Projected namespace nominated by the directive.
    pub target: NsRef,
}

/// The optional new-root namespace stub and import in a guarded pair.
#[derive(Clone, Copy, Debug)]
pub struct SplitGuardedImport<'a> {
    /// Insertion before the original token at a file-scope declaration boundary.
    pub at: Loc,
    /// The stub's absolute namespace path, starting with the destination root.
    pub target: &'a [Symbol],
    /// Stable plan identity of the inserted directive.
    pub id: u64,
}

/// The retained leg and optional guarded leg of a split directive pair.
#[derive(Clone, Copy, Debug)]
pub struct SplitDirectivePair<'a> {
    /// Written directive whose nomination is replaced in both alternatives.
    pub retained_directive: DeclId,
    /// Absolute path to write, with a leading `::`, on the retained leg.
    pub retained: &'a [Symbol],
    /// Stub followed by a rooted import. Omit this to model the unguarded image.
    pub guard: Option<SplitGuardedImport<'a>>,
}

/// An empty opening chain of a directive pair's original nominee, inserted
/// at file scope before the outermost opening that encloses the pair's
/// retained directive (WP-5433). It declares the same namespaces as every
/// other opening of the nominee's chain, so the retained leg can nominate
/// the retained part of a nominee whose earlier openings all move.
#[derive(Clone, Copy, Debug)]
pub struct SplitRetainedStub<'a> {
    /// The retained directive of the pair this stub serves.
    pub directive: DeclId,
    /// Insertion before the original token at a file-scope declaration
    /// boundary, in the directive's file and include opening.
    pub at: Loc,
    /// The stub's absolute namespace path, from the old root to the pair's
    /// original nominee.
    pub path: &'a [Symbol],
    /// Stable plan identity of the inserted stub.
    pub id: u64,
}

/// Why kiln refuses a [`SplitRetainedStub`] (WP-5433).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SplitRetainedStubRefusal {
    /// No directive pair in the set has the stub's directive.
    NoPair,
    /// A second stub for the same directive, or a stub identifier that
    /// another stub or a guarded import of the set also uses.
    Duplicate,
    /// The path does not name the pair's original nominee from the global
    /// namespace, or the old root is not a member of the global namespace.
    WrongPath,
    /// A namespace of the path is inline: the stub, written without
    /// `inline`, could become its first opening ([namespace.def.general]).
    InlineNamespace(DeclId),
    /// The site is not a file position, or it lies in a macro invocation.
    MacroSite,
    /// `namespace` or a path component is an active macro at the site.
    MacroName(Symbol),
    /// The site is not a certified namespace-scope declaration boundary.
    NotDeclarationBoundary,
    /// The site lies inside a namespace opening, a class, a function or
    /// another declaration rather than at file scope.
    NotFileScope,
    /// The site is in a different file or include opening than the directive.
    DifferentOpening,
    /// The site does not precede the directive.
    AfterDirective,
    /// The site precedes the first opening of this namespace of the path,
    /// so the stub would declare it earlier and could change what a lookup
    /// of its name finds between the two.
    PrecedesFirstOpening(DeclId),
    /// A declaration other than the namespace itself has a path component's
    /// name in the scope that holds it, or in that scope's inline namespace
    /// set: the stub could conflict with it ([basic.scope.scope]) or make a
    /// lookup of the name ambiguous.
    ConflictingDeclaration(DeclId),
}

/// Why a multi-pair split directive set could not be validated (WP-5398).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SplitDirectivePairConflict {
    /// No directive pairs were supplied.
    Empty,
    /// The same written using-directive appears more than once.
    DuplicateDirective(DeclId),
    /// Two guarded pairs share the same caller-supplied guard identifier;
    /// names the conflicting directive.
    DuplicateGuardId(DeclId),
    /// Two pairs (or a pair's guard) come from different files, include
    /// openings, or lexical namespace openings; names the offending directive.
    DifferentOpening(DeclId),
    /// Two pairs nominate the same or inline-overlapping namespace, or a
    /// pair's guarded import duplicates an ordinary added directive target;
    /// names the offending directive.
    OverlappingNominee(DeclId),
    /// A retained-nominee stub for this directive was refused (WP-5433).
    RetainedStub(DeclId, SplitRetainedStubRefusal),
}

impl SplitDirectivePairConflict {
    /// Offending directive declaration, if this conflict names one.
    #[must_use]
    pub const fn decl(self) -> Option<DeclId> {
        match self {
            Self::Empty => None,
            Self::DuplicateDirective(d)
            | Self::DuplicateGuardId(d)
            | Self::DifferentOpening(d)
            | Self::OverlappingNominee(d)
            | Self::RetainedStub(d, _) => Some(d),
        }
    }
}

/// A client respelling of a written using-directive's nomination in a split
/// projection (WP-5432): the directive's text after `using namespace` is
/// replaced by `written`, which must nominate the namespace at `target`.
#[derive(Clone, Copy, Debug)]
pub struct SplitDirectiveRespelling<'a> {
    /// The written using-directive whose nomination is replaced.
    pub directive: DeclId,
    /// Components of the new nomination, in source order.
    pub written: &'a [Symbol],
    /// The new nomination starts with `::`.
    pub rooted: bool,
    /// The projected namespace the respelled directive must nominate, as its
    /// canonical path from global scope. It must be the retained or moved
    /// part of the directive's original nominee.
    pub target: &'a [Symbol],
}

/// Why a client respelling of a written using-directive was refused
/// (WP-5432). Each variant names the offending directive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SplitDirectiveRespellingConflict {
    /// The declaration is not a written using-directive: a namespace alias,
    /// the implicit directive of an unnamed namespace, or another
    /// declaration.
    NotADirective(DeclId),
    /// The directive, or a token of it, is written in a macro expansion.
    MacroWritten(DeclId),
    /// The same directive is respelled more than once.
    DuplicateDirective(DeclId),
    /// The split already reads the directive by a respelling it infers for a
    /// wholly renamed nominee or a retained part (WP-5136, WP-5160).
    InferredRespelling(DeclId),
    /// The directive is the retained directive of a directive pair.
    PairDirective(DeclId),
    /// Another inclusion of the same directive text is not respelled the
    /// same way. Names that copy.
    UnrespelledCopy(DeclId),
    /// The target is not the retained or moved part of the directive's
    /// original nominee.
    ForeignTarget(DeclId),
    /// At the directive, the target path does not find a namespace with
    /// that canonical path, or the respelled nomination does not find
    /// exactly that namespace.
    WrongTarget(DeclId),
}

impl SplitDirectiveRespellingConflict {
    /// The directive this conflict names.
    #[must_use]
    pub const fn decl(self) -> DeclId {
        match self {
            Self::NotADirective(d)
            | Self::MacroWritten(d)
            | Self::DuplicateDirective(d)
            | Self::InferredRespelling(d)
            | Self::PairDirective(d)
            | Self::UnrespelledCopy(d)
            | Self::ForeignTarget(d)
            | Self::WrongTarget(d) => d,
        }
    }
}

/// A whole-unit emptiness proof for one part of a split namespace: the
/// prospective moved part (`split_nominee_emptiness`) or the retained part
/// (`split_retained_emptiness`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitNomineeEmptiness {
    /// No projected declaration, subnamespace, alias or directive names this part.
    Empty,
    /// A projected declaration, nested namespace, alias, or written directive.
    /// For the retained part, also an opening that has a retained segment.
    Declaration(DeclId),
    /// An added directive that nominates this part or is in its scope.
    AddedDirective(SplitDirectiveId),
    /// A synthetic using-declaration in this part or its inline namespace set.
    Forwarder(u32),
}

type RawSegment = (Option<Loc>, Option<Loc>, SplitSide);

struct DestinationNamespace {
    original: DeclId,
    parent: NsRef,
    name: Option<Symbol>,
    /// The primary of the namespace that already has this destination's name
    /// in the edited program: the destination reopens it, so both are one
    /// namespace (`[namespace.def.general]/2`).
    existing: Option<DeclId>,
}

#[derive(Clone, Copy)]
struct ResolvedSegment {
    start: Option<Loc>,
    side: SplitSide,
    ns: NsRef,
}

struct OpeningPlan {
    segments: Vec<ResolvedSegment>,
}

impl OpeningPlan {
    fn cuts(&self) -> impl Iterator<Item = Loc> + '_ {
        self.segments.iter().skip(1).filter_map(|s| s.start)
    }

    fn side_at_entry(&self, sm: &SourceManager, lo: Loc) -> SplitSide {
        self.segment_at(sm, lo).side
    }

    fn side_at_exit(&self, sm: &SourceManager, hi: Loc) -> SplitSide {
        // Half-open containment: `hi == boundary` belongs to the earlier segment `[..., boundary)`.
        let mut idx = 0;
        for (i, seg) in self.segments.iter().enumerate().skip(1) {
            if let Some(b) = seg.start
                && loc_lt(sm, b, hi)
            {
                idx = i;
            } else {
                break;
            }
        }
        self.segments[idx].side
    }

    fn segment_at(&self, sm: &SourceManager, at: Loc) -> ResolvedSegment {
        let mut idx = 0;
        for (i, seg) in self.segments.iter().enumerate().skip(1) {
            if let Some(b) = seg.start
                && loc_le(sm, b, at)
            {
                idx = i;
            } else {
                break;
            }
        }
        self.segments[idx]
    }
}

#[derive(Clone, Copy)]
enum NsStart {
    /// Original lexical opening whose initial segment is on this side.
    Opening(DeclId),
    /// Reopen of `opening` at cut boundary `at` (directly or via a descendant).
    Reopen { opening: DeclId, at: Loc },
    /// A nested stub inserted at file scope. `anchor` is the translation unit
    /// for a guard stub of a destination namespace, or the namespace's own
    /// primary declaration for a retained-nominee stub (WP-5433), so a raw
    /// lookup entry for it names that namespace.
    Stub { anchor: DeclId, at: Loc },
}

impl NsStart {
    fn opening_decl(self) -> DeclId {
        match self {
            NsStart::Opening(op) | NsStart::Reopen { opening: op, .. } => op,
            NsStart::Stub { anchor, .. } => anchor,
        }
    }

    fn loc(self, ast: &Ast) -> Loc {
        match self {
            NsStart::Opening(op) => ast.decls.get(op).loc(),
            NsStart::Reopen { at, .. } | NsStart::Stub { at, .. } => at,
        }
    }
}

#[derive(Clone, Copy)]
struct Directive {
    id: SplitDirectiveId,
    at: Loc,
    starts_segment: bool,
    target: NsRef,
}

/// A client respelling installed in a split (WP-5432).
struct RespelledDirective {
    written: Vec<Symbol>,
    rooted: bool,
    target: Vec<Symbol>,
}

#[derive(Clone)]
struct RecordedAddedDirective {
    at: Loc,
    opening: DeclId,
    scope: NsRef,
    written: Vec<Symbol>,
    rooted: bool,
    target_path: Vec<Symbol>,
    before_boundary: bool,
}

pub(super) struct OpeningSplit {
    /// A site-bounded split lacks a complete opening set for inferring a respelling.
    bounded: bool,
    /// Resolved segments for every lexical opening in the affected `old_root` tree.
    openings: HashMap<DeclId, OpeningPlan>,
    /// Openings whose original namespace was reached through an unwritten inline parent.
    omitted_inline_openings: Vec<DeclId>,
    /// All opening and reopen starts per projected namespace affected by the split.
    ns_starts: HashMap<NsRef, Vec<NsStart>>,
    /// Semantic namespace primaries affected by the split.
    affected_primaries: HashSet<DeclId>,
    destinations: Vec<DestinationNamespace>,
    /// The renamed namespace: its openings are the root openings of the plan.
    root: DeclId,
    /// Destination identifier for the renamed root namespace.
    new_root: Symbol,
    by_original: HashMap<DeclId, NsRef>,
    /// The destination that reopens a namespace, by that namespace's primary.
    by_existing: HashMap<DeclId, NsRef>,
    /// Destinations whose two halves disagree about being inline or about
    /// their `abi_tag`. A lookup that reaches one is unanswerable.
    mismatched: Vec<NsRef>,
    /// Destinations whose text merges with a namespace that this projection
    /// does not join: one of the same name in an inline namespace of the
    /// reopened parent. A lookup in one is unanswerable.
    unread: RefCell<HashSet<NsRef>>,
    inline: HashMap<NsRef, bool>,
    directives: HashMap<NsRef, Vec<Directive>>,
    added_directives: Vec<RecordedAddedDirective>,
    retained_directives: Vec<(DeclId, Vec<Symbol>)>,
    /// Client respellings of written using-directives (WP-5432).
    respelled: HashMap<DeclId, RespelledDirective>,
    /// The respelled directives' positions, in translation-unit order.
    respelled_order: Vec<(Loc, DeclId)>,
    pair_guards: Vec<(Loc, Vec<Symbol>, u64)>,
    /// Retained-nominee stubs: the pair's retained directive and the
    /// namespaces the stub opens, outermost first (WP-5433).
    retained_stubs: Vec<(DeclId, Vec<DeclId>)>,
    written_targets: RefCell<HashMap<DeclId, Result<NsRef, NsViewError>>>,
    /// Written directives and namespace aliases for which the caller found
    /// no certifiable respelling of the projected target. They resolve by text.
    dangling: HashSet<DeclId>,
    /// Written directives and namespace aliases that require a respelling
    /// to find their projected target.
    renamed: RefCell<HashSet<DeclId>>,
    /// Memoized `check_template_specs_owner` verdicts keyed by
    /// `(primary_template, expected_owner)`.
    template_specs_owners: RefCell<HashMap<(DeclId, NsRef), Result<(), NsViewError>>>,
    /// Cached lexical member sets (`ast.members(ctx)`) for O(1) membership
    /// checks when scanning template specialization redeclarations.
    lexical_members: RefCell<HashMap<DeclId, HashSet<DeclId>>>,
    /// The retained-emptiness proof per namespace primary, shared by
    /// [`Self::renamed_whole`] and the public query. Cleared whenever an
    /// input of the proof changes: an added directive or the forwarder
    /// overlay (openings, segments and starts are fixed at construction).
    retained_proofs: RefCell<HashMap<DeclId, Result<SplitNomineeEmptiness, NsViewError>>>,
    /// Number of retained-emptiness walks, for the once-per-primary test.
    retained_walks: Cell<u32>,
}

impl OpeningSplit {
    pub(super) fn clear_lookup_memos(&mut self) {
        self.written_targets.get_mut().clear();
        self.renamed.get_mut().clear();
        self.template_specs_owners.get_mut().clear();
        self.retained_proofs.get_mut().clear();
    }

    pub(super) fn is_bounded(&self) -> bool {
        self.bounded
    }

    pub(super) fn set_pairs<'a>(
        &mut self,
        ast: &Ast,
        sm: &SourceManager,
        directives: &[SplitUsingDirective<'_>],
        pairs: &[SplitDirectivePair<'a>],
        allow_root_and_empty_dest: bool,
    ) -> Result<Vec<SplitDirectivePair<'a>>, NsViewError> {
        if pairs.is_empty() {
            return Err(NsViewError::InvalidDirectivePairs(SplitDirectivePairConflict::Empty));
        }
        if pairs.len() == 1 {
            let mut seen_nominees = Vec::with_capacity(1);
            self.install_pair(
                ast,
                sm,
                directives,
                pairs[0],
                allow_root_and_empty_dest,
                false,
                &mut seen_nominees,
            )?;
            return Ok(vec![pairs[0]]);
        }
        let canonical = Self::canonicalize_pair_openings(ast, sm, pairs)?;
        let mut seen_nominees: Vec<DeclId> = Vec::with_capacity(canonical.len());
        for pair in &canonical {
            self.install_pair(
                ast,
                sm,
                directives,
                *pair,
                allow_root_and_empty_dest,
                true,
                &mut seen_nominees,
            )?;
        }
        Ok(canonical)
    }

    fn canonicalize_pair_openings<'a>(
        ast: &Ast,
        sm: &SourceManager,
        pairs: &[SplitDirectivePair<'a>],
    ) -> Result<Vec<SplitDirectivePair<'a>>, NsViewError> {
        use SplitDirectivePairConflict as C;
        if pairs.is_empty() {
            return Err(NsViewError::InvalidDirectivePairs(C::Empty));
        }
        let mut seen_directives = HashSet::with_capacity(pairs.len());
        for pair in pairs {
            let directive = pair.retained_directive;
            let decl = ast.decls.get(directive);
            if decl.kind() != DeclKind::UsingDirective
                || decl.has(DeclFlags::IMPLICIT)
                || ast.using_target(directive).is_none()
            {
                return Err(NsViewError::Unanswerable(directive));
            }
            if !seen_directives.insert(directive) {
                return Err(NsViewError::InvalidDirectivePairs(C::DuplicateDirective(directive)));
            }
        }
        // Canonicalize pair order by translation-unit position and DeclId so
        // destination numbering, validation errors, and lookups are invariant
        // to the caller's slice order.
        let mut canonical: Vec<_> = pairs.to_vec();
        let dir_loc = |d: DeclId| {
            ast.decl_extent(d).map_or_else(|| ast.decls.get(d).loc(), |ext| ext.name.lo)
        };
        canonical.sort_by(|a, b| {
            tu_cmp(sm, dir_loc(a.retained_directive), dir_loc(b.retained_directive))
                .then_with(|| a.retained_directive.cmp(&b.retained_directive))
        });

        let mut seen_guard_ids = HashSet::new();
        let mut first_opening: Option<((Loc, Loc), DeclId)> = None;
        for pair in &canonical {
            let directive = pair.retained_directive;
            if let Some(guard) = pair.guard
                && !seen_guard_ids.insert(guard.id)
            {
                return Err(NsViewError::InvalidDirectivePairs(C::DuplicateGuardId(directive)));
            }
            let refuse = NsViewError::Unanswerable(directive);
            let ext = ast.decl_extent(directive).ok_or(refuse)?;
            let dir_at = sm.expansion_loc(ext.name.lo);
            let dir_bounds = sm.entry_bounds(dir_at).ok_or(refuse)?;
            let lex_ctx = ast.decls.lexical_ctx(directive).ok_or(refuse)?;
            if !matches!(
                ast.decls.get(lex_ctx).kind(),
                DeclKind::TranslationUnit | DeclKind::Namespace
            ) {
                return Err(refuse);
            }
            if let Some((expected_bounds, expected_ctx)) = first_opening {
                if dir_bounds != expected_bounds || lex_ctx != expected_ctx {
                    return Err(NsViewError::InvalidDirectivePairs(C::DifferentOpening(directive)));
                }
            } else {
                first_opening = Some((dir_bounds, lex_ctx));
            }
            if let Some(guard) = pair.guard {
                if sm.offset_of(guard.at).is_none() {
                    return Err(NsViewError::InvalidAddedDirective(guard.at));
                }
                let guard_bounds = sm
                    .entry_bounds(sm.expansion_loc(guard.at))
                    .ok_or(NsViewError::InvalidAddedDirective(guard.at))?;
                if guard_bounds != dir_bounds {
                    return Err(NsViewError::InvalidDirectivePairs(C::DifferentOpening(directive)));
                }
            }
        }
        Ok(canonical)
    }

    #[allow(clippy::too_many_arguments)]
    fn install_pair(
        &mut self,
        ast: &Ast,
        sm: &SourceManager,
        directives: &[SplitUsingDirective<'_>],
        pair: SplitDirectivePair<'_>,
        allow_root_and_empty_dest: bool,
        check_added_overlap: bool,
        seen_nominees: &mut Vec<DeclId>,
    ) -> Result<(), NsViewError> {
        use SplitDirectivePairConflict as C;
        let directive = pair.retained_directive;
        let refuse = NsViewError::Unanswerable(directive);
        let root = if allow_root_and_empty_dest {
            if semantic_namespace(ast, self.root) != ast.tu {
                return Err(refuse);
            }
            self.root
        } else {
            let Some(root) = self.destinations.first().map(|dest| dest.original) else {
                return Err(refuse);
            };
            root
        };
        let target = ast.using_target(directive).ok_or(refuse)?;
        let nominee = ast.primary_context(ast.resolve_alias(target));
        let chain = if allow_root_and_empty_dest {
            Self::chain_from_root(ast, root, nominee)
        } else {
            Self::nested_chain(ast, root, nominee)
        }
        .ok_or(refuse)?;
        if seen_nominees.iter().any(|&prev| Self::inline_related(ast, nominee, prev)) {
            return Err(NsViewError::InvalidDirectivePairs(C::OverlappingNominee(directive)));
        }
        seen_nominees.push(nominee);
        self.retained_directives.push((directive, pair.retained.to_vec()));
        let Some(guard) = pair.guard else { return Ok(()) };
        let guard_refuse = NsViewError::InvalidAddedDirective(guard.at);
        if sm.offset_of(guard.at).is_none() || guard.target.len() != chain.len() {
            return Err(guard_refuse);
        }
        let mut parent = NsRef::Real(ast.tu);
        for (index, (original, &name)) in chain.into_iter().zip(guard.target).enumerate() {
            let expected = if index == 0 {
                Some(self.new_root)
            } else {
                ast.decls.get(original).name().as_ident()
            };
            if expected != Some(name) || ast.is_inline_namespace(original) {
                return Err(guard_refuse);
            }
            let ns = self.destination(ast, original, parent, DeclName::ident(name));
            if self.parent(ast, ns) != Some(parent) {
                return Err(guard_refuse);
            }
            self.record_start(ns, NsStart::Stub { anchor: ast.tu, at: guard.at });
            parent = ns;
        }
        if check_added_overlap
            && directives.iter().any(|d| d.opening == ast.tu && d.target == guard.target)
        {
            return Err(NsViewError::InvalidDirectivePairs(C::OverlappingNominee(directive)));
        }
        self.pair_guards.push((guard.at, guard.target.to_vec(), guard.id));
        Ok(())
    }

    pub(super) fn check_guard_stub(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        guard: SplitGuardedImport<'_>,
    ) -> Result<(), NsViewError> {
        let view = &lookup.view;
        let ast = view.ast;
        let refuse = NsViewError::InvalidAddedDirective(guard.at);
        let mut scope = NsRef::Real(ast.tu);
        for &component in guard.target {
            // A namespace definition is an ordinary declaration in the
            // enclosing scope. A namespace-only nomination would hide
            // a conflicting non-namespace declaration here.
            let owned = view
                .finish(self.own(
                    lookup,
                    scope,
                    DeclName::ident(component),
                    LookupKind::Ordinary,
                    LookupLimit::EndOfTu,
                    true,
                ))
                .map_err(|_| refuse)?;
            let [next] = owned.new.as_slice() else { return Err(refuse) };
            if !owned.raw.is_empty() || self.parent(ast, *next) != Some(scope) {
                return Err(refuse);
            }
            scope = *next;
        }
        Ok(())
    }

    /// Installs the retained-nominee stubs of a directive pair set (WP-5433).
    /// Each stub opens its pair's original nominee chain at its site, as the
    /// same namespaces that every other opening of the chain declares.
    /// [`Self::check_retained_stubs`] completes the checks once the
    /// projection can answer lookups.
    pub(super) fn set_retained_stubs(
        &mut self,
        ast: &Ast,
        sm: &SourceManager,
        pairs: &[SplitDirectivePair<'_>],
        stubs: &[SplitRetainedStub<'_>],
    ) -> Result<(), NsViewError> {
        use SplitRetainedStubRefusal as S;
        let mut seen_directives = HashSet::with_capacity(stubs.len());
        let mut seen_ids: HashSet<u64> =
            pairs.iter().filter_map(|pair| pair.guard.map(|guard| guard.id)).collect();
        for stub in split_directive_inputs_in_tu_order(ast, sm, stubs, &[]).0 {
            let directive = stub.directive;
            let refuse = |reason| {
                NsViewError::InvalidDirectivePairs(SplitDirectivePairConflict::RetainedStub(
                    directive, reason,
                ))
            };
            if !pairs.iter().any(|pair| pair.retained_directive == directive) {
                return Err(refuse(S::NoPair));
            }
            if !seen_directives.insert(directive) || !seen_ids.insert(stub.id) {
                return Err(refuse(S::Duplicate));
            }
            let unanswerable = NsViewError::Unanswerable(directive);
            let target = ast.using_target(directive).ok_or(unanswerable)?;
            let nominee = ast.primary_context(ast.resolve_alias(target));
            let directive_at =
                sm.expansion_loc(ast.decl_extent(directive).ok_or(unanswerable)?.name.lo);
            let chain = self
                .install_retained_stub(ast, sm, directive_at, nominee, stub.at, stub.path)
                .map_err(refuse)?;
            self.retained_stubs.push((directive, chain));
        }
        Ok(())
    }

    /// Checks one retained-nominee stub at `at` against the directive at
    /// `directive_at` that nominates `nominee`, records the stub as a start
    /// of every namespace of the nominee's chain, and returns that chain.
    fn install_retained_stub(
        &mut self,
        ast: &Ast,
        sm: &SourceManager,
        directive_at: Loc,
        nominee: DeclId,
        at: Loc,
        path: &[Symbol],
    ) -> Result<Vec<DeclId>, SplitRetainedStubRefusal> {
        use SplitRetainedStubRefusal as S;
        // The stub names its namespaces from the global namespace, so the
        // old root must be a member of it.
        if semantic_namespace(ast, self.root) != ast.tu {
            return Err(S::WrongPath);
        }
        let chain: Vec<DeclId> = Self::chain_from_root(ast, self.root, nominee)
            .ok_or(S::WrongPath)?
            .into_iter()
            .map(|ns| ast.primary_context(ns))
            .collect();
        if chain.len() != path.len()
            || chain
                .iter()
                .zip(path)
                .any(|(&ns, &name)| ast.decls.get(ns).name().as_ident() != Some(name))
            || chain.iter().any(|ns| !self.affected_primaries.contains(ns))
        {
            return Err(S::WrongPath);
        }
        if let Some(&inline) = chain.iter().find(|&&ns| ast.is_inline_namespace(ns)) {
            return Err(S::InlineNamespace(inline));
        }
        if !at.is_file() || sm.offset_of(at).is_none() {
            return Err(S::MacroSite);
        }
        let bounds = sm.entry_bounds(at).ok_or(S::MacroSite)?;
        if sm.entry_bounds(directive_at) != Some(bounds) {
            return Err(S::DifferentOpening);
        }
        if !loc_lt(sm, at, directive_at) {
            return Err(S::AfterDirective);
        }
        // A file-scope site lies strictly inside no declaration of the
        // translation unit: not in a namespace opening, a class, a function,
        // a linkage specification or between a declaration's tokens. A
        // declaration written in macro invocations spans those invocations,
        // their argument text included.
        for member in ast.members(ast.tu) {
            let Some(ext) = ast.decl_extent(member) else { continue };
            let (lo, hi) = (sm.expansion_span(ext.full.lo).lo, sm.expansion_span(ext.full.hi).hi);
            if loc_lt(sm, lo, at) && loc_lt(sm, at, hi) {
                return Err(S::NotFileScope);
            }
        }
        // Each namespace must already be declared at the site in the
        // original unit. Every lookup of its name after the site then finds
        // the same namespace with or without the stub.
        for &ns in &chain {
            let declared = ast.redecls_of(ns).any(|opening| {
                let loc = sm.expansion_loc(ast.decls.get(opening).loc());
                ast.modules.owner(opening).unit == 0 && loc.is_file() && loc_lt(sm, loc, at)
            });
            if !declared {
                return Err(S::PrecedesFirstOpening(ns));
            }
        }
        for &ns in &chain {
            self.record_start(NsRef::Real(ns), NsStart::Stub { anchor: ns, at });
        }
        Ok(chain)
    }

    /// The lookup checks of the installed retained-nominee stubs, in the
    /// order [`Self::set_retained_stubs`] installed them: in the scope that
    /// holds each namespace of a stub's chain, and in that scope's inline
    /// namespace set, the whole unit declares nothing else with the
    /// namespace's name (WP-5433). The checks read declarations only, never
    /// a nomination, so a client respelling (WP-5432) cannot change them.
    pub(super) fn check_retained_stubs(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
    ) -> Result<(), NsViewError> {
        let view = &lookup.view;
        let ast = view.ast;
        for (directive, chain) in &self.retained_stubs {
            let directive = *directive;
            let unanswerable = NsViewError::Unanswerable(directive);
            let mut scope = NsRef::Real(ast.tu);
            for &ns in chain {
                // The installed chain spells the stub's path.
                let component = ast.decls.get(ns).name().as_ident().ok_or(unanswerable)?;
                let owned = view
                    .finish(self.own(
                        lookup,
                        scope,
                        DeclName::ident(component),
                        LookupKind::All,
                        LookupLimit::EndOfTu,
                        true,
                    ))
                    .map_err(|_| unanswerable)?;
                if let Some(&other) = owned.raw.iter().find(|&&d| {
                    ast.decls.get(d).kind() != DeclKind::Namespace || ast.primary_context(d) != ns
                }) {
                    return Err(NsViewError::InvalidDirectivePairs(
                        SplitDirectivePairConflict::RetainedStub(
                            directive,
                            SplitRetainedStubRefusal::ConflictingDeclaration(other),
                        ),
                    ));
                }
                if owned.raw.is_empty() || !owned.new.is_empty() {
                    return Err(unanswerable);
                }
                scope = NsRef::Real(ns);
            }
        }
        Ok(())
    }

    /// Installs the client respellings of written using-directives
    /// (WP-5432), after the directive pairs and before any lookup. The
    /// nominations are resolved later, in translation-unit order with the
    /// added directives ([`NamespaceLookupAt::add_split_directives_and_guards`]).
    pub(super) fn set_respellings(
        &mut self,
        ast: &Ast,
        sm: &SourceManager,
        respellings: &[SplitDirectiveRespelling<'_>],
    ) -> Result<(), NsViewError> {
        use SplitDirectiveRespellingConflict as C;
        let refuse = |c| Err(NsViewError::InvalidDirectiveRespelling(c));
        let text_key = |d: DeclId| {
            let ext = ast.decl_extent(d)?;
            let spans = [ext.full.lo, ext.full.hi, ext.name.lo, ext.name.hi];
            let qual = ext.qual.is_valid().then_some(ext.qual);
            spans
                .into_iter()
                .chain(qual)
                .all(|loc| loc.is_file() && sm.offset_of(loc).is_some())
                .then(|| sm.offset_of(ext.name.lo))
                .flatten()
                .map(|key| (key, ext.name.lo))
        };
        for respelling in split_directive_inputs_in_tu_order(ast, sm, &[], respellings).1 {
            let d = respelling.directive;
            let node = ast.decls.get(d);
            if node.kind() != DeclKind::UsingDirective
                || node.has(DeclFlags::IMPLICIT)
                || ast.using_target(d).is_none()
            {
                return refuse(C::NotADirective(d));
            }
            let Some((_, at)) = text_key(d) else { return refuse(C::MacroWritten(d)) };
            if self.retained_directives.iter().any(|&(id, _)| id == d) {
                return refuse(C::PairDirective(d));
            }
            let respelled = RespelledDirective {
                written: respelling.written.to_vec(),
                rooted: respelling.rooted,
                target: respelling.target.to_vec(),
            };
            if self.respelled.insert(d, respelled).is_some() {
                return refuse(C::DuplicateDirective(d));
            }
            self.respelled_order.push((at, d));
        }
        if self.respelled.is_empty() {
            return Ok(());
        }
        // One file text delivered more than once declares one directive per
        // inclusion. The edit changes them all, so all must be respelled
        // alike.
        let mut copies: HashMap<_, Vec<DeclId>> = HashMap::new();
        for d in ast.decls.ids() {
            let node = ast.decls.get(d);
            if node.kind() == DeclKind::UsingDirective
                && !node.has(DeclFlags::IMPLICIT)
                && let Some((key, _)) = text_key(d)
            {
                copies.entry(key).or_default().push(d);
            }
        }
        let mut order: Vec<_> = self.respelled_order.clone();
        order.sort_by(|a, b| tu_cmp(sm, a.0, b.0).then_with(|| a.1.cmp(&b.1)));
        for &(_, d) in &order {
            let Some((key, _)) = text_key(d) else { continue };
            let mine = &self.respelled[&d];
            for &copy in copies.get(&key).into_iter().flatten() {
                let same = self.respelled.get(&copy).is_some_and(|other| {
                    other.written == mine.written
                        && other.rooted == mine.rooted
                        && other.target == mine.target
                });
                if !same {
                    return refuse(C::UnrespelledCopy(copy));
                }
            }
        }
        self.respelled_order = order;
        Ok(())
    }

    pub(super) fn chain_from_root(ast: &Ast, root: DeclId, leaf: DeclId) -> Option<Vec<DeclId>> {
        let mut chain = Vec::new();
        let mut current = leaf;
        for _ in 0..CHAIN_BOUND {
            if ast.decls.get(current).kind() != DeclKind::Namespace {
                break;
            }
            ast.decls.get(current).name().as_ident()?;
            chain.push(current);
            if current == root {
                chain.reverse();
                return Some(chain);
            }
            current = semantic_namespace(ast, current);
        }
        None
    }

    fn nested_chain(ast: &Ast, root: DeclId, leaf: DeclId) -> Option<Vec<DeclId>> {
        if leaf == root {
            return None;
        }
        Self::chain_from_root(ast, root, leaf)
    }

    fn is_inline_descendant(ast: &Ast, mut cur: DeclId, ancestor: DeclId) -> bool {
        for _ in 0..CHAIN_BOUND {
            if !ast.is_inline_namespace(cur) {
                return false;
            }
            let parent = semantic_namespace(ast, cur);
            if parent == ancestor {
                return true;
            }
            if parent == ast.tu || parent == cur {
                return false;
            }
            cur = parent;
        }
        false
    }

    fn inline_related(ast: &Ast, a: DeclId, b: DeclId) -> bool {
        a == b || Self::is_inline_descendant(ast, a, b) || Self::is_inline_descendant(ast, b, a)
    }

    fn nominee_emptiness(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        retained: DeclId,
    ) -> Result<SplitNomineeEmptiness, NsViewError> {
        use SplitNomineeEmptiness as E;
        let view = &lookup.view;
        let ast = view.ast;
        let refuse = NsViewError::Unanswerable(retained);
        let sm = view.exact.as_ref().ok_or(refuse)?.sm;
        let root = self.destinations.first().ok_or(refuse)?.original;
        if self.bounded
            || Self::nested_chain(ast, root, retained).is_none()
            || sm.has_snapshot_prefix()
            || ast.modules.units.first().is_some_and(|unit| !unit.imports.is_empty())
        {
            return Err(refuse);
        }
        let existing = self.existing_counterpart(ast, root, retained);
        let Some(part) = self.moved_namespace(retained).or(existing.map(NsRef::Real)) else {
            return Ok(E::Empty);
        };
        // The namespace that already has the counterpart's path keeps its own
        // members.
        if let Some(existing) = existing {
            for opening in ast.redecls_of(existing) {
                if let Some(member) = ast.members(opening).next() {
                    return Ok(E::Declaration(member));
                }
            }
        }
        if let Some(overlay) = view.synthetic_overlay() {
            let inline = self.inline_set(ast, part);
            if let Some((index, _)) =
                overlay.items().find(|(_, item)| item.scope == part || inline.contains(&item.scope))
            {
                return Ok(E::Forwarder(index));
            }
        }
        for (index, child) in self.destinations.iter().enumerate() {
            if child.parent == part
                && self
                    .ns_starts
                    .get(&NsRef::New(index as u32))
                    .is_some_and(|starts| !starts.is_empty())
            {
                return Ok(E::Declaration(child.original));
            }
        }
        let openings = ast.redecls_of(retained);
        for opening in openings.filter(|_| matches!(part, NsRef::New(_))) {
            if ast.modules.owner(opening).unit != 0 || !self.openings.contains_key(&opening) {
                return Err(NsViewError::Unanswerable(opening));
            }
            let mut work: Vec<_> = ast.members(opening).collect();
            while let Some(member) = work.pop() {
                let node = ast.decls.get(member);
                if matches!(node.kind(), DeclKind::Export | DeclKind::LinkageSpec) {
                    work.extend(ast.members(member));
                    continue;
                }
                if node.kind() == DeclKind::Namespace || is_split_instantiation_backing(ast, member)
                {
                    continue;
                }
                if self.decl_scope(ast, sm, member)? == part {
                    return Ok(E::Declaration(member));
                }
            }
        }
        for (&scope, directives) in &self.directives {
            if let Some(directive) = directives.iter().find(|d| scope == part || d.target == part) {
                return Ok(E::AddedDirective(directive.id));
            }
        }
        for decl in ast.decls.ids() {
            let kind = ast.decls.get(decl).kind();
            if !matches!(kind, DeclKind::NamespaceAlias | DeclKind::UsingDirective) {
                continue;
            }
            let refuse = NsViewError::Unanswerable(decl);
            let target = ast.using_target(decl).ok_or(refuse)?;
            let written = if kind == DeclKind::NamespaceAlias {
                view.alias_written(decl)
            } else {
                view.directive_written(decl)
            };
            let nominee = view.ns_primary(target);
            if nominee != retained
                && Some(nominee) != existing
                && matches!(written, Written::Known { names, .. }
                    if names.first() != Some(&ast.decls.get(retained).name()))
            {
                continue;
            }
            let enclosing = ast.decls.lexical_ctx(decl).ok_or(refuse)?;
            if !matches!(
                ast.decls.get(enclosing).kind(),
                DeclKind::TranslationUnit | DeclKind::Namespace
            ) {
                return Err(refuse);
            }
            if self.written_target(lookup, decl)? == part {
                return Ok(E::Declaration(decl));
            }
        }
        Ok(E::Empty)
    }

    /// The namespace of this unit that has the path of the moved counterpart
    /// of `retained`, a namespace below the renamed `root`.
    fn existing_counterpart(&self, ast: &Ast, root: DeclId, retained: DeclId) -> Option<DeclId> {
        let mut holder = self.existing(NsRef::New(0))?;
        for original in Self::nested_chain(ast, root, retained)?.into_iter().skip(1) {
            holder = existing_child(ast, holder, original, ast.decls.get(original).name())?;
        }
        Some(holder)
    }

    /// The whole-unit proof that nothing of namespace `primary` stays in its
    /// retained part. It is the only test for a wholly moved namespace:
    /// [`Self::renamed_whole`] reads a written nomination as the moved
    /// namespace only when this returns `Ok(Empty)`, and
    /// [`NamespaceLookupAt::split_retained_emptiness`] returns it unchanged.
    ///
    /// The retained part exists only through retained openings, segments and
    /// reopenings of the namespace. Each kind of content that could stay is
    /// checked in turn, so the answer names the most specific one: a
    /// forwarder, an added directive placed in or nominating the part, a
    /// declaration of any kind placed in it, a nested namespace opening on
    /// the retained side, then any retained opening, segment or reopening.
    /// Synthesized members are placed like written ones, so a member whose
    /// placement across a cut is unknown refuses.
    ///
    /// The answer is computed once per primary and kept in `retained_proofs`
    /// until an added directive or the forwarder overlay changes.
    fn retained_emptiness(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        primary: DeclId,
    ) -> Result<SplitNomineeEmptiness, NsViewError> {
        if let Some(&proof) = self.retained_proofs.borrow().get(&primary) {
            return proof;
        }
        self.retained_walks.set(self.retained_walks.get() + 1);
        let proof = self.walk_retained_emptiness(lookup, primary);
        self.retained_proofs.borrow_mut().insert(primary, proof);
        proof
    }

    fn walk_retained_emptiness(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        primary: DeclId,
    ) -> Result<SplitNomineeEmptiness, NsViewError> {
        use SplitNomineeEmptiness as E;
        let view = &lookup.view;
        let ast = view.ast;
        let refuse = NsViewError::Unanswerable(primary);
        let sm = view.exact.as_ref().ok_or(refuse)?.sm;
        // A site-bounded split omits later openings, and an imported module
        // can open the namespace outside this unit's opening plans.
        if self.bounded || ast.modules.units.first().is_some_and(|unit| !unit.imports.is_empty()) {
            return Err(refuse);
        }
        let part = NsRef::Real(primary);
        if let Some(overlay) = view.synthetic_overlay()
            && let Some((index, _)) = overlay.items().find(|(_, item)| item.scope == part)
        {
            return Ok(E::Forwarder(index));
        }
        let mut added: Vec<_> = self
            .directives
            .iter()
            .flat_map(|(&scope, directives)| directives.iter().map(move |d| (scope, d)))
            .filter(|&(scope, d)| scope == part || d.target == part)
            .map(|(_, d)| d.id)
            .collect();
        added.sort_by_key(|&id| directive_tie_rank(id));
        if let Some(&id) = added.first() {
            return Ok(E::AddedDirective(id));
        }
        let openings: Vec<_> = ast.redecls_of(primary).collect();
        // Every opening of the namespace in this unit has a plan, so the
        // retained starts below are complete.
        if let Some(&opening) = openings.iter().find(|op| !self.openings.contains_key(op)) {
            return Err(NsViewError::Unanswerable(opening));
        }
        let mut nested = None;
        for &opening in &openings {
            let mut work: Vec<_> = ast.members(opening).collect();
            work.reverse();
            while let Some(member) = work.pop() {
                let node = ast.decls.get(member);
                if matches!(node.kind(), DeclKind::Export | DeclKind::LinkageSpec) {
                    work.extend(ast.members(member).collect::<Vec<_>>().into_iter().rev());
                    continue;
                }
                if node.kind() == DeclKind::Namespace {
                    // A nested opening's plan is recorded with its parent's.
                    // A retained segment of it also starts this part.
                    if nested.is_none()
                        && self.openings.get(&member).is_some_and(|plan| {
                            plan.segments.iter().any(|s| s.side == SplitSide::Retained)
                        })
                    {
                        nested = Some(member);
                    }
                    continue;
                }
                if self.decl_scope(ast, sm, member)? == part {
                    return Ok(E::Declaration(member));
                }
            }
        }
        if let Some(opening) = nested {
            return Ok(E::Declaration(opening));
        }
        if let Some(start) = self.ns_starts.get(&part).and_then(|starts| starts.first()) {
            return Ok(E::Declaration(start.opening_decl()));
        }
        Ok(E::Empty)
    }

    pub(super) fn new(
        ast: &Ast,
        sm: &SourceManager,
        selected: &HashSet<DeclId>,
        new_root: Symbol,
    ) -> Result<Self, NsViewError> {
        if selected.is_empty() {
            return Err(NsViewError::Unanswerable(ast.tu));
        }
        let segments: Vec<_> = selected
            .iter()
            .copied()
            .map(|opening| SplitSegment { opening, start: None, end: None, side: SplitSide::Moved })
            .collect();
        Self::with_segments(ast, sm, None, &segments, new_root)
    }

    /// `root` is the renamed namespace (any opening of it). `None` takes the
    /// outermost namespace of the segments' openings.
    pub(super) fn with_segments(
        ast: &Ast,
        sm: &SourceManager,
        root: Option<DeclId>,
        segments: &[SplitSegment],
        new_root: Symbol,
    ) -> Result<Self, NsViewError> {
        Self::with_segments_through(ast, sm, root, segments, new_root, None)
    }

    fn with_segments_through(
        ast: &Ast,
        sm: &SourceManager,
        root: Option<DeclId>,
        segments: &[SplitSegment],
        new_root: Symbol,
        through: Option<Loc>,
    ) -> Result<Self, NsViewError> {
        let root = match root {
            Some(root) => {
                if ast.decls.get(root).kind() != DeclKind::Namespace {
                    return Err(NsViewError::Unanswerable(root));
                }
                Some(ast.primary_context(root))
            }
            None => None,
        };
        let (original_root, explicit_by_opening) =
            collect_explicit_segments(ast, sm, root, segments)?;
        let mut split = Self {
            bounded: through.is_some(),
            openings: HashMap::new(),
            omitted_inline_openings: Vec::new(),
            ns_starts: HashMap::new(),
            affected_primaries: HashSet::new(),
            destinations: Vec::new(),
            root: original_root,
            new_root,
            by_original: HashMap::new(),
            by_existing: HashMap::new(),
            mismatched: Vec::new(),
            unread: RefCell::new(HashSet::new()),
            inline: HashMap::new(),
            directives: HashMap::new(),
            added_directives: Vec::new(),
            retained_directives: Vec::new(),
            respelled: HashMap::new(),
            respelled_order: Vec::new(),
            pair_guards: Vec::new(),
            retained_stubs: Vec::new(),
            written_targets: RefCell::new(HashMap::new()),
            dangling: HashSet::new(),
            renamed: RefCell::new(HashSet::new()),
            template_specs_owners: RefCell::new(HashMap::new()),
            lexical_members: RefCell::new(HashMap::new()),
            retained_proofs: RefCell::new(HashMap::new()),
            retained_walks: Cell::new(0),
        };

        let mut affected = HashSet::new();
        for def in ast.namespace_defs() {
            let lexical = lexical_namespace(ast, def.parent);
            let original = ast.primary_context(def.decl);
            let is_root = original == original_root;
            let later = through.is_some_and(|at| {
                opening_strictly_after(ast, sm, def, at)
                    && explicit_by_opening.get(&def.decl).is_none_or(|segs| {
                        segs.iter()
                            .flat_map(|&(lo, hi, _)| [lo, hi].into_iter().flatten())
                            .all(|b| strictly_after(sm, b, at))
                    })
            });
            if is_root {
                let group_parent =
                    ast.namespace_def(def.first_decl).map_or(def.parent, |first| first.parent);
                if skip_cxx_linkage(ast, group_parent) != lexical_namespace(ast, group_parent) {
                    // An opening of the split root under `extern "C"` or `export`
                    // cannot be partitioned by whole-opening `extern "C++"` rules.
                    if !later {
                        return Err(NsViewError::Unanswerable(def.decl));
                    }
                }
            } else if !affected.contains(&lexical) {
                continue;
            }
            affected.insert(def.decl);
            split.affected_primaries.insert(original);
            if later {
                continue;
            }
            if ast.primary_context(lexical) != semantic_namespace(ast, def.decl) {
                if is_root {
                    // A root opening written in a namespace other than its
                    // semantic parent cannot rename in place without changing
                    // which namespace the header declares.
                    return Err(NsViewError::Unanswerable(def.decl));
                }
                split.omitted_inline_openings.push(def.decl);
            }
            let raw_segs = split.resolve_opening_raw_segments(
                ast,
                sm,
                def,
                (lexical, is_root),
                &explicit_by_opening,
            )?;
            split.record_opening_plan(ast, def, original, raw_segs, new_root)?;
        }

        split.check_inline_consistency(ast, sm)?;
        Ok(split)
    }

    fn resolve_opening_raw_segments(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        def: NamespaceDef,
        (lexical, is_root): (DeclId, bool),
        explicit_by_opening: &HashMap<DeclId, Vec<RawSegment>>,
    ) -> Result<Vec<RawSegment>, NsViewError> {
        if let Some(segs) = explicit_by_opening.get(&def.decl) {
            if !is_root && def.first_decl == def.decl {
                let parent_plan =
                    self.openings.get(&lexical).ok_or(NsViewError::Unanswerable(def.decl))?;
                verify_child_alignment(ast, sm, def.decl, parent_plan, segs)?;
            }
            return Ok(segs.clone());
        }
        if is_root {
            return Ok(vec![(None, None, SplitSide::Retained)]);
        }
        let parent_plan = self.openings.get(&lexical).ok_or(NsViewError::Unanswerable(def.decl))?;
        let side = if parent_plan.segments.len() == 1 {
            parent_plan.segments[0].side
        } else {
            let (lo, hi) = decl_file_span(ast, sm, def.first_decl)
                .ok_or(NsViewError::Unanswerable(def.decl))?;
            if parent_plan.cuts().any(|b| loc_lt(sm, lo, b) && loc_lt(sm, b, hi)) {
                return Err(NsViewError::Unanswerable(def.decl));
            }
            parent_plan.side_at_entry(sm, lo)
        };
        Ok(vec![(None, None, side)])
    }

    fn record_opening_plan(
        &mut self,
        ast: &Ast,
        def: NamespaceDef,
        original: DeclId,
        raw_segs: Vec<RawSegment>,
        new_root: Symbol,
    ) -> Result<(), NsViewError> {
        if raw_segs.iter().any(|&(_, _, side)| side == SplitSide::Moved) {
            self.ensure_destination(ast, def.decl, new_root)?;
        }
        let mut resolved = Vec::with_capacity(raw_segs.len());
        for (start, _end, side) in raw_segs {
            let ns = match side {
                SplitSide::Retained => NsRef::Real(original),
                SplitSide::Moved => self
                    .by_original
                    .get(&original)
                    .copied()
                    .ok_or(NsViewError::Unanswerable(def.decl))?,
            };
            resolved.push(ResolvedSegment { start, side, ns });
            match start {
                None => self.record_start(ns, NsStart::Opening(def.decl)),
                Some(at) => {
                    self.record_start(ns, NsStart::Reopen { opening: def.decl, at });
                    // Reopening a nested opening closes and reopens the whole
                    // root-to-run brace chain on `side`.
                    let mut anc = def.parent;
                    while original != self.root && anc != ast.tu {
                        let Some(anc_def) = ast.namespace_def(anc) else {
                            return Err(NsViewError::Unanswerable(def.decl));
                        };
                        let anc_orig = ast.primary_context(anc_def.decl);
                        let anc_ns = match side {
                            SplitSide::Retained => NsRef::Real(anc_orig),
                            SplitSide::Moved => self
                                .by_original
                                .get(&anc_orig)
                                .copied()
                                .ok_or(NsViewError::Unanswerable(def.decl))?,
                        };
                        self.record_start(anc_ns, NsStart::Reopen { opening: anc_def.decl, at });
                        if anc_orig == self.root {
                            // The chain ends at the root opening: namespaces
                            // enclosing the root record no reopening.
                            break;
                        }
                        anc = anc_def.parent;
                    }
                }
            }
        }
        self.openings.insert(def.decl, OpeningPlan { segments: resolved });
        Ok(())
    }

    fn check_inline_consistency(
        &mut self,
        ast: &Ast,
        sm: &SourceManager,
    ) -> Result<(), NsViewError> {
        let affected_primaries: Vec<_> = self.affected_primaries.iter().copied().collect();
        for primary in affected_primaries {
            if !ast.decls.namespace(primary).is_some_and(NamespaceData::is_inline) {
                continue;
            }
            let canonical_tag = inline_canonical_abi_tag(ast, primary)?;
            let projected = [Some(NsRef::Real(primary)), self.by_original.get(&primary).copied()];
            for ns in projected.into_iter().flatten() {
                let Some(starts) = self.ns_starts.get(&ns) else { continue };
                if starts.is_empty() {
                    continue;
                }
                let mut ordered = starts.clone();
                ordered.sort_by(|a, b| {
                    tu_cmp(sm, a.loc(ast), b.loc(ast))
                        .then_with(|| a.opening_decl().cmp(&b.opening_decl()))
                });
                // A synthesized reopen of an originally-inline namespace emits
                // `inline` ([namespace.def.general]/3, /5; WP-5178), so a side
                // whose first start is a reopen is inline. For every split (cut
                // or whole-opening; WP-5235), refuse if either projected side
                // of an affected inline namespace would start at a non-inline
                // opening (which would silently drop inline-ness on that side
                // under [namespace.def]/5).
                let first_inline = match ordered[0] {
                    NsStart::Reopen { .. } => true,
                    NsStart::Opening(op) => {
                        ast.namespace_def(op).is_some_and(|d| d.inline_kw.is_some())
                    }
                    // A guard stub is written without `inline` (WP-5231 refuses a guard
                    // chain with an inline component), so a side it starts is non-inline:
                    // fail closed like a non-inline opening.
                    NsStart::Stub { .. } => false,
                };
                if !first_inline {
                    return Err(NsViewError::Unanswerable(ordered[0].opening_decl()));
                }
                // Clang takes an inline namespace's `abi_tag` only from its
                // first opening in the TU and silently ignores tags on later
                // reopens. Refuse any split (cut or whole-opening) whose
                // earliest start on either projected side is an untagged
                // opening; a synthesized reopen counts only when it is itself
                // that side's earliest start.
                if let Some(tag) = canonical_tag
                    && let NsStart::Opening(op0) = ordered[0]
                    && !opening_has_abi_tag(ast, op0, tag)
                {
                    return Err(NsViewError::Unanswerable(op0));
                }
                self.inline.insert(ns, true);
            }
        }
        Ok(())
    }

    fn ensure_destination(
        &mut self,
        ast: &Ast,
        opening: DeclId,
        new_root: Symbol,
    ) -> Result<NsRef, NsViewError> {
        let mut chain = Vec::new();
        let mut cur = opening;
        loop {
            let def = ast.namespace_def(cur).ok_or(NsViewError::Unanswerable(opening))?;
            chain.push(def);
            if ast.primary_context(def.decl) == self.root {
                break;
            }
            cur = skip_cxx_linkage(ast, def.parent);
        }
        chain.reverse();
        // The destination root is a sibling of the renamed namespace.
        let mut parent = NsRef::Real(semantic_namespace(ast, self.root));
        for (i, def) in chain.into_iter().enumerate() {
            let original = ast.primary_context(def.decl);
            let is_root = i == 0;
            if is_root && self.destinations.first().is_some_and(|d| d.original != original) {
                return Err(NsViewError::Unanswerable(def.decl));
            }
            let semantic_parent = semantic_namespace(ast, def.decl);
            if !is_root && semantic_parent != self.original(parent) {
                // The name can reopen through an inline parent already present on
                // this side. Validate that path at the opening's exact site below.
                parent = self
                    .by_original
                    .get(&semantic_parent)
                    .copied()
                    .ok_or(NsViewError::Unanswerable(def.decl))?;
            }
            let name =
                if is_root { DeclName::ident(new_root) } else { ast.decls.get(def.decl).name() };
            let ns = self.destination(ast, original, parent, name);
            if self.parent(ast, ns) != Some(parent) {
                return Err(NsViewError::Unanswerable(def.decl));
            }
            parent = ns;
        }
        Ok(parent)
    }

    /// The destination of namespace `original` in `parent`, made on first use.
    /// It reopens the namespace of the same name that `parent` already has.
    fn destination(&mut self, ast: &Ast, original: DeclId, parent: NsRef, name: DeclName) -> NsRef {
        if let Some(&ns) = self.by_original.get(&original) {
            return ns;
        }
        let ns = NsRef::New(self.destinations.len() as u32);
        let holder = match parent {
            NsRef::Real(d) => Some(d),
            NsRef::New(_) => self.existing(parent),
        };
        let existing = holder.and_then(|holder| existing_child(ast, holder, original, name));
        if let Some(existing) = existing {
            self.by_existing.insert(existing, ns);
            if ast.is_inline_namespace(existing) != ast.is_inline_namespace(original)
                || ast.is_inline_namespace(original)
                    && inline_canonical_abi_tag(ast, existing)
                        != inline_canonical_abi_tag(ast, original)
            {
                self.mismatched.push(ns);
            }
        }
        let via_inline = existing.is_none()
            && holder.is_some_and(|holder| {
                ast.lookup_local(holder, name).iter_with_flags().any(|(d, flags)| {
                    flags.contains(LookupFlags::VIA_INLINE)
                        && ast.decls.get(d).kind() == DeclKind::Namespace
                        && ast.primary_context(d) != original
                })
            });
        if via_inline || self.unread.borrow().contains(&parent) {
            self.unread.borrow_mut().insert(ns);
        }
        let name = name.as_ident();
        self.destinations.push(DestinationNamespace { original, parent, name, existing });
        self.by_original.insert(original, ns);
        ns
    }

    fn check_omitted_inline_openings(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        sm: &SourceManager,
    ) -> Result<(), NsViewError> {
        let ast = lookup.view.ast;
        for &opening in &self.omitted_inline_openings {
            let refuse = NsViewError::Unanswerable(opening);
            let def = ast.namespace_def(opening).ok_or(refuse)?;
            let lexical = ast.primary_context(lexical_namespace(ast, def.parent));
            let name = ast.decls.get(opening).name();
            for segment in &self.openings[&opening].segments {
                let at = segment.start.or_else(|| def.name.map(|name| name.lo)).ok_or(refuse)?;
                if !at.is_file() || sm.entry_bounds(at).is_none() {
                    return Err(refuse);
                }
                let lexical = match segment.side {
                    SplitSide::Retained => NsRef::Real(lexical),
                    SplitSide::Moved => self.moved_namespace(lexical).ok_or(refuse)?,
                };
                let limit = LookupLimit::Site(ExactSite {
                    at,
                    written: at,
                    moved: None,
                    member_owner: None,
                    before_boundary: true,
                });
                for parent in self.inline_path_to_lexical(ast, segment.ns, lexical).ok_or(refuse)? {
                    if self.opening_before(lookup, self.original(parent), parent, limit).is_none() {
                        lookup.view.take_fail();
                        return Err(refuse);
                    }
                }
                // Namespace definitions search the enclosing namespace and its
                // inline set without following using-directives or aliases.
                let candidates = self.own(lookup, lexical, name, LookupKind::Ordinary, limit, true);
                if lookup.view.take_fail().is_some()
                    || candidates.raw.is_empty() && candidates.new.is_empty()
                    || candidates.raw.into_iter().any(|d| {
                        ast.decls.get(d).kind() != DeclKind::Namespace
                            || ast.decls.get(d).has(DeclFlags::INVALID)
                            || segment.ns != NsRef::Real(ast.primary_context(d))
                    })
                    || candidates.new.iter().any(|&ns| ns != segment.ns)
                {
                    if self.existing(lexical).is_some() {
                        // Members of the reopened namespace decide what this
                        // opening reopens. The rest of the unit is unaffected.
                        self.unread.borrow_mut().insert(segment.ns);
                        continue;
                    }
                    return Err(refuse);
                }
            }
        }
        Ok(())
    }

    fn inline_path_to_lexical(&self, ast: &Ast, ns: NsRef, lexical: NsRef) -> Option<Vec<NsRef>> {
        let mut parent = self.parent(ast, ns)?;
        let mut path = Vec::new();
        for _ in 0..CHAIN_BOUND {
            if parent == lexical {
                return Some(path);
            }
            if !self.is_inline(ast, parent) {
                break;
            }
            path.push(parent);
            parent = self.parent(ast, parent)?;
        }
        None
    }

    fn record_start(&mut self, ns: NsRef, start: NsStart) {
        let list = self.ns_starts.entry(ns).or_default();
        let dup = list.iter().any(|existing| match (*existing, start) {
            (NsStart::Opening(a), NsStart::Opening(b)) => a == b,
            (NsStart::Reopen { opening: oa, at: la }, NsStart::Reopen { opening: ob, at: lb }) => {
                oa == ob && la == lb
            }
            (NsStart::Stub { at: a, .. }, NsStart::Stub { at: b, .. }) => a == b,
            _ => false,
        });
        if !dup {
            list.push(start);
        }
    }

    pub(super) fn name(&self, index: u32) -> Option<Symbol> {
        self.destinations.get(index as usize)?.name
    }

    pub(super) fn moved_namespace(&self, original: DeclId) -> Option<NsRef> {
        self.by_original.get(&original).copied()
    }

    pub(super) fn original(&self, ns: NsRef) -> DeclId {
        match ns {
            NsRef::Real(d) => d,
            NsRef::New(i) => self.destinations[i as usize].original,
        }
    }

    /// The namespace that destination `ns` reopens.
    pub(super) fn existing(&self, ns: NsRef) -> Option<DeclId> {
        match ns {
            NsRef::Real(_) => None,
            NsRef::New(i) => self.destinations.get(i as usize)?.existing,
        }
    }

    /// The primaries of the namespaces that the destinations reopen.
    pub(super) fn reopened(&self) -> impl Iterator<Item = DeclId> + '_ {
        self.destinations.iter().filter_map(|dest| dest.existing)
    }

    /// Whether some destination reopens a namespace of the unit.
    pub(super) fn joins(&self) -> bool {
        !self.by_existing.is_empty()
    }

    /// The one name of a namespace in lookup results. [`Self::decl_scope`]
    /// instead tells which text holds a declaration: `Real(existing)` for the
    /// namespace's own openings, `New` for the moved ones.
    pub(super) fn canonical(&self, ns: NsRef) -> NsRef {
        match ns {
            NsRef::Real(d) => self.by_existing.get(&d).copied().unwrap_or(ns),
            NsRef::New(_) => ns,
        }
    }

    /// The texts that hold the members of canonical namespace `ns`, each with
    /// the namespace that holds them in this unit.
    pub(super) fn halves(&self, ns: NsRef) -> impl Iterator<Item = (NsRef, DeclId)> + use<> {
        std::iter::once((ns, self.original(ns)))
            .chain(self.existing(ns).map(|d| (NsRef::Real(d), d)))
    }

    /// Whether namespace `primary` of this unit is (part of) `ns`.
    pub(super) fn is_part(&self, ns: NsRef, primary: DeclId) -> bool {
        self.halves(ns).any(|(_, original)| original == primary)
    }

    /// The child namespace `primary` of the text `half`.
    fn child_of_half(&self, half: NsRef, primary: DeclId) -> Option<NsRef> {
        match half {
            NsRef::Real(_) => Some(self.canonical(NsRef::Real(primary))),
            NsRef::New(_) => self.by_original.get(&primary).copied(),
        }
    }

    pub(super) fn original_for_new(&self, index: u32) -> Option<DeclId> {
        self.destinations.get(index as usize).map(|dest| dest.original)
    }

    pub(super) fn parent(&self, ast: &Ast, ns: NsRef) -> Option<NsRef> {
        match ns {
            NsRef::Real(d) => {
                (d != ast.tu).then(|| self.canonical(NsRef::Real(semantic_namespace(ast, d))))
            }
            NsRef::New(i) => self.destinations.get(i as usize).map(|dest| dest.parent),
        }
    }

    fn opening_at(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        opening: DeclId,
        at: Loc,
        at_boundary: Option<BoundarySide>,
    ) -> Result<NsRef, NsViewError> {
        let Some(plan) = self.openings.get(&opening) else {
            if at_boundary.is_some() {
                return Err(NsViewError::InvalidAddedDirective(at));
            }
            return Ok(self.canonical(NsRef::Real(ast.primary_context(opening))));
        };
        if plan.segments.len() == 1 {
            if at_boundary.is_some() {
                return Err(NsViewError::InvalidAddedDirective(at));
            }
            return Ok(plan.segments[0].ns);
        }
        if let Some(boundary_idx) = plan
            .segments
            .iter()
            .enumerate()
            .skip(1)
            .find_map(|(i, s)| s.start.filter(|&b| b == at).map(|_| i))
        {
            return match at_boundary {
                Some(BoundarySide::EndsSegment) => Ok(plan.segments[boundary_idx - 1].ns),
                Some(BoundarySide::StartsSegment) => Ok(plan.segments[boundary_idx].ns),
                None => Err(NsViewError::InvalidAddedDirective(at)),
            };
        }
        if at_boundary.is_some() {
            return Err(NsViewError::InvalidAddedDirective(at));
        }
        Ok(plan.segment_at(sm, at).ns)
    }

    pub(super) fn insertion_side(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        opening: DeclId,
        at: Loc,
        scope: NsRef,
    ) -> Result<Option<BoundarySide>, NsViewError> {
        if let Some((ending, starting)) = self.boundary_scopes(opening, at) {
            return if scope == starting {
                Ok((starting != ending).then_some(BoundarySide::StartsSegment))
            } else if scope == ending {
                Ok(Some(BoundarySide::EndsSegment))
            } else {
                Err(NsViewError::Unanswerable(opening))
            };
        }
        (self.opening_at(lookup.view.ast, lookup.source_manager(), opening, at, None)? == scope)
            .then_some(None)
            .ok_or(NsViewError::Unanswerable(opening))
    }

    fn boundary_scopes(&self, opening: DeclId, at: Loc) -> Option<(NsRef, NsRef)> {
        let plan = self.openings.get(&opening)?;
        plan.segments
            .windows(2)
            .find_map(|pair| (pair[1].start == Some(at)).then_some((pair[0].ns, pair[1].ns)))
    }

    pub(super) fn site_ends_segment(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        enclosing: DeclId,
        at: Loc,
    ) -> bool {
        let (_, member, opening) = Self::lexical_member_and_opening(ast, enclosing);
        self.boundary_scopes(opening, at).is_some_and(|(ending, starting)| {
            ending != starting && self.decl_scope(ast, sm, member) == Ok(ending)
        })
    }

    fn lexical_member_and_opening(ast: &Ast, d: DeclId) -> (DeclId, DeclId, DeclId) {
        let target = written_pattern(ast, ast.shadow_using(d).unwrap_or(d));
        let mut member = target;
        let mut parent = ast.decls.lexical_ctx(member).unwrap_or(ast.tu);
        while !matches!(
            ast.decls.get(parent).kind(),
            DeclKind::Namespace | DeclKind::TranslationUnit
        ) {
            // WP-5162: a member of an implicit instantiation (a hidden
            // friend of `R<int>`) is placed where the template is written.
            member = written_pattern(ast, parent);
            let Some(next) = ast.decls.lexical_ctx(member) else {
                return (target, member, ast.tu);
            };
            parent = next;
        }
        (target, member, parent)
    }

    fn place_segmented_spans(
        plan: &OpeningPlan,
        ast: &Ast,
        sm: &SourceManager,
        d: DeclId,
        member: DeclId,
    ) -> Result<Vec<(Span, NsRef)>, NsViewError> {
        // A cut requires local extent provenance for both ownership and
        // redeclaration detail queries.
        if ast.modules.owner(member).unit != 0 {
            return Err(NsViewError::Unanswerable(d));
        }
        let spans = split_decl_file_spans(ast, sm, member);
        if spans.is_empty() {
            return Err(NsViewError::Unanswerable(d));
        }
        let mut out = Vec::with_capacity(spans.len());
        for span in spans {
            let (lo, hi) = span.ok_or(NsViewError::Unanswerable(d))?;
            if loc_lt(sm, hi, lo) || plan.cuts().any(|b| loc_lt(sm, lo, b) && loc_lt(sm, b, hi)) {
                return Err(NsViewError::Unanswerable(d));
            }
            out.push((Span::new(lo, hi), plan.segment_at(sm, lo).ns));
        }
        Ok(out)
    }

    fn collect_spans_with_ns(
        ast: &Ast,
        sm: &SourceManager,
        d: DeclId,
        member: DeclId,
        ns: NsRef,
    ) -> Result<Vec<(Span, NsRef)>, NsViewError> {
        let mut spans = split_decl_file_spans(ast, sm, d);
        if spans.is_empty() && member != d {
            spans = split_decl_file_spans(ast, sm, member);
        }
        if spans.is_empty() {
            return Err(NsViewError::Unanswerable(d));
        }
        let mut out = Vec::with_capacity(spans.len());
        for span in spans {
            let (lo, hi) = span.ok_or(NsViewError::Unanswerable(d))?;
            out.push((Span::new(lo, hi), ns));
        }
        Ok(out)
    }

    fn decl_placed_spans(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        d: DeclId,
    ) -> Result<Vec<(Span, NsRef)>, NsViewError> {
        let (target, member, opening) = Self::lexical_member_and_opening(ast, d);
        let Some(plan) = self.openings.get(&opening) else {
            return Self::collect_spans_with_ns(
                ast,
                sm,
                d,
                member,
                NsRef::Real(ast.primary_context(opening)),
            );
        };
        if plan.segments.len() == 1 {
            return Self::collect_spans_with_ns(ast, sm, d, member, plan.segments[0].ns);
        }
        let placed_member = Self::place_segmented_spans(plan, ast, sm, d, member)?;
        if member == target {
            return Ok(placed_member);
        }
        let first_ns = placed_member[0].1;
        if placed_member.iter().all(|&(_, ns)| ns == first_ns) {
            let own = split_decl_file_spans(ast, sm, d);
            if !own.is_empty() && own.iter().all(Option::is_some) {
                return Ok(own
                    .into_iter()
                    .flatten()
                    .map(|(lo, hi)| (Span::new(lo, hi), first_ns))
                    .collect());
            }
        }
        Ok(placed_member)
    }

    pub(super) fn decl_scope(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        d: DeclId,
    ) -> Result<NsRef, NsViewError> {
        let (_, member, opening) = Self::lexical_member_and_opening(ast, d);
        let Some(plan) = self.openings.get(&opening) else {
            return Ok(NsRef::Real(ast.primary_context(opening)));
        };
        if plan.segments.len() == 1 {
            return Ok(plan.segments[0].ns);
        }
        let placed = Self::place_segmented_spans(plan, ast, sm, d, member)?;
        let mut owner = None;
        for (_, side) in placed {
            if owner.replace(side).is_some_and(|prev| prev != side) {
                return Err(NsViewError::SplitRedeclaration(d));
            }
        }
        owner.ok_or(NsViewError::Unanswerable(d))
    }

    pub(super) fn decl_side(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        d: DeclId,
    ) -> Result<Option<SplitSide>, NsViewError> {
        if let Some(plan) = self.openings.get(&d) {
            let first = plan.segments[0].side;
            return Ok(plan.segments.iter().all(|s| s.side == first).then_some(first));
        }
        let (_, member, opening) = Self::lexical_member_and_opening(ast, d);
        let Some(plan) = self.openings.get(&opening) else {
            return Ok(None);
        };
        if plan.segments.len() == 1 {
            return Ok(Some(plan.segments[0].side));
        }
        let placed = Self::place_segmented_spans(plan, ast, sm, d, member)?;
        let first_side = side_of_ns(placed[0].1);
        Ok(placed.iter().all(|&(_, ns)| side_of_ns(ns) == first_side).then_some(first_side))
    }

    pub(super) fn site_side(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        at: Loc,
        enclosing: DeclId,
    ) -> Option<SplitSide> {
        let at = if at.is_macro() { sm.expansion_loc(at) } else { at };
        let mut opening = lexical_namespace(ast, enclosing);
        if ast.decls.get(opening).kind() == DeclKind::Namespace
            && at.is_file()
            && !opening_contains_loc(ast, sm, opening, at)
            && let Some(actual) =
                ast.redecls_of(opening).find(|&op| opening_contains_loc(ast, sm, op, at))
        {
            opening = actual;
        }
        let plan = self.openings.get(&opening)?;
        if plan.segments.len() == 1 {
            return Some(plan.segments[0].side);
        }
        if at.is_file() && sm.entry_bounds(at).is_some() {
            Some(plan.segment_at(sm, at).side)
        } else {
            self.decl_side(ast, sm, enclosing).ok().flatten()
        }
    }

    fn collect_namespace_split_redeclarations(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        primary: DeclId,
    ) -> Result<Vec<SplitRedeclaration>, NsViewError> {
        if !self.affected_primaries.contains(&primary) {
            return Ok(Vec::new());
        }
        let has_real =
            self.ns_starts.get(&NsRef::Real(primary)).is_some_and(|starts| !starts.is_empty());
        let has_moved = self
            .by_original
            .get(&primary)
            .is_some_and(|ns| self.ns_starts.get(ns).is_some_and(|starts| !starts.is_empty()));
        if !(has_real && has_moved) {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for op in ast.redecls_of(primary) {
            let Some(plan) = self.openings.get(&op) else { continue };
            let Some((lo, hi)) = split_decl_file_spans(ast, sm, op).into_iter().next().flatten()
            else {
                return Err(NsViewError::Unanswerable(op));
            };
            let span = Span::new(lo, hi);
            if plan.segments.iter().any(|s| s.side == SplitSide::Retained) {
                out.push(SplitRedeclaration { decl: op, span, side: SplitSide::Retained });
            }
            if plan.segments.iter().any(|s| s.side == SplitSide::Moved) {
                out.push(SplitRedeclaration { decl: op, span, side: SplitSide::Moved });
            }
        }
        Ok(out)
    }

    fn collect_entity_split_redeclarations(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        entity: DeclId,
        primary_template: Option<DeclId>,
    ) -> Result<Vec<SplitRedeclaration>, NsViewError> {
        let root = primary_template.unwrap_or(entity);
        let mut saw_ordinary = false;
        let mut participants: Vec<(DeclId, DeclId, bool)> = Vec::new();
        for r in ast.redecls_of(root) {
            if ast.decls.get(r).has(DeclFlags::INVALID) {
                continue;
            }
            if ast.is_block_scope_extern(r) {
                participants.push((r, ast.enclosing_namespace_by_ctx(r), true));
                continue;
            }
            let r_home = semantic_namespace(ast, r);
            if !matches!(
                ast.decls.get(r_home).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            ) {
                return self.collect_member_split_redeclarations(ast, sm, root);
            }
            if is_friend_decl(ast, r) {
                let extent = ast.decl_extent(r).or_else(|| {
                    ast.template_info(r)
                        .and_then(|info| info.pattern)
                        .and_then(|p| ast.decl_extent(p))
                });
                if !extent.is_some_and(|e| e.qual.is_valid()) {
                    participants.push((r, r_home, false));
                }
            } else {
                saw_ordinary = true;
                participants.push((r, r_home, false));
            }
        }
        if !saw_ordinary {
            return Ok(Vec::new());
        }
        Self::collect_template_spec_participants(
            ast,
            root,
            primary_template,
            entity,
            &mut participants,
        );
        self.resolve_split_participants(ast, sm, &participants)
    }

    fn collect_template_spec_participants(
        ast: &Ast,
        root: DeclId,
        primary_template: Option<DeclId>,
        entity: DeclId,
        participants: &mut Vec<(DeclId, DeclId, bool)>,
    ) {
        if matches!(
            ast.decls.get(root).kind(),
            DeclKind::FunctionTemplate
                | DeclKind::ClassTemplate
                | DeclKind::VarTemplate
                | DeclKind::TypeAliasTemplate
        ) {
            let primary = ast.first(root);
            for &spec in ast.templates.specs_of(primary) {
                let Some((_, info)) = ast.spec_info(spec) else { continue };
                if !matches!(
                    info.kind,
                    SpecKind::ExplicitSpecialization
                        | SpecKind::ExplicitInstantiationDeclaration
                        | SpecKind::ExplicitInstantiationDefinition
                ) {
                    continue;
                }
                for r in ast.redecls_of(spec) {
                    let decl = ast.decls.get(r);
                    if decl.has(DeclFlags::INVALID)
                        || is_split_instantiation_backing(ast, r)
                        || (!decl.misc().expl_inst_directive()
                            && ast
                                .decls
                                .lexical_ctx(r)
                                .is_none_or(|c| !ast.members(c).any(|m| m == r)))
                    {
                        continue;
                    }
                    participants.push((r, semantic_namespace(ast, r), false));
                }
            }
            for &idx in ast.templates.partials_of(primary) {
                let Some(partial) = ast.templates.partial(idx) else { continue };
                for r in ast.redecls_of(partial.partial) {
                    if ast.decls.get(r).has(DeclFlags::INVALID)
                        || ast.decls.lexical_ctx(r).is_none_or(|c| !ast.members(c).any(|m| m == r))
                    {
                        continue;
                    }
                    participants.push((r, semantic_namespace(ast, r), false));
                }
            }
        }
        if primary_template.is_some() {
            for r in ast.redecls_of(entity) {
                let decl = ast.decls.get(r);
                if decl.has(DeclFlags::INVALID)
                    || is_split_instantiation_backing(ast, r)
                    || (!decl.misc().expl_inst_directive()
                        && ast.decl_extent(r).is_none()
                        && ast.decls.lexical_ctx(r).is_none_or(|c| !ast.members(c).any(|m| m == r)))
                {
                    continue;
                }
                let r_home = semantic_namespace(ast, r);
                if matches!(
                    ast.decls.get(r_home).kind(),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                ) {
                    participants.push((r, r_home, false));
                }
            }
        }
    }

    fn collect_member_split_redeclarations(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        root: DeclId,
    ) -> Result<Vec<SplitRedeclaration>, NsViewError> {
        let mut participants = Vec::new();
        for r in ast.redecls_of(root) {
            if ast.decls.get(r).has(DeclFlags::INVALID) {
                continue;
            }
            let enclosing_ns = ast.enclosing_namespace_by_ctx(r);
            if !matches!(
                ast.decls.get(enclosing_ns).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            ) {
                return Ok(Vec::new());
            }
            participants.push((r, enclosing_ns, false));
        }
        self.resolve_split_participants(ast, sm, &participants)
    }

    fn resolve_split_participants(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        participants: &[(DeclId, DeclId, bool)],
    ) -> Result<Vec<SplitRedeclaration>, NsViewError> {
        let mut has_retained = false;
        let mut has_moved = false;
        let mut active = Vec::new();
        for &(r, r_home, is_block_extern) in participants {
            match self.decl_scope(ast, sm, r) {
                Ok(scope) => {
                    let effective = if self.original(scope) == r_home {
                        Some(scope)
                    } else if is_block_extern {
                        Some(NsRef::Real(r_home))
                    } else {
                        None
                    };
                    if let Some(eff) = effective {
                        match side_of_ns(eff) {
                            SplitSide::Retained => has_retained = true,
                            SplitSide::Moved => has_moved = true,
                        }
                        active.push((r, r_home, is_block_extern));
                    }
                }
                Err(NsViewError::SplitRedeclaration(_)) => {
                    has_retained = true;
                    has_moved = true;
                    active.push((r, r_home, is_block_extern));
                }
                Err(err) => return Err(err),
            }
        }
        if !(has_retained && has_moved) {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for (r, r_home, is_block_extern) in active {
            for (span, scope) in self.decl_placed_spans(ast, sm, r)? {
                let effective = if self.original(scope) == r_home {
                    Some(scope)
                } else if is_block_extern {
                    Some(NsRef::Real(r_home))
                } else {
                    None
                };
                if let Some(eff) = effective {
                    out.push(SplitRedeclaration { decl: r, span, side: side_of_ns(eff) });
                }
            }
        }
        Ok(out)
    }

    pub(super) fn projected_namespace_target(
        &self,
        decl: DeclId,
        primary: DeclId,
    ) -> Result<NsRef, NsViewError> {
        if !self.affected_primaries.contains(&primary) {
            return Ok(self.canonical(NsRef::Real(primary)));
        }
        let has_real =
            self.ns_starts.get(&NsRef::Real(primary)).is_some_and(|starts| !starts.is_empty());
        let moved = self
            .by_original
            .get(&primary)
            .copied()
            .filter(|ns| self.ns_starts.get(ns).is_some_and(|starts| !starts.is_empty()));
        match (has_real, moved) {
            (true, Some(_)) => Err(NsViewError::SplitRedeclaration(decl)),
            (false, Some(new_ns)) => Ok(new_ns),
            (true, None) => Ok(NsRef::Real(primary)),
            (false, None) => Err(NsViewError::Unanswerable(decl)),
        }
    }

    pub(super) fn projected_namespace_owner(
        &self,
        ast: &Ast,
        decl: DeclId,
        primary: DeclId,
    ) -> Result<Option<NsRef>, NsViewError> {
        match self.projected_namespace_target(decl, primary)? {
            NsRef::Real(_) => Ok(self.parent(ast, NsRef::Real(primary))),
            new_ns @ NsRef::New(_) => {
                let parent = self.parent(ast, new_ns);
                if primary == self.root {
                    Err(NsViewError::SplitRedeclaration(decl))
                } else {
                    Ok(parent)
                }
            }
        }
    }

    pub(super) fn projected_entity_owner(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        entity: DeclId,
        primary_template: Option<DeclId>,
    ) -> Result<Option<NsRef>, NsViewError> {
        let ast = lookup.view.ast;
        let exact = lookup.view.exact.as_ref().ok_or(NsViewError::Unanswerable(entity))?;
        if let Some(template) = primary_template {
            let Some(template_owner) = self.projected_entity_owner(lookup, template, None)? else {
                return Ok(None);
            };
            // The template and its specializations share one original
            // namespace, so they are compared in the text that holds them.
            let text = self
                .halves(template_owner)
                .find(|&(_, original)| original == semantic_namespace(ast, template))
                .map_or(template_owner, |(half, _)| half);
            self.check_spec_redecls_owner(ast, exact.sm, entity, text)?;
            return Ok(Some(template_owner));
        }

        let mut saw_ordinary = false;
        let mut owner: Option<NsRef> = None;
        let mut attached: Vec<(DeclId, NsRef)> = Vec::new();
        for r in ast.redecls_of(entity) {
            let r_decl = ast.decls.get(r);
            if r_decl.has(DeclFlags::INVALID) {
                continue;
            }
            if ast.is_block_scope_extern(r) {
                // A block-scope function or `extern` variable declaration has
                // the enclosing function as its semantic context and binds in
                // the innermost enclosing namespace ([basic.link]/6,
                // [dcl.meaning.general]/3.5). Record its lexical side when it
                // is written in the same original namespace, and otherwise
                // conservatively fall back to `Real(r_home)` (refusing with
                // `SplitRedeclaration` / `QualifierUnstable` if the ordinary
                // declarations move while a block-scope `extern` sits inside
                // an out-of-line qualified definition in another lexical
                // namespace; spec/ast.md §4.3.1).
                let r_home = ast.enclosing_namespace_by_ctx(r);
                let lexical = self.decl_scope(ast, exact.sm, r)?;
                let scope =
                    if self.original(lexical) == r_home { lexical } else { NsRef::Real(r_home) };
                attached.push((r, scope));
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
                // An unqualified friend inside the same original namespace
                // attaches to its lexical side; reject if it disagrees with
                // the ordinary declarations' projected side.
                let extent = ast.decl_extent(r).or_else(|| {
                    ast.template_info(r)
                        .and_then(|info| info.pattern)
                        .and_then(|p| ast.decl_extent(p))
                });
                let qualified = extent.is_some_and(|e| e.qual.is_valid());
                if !qualified {
                    let scope = self.decl_scope(ast, exact.sm, r)?;
                    if self.original(scope) == r_home {
                        attached.push((r, scope));
                    }
                }
            } else {
                saw_ordinary = true;
                let scope = self.decl_scope(ast, exact.sm, r)?;
                if self.original(scope) == r_home {
                    if owner.is_some_and(|prev| prev != scope) {
                        return Err(NsViewError::SplitRedeclaration(r));
                    }
                    owner = Some(scope);
                }
            }
        }
        if !saw_ordinary {
            return Ok(None);
        }
        let Some(owner) = owner else {
            return Err(NsViewError::Unanswerable(entity));
        };
        for (r, scope) in attached {
            if scope != owner {
                return Err(NsViewError::SplitRedeclaration(r));
            }
        }
        if matches!(
            ast.decls.get(entity).kind(),
            DeclKind::FunctionTemplate
                | DeclKind::ClassTemplate
                | DeclKind::VarTemplate
                | DeclKind::TypeAliasTemplate
        ) {
            self.check_template_specs_owner(ast, exact.sm, ast.first(entity), owner)?;
        }
        Ok(Some(self.canonical(owner)))
    }

    fn is_lexical_member(&self, ast: &Ast, decl: DeclId) -> bool {
        let Some(ctx) = ast.decls.lexical_ctx(decl) else { return false };
        let mut cache = self.lexical_members.borrow_mut();
        let members = cache.entry(ctx).or_insert_with(|| ast.members(ctx).collect());
        members.contains(&decl)
    }

    fn check_spec_redecls_owner(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        spec: DeclId,
        expected: NsRef,
    ) -> Result<(), NsViewError> {
        for r in ast.redecls_of(spec) {
            if ast.decls.get(r).has(DeclFlags::INVALID)
                || is_split_instantiation_backing(ast, r)
                || (!ast.decls.get(r).misc().expl_inst_directive()
                    && ast.decl_extent(r).is_none()
                    && !self.is_lexical_member(ast, r))
            {
                continue;
            }
            let r_home = semantic_namespace(ast, r);
            if !matches!(
                ast.decls.get(r_home).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            ) {
                continue;
            }
            let scope = self.decl_scope(ast, sm, r)?;
            if self.original(scope) == r_home && scope != expected {
                return Err(NsViewError::SplitRedeclaration(r));
            }
        }
        Ok(())
    }

    fn check_template_specs_owner(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        primary: DeclId,
        expected: NsRef,
    ) -> Result<(), NsViewError> {
        if let Some(cached) = self.template_specs_owners.borrow().get(&(primary, expected)).copied()
        {
            return cached;
        }
        let result = self.check_template_specs_owner_uncached(ast, sm, primary, expected);
        self.template_specs_owners.borrow_mut().insert((primary, expected), result);
        result
    }

    fn check_template_specs_owner_uncached(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        primary: DeclId,
        expected: NsRef,
    ) -> Result<(), NsViewError> {
        for &spec in ast.templates.specs_of(primary) {
            let Some((_, info)) = ast.spec_info(spec) else { continue };
            if !matches!(
                info.kind,
                SpecKind::ExplicitSpecialization
                    | SpecKind::ExplicitInstantiationDeclaration
                    | SpecKind::ExplicitInstantiationDefinition
            ) {
                continue;
            }
            for r in ast.redecls_of(spec) {
                let decl = ast.decls.get(r);
                if decl.has(DeclFlags::INVALID)
                    || is_split_instantiation_backing(ast, r)
                    || (!decl.misc().expl_inst_directive() && !self.is_lexical_member(ast, r))
                {
                    continue;
                }
                let r_home = semantic_namespace(ast, r);
                let scope = self.decl_scope(ast, sm, r)?;
                if self.original(scope) == r_home && scope != expected {
                    return Err(NsViewError::SplitRedeclaration(r));
                }
            }
        }
        for &idx in ast.templates.partials_of(primary) {
            let Some(partial) = ast.templates.partial(idx) else { continue };
            for r in ast.redecls_of(partial.partial) {
                if ast.decls.get(r).has(DeclFlags::INVALID) || !self.is_lexical_member(ast, r) {
                    continue;
                }
                let r_home = semantic_namespace(ast, r);
                let scope = self.decl_scope(ast, sm, r)?;
                if self.original(scope) == r_home && scope != expected {
                    return Err(NsViewError::SplitRedeclaration(r));
                }
            }
        }
        Ok(())
    }

    pub(super) fn site_scope(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        d: DeclId,
        at: Loc,
    ) -> Result<NsRef, NsViewError> {
        let ast = lookup.view.ast;
        let sm = lookup.view.exact.as_ref().ok_or(NsViewError::Unanswerable(d))?.sm;
        if opening_contains_loc(ast, sm, d, at) {
            let Some(plan) = self.openings.get(&d) else {
                return Ok(self.canonical(NsRef::Real(ast.primary_context(d))));
            };
            return Ok(if plan.segments.len() == 1 {
                plan.segments[0].ns
            } else {
                plan.segment_at(sm, at).ns
            });
        }
        let semantic = ast.enclosing_namespace_by_ctx(d);
        let lexical = self.decl_scope(ast, sm, d)?;
        if self.original(lexical) == semantic {
            return Ok(self.canonical(lexical));
        }
        if !self.affected_primaries.contains(&semantic) {
            return Ok(self.canonical(NsRef::Real(semantic)));
        }
        self.ool_projected_scope(lookup, d, semantic)
    }

    /// Resolves the edited namespace scope for an out-of-line declaration (or
    /// nested member/local/lambda inside one) whose semantic namespace
    /// `semantic` is affected by this split (`[basic.lookup.unqual]`,
    /// `[namespace.memdef]/2`; WP-5205).
    ///
    /// Walks `d` up its semantic ownership chain to the direct member of
    /// `semantic` and projects that entity via [`NamespaceLookupAt::projected_owner`],
    /// failing closed when the entity is split or cannot be projected to a
    /// unique namespace.
    fn ool_projected_scope(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        d: DeclId,
        semantic: DeclId,
    ) -> Result<NsRef, NsViewError> {
        let ast = lookup.view.ast;
        if ast.decls.get(d).kind() == DeclKind::Namespace {
            let primary = ast.primary_context(d);
            let has_real =
                self.ns_starts.get(&NsRef::Real(primary)).is_some_and(|starts| !starts.is_empty());
            let moved = self
                .by_original
                .get(&primary)
                .copied()
                .filter(|ns| self.ns_starts.get(ns).is_some_and(|starts| !starts.is_empty()));
            return match (has_real, moved) {
                (true, None) => Ok(NsRef::Real(primary)),
                (false, Some(new_ns)) => Ok(new_ns),
                _ => Err(NsViewError::Unanswerable(d)),
            };
        }
        let mut cur = d;
        let mut direct_member = None;
        for _ in 0..CHAIN_BOUND {
            if ast.decls.get(cur).kind() == DeclKind::Friend {
                if let FriendTarget::Decl(target) = ast.decls.friend_target(cur) {
                    cur = target;
                    continue;
                }
                return Err(NsViewError::Unanswerable(d));
            }
            let is_lambda = ast.closure_lambda(cur).is_some()
                || ast
                    .decls
                    .record(ast.first(cur))
                    .is_some_and(|rec| rec.defn.contains(DefinitionBits::LAMBDA));
            if is_lambda
                && let Some(owner) = ast.closure_owner(cur)
                && owner != cur
            {
                cur = owner;
                continue;
            }
            let Some(mut parent) = ast.decls.get(cur).ctx() else {
                break;
            };
            while matches!(ast.decls.get(parent).kind(), DeclKind::LinkageSpec | DeclKind::Export) {
                let Some(next) = ast.decls.get(parent).ctx() else { break };
                if next == parent {
                    break;
                }
                parent = next;
            }
            if ast.decls.get(parent).kind() == DeclKind::Namespace
                && ast.primary_context(parent) == semantic
            {
                direct_member = Some(cur);
                break;
            }
            if ast.decls.get(parent).kind() == DeclKind::TranslationUnit {
                break;
            }
            cur = parent;
        }
        let Some(member) = direct_member else {
            return Err(NsViewError::Unanswerable(d));
        };
        match lookup.projected_owner(member)? {
            Some(owner) if self.is_part(owner, semantic) => Ok(owner),
            _ => Err(NsViewError::Unanswerable(d)),
        }
    }

    pub(super) fn is_inline(&self, ast: &Ast, ns: NsRef) -> bool {
        self.inline.get(&ns).copied().unwrap_or_else(|| {
            self.halves(ns).any(|(_, original)| ast.is_inline_namespace(original))
        })
    }

    pub(super) fn inline_set(&self, ast: &Ast, ns: NsRef) -> Vec<NsRef> {
        let mut result = Vec::new();
        let mut work = vec![self.canonical(ns)];
        while let Some(parent) = work.pop() {
            for (half, original) in self.halves(parent) {
                for &child in ast.lookup.inline_children(original) {
                    let Some(candidate) = self.child_of_half(half, ast.primary_context(child))
                    else {
                        continue;
                    };
                    if self.inline.get(&candidate) != Some(&false)
                        && self.parent(ast, candidate) == Some(parent)
                        && !result.contains(&candidate)
                    {
                        result.push(candidate);
                        work.push(candidate);
                    }
                }
            }
        }
        result
    }

    pub(super) fn own(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        ns: NsRef,
        name: DeclName,
        kind: LookupKind,
        limit: LookupLimit,
        inline: bool,
    ) -> ExactCandidates {
        let ast = lookup.view.ast;
        let ns = self.canonical(ns);
        let mut entries = ExactCandidates::default();
        let holders = if inline { self.inline_set(ast, ns) } else { Vec::new() };
        let accepts_namespace = matches!(
            kind,
            LookupKind::Namespace | LookupKind::Nested | LookupKind::All | LookupKind::Ordinary
        );
        for holder in std::iter::once(ns).chain(holders) {
            if let Some(&NsRef::New(i)) =
                self.mismatched.iter().find(|&&ns| self.parent(ast, ns) == Some(holder))
            {
                let refused = self.destinations[i as usize].original;
                lookup.view.refuse(NsViewError::Unanswerable(refused));
            }
            if self.unread.borrow().contains(&holder) {
                lookup.view.refuse(NsViewError::Unanswerable(self.original(holder)));
            }
            for half in self.halves(holder) {
                self.direct(lookup, (holder, half), name, kind, limit, &mut entries);
            }
            // The destination root is a member of the namespace that encloses
            // the renamed one, found like any member of it.
            if accepts_namespace
                && let Some(new) = self.destinations.first()
                && holder == new.parent
                && new.name.is_some_and(|symbol| DeclName::ident(symbol) == name)
                && !entries.new.contains(&NsRef::New(0))
                && self.opening_before(lookup, new.original, NsRef::New(0), limit).is_some()
            {
                entries.new.push(NsRef::New(0));
            }
        }
        entries
    }

    pub(super) fn membership(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        owner: NsRef,
        (name, kind): (DeclName, LookupKind),
        limit: LookupLimit,
        inline: bool,
        owns_entry: impl Fn(DeclId) -> bool,
    ) -> (bool, bool) {
        let direct =
            self.own(lookup, owner, name, kind, limit, false).raw.into_iter().any(&owns_entry);
        let owns = direct
            || inline
                && self.own(lookup, owner, name, kind, limit, true).raw.into_iter().any(owns_entry);
        (owns, direct)
    }

    fn opening_before(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        primary: DeclId,
        ns: NsRef,
        limit: LookupLimit,
    ) -> Option<DeclId> {
        let ast = lookup.view.ast;
        if let Some(existing) = self.existing(ns)
            && let Some(opening) = ast.redecls_of(existing).find(|&opening| {
                ast.module_visible_redecl(opening, lookup.module_visibility()) == Some(opening)
                    && lookup.view.before_limit(opening, limit)
            })
        {
            return Some(opening);
        }
        if self.affected_primaries.contains(&primary) || matches!(ns, NsRef::New(_)) {
            let starts = self.ns_starts.get(&ns)?;
            let sm = lookup.view.exact.as_ref()?.sm;
            return starts.iter().copied().find_map(|start| {
                let op = start.opening_decl();
                if ast.module_visible_redecl(op, lookup.module_visibility()) != Some(op) {
                    return None;
                }
                let before = match start {
                    NsStart::Opening(d) => lookup.view.before_limit(d, limit),
                    NsStart::Reopen { at, .. } => {
                        if ast.modules.owner(op).unit != 0 {
                            lookup.view.refuse(NsViewError::Unanswerable(op));
                            return None;
                        }
                        reopen_before_limit(sm, ast, at, limit)
                    }
                    NsStart::Stub { at, .. } => reopen_before_limit(sm, ast, at, limit),
                };
                before.then_some(op)
            });
        }
        ast.redecls_of(primary).find(|&opening| {
            ast.module_visible_redecl(opening, lookup.module_visibility()) == Some(opening)
                && lookup.view.before_limit(opening, limit)
        })
    }

    fn direct(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        (namespace, (holder, original)): (NsRef, (NsRef, DeclId)),
        name: DeclName,
        kind: LookupKind,
        limit: LookupLimit,
        entries: &mut ExactCandidates,
    ) {
        let view = &lookup.view;
        let ast = view.ast;
        let Some(exact) = &view.exact else { return };
        let forwarder_name = lookup.reading_forwarder.get() && kind == LookupKind::All;
        if let Some(shadows) = lookup.source_index().shadows.get(&(original, name)) {
            for &shadow in shadows {
                let written = ast.shadow_using(shadow).unwrap_or(shadow);
                let scope = match self.decl_scope(ast, exact.sm, written) {
                    Ok(scope) => scope,
                    Err(err) => {
                        view.refuse(err);
                        return;
                    }
                };
                if scope != holder
                    || !ast.accept_lookup(ast.strip_shadow(shadow), kind, ast.lang_c)
                    || !view.before_limit(shadow, limit)
                {
                    continue;
                }
                if forwarder_name && Self::forwarder_using_is_stable(lookup, written) {
                    entries.raw.push(shadow);
                } else {
                    // The finished table can replace an earlier shadow.
                    view.refuse(NsViewError::Unanswerable(shadow));
                    return;
                }
            }
        }
        for (entry, flags) in ast.lookup_local(original, name).iter_with_flags() {
            if flags.contains(LookupFlags::VIA_INLINE)
                || flags.contains(LookupFlags::ADL_ONLY)
                || (forwarder_name && ast.shadow_using(entry).is_some())
                || !ast.accept_lookup(ast.strip_shadow(entry), kind, ast.lang_c)
            {
                continue;
            }
            if ast.decls.get(entry).kind() == DeclKind::Namespace {
                let primary = ast.primary_context(entry);
                let Some(child) = self.child_of_half(holder, primary) else { continue };
                if self.parent(ast, child) != Some(namespace) {
                    continue;
                }
                if let Some(raw) = self.opening_before(lookup, primary, child, limit) {
                    if matches!(child, NsRef::New(_)) {
                        // Each half of a joined parent can name the child.
                        if !entries.new.contains(&child) {
                            entries.new.push(child);
                        }
                    } else {
                        entries.raw.push(raw);
                    }
                }
                continue;
            }
            self.collect_direct_entry(lookup, holder, original, entry, name, limit, entries);
        }
    }

    fn forwarder_using_is_stable(lookup: &NamespaceLookupAt<'_, '_>, using: DeclId) -> bool {
        let view = &lookup.view;
        let ast = view.ast;
        let Some(enclosing) = ast.decls.lexical_ctx(using) else { return false };
        let Some(at) = ast.decl_extent(using).map(|ext| ext.name.lo) else { return false };
        let Written::Known { names, global, .. } = view.using_written(using) else { return false };
        let Some(path) =
            names.into_iter().rev().map(DeclName::as_ident).collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        if !lookup.verifying_forwarder_usings.borrow_mut().insert(using) {
            return false;
        }
        let previous_refusal = view.take_fail();
        let found = lookup.lookup(
            at,
            enclosing,
            &path,
            global,
            ast.decls.get(using).name(),
            LookupKind::All,
        );
        if let Some(previous_refusal) = previous_refusal {
            view.refuse(previous_refusal);
        }
        lookup.verifying_forwarder_usings.borrow_mut().remove(&using);
        let Ok(Some(found)) = found else { return false };
        let crate::lookup::NsLookupResult::Found(entries) = found.found else { return false };
        let shadows = ast.using_shadows(using);
        entries.len() == shadows.len()
            && found.forwarded.is_empty()
            && found.new_namespaces.is_empty()
            && shadows.into_iter().all(|shadow| {
                let named = ast.shadow_named(shadow);
                let entity = ast.first(ast.strip_shadow(shadow));
                entries.iter().any(|entry| {
                    ast.first(entry.decl) == entity
                        && named == ast.shadow_using(entry.found).map(|_| entry.found)
                })
            })
    }

    #[expect(clippy::too_many_arguments, reason = "per-entry direct lookup helper in a split")]
    fn collect_direct_entry(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        holder: NsRef,
        original: DeclId,
        entry: DeclId,
        name: DeclName,
        limit: LookupLimit,
        entries: &mut ExactCandidates,
    ) {
        let view = &lookup.view;
        let ast = view.ast;
        let Some(exact) = &view.exact else { return };
        let mut visible = None;
        let mut uncertain_elab = None;
        let mut other_side = false;
        let tag_table = is_tag_kind(ast.decls.get(ast.strip_shadow(entry)).kind())
            .then(|| view.layout_evidence())
            .flatten();
        for raw in ast.redecls_of(entry) {
            let decl = ast.decls.get(raw);
            if decl.has(DeclFlags::INVALID) || !view.ordinary_in(raw, original) {
                continue;
            }
            let written = ast.shadow_using(raw).unwrap_or(raw);
            let scope = match self.decl_scope(ast, exact.sm, written) {
                Ok(scope) => scope,
                Err(err) => {
                    view.refuse(err);
                    continue;
                }
            };
            // Declaration-id edits are checked against their earlier
            // owning declarations. A qualified definition does not
            // create a declaration in its lexical namespace.
            if self.original(scope) != original {
                continue;
            }
            if scope != holder {
                other_side = true;
                continue;
            }
            if visible.is_none()
                && ast.module_visible_redecl(raw, lookup.module_visibility()) == Some(raw)
                && view.before_limit(raw, limit)
            {
                let elab_declared = tag_table.is_some_and(|table| {
                    table.by_name.get(&name).into_iter().flatten().any(|&index| {
                        matches!(
                            table.uses[index as usize].outcome,
                            ElaboratedOutcome::Declared(declared) if declared == raw
                        )
                    })
                });
                if elab_declared && (matches!(holder, NsRef::New(_)) || !self.directives.is_empty())
                {
                    uncertain_elab.get_or_insert(raw);
                } else {
                    visible = Some(raw);
                }
            }
        }
        if let Some(raw) = visible.or(uncertain_elab) {
            // Admission reports the conflicting declarations after resolving
            // the functions in the nominated side. Regular lookup still
            // requires an unsplit declaration chain.
            let forwarder_function = lookup.reading_forwarder.get()
                && matches!(
                    ast.decls.get(raw).kind(),
                    DeclKind::Function | DeclKind::FunctionTemplate
                );
            if other_side
                && !forwarder_function
                && (!ast.all_redecls_c_language_linkage(raw)
                    || ast.c_language_linkage_entity_has_default_arg(raw))
            {
                view.refuse(NsViewError::SplitRedeclaration(raw));
            } else if !forwarder_function
                // Alias templates cannot be specialized or explicitly
                // instantiated (`[temp.alias]`).
                && matches!(
                    ast.decls.get(raw).kind(),
                    DeclKind::FunctionTemplate
                        | DeclKind::ClassTemplate
                        | DeclKind::VarTemplate
                )
                && let Err(err) =
                    self.check_template_specs_owner(ast, exact.sm, ast.first(raw), holder)
            {
                view.refuse(err);
            } else if visible.is_none() {
                view.refuse(NsViewError::Unanswerable(raw));
            } else if ast.shadow_using(raw).is_some() {
                // Use its own source point and identity, but a using
                // shadow's target set may change when its owner splits.
                view.refuse(NsViewError::Unanswerable(raw));
            } else {
                entries.raw.push(raw);
            }
        }
    }

    pub(super) fn edges(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        ns: NsRef,
        limit: LookupLimit,
        mut visit: impl FnMut(SplitNomination),
    ) {
        let view = &lookup.view;
        let ast = view.ast;
        let Some(exact) = &view.exact else { return };
        let site_opt = match limit {
            LookupLimit::Site(site) => {
                Some((exact.sm.expansion_loc(site.at), site.before_boundary))
            }
            LookupLimit::EndOfTu => None,
            LookupLimit::Decl(_) | LookupLimit::BeforeDeclIndex(_) => return,
        };
        let ns = self.canonical(ns);
        for holder in std::iter::once(ns).chain(self.inline_set(ast, ns)) {
            let mut emit = |directive, target| {
                visit(SplitNomination { scope: holder, directive, target });
            };
            for (half, original) in self.halves(holder) {
                let mut written = Vec::new();
                view.directive_decls_of(original, &mut written);
                for directive in written {
                    if ast.decls.get(directive).has(DeclFlags::IMPLICIT) {
                        let Some(target) = ast.using_target(directive) else {
                            view.refuse(NsViewError::Unanswerable(directive));
                            continue;
                        };
                        let anon = view.ns_primary(target);
                        let Some(child) = self.child_of_half(half, anon) else { continue };
                        if self.parent(ast, child) == Some(holder)
                            && self.opening_before(lookup, anon, child, limit).is_some()
                        {
                            emit(SplitDirectiveId::Written(directive), child);
                        }
                        continue;
                    }
                    let scope = match self.decl_scope(ast, exact.sm, directive) {
                        Ok(scope) => scope,
                        Err(err) => {
                            view.refuse(err);
                            continue;
                        }
                    };
                    if scope != half || !view.before_limit(directive, limit) {
                        continue;
                    }
                    match self.written_target(lookup, directive) {
                        Ok(target) => emit(SplitDirectiveId::Written(directive), target),
                        Err(error) => view.refuse(error),
                    }
                }
            }
            if let Some(added) = self.directives.get(&holder) {
                for directive in added {
                    if let Some((site_at, before_boundary)) = site_opt
                        && !inserted_before_site(
                            exact.sm,
                            directive.at,
                            directive.starts_segment,
                            site_at,
                            before_boundary,
                        )
                    {
                        if directive.at == site_at {
                            continue;
                        }
                        break;
                    }
                    emit(directive.id, directive.target);
                }
            }
        }
    }

    fn written_target(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        decl: DeclId,
    ) -> Result<NsRef, NsViewError> {
        if let Some(target) = self.written_targets.borrow().get(&decl).copied() {
            return target;
        }
        // Re-entering the same declaration is a proof failure, even if
        // malformed source locations suggest that it precedes itself.
        let refuse = NsViewError::Unanswerable(decl);
        self.written_targets.borrow_mut().insert(decl, Err(refuse));
        let target = self.resolve_written_target(lookup, decl);
        self.written_targets.borrow_mut().insert(decl, target);
        target
    }

    fn resolve_written_target(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        decl: DeclId,
    ) -> Result<NsRef, NsViewError> {
        let view = &lookup.view;
        let ast = view.ast;
        let refuse = NsViewError::Unanswerable(decl);
        let exact = view.exact.as_ref().ok_or(refuse)?;
        let scope = self.decl_scope(ast, exact.sm, decl)?;
        let alias = ast.decls.get(decl).kind() == DeclKind::NamespaceAlias;
        let (written, original) = if alias {
            (view.alias_written(decl), view.ns_primary(decl))
        } else {
            let target = ast.using_target(decl).ok_or(refuse)?;
            (view.directive_written(decl), view.ns_primary(target))
        };
        let Written::Known { names, global, .. } = written else { return Err(refuse) };
        let path: Vec<_> = names
            .iter()
            .rev()
            .copied()
            .map(DeclName::as_ident)
            .collect::<Option<_>>()
            .ok_or(refuse)?;
        let at = ast.decl_extent(decl).ok_or(refuse)?.name.lo;
        if let Some((_, path)) = self.retained_directives.iter().find(|(id, _)| *id == decl) {
            let target = lookup.resolve_split_nomination(scope, at, false, path, true)?;
            if target == Some(NsRef::Real(original))
                && lookup.path(NsRef::Real(original))?.as_ref() == Some(path)
            {
                return Ok(NsRef::Real(original));
            }
            return Err(refuse);
        }
        if let Some(respelled) = self.respelled.get(&decl) {
            let target = self.resolve_respelled(
                lookup,
                decl,
                (scope, at),
                original,
                respelled,
                (&path, global),
            )?;
            self.renamed.borrow_mut().insert(decl);
            return Ok(target);
        }
        let (target, inferred) = self.read_written_nomination(
            lookup,
            decl,
            (scope, at),
            original,
            alias,
            (&path, global),
        )?;
        if inferred {
            self.renamed.borrow_mut().insert(decl);
        }
        Ok(target)
    }

    /// The nomination of written directive or alias `decl` by its text, or by
    /// a respelling the split infers (`true`): to a wholly renamed target, or
    /// to a directive's retained part.
    fn read_written_nomination(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        decl: DeclId,
        (scope, at): (NsRef, Loc),
        original: DeclId,
        alias: bool,
        (path, global): (&[Symbol], bool),
    ) -> Result<(NsRef, bool), NsViewError> {
        let refuse = NsViewError::Unanswerable(decl);
        if let Some(target) = lookup.resolve_split_nomination(scope, at, false, path, global)?
            && self.is_part(target, original)
        {
            return Ok((target, false));
        }
        // A wholly renamed target can resolve by its rooted path or a
        // visible relative tail. A divided using-directive can use its
        // retained part when the rooted path proves it at the directive.
        // A site-bounded split lacks the opening evidence for either case.
        if !self.bounded
            && at.is_file()
            && !self.dangling.contains(&decl)
            && let Some(nominee) = self
                .renamed_whole(lookup, original)
                .or_else(|| if alias { None } else { self.retained_part(original) })
        {
            let mut reachable = false;
            if let Some(full) = lookup.path(nominee)?
                && lookup.resolve_split_nomination(scope, at, false, &full, true)? == Some(nominee)
            {
                reachable = true;
            }
            if !reachable && matches!(nominee, NsRef::New(_)) {
                let tail = lookup.tail_path(nominee)?;
                for i in 0..tail.len() {
                    if lookup.resolve_split_nomination(scope, at, false, &tail[i..], false)?
                        == Some(nominee)
                    {
                        reachable = true;
                        break;
                    }
                }
            }
            if reachable {
                return Ok((nominee, true));
            }
        }
        Err(refuse)
    }

    /// The nomination of written using-directive `decl` under the client's
    /// respelling (WP-5432). Kiln resolves both the target path and the
    /// respelled nomination at the directive itself, in this projection: the
    /// target must be the retained or moved part of the original nominee and
    /// the respelled nomination must find exactly it.
    fn resolve_respelled(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        decl: DeclId,
        (scope, at): (NsRef, Loc),
        original: DeclId,
        respelled: &RespelledDirective,
        (path, global): (&[Symbol], bool),
    ) -> Result<NsRef, NsViewError> {
        use SplitDirectiveRespellingConflict as C;
        let conflict = |c: fn(DeclId) -> C| NsViewError::InvalidDirectiveRespelling(c(decl));
        // A directive the split already reads by an inferred respelling has
        // that respelling as its contract (WP-5136): a second one is refused.
        if matches!(
            self.read_written_nomination(
                lookup,
                decl,
                (scope, at),
                original,
                false,
                (path, global)
            ),
            Ok((_, true))
        ) {
            return Err(conflict(C::InferredRespelling));
        }
        let target = lookup
            .resolve_split_nomination(scope, at, false, &respelled.target, true)?
            .ok_or_else(|| conflict(C::WrongTarget))?;
        if lookup.path(target)?.as_deref() != Some(respelled.target.as_slice()) {
            return Err(conflict(C::WrongTarget));
        }
        if !self.is_part(target, original) {
            return Err(conflict(C::ForeignTarget));
        }
        if lookup.resolve_split_nomination(
            scope,
            at,
            false,
            &respelled.written,
            respelled.rooted,
        )? != Some(target)
        {
            return Err(conflict(C::WrongTarget));
        }
        Ok(target)
    }

    /// The part of namespace `primary` that stays on the retained side, when
    /// the split affects the namespace and some opening or segment of it
    /// stays.
    fn retained_part(&self, primary: DeclId) -> Option<NsRef> {
        let kept = NsRef::Real(primary);
        (self.affected_primaries.contains(&primary)
            && self.ns_starts.get(&kept).is_some_and(|starts| !starts.is_empty()))
        .then_some(kept)
    }

    /// The destination of namespace `primary` when the split moves it whole:
    /// the moved part has an opening, and [`Self::retained_emptiness`] proves
    /// that nothing of it stays on the retained side.
    fn renamed_whole(&self, lookup: &NamespaceLookupAt<'_, '_>, primary: DeclId) -> Option<NsRef> {
        let moved = self
            .by_original
            .get(&primary)
            .copied()
            .filter(|ns| self.ns_starts.get(ns).is_some_and(|starts| !starts.is_empty()))?;
        matches!(self.retained_emptiness(lookup, primary), Ok(SplitNomineeEmptiness::Empty))
            .then_some(moved)
    }

    pub(super) fn retained_directive_path(&self, decl: DeclId) -> Option<&[Symbol]> {
        self.retained_directives.iter().find(|(id, _)| *id == decl).map(|(_, path)| path.as_slice())
    }

    pub(super) fn namespace(
        &self,
        lookup: &NamespaceLookupAt<'_, '_>,
        target: NsRef,
    ) -> Result<NsRef, NsViewError> {
        match target {
            NsRef::New(i) if (i as usize) < self.destinations.len() => Ok(target),
            NsRef::New(i) => Err(NsViewError::NoSuchNewNs(i)),
            NsRef::Real(d) => {
                lookup.view.check_decl(d)?;
                if lookup.view.ast.decls.get(d).kind() == DeclKind::NamespaceAlias {
                    self.written_target(lookup, d)
                } else {
                    lookup.view.check_ns(target).map(|ns| self.canonical(ns))
                }
            }
        }
    }
}

/// The namespace that `namespace name {` written directly in namespace
/// `holder` reopens, other than `original` itself.
fn existing_child(ast: &Ast, holder: DeclId, original: DeclId, name: DeclName) -> Option<DeclId> {
    let holder = ast.primary_context(holder);
    if ast.is_anonymous_namespace(original) {
        return ast.namespace_defs().map(|def| ast.primary_context(def.decl)).find(|&d| {
            d != original && ast.is_anonymous_namespace(d) && semantic_namespace(ast, d) == holder
        });
    }
    ast.lookup_local(holder, name).iter_with_flags().find_map(|(entry, flags)| {
        let primary = (ast.decls.get(entry).kind() == DeclKind::Namespace
            && !flags.contains(LookupFlags::VIA_INLINE))
        .then(|| ast.primary_context(entry))?;
        (primary != original && semantic_namespace(ast, primary) == holder).then_some(primary)
    })
}

fn collect_explicit_segments(
    ast: &Ast,
    sm: &SourceManager,
    root: Option<DeclId>,
    segments: &[SplitSegment],
) -> Result<(DeclId, HashMap<DeclId, Vec<RawSegment>>), NsViewError> {
    if segments.is_empty() {
        return Err(NsViewError::Unanswerable(ast.tu));
    }
    let mut by_opening: HashMap<DeclId, Vec<RawSegment>> = HashMap::new();
    let mut original_root = None;
    for &seg in segments {
        let Some(def) = ast.namespace_def(seg.opening) else {
            return Err(NsViewError::Unanswerable(seg.opening));
        };
        let Some(root_def) = root_namespace_def(ast, def, root) else {
            return Err(NsViewError::Unanswerable(seg.opening));
        };
        let root_primary = ast.primary_context(root_def.decl);
        if original_root.is_some_and(|r| r != root_primary) {
            return Err(NsViewError::Unanswerable(seg.opening));
        }
        original_root = Some(root_primary);
        by_opening.entry(seg.opening).or_default().push((seg.start, seg.end, seg.side));
    }
    let original_root = original_root.ok_or(NsViewError::Unanswerable(ast.tu))?;
    for (&opening, segs) in &by_opening {
        if segs.is_empty() || segs[0].0.is_some() || segs.last().is_some_and(|s| s.1.is_some()) {
            return Err(NsViewError::Unanswerable(opening));
        }
        let mut prev_cut = None;
        for pair in segs.windows(2) {
            let (Some(b1), Some(b2)) = (pair[0].1, pair[1].0) else {
                return Err(NsViewError::Unanswerable(opening));
            };
            if b1 != b2 || prev_cut.is_some_and(|p| !loc_lt(sm, p, b1)) {
                return Err(NsViewError::Unanswerable(opening));
            }
            prev_cut = Some(b1);
        }
    }
    let mut group_members: HashMap<DeclId, Vec<DeclId>> = HashMap::new();
    for def in ast.namespace_defs() {
        if root_namespace_def(ast, def, Some(original_root)).is_some() {
            group_members.entry(def.first_decl).or_default().push(def.decl);
        }
    }
    for members in group_members.values() {
        let mut canonical: Option<Vec<RawSegment>> = None;
        for &decl in members {
            if let Some(segs) = by_opening.get(&decl) {
                if let Some(prev) = &canonical {
                    if prev != segs {
                        return Err(NsViewError::Unanswerable(decl));
                    }
                } else {
                    canonical = Some(segs.clone());
                }
            }
        }
        if let Some(segs) = canonical {
            for &decl in members {
                by_opening.entry(decl).or_insert_with(|| segs.clone());
            }
        }
    }
    Ok((original_root, by_opening))
}

/// The root opening that holds opening `def`: the enclosing opening of
/// namespace `root`, or the outermost enclosing opening without one.
fn root_namespace_def(
    ast: &Ast,
    mut def: NamespaceDef,
    root: Option<DeclId>,
) -> Option<NamespaceDef> {
    loop {
        if root == Some(ast.primary_context(def.decl)) {
            return Some(def);
        }
        let parent = skip_cxx_linkage(ast, def.parent);
        if parent == ast.tu {
            return root.is_none().then_some(def);
        }
        def = ast.namespace_def(parent)?;
    }
}

fn skip_cxx_linkage(ast: &Ast, mut d: DeclId) -> DeclId {
    while ast.decls.get(d).kind() == DeclKind::LinkageSpec
        && ast.decls.scope(d).is_some_and(|s| s.linkage_lang() == Some(LinkageLang::Cxx))
    {
        let Some(parent) = ast.decls.lexical_ctx(d) else { break };
        if parent == d {
            break;
        }
        d = parent;
    }
    d
}

fn verify_child_alignment(
    ast: &Ast,
    sm: &SourceManager,
    child: DeclId,
    parent: &OpeningPlan,
    child_segs: &[(Option<Loc>, Option<Loc>, SplitSide)],
) -> Result<(), NsViewError> {
    let refuse = || NsViewError::Unanswerable(child);
    let (lo, hi) = decl_file_span(ast, sm, child).ok_or_else(refuse)?;
    let entry_side = parent.side_at_entry(sm, lo);
    let exit_side = parent.side_at_exit(sm, hi);
    if child_segs[0].2 != entry_side || child_segs.last().is_none_or(|s| s.2 != exit_side) {
        return Err(refuse());
    }
    let parent_inner: Vec<_> = parent
        .segments
        .windows(2)
        .filter_map(|pair| {
            let cut = pair[1].start?;
            (loc_lt(sm, lo, cut) && loc_lt(sm, cut, hi)).then_some((
                cut,
                pair[0].side,
                pair[1].side,
            ))
        })
        .collect();
    if parent_inner.is_empty() {
        return Ok(());
    }
    let child_cuts: Vec<_> =
        child_segs.windows(2).filter_map(|pair| Some((pair[1].0?, pair[0].2, pair[1].2))).collect();
    if parent_inner != child_cuts {
        return Err(refuse());
    }
    Ok(())
}

/// The declaration whose text places `d`: its pattern for an instantiation
/// that writes no text of its own, and `d` otherwise.
fn written_pattern(ast: &Ast, d: DeclId) -> DeclId {
    if let Some((_, spec)) = ast.spec_info(d)
        && matches!(spec.kind, SpecKind::ImplicitInstantiation | SpecKind::Undeclared)
    {
        return spec.template;
    }
    split_instantiation_pattern(ast, d).unwrap_or(d)
}

/// The written pattern of a synthesized declaration in a split opening.
/// An explicit-instantiation directive owns its own written occurrence,
/// even when its extent is unavailable.
fn split_instantiation_pattern(ast: &Ast, d: DeclId) -> Option<DeclId> {
    if ast.decl_extent(d).is_some() || ast.decls.get(d).misc().expl_inst_directive() {
        return None;
    }
    if let Some((_, member)) = ast.member_spec_info(ast.first(d))
        && member.kind != SpecKind::ExplicitSpecialization
    {
        return Some(member.instantiated_from);
    }
    let (_, spec) = ast.spec_info(d)?;
    (matches!(
        spec.kind,
        SpecKind::ExplicitInstantiationDeclaration | SpecKind::ExplicitInstantiationDefinition
    ) && ast.redecls_of(d).any(|r| ast.decls.get(r).misc().expl_inst_directive()))
    .then_some(spec.template)
}

/// Whether `d` writes no source text of its own and follows its written
/// pattern in a split. This includes instantiated members and backing
/// specializations of separately written explicit-instantiation directives.
#[must_use]
pub fn is_split_instantiation_backing(ast: &Ast, d: DeclId) -> bool {
    split_instantiation_pattern(ast, d).is_some()
}

/// Each file span used to place declaration `d` against the boundaries of a
/// cut namespace opening. Shared by the straddle scan and `OpeningSplit::decl_scope`.
/// A recorded extent with missing or unordered file locations yields `None`.
/// A declaration without an extent of its own can share its carrier's span.
#[must_use]
pub fn split_decl_file_spans(ast: &Ast, sm: &SourceManager, d: DeclId) -> Vec<Option<(Loc, Loc)>> {
    let mut rows: Vec<_> =
        ast.decl_extents.rows_of(d).map(|e| extent_file_span(sm, e.full)).collect();
    if rows.is_empty()
        && let Some(span) = decl_file_span(ast, sm, d)
    {
        rows.push(Some(span));
    }
    rows
}

fn decl_file_span(ast: &Ast, sm: &SourceManager, d: DeclId) -> Option<(Loc, Loc)> {
    let ext = ast
        .decl_extent(d)
        .or_else(|| ast.described_template(d).and_then(|t| ast.decl_extent(t)))
        .or_else(|| ast.template_info(d).and_then(|t| t.pattern).and_then(|p| ast.decl_extent(p)))
        .or_else(|| ast.decls.binding_decomp(d).and_then(|v| ast.decl_extent(v)))
        .or_else(|| indirect_field_extent(ast, d))?;
    extent_file_span(sm, ext.full)
}

/// The declaration extent covering an `IndirectField` (`[class.union.anon]/1`):
/// the anonymous-union object at the head of its chain, or the outermost
/// enclosing anonymous record when only the record carries an extent.
fn indirect_field_extent(ast: &Ast, d: DeclId) -> Option<&crate::decl_extents::DeclExtent> {
    if ast.decls.get(d).kind() != DeclKind::IndirectField {
        return None;
    }
    let mut chain = ast.lists.iter::<DeclId>(ast.indirect_field_chain(d));
    let first = chain.next()?;
    if let Some(ext) = ast.decl_extent(first) {
        return Some(ext);
    }
    let leaf = chain.last().unwrap_or(first);
    let mut cur = ast.decls.get(leaf).ctx()?;
    let mut outer_anon = None;
    for _ in 0..CHAIN_BOUND {
        if ast.is_anonymous_record(cur) {
            outer_anon = Some(cur);
            let Some(next) = ast.decls.get(cur).ctx() else { break };
            cur = next;
        } else {
            break;
        }
    }
    outer_anon.and_then(|rec| ast.decl_extent(rec))
}

fn extent_file_span(sm: &SourceManager, span: Span) -> Option<(Loc, Loc)> {
    let lo = sm.expansion_loc(span.lo);
    let hi = if span.hi.is_macro() { sm.expansion_span(span.hi).hi } else { span.hi };
    (lo.is_file()
        && hi.is_file()
        && sm.entry_bounds(lo).is_some()
        && sm.entry_bounds(hi).is_some()
        && loc_le(sm, lo, hi))
    .then_some((lo, hi))
}

/// Where a directive a stub or respelling names sorts in translation-unit
/// order: its name, or its location when it has no written name. An
/// identifier outside the unit sorts first.
fn directive_order_loc(ast: &Ast, directive: DeclId) -> Loc {
    if directive.index() as usize > ast.decls.len() {
        return Loc::INVALID;
    }
    ast.decl_extent(directive)
        .map(|ext| ext.name.lo)
        .filter(|loc| loc.is_valid())
        .unwrap_or_else(|| ast.decls.get(directive).loc())
}

/// The retained-nominee stubs and the client directive respellings of a
/// split in the order every projection and requalification session takes
/// them in (WP-5435): translation-unit order of their directives, then
/// declaration ID; stubs of one directive then by site, identifier and path.
/// Which stub or respelling a refusal names therefore does not depend on
/// the order the caller lists them in. Two respellings of one directive are
/// refused either way.
#[must_use]
pub fn split_directive_inputs_in_tu_order<'s>(
    ast: &Ast,
    sm: &SourceManager,
    stubs: &[SplitRetainedStub<'s>],
    respellings: &[SplitDirectiveRespelling<'s>],
) -> (Vec<SplitRetainedStub<'s>>, Vec<SplitDirectiveRespelling<'s>>) {
    let by_directive = |a: DeclId, b: DeclId| {
        tu_cmp(sm, directive_order_loc(ast, a), directive_order_loc(ast, b)).then_with(|| a.cmp(&b))
    };
    let mut stubs = stubs.to_vec();
    stubs.sort_by(|a, b| {
        by_directive(a.directive, b.directive)
            .then_with(|| tu_cmp(sm, a.at, b.at))
            .then_with(|| a.id.cmp(&b.id))
            .then_with(|| a.path.cmp(b.path))
    });
    let mut respellings = respellings.to_vec();
    respellings.sort_by(|a, b| by_directive(a.directive, b.directive));
    (stubs, respellings)
}

fn loc_lt(sm: &SourceManager, a: Loc, b: Loc) -> bool {
    if a == b {
        return false;
    }
    if sm.same_entry_distance(a, b).is_some() {
        return true;
    }
    if sm.same_entry_distance(b, a).is_some() {
        return false;
    }
    is_before_in_tu(sm, a, b)
}

fn loc_le(sm: &SourceManager, a: Loc, b: Loc) -> bool {
    a == b || loc_lt(sm, a, b)
}

fn strictly_after(sm: &SourceManager, later: Loc, site: Loc) -> bool {
    [site, later]
        .into_iter()
        .all(|at| at.is_file() && sm.offset_of(at).is_some_and(|(file, _)| !sm.is_virtual(file)))
        && loc_lt(sm, site, later)
}

fn opening_strictly_after(ast: &Ast, sm: &SourceManager, def: NamespaceDef, site: Loc) -> bool {
    !def.not_spelled
        && def.rbrace.is_some()
        && ast.modules.owner(def.decl).unit == 0
        && !ast.modules.is_merged_into_main(def.decl)
        && strictly_after(sm, def.namespace_kw, site)
}

fn reopen_before_limit(sm: &SourceManager, ast: &Ast, at: Loc, limit: LookupLimit) -> bool {
    match limit {
        LookupLimit::Decl(d) => {
            let loc = ast.decls.get(d).loc();
            loc.is_valid() && loc_le(sm, at, loc)
        }
        LookupLimit::BeforeDeclIndex(_) => false,
        LookupLimit::Site(site) => {
            let site_at = sm.expansion_loc(site.at);
            loc_lt(sm, at, site_at) || (!site.before_boundary && at == site_at)
        }
        LookupLimit::EndOfTu => true,
    }
}

fn boundary_rank(side: Option<BoundarySide>) -> u8 {
    match side {
        Some(BoundarySide::EndsSegment) => 0,
        None => 1,
        Some(BoundarySide::StartsSegment) => 2,
    }
}

fn directive_tie_rank(id: SplitDirectiveId) -> (u8, u64) {
    match id {
        SplitDirectiveId::Written(d) => (0, u64::from(d.index())),
        SplitDirectiveId::Inserted(i) => (1, i as u64),
        SplitDirectiveId::Guarded(g) => (2, g),
    }
}

fn side_of_ns(ns: NsRef) -> SplitSide {
    match ns {
        NsRef::Real(_) => SplitSide::Retained,
        NsRef::New(_) => SplitSide::Moved,
    }
}

fn side_rank(side: SplitSide) -> u8 {
    match side {
        SplitSide::Retained => 0,
        SplitSide::Moved => 1,
    }
}

fn opening_contains_loc(ast: &Ast, sm: &SourceManager, opening: DeclId, at: Loc) -> bool {
    ast.namespace_def(opening).is_some_and(|def| {
        def.rbrace.is_some_and(|end| {
            let after_open = is_before_in_tu(sm, def.lbrace, at)
                || (def.lbrace.is_macro() && sm.expansion_loc(def.lbrace) == at);
            let before_close =
                is_before_in_tu(sm, at, end) || (end.is_macro() && sm.expansion_loc(end) == at);
            after_open && before_close
        })
    })
}

fn sort_and_dedup_redeclarations(sm: &SourceManager, entries: &mut Vec<SplitRedeclaration>) {
    entries.sort_by(|a, b| {
        tu_cmp(sm, a.span.lo, b.span.lo)
            .then_with(|| tu_cmp(sm, a.span.hi, b.span.hi))
            .then_with(|| a.decl.cmp(&b.decl))
            .then_with(|| side_rank(a.side).cmp(&side_rank(b.side)))
    });
    entries.dedup();
}

fn lexical_namespace(ast: &Ast, mut d: DeclId) -> DeclId {
    while !matches!(ast.decls.get(d).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
        let Some(parent) = ast.decls.lexical_ctx(d) else { return ast.tu };
        d = parent;
    }
    d
}

impl NamespaceLookupAt<'_, '_> {
    /// Whether a directive inserted outside the original scope's openings
    /// adds a route to `target` in this split.
    pub fn has_external_inserted_route(&self, target: NsRef, original_scope: DeclId) -> bool {
        self.split.as_ref().is_some_and(|split| {
            split.directives.iter().any(|(&scope, directives)| {
                !split.is_part(scope, original_scope)
                    && directives.iter().any(|d| {
                        d.target == target && !matches!(d.id, SplitDirectiveId::Written(_))
                    })
            })
        })
    }

    /// Checks the prospective moved counterpart of the retained nested
    /// namespace `retained` across the complete observing unit. An empty
    /// namespace can still have openings and participate in name lookup.
    ///
    /// # Errors
    /// The namespace or its placement, aliases, directives, or imported
    /// provenance cannot be established. A prefix view cannot prove emptiness.
    pub fn split_nominee_emptiness(
        &self,
        retained: DeclId,
    ) -> Result<SplitNomineeEmptiness, NsViewError> {
        let view = &self.view;
        view.check_decl(retained)?;
        let split = self.split.as_ref().ok_or(NsViewError::Unanswerable(retained))?;
        view.take_fail();
        let empty = split.nominee_emptiness(self, view.ast.primary_context(retained))?;
        view.finish(empty)
    }

    /// Checks that nothing of namespace `nominee` (any opening of it) stays
    /// in its retained part, across the complete observing unit: no
    /// forwarder, added directive, declaration, alias, written directive or
    /// using-declaration, nested namespace opening, opening, segment or
    /// reopening. `Empty` means the edited unit has no retained namespace of
    /// this name, so no lookup can find it. A written directive or alias is
    /// read as nominating the moved namespace by a respelling
    /// ([`Self::split_directive_renamed`]) only when this proof is `Empty`:
    /// both answers come from the same check.
    ///
    /// # Errors
    /// The view is not a split projection, the split is site-bounded, the
    /// unit imports a module, an opening of `nominee` has no opening plan
    /// (it is outside the renamed namespace), or a member's placement cannot
    /// be established.
    pub fn split_retained_emptiness(
        &self,
        nominee: DeclId,
    ) -> Result<SplitNomineeEmptiness, NsViewError> {
        self.view.check_decl(nominee)?;
        let split = self.split.as_ref().ok_or(NsViewError::Unanswerable(nominee))?;
        split.retained_emptiness(self, self.view.ast.primary_context(nominee))
    }

    /// The number of retained-emptiness walks this split has run, and the
    /// number of primaries whose proof it holds now. Each walk is kept until
    /// an input of the proof changes, so a query reuses it. Test support.
    #[doc(hidden)]
    #[must_use]
    pub fn split_retained_proof_walks(&self) -> (u32, usize) {
        self.split.as_ref().map_or((0, 0), |split| {
            (split.retained_walks.get(), split.retained_proofs.borrow().len())
        })
    }

    /// Resolves a namespace nomination at one site in an in-place segment split.
    /// The caller certifies the opening, cut and insertion boundaries as for
    /// [`Self::with_split_segments`]. If a later opening prevents constructing
    /// the complete view, the query can use only the prefix that reaches the
    /// site. The prefix cannot escape this query. A resulting `New` namespace
    /// belongs to this answer's projection.
    ///
    /// # Errors
    /// Returns a refusal if the projection or lookup at this site is uncertain.
    /// Recovery requires a strictly later file-spelled opening, unchanged
    /// in-place ordering, and no earlier or unplaced module or snapshot input.
    pub fn lookup_split_namespace_at(
        ast: &Ast,
        sm: &SourceManager,
        segments: &[SplitSegment],
        new_root: Symbol,
        directives: &[SplitUsingDirective<'_>],
        (at, enclosing): (Loc, DeclId),
        (path, rooted): (&[Symbol], bool),
    ) -> Result<Option<NsRef>, NsViewError> {
        let error =
            match NamespaceLookupAt::with_split_segments(ast, sm, segments, new_root, directives) {
                Ok(lookup) => {
                    return lookup.lookup_namespace_path_at(
                        at,
                        enclosing,
                        path,
                        rooted,
                        LookupKind::Namespace,
                    );
                }
                Err(error @ NsViewError::Unanswerable(d))
                    if ast
                        .namespace_def(d)
                        .is_some_and(|def| opening_strictly_after(ast, sm, def, at)) =>
                {
                    error
                }
                Err(error) => return Err(error),
            };
        if sm.has_snapshot_prefix()
            || ast.decl_extents.module_decls().iter().any(|d| !strictly_after(sm, d.full.lo, at))
            // The module table records loaded dependencies but does not
            // associate each with its visibility point (including implicit
            // header-unit imports).
            || ast.modules.units.first().is_some_and(|unit| !unit.imports.is_empty())
        {
            return Err(error);
        }
        let mut lookup = NamespaceLookupAt::new(ast, sm, &NsCounterfactual::NONE)?;
        lookup.split = Some(Box::new(OpeningSplit::with_segments_through(
            ast,
            sm,
            None,
            segments,
            new_root,
            Some(at),
        )?));
        let directives: Vec<_> =
            directives.iter().copied().filter(|d| !strictly_after(sm, d.at, at)).collect();
        lookup.add_split_directives(sm, &directives)?;
        lookup.lookup_namespace_path_at(at, enclosing, path, rooted, LookupKind::Namespace)
    }

    /// Returns the split redeclarations on the opposite side of `decl` when
    /// this view is an in-place namespace split and `decl`'s entity has
    /// participating declarations on both `Retained` and `Moved` sides
    /// (WP-5198).
    ///
    /// When `decl` itself lies outside the split namespace tree (for example,
    /// an out-of-line qualified definition at translation-unit scope) or spans
    /// both sides, returns all participating declarations across both sides.
    /// Returns [`SplitRedeclarations::NotApplicable`] on a non-split view, and
    /// an empty [`SplitRedeclarations::Opposite`] when `decl`'s entity is not
    /// split across sides.
    ///
    /// # Errors
    /// Returns [`NsViewError::NoSuchDecl`] when `decl` is invalid or
    /// [`NsViewError::Unanswerable`] when required source-span evidence is
    /// unavailable in a split view.
    pub fn split_redeclarations(&self, decl: DeclId) -> Result<SplitRedeclarations, NsViewError> {
        let Some(split) = &self.split else {
            return Ok(SplitRedeclarations::NotApplicable);
        };
        self.view.check_decl(decl)?;
        let exact = self.view.exact.as_ref().ok_or(NsViewError::Unanswerable(decl))?;
        let side = split.decl_side(self.view.ast, exact.sm, decl)?;
        self.split_redeclarations_from_side(decl, side)
    }

    /// Returns the split redeclarations of `decl`'s entity filtered relative to
    /// `site_side` (`Some(side)` keeps only entries on `side.opposite()`;
    /// `None` keeps entries on both sides) in deterministic translation-unit
    /// order (WP-5198).
    ///
    /// Returns [`SplitRedeclarations::NotApplicable`] on a non-split view, and
    /// an empty [`SplitRedeclarations::Opposite`] when `decl`'s entity is not
    /// split across sides.
    ///
    /// # Errors
    /// Returns [`NsViewError::NoSuchDecl`] when `decl` is invalid or
    /// [`NsViewError::Unanswerable`] when required source-span evidence is
    /// unavailable in a split view.
    pub fn split_redeclarations_from_side(
        &self,
        decl: DeclId,
        site_side: Option<SplitSide>,
    ) -> Result<SplitRedeclarations, NsViewError> {
        let Some(split) = &self.split else {
            return Ok(SplitRedeclarations::NotApplicable);
        };
        self.view.check_decl(decl)?;
        let exact = self.view.exact.as_ref().ok_or(NsViewError::Unanswerable(decl))?;
        let mut entries = self.split_redeclarations_inner(split, exact.sm, decl, 0)?;
        if let Some(side) = site_side {
            let want = side.opposite();
            entries.retain(|e| e.side == want);
        }
        sort_and_dedup_redeclarations(exact.sm, &mut entries);
        Ok(SplitRedeclarations::Opposite(entries))
    }

    /// Returns the moved destination [`NsRef::New`] assigned to original
    /// semantic namespace `primary` in this split view, if any opening or
    /// segment of `primary` moved (WP-5178).
    #[must_use]
    pub fn split_moved_namespace(&self, primary: DeclId) -> Option<NsRef> {
        let split = self.split.as_ref()?;
        self.view.check_decl(primary).ok()?;
        split.moved_namespace(self.view.ast.primary_context(primary))
    }

    /// Returns which side of this split view a lexical site `(at, enclosing)`
    /// lies on (`Some(Moved)` or `Some(Retained)` inside the split namespace
    /// tree, `None` outside it or on a non-split view).
    #[must_use]
    pub fn split_site_side(&self, at: Loc, enclosing: DeclId) -> Option<SplitSide> {
        let split = self.split.as_ref()?;
        let exact = self.view.exact.as_ref()?;
        self.view.check_decl(enclosing).ok()?;
        split.site_side(self.view.ast, exact.sm, at, enclosing)
    }

    /// Returns which side of this split view declaration `decl` lies on
    /// (`Some(Moved)` or `Some(Retained)` when it lands on one side inside the
    /// split namespace tree, `None` outside it, on both sides, or on a
    /// non-split view).
    ///
    /// # Errors
    /// Returns [`NsViewError::NoSuchDecl`] when `decl` is invalid or
    /// [`NsViewError::Unanswerable`] when required span evidence is missing.
    pub fn split_decl_side(&self, decl: DeclId) -> Result<Option<SplitSide>, NsViewError> {
        let Some(split) = &self.split else {
            return Ok(None);
        };
        self.view.check_decl(decl)?;
        let exact = self.view.exact.as_ref().ok_or(NsViewError::Unanswerable(decl))?;
        split.decl_side(self.view.ast, exact.sm, decl)
    }

    fn split_redeclarations_inner(
        &self,
        split: &OpeningSplit,
        sm: &SourceManager,
        decl: DeclId,
        depth: usize,
    ) -> Result<Vec<SplitRedeclaration>, NsViewError> {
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
            | DeclKind::Field
            | DeclKind::IndirectField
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
            | DeclKind::ConstevalBlock
            | DeclKind::UnresolvedUsingValue
            | DeclKind::UnresolvedUsingTypename
            | DeclKind::UnresolvedUsingIfExists
            | DeclKind::UsingPack => Ok(Vec::new()),
            DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow | DeclKind::UsingEnum => {
                let target = ast.using_target(decl).ok_or(NsViewError::Unanswerable(decl))?;
                self.split_redeclarations_inner(split, sm, target, depth + 1)
            }
            DeclKind::Using => {
                let mut out = Vec::new();
                for shadow in ast.using_shadows(decl) {
                    out.extend(self.split_redeclarations_inner(split, sm, shadow, depth + 1)?);
                }
                Ok(out)
            }
            DeclKind::Namespace => {
                split.collect_namespace_split_redeclarations(ast, sm, ast.primary_context(decl))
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
                split.collect_entity_split_redeclarations(ast, sm, entity, primary_template)
            }
        }
    }

    /// The namespace that written using-directive or namespace alias
    /// `directive` nominates in this split projection: by its text or by a
    /// respelling to a wholly renamed namespace or a directive's retained part.
    ///
    /// # Errors
    /// The view is not a split projection, `directive` is not a written
    /// using-directive or namespace alias, or its nomination is unanswerable.
    pub fn split_directive_nominee(&self, directive: DeclId) -> Result<NsRef, NsViewError> {
        let split = self.split_directive(directive)?;
        self.view.take_fail();
        split.written_target(self, directive)
    }

    /// The immediate parent of the namespace that `directive` nominates
    /// in this split projection.
    ///
    /// # Errors
    /// As [`Self::split_directive_nominee`].
    pub fn split_directive_owner(&self, directive: DeclId) -> Result<NsRef, NsViewError> {
        let nominee = self.split_directive_nominee(directive)?;
        self.parent(nominee).ok_or(NsViewError::Unanswerable(directive))
    }

    /// The projected target of a written directive or namespace alias that
    /// the split reads by a respelling, or `None` when its text finds the
    /// target. [`Self::split_directive_respelling`] checks the spelling.
    ///
    /// # Errors
    /// The view is not a split projection, `directive` is not a written
    /// using-directive or namespace alias, or its nomination is unanswerable.
    pub fn split_directive_renamed(&self, directive: DeclId) -> Result<Option<NsRef>, NsViewError> {
        let split = self.split_directive(directive)?;
        self.view.take_fail();
        let nominee = split.written_target(self, directive)?;
        Ok(split.renamed.borrow().contains(&directive).then_some(nominee))
    }

    /// Written directives with a wholly moved or retained nominee and aliases
    /// with a wholly moved target, with their written-reference rows in table
    /// order. The row indexes are filtered before resolving any nomination.
    /// An ordinary projection returns an empty list.
    #[must_use]
    pub fn split_renamed_directive_candidates(&self) -> Vec<(WrittenRefId, DeclId)> {
        let Some(split) = &self.split else { return Vec::new() };
        let renamed: HashSet<DeclId> = split
            .by_original
            .keys()
            .copied()
            .filter(|&primary| split.renamed_whole(self, primary).is_some())
            .collect();
        let mut directive_nominees = renamed.clone();
        directive_nominees.extend(
            split
                .affected_primaries
                .iter()
                .copied()
                .filter(|&primary| split.retained_part(primary).is_some()),
        );
        if directive_nominees.is_empty() && split.respelled.is_empty() {
            return Vec::new();
        }
        let view = &self.view;
        let ast = view.ast;
        let udir_rows = ast.written_refs.using_directive_rows();
        let directives = udir_rows.iter().filter_map(|&id| {
            let directive = ast.written_refs.get(id).enclosing?;
            view.check_decl(directive).ok()?;
            let decl = ast.decls.get(directive);
            if decl.kind() != DeclKind::UsingDirective || decl.has(DeclFlags::IMPLICIT) {
                return None;
            }
            let nominee = view.ns_primary(ast.using_target(directive)?);
            (directive_nominees.contains(&nominee) || split.respelled.contains_key(&directive))
                .then_some((id, directive))
        });
        let alias_rows = ast.written_refs.namespace_alias_rows();
        let aliases = alias_rows.iter().filter_map(|&id| {
            let alias = ast.written_refs.get(id).enclosing?;
            view.check_decl(alias).ok()?;
            let decl = ast.decls.get(alias);
            if decl.kind() != DeclKind::NamespaceAlias || decl.has(DeclFlags::IMPLICIT) {
                return None;
            }
            renamed.contains(&view.ns_primary(alias)).then_some((id, alias))
        });
        let mut out: Vec<_> = directives.chain(aliases).collect();
        out.sort_by_key(|&(id, _)| id);
        out
    }

    /// The namespace that the nomination `path` (after `::` when `rooted`)
    /// finds when written in place of written using-directive or namespace
    /// alias `directive`'s nomination in this split projection, or `None` when
    /// it finds none.
    ///
    /// # Errors
    /// The view is not a split projection, `directive` is not a written
    /// using-directive or namespace alias, or the lookup is unanswerable.
    pub fn split_directive_respelling(
        &self,
        directive: DeclId,
        path: &[Symbol],
        rooted: bool,
    ) -> Result<Option<NsRef>, NsViewError> {
        let split = self.split_directive(directive)?;
        let refuse = NsViewError::Unanswerable(directive);
        let ast = self.view.ast;
        let exact = self.view.exact.as_ref().ok_or(refuse)?;
        let scope = split.decl_scope(ast, exact.sm, directive)?;
        let at = ast.decl_extent(directive).ok_or(refuse)?.name.lo;
        self.view.take_fail();
        self.resolve_split_nomination(scope, at, false, path, rooted)
    }

    /// Marks written using-directives and namespace aliases as dangling in
    /// this split projection. They resolve by text when the caller found no
    /// certifiable respelling. Call this on a freshly built projection before
    /// any query, because answers already given are never revisited.
    #[must_use]
    pub fn with_dangling_directives(
        mut self,
        directives: impl IntoIterator<Item = DeclId>,
    ) -> Self {
        if let Some(split) = &mut self.split {
            split.dangling.extend(directives);
            // Nominations read during construction (the respellings are
            // resolved eagerly) are read again.
            split.clear_lookup_memos();
            self.last_site.set(None);
            self.added_conflicts.take();
        }
        self
    }

    /// Whether `directive` is respelled by the client in this split
    /// projection ([`Self::with_respelled_split_segments`]).
    #[must_use]
    pub fn split_directive_respelled(&self, directive: DeclId) -> bool {
        self.split.as_ref().is_some_and(|split| split.respelled.contains_key(&directive))
    }

    fn split_directive(&self, directive: DeclId) -> Result<&OpeningSplit, NsViewError> {
        self.view.check_decl(directive)?;
        let decl = self.view.ast.decls.get(directive);
        match &self.split {
            Some(split)
                if matches!(decl.kind(), DeclKind::UsingDirective | DeclKind::NamespaceAlias)
                    && !decl.has(DeclFlags::IMPLICIT) =>
            {
                Ok(split)
            }
            _ => Err(NsViewError::Unanswerable(directive)),
        }
    }

    pub(super) fn add_split_directives(
        &mut self,
        sm: &SourceManager,
        directives: &[SplitUsingDirective<'_>],
    ) -> Result<(), NsViewError> {
        self.add_split_directives_and_guards(sm, directives, &[])
    }

    pub(super) fn add_split_directives_and_guards(
        &mut self,
        sm: &SourceManager,
        directives: &[SplitUsingDirective<'_>],
        guards: &[SplitGuardedImport<'_>],
    ) -> Result<(), NsViewError> {
        self.split.as_ref().expect("split lookup").check_omitted_inline_openings(self, sm)?;
        let mut ordered: Vec<_> = directives
            .iter()
            .copied()
            .enumerate()
            .map(|(index, directive)| (SplitDirectiveId::Inserted(index), directive))
            .collect();
        for &guard in guards {
            ordered.push((
                SplitDirectiveId::Guarded(guard.id),
                SplitUsingDirective {
                    at: guard.at,
                    opening: self.view.ast.tu,
                    written: guard.target,
                    rooted: true,
                    target: guard.target,
                    at_boundary: None,
                },
            ));
        }
        ordered.sort_by(|(id_a, a), (id_b, b)| {
            tu_cmp(sm, a.at, b.at)
                .then_with(|| boundary_rank(a.at_boundary).cmp(&boundary_rank(b.at_boundary)))
                .then_with(|| directive_tie_rank(*id_a).cmp(&directive_tie_rank(*id_b)))
        });
        let mut respelled_checked = 0;
        for (id, directive) in ordered {
            // A respelled directive before this insertion is resolved first,
            // so a refusal names it rather than the insertion.
            self.check_respellings_before(sm, Some(directive.at), &mut respelled_checked)?;
            let invalid = || NsViewError::InvalidAddedDirective(directive.at);
            self.view.check_decl(directive.opening)?;
            if !matches!(
                self.view.ast.decls.get(directive.opening).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            ) || sm.offset_of(directive.at).is_none()
            {
                return Err(invalid());
            }
            let scope = self
                .split
                .as_ref()
                .expect("split lookup")
                .opening_at(
                    self.view.ast,
                    sm,
                    directive.opening,
                    directive.at,
                    directive.at_boundary,
                )
                .map_err(|_| invalid())?;
            let before_boundary = directive.at_boundary == Some(BoundarySide::EndsSegment);
            let check = |path, rooted| {
                self.resolve_split_nomination(scope, directive.at, before_boundary, path, rooted)
                    .map_err(|_| invalid())?
                    .ok_or_else(invalid)
            };
            let target = check(directive.target, true)?;
            if self.path(target).map_err(|_| invalid())?.as_deref() != Some(directive.target)
                || check(directive.written, directive.rooted)? != target
            {
                return Err(invalid());
            }
            let split = self.split.as_mut().expect("split lookup");
            // The retained-emptiness proof reads the added directives.
            split.retained_proofs.get_mut().clear();
            split.directives.entry(scope).or_default().push(Directive {
                id,
                at: directive.at,
                starts_segment: directive.at_boundary == Some(BoundarySide::StartsSegment),
                target,
            });
            split.added_directives.push(RecordedAddedDirective {
                at: directive.at,
                opening: directive.opening,
                scope,
                written: directive.written.to_vec(),
                rooted: directive.rooted,
                target_path: directive.target.to_vec(),
                before_boundary,
            });
        }
        self.check_respellings_before(sm, None, &mut respelled_checked)
    }

    /// Resolves the respelled directives before `limit` (all when `None`)
    /// from position `next` of their translation-unit order (WP-5432).
    fn check_respellings_before(
        &self,
        sm: &SourceManager,
        limit: Option<Loc>,
        next: &mut usize,
    ) -> Result<(), NsViewError> {
        let split = self.split.as_ref().expect("split lookup");
        while let Some(&(at, directive)) = split.respelled_order.get(*next) {
            if limit.is_some_and(|limit| tu_cmp(sm, at, limit) != std::cmp::Ordering::Less) {
                break;
            }
            *next += 1;
            self.view.take_fail();
            split.written_target(self, directive)?;
        }
        Ok(())
    }

    pub(super) fn resolve_split_nomination(
        &self,
        scope: NsRef,
        at: Loc,
        before_boundary: bool,
        path: &[Symbol],
        rooted: bool,
    ) -> Result<Option<NsRef>, NsViewError> {
        let view = &self.view;
        let limit = LookupLimit::Site(ExactSite {
            at,
            written: at,
            moved: None,
            member_owner: None,
            before_boundary,
        });
        let mut cur = rooted.then_some(NsRef::Real(view.ast.tu));
        for (i, &part) in path.iter().enumerate() {
            let name = DeclName::ident(part);
            let kind = if i + 1 == path.len() { LookupKind::Namespace } else { LookupKind::Nested };
            let found = match cur {
                Some(ns) => self.qualified(ns, name, kind, limit),
                None => self.unqualified(scope, name, kind, limit),
            };
            cur = self.qualifier_scope(view.finish(found)?)?;
            if cur.is_none() {
                break;
            }
        }
        Ok((!path.is_empty()).then_some(cur).flatten())
    }
}

/// Returns the canonical non-implicit `abi_tag` symbol across all openings of
/// inline namespace `primary`, or `Err(Unanswerable(op))` on conflicting or
/// unrepresentable `abi_tag` attributes.
fn inline_canonical_abi_tag(ast: &Ast, primary: DeclId) -> Result<Option<Symbol>, NsViewError> {
    let mut found: Option<Symbol> = None;
    for op in ast.redecls_of(primary) {
        for id in ast.lists.iter::<AttrId>(ast.attrs.of_decl(op)) {
            let node = *ast.attrs.get(id);
            if node.kind != AttrKind::ABI_TAG {
                continue;
            }
            if node.flags & AttrNode::IMPLICIT != 0 || node.b != 0 {
                return Err(NsViewError::Unanswerable(op));
            }
            let sym = Symbol::from_index(node.a);
            if let Some(prev) = found {
                if prev != sym {
                    return Err(NsViewError::Unanswerable(op));
                }
            } else {
                found = Some(sym);
            }
        }
    }
    Ok(found)
}

fn opening_has_abi_tag(ast: &Ast, op: DeclId, tag: Symbol) -> bool {
    ast.lists.iter::<AttrId>(ast.attrs.of_decl(op)).any(|id| {
        let node = *ast.attrs.get(id);
        node.kind == AttrKind::ABI_TAG
            && node.flags & AttrNode::IMPLICIT == 0
            && node.b == 0
            && Symbol::from_index(node.a) == tag
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_source::symbol::Interner;

    use super::*;
    use crate::QualType;
    use crate::builder::{AstBuilder, DeclHead};
    use crate::decl::VarSpec;
    use crate::decl_extents::{DeclEnd, DeclExtent, NamespaceHead};
    use crate::types::{TargetTypes, TypeContext};

    fn record_namespace_opening(
        ast: &mut Ast,
        sm: &SourceManager,
        file: kiln_source::FileId,
        decl: DeclId,
        head: (usize, usize, usize),
        braces: (usize, usize),
    ) {
        let loc_off = |off: usize| sm.loc(file, u32::try_from(off).unwrap());
        let (kw, name, len) = head;
        let (lbrace, rbrace) = braces;
        ast.decl_extents.set(
            decl,
            DeclExtent {
                full: Span::new(loc_off(kw), loc_off(rbrace + 1)),
                name: Span::new(loc_off(name), loc_off(name + len)),
                body: Span::new(loc_off(lbrace), loc_off(rbrace + 1)),
                end: DeclEnd::Brace,
                ..DeclExtent::default()
            },
        );
        ast.decl_extents.set_namespace_head(
            decl,
            NamespaceHead {
                namespace_kw: loc_off(kw),
                inline_kw: Loc::INVALID,
                rbrace: loc_off(rbrace),
                flags: 0,
            },
        );
    }

    /// `[namespace.def]`: a site-bounded split projection omits openings
    /// strictly after its bound and therefore cannot certify whole-unit
    /// emptiness of a prospective moved nested namespace, or of the retained
    /// part of one.
    #[test]
    fn bounded_split_refuses_nominee_emptiness() {
        let src = concat!(
            "namespace legacy {}\n",
            "namespace legacy { namespace yaml {} }\n",
            "namespace legacy { namespace yaml { int later; } }\n",
        );
        let path =
            std::env::temp_dir().join(format!("kiln-bounded-nominee-{}.cpp", std::process::id()));
        std::fs::write(&path, src).expect("write bounded test source");
        let sm = SourceManager::new();
        let file = sm.load_file(&path).expect("load bounded test source");
        let _ = std::fs::remove_file(&path);
        let loc_off = |off: usize| sm.loc(file, u32::try_from(off).unwrap());

        let interner = Arc::new(Interner::new());
        let mut ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
        ast.decl_extents.set_on(true);
        let tu = ast.tu;
        let (legacy_sym, yaml_sym, later_sym, mason_sym) = (
            interner.intern("legacy"),
            interner.intern("yaml"),
            interner.intern("later"),
            interner.intern("mason"),
        );

        let line2_start = src.find('\n').unwrap() + 1;
        let line2_end = line2_start + src[line2_start..].find('\n').unwrap();
        let line3_start = line2_end + 1;
        let line3_end = line3_start + src[line3_start..].find('\n').unwrap();

        let (legacy1, legacy2, yaml2, legacy3, yaml3, later) = {
            let mut b = AstBuilder::new(&mut ast);
            let mut ns = |ctx, sym, off, prev| {
                b.namespace(DeclHead::new(ctx, DeclName::ident(sym), loc_off(off)), false, prev)
            };
            let legacy1 = ns(tu, legacy_sym, 10, None);
            let legacy2 = ns(tu, legacy_sym, line2_start + 10, Some(legacy1));
            let yaml2 = ns(legacy2, yaml_sym, line2_start + 29, None);
            let legacy3 = ns(tu, legacy_sym, line3_start + 10, Some(legacy2));
            let yaml3 = ns(legacy3, yaml_sym, line3_start + 29, Some(yaml2));
            let later = b.var(
                DeclHead::new(yaml3, DeclName::ident(later_sym), loc_off(line3_start + 40)),
                QualType::INT,
                VarSpec::new(),
                None,
            );
            (legacy1, legacy2, yaml2, legacy3, yaml3, later)
        };

        for (decl, head, braces) in [
            (legacy1, (0, 10, 6), (17, 18)),
            (legacy2, (line2_start, line2_start + 10, 6), (line2_start + 17, line2_end - 1)),
            (yaml2, (line2_start + 19, line2_start + 29, 4), (line2_start + 34, line2_start + 35)),
            (legacy3, (line3_start, line3_start + 10, 6), (line3_start + 17, line3_end - 1)),
            (yaml3, (line3_start + 19, line3_start + 29, 4), (line3_start + 34, line3_end - 3)),
        ] {
            record_namespace_opening(&mut ast, &sm, file, decl, head, braces);
        }

        let segments = [
            SplitSegment { opening: legacy1, start: None, end: None, side: SplitSide::Moved },
            SplitSegment { opening: legacy3, start: None, end: None, side: SplitSide::Moved },
        ];

        let mut unbounded =
            NamespaceLookupAt::with_split_segments(&ast, &sm, &segments, mason_sym, &[])
                .expect("unbounded split");
        assert_eq!(
            unbounded.split_nominee_emptiness(yaml2),
            Ok(SplitNomineeEmptiness::Declaration(later)),
        );

        let bound = loc_off(line2_end);
        let split =
            OpeningSplit::with_segments_through(&ast, &sm, None, &segments, mason_sym, Some(bound))
                .expect("bounded split");
        assert!(split.is_bounded());
        assert!(split.moved_namespace(yaml2).is_none());

        let mut bounded =
            NamespaceLookupAt::new(&ast, &sm, &NsCounterfactual::NONE).expect("exact lookup");
        bounded.split = Some(Box::new(split));
        assert_eq!(bounded.split_nominee_emptiness(yaml2), Err(NsViewError::Unanswerable(yaml2)));

        // WP-5428: the retained part of `yaml` is its empty retained opening,
        // and a bounded projection cannot prove the retained part either.
        assert_eq!(
            unbounded.split_retained_emptiness(yaml3),
            Ok(SplitNomineeEmptiness::Declaration(yaml2)),
        );
        assert_eq!(bounded.split_retained_emptiness(yaml2), Err(NsViewError::Unanswerable(yaml2)));

        // WP-5428 r1 F1: `::legacy::yaml` nominated after `yaml2`, in the
        // retained `legacy2`, is the retained part's first evidence.
        let path = [legacy_sym, yaml_sym];
        let nominate = SplitUsingDirective {
            at: loc_off(line2_end - 1),
            opening: legacy2,
            written: &path,
            rooted: true,
            target: &path,
            at_boundary: None,
        };
        retained_proof_is_kept_until_an_input_changes(
            &mut unbounded,
            &sm,
            nominate,
            (yaml2, yaml3),
        );
    }

    /// WP-5433: a retained-nominee stub reopens the original nominee where
    /// every earlier opening moves, so the rooted retained spelling names it
    /// at a later site ([namespace.def.general], [basic.lookup.qual]). The
    /// stub is refused for a wrong path, after the directive, before every
    /// opening of the namespace, and inside a file-scope declaration.
    #[test]
    fn retained_stub_reopens_the_original_nominee() {
        use SplitRetainedStubRefusal as S;
        // Line 1 moves; lines 2 and 3 are blank; line 4 is retained.
        let src = "namespace legacy {}\n\n\nnamespace legacy {}\n";
        let path =
            std::env::temp_dir().join(format!("kiln-retained-stub-{}.cpp", std::process::id()));
        std::fs::write(&path, src).expect("write stub test source");
        let sm = SourceManager::new();
        let file = sm.load_file(&path).expect("load stub test source");
        let _ = std::fs::remove_file(&path);
        let loc_off = |off: usize| sm.loc(file, u32::try_from(off).unwrap());

        let interner = Arc::new(Interner::new());
        let mut ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
        ast.decl_extents.set_on(true);
        let tu = ast.tu;
        let (legacy_sym, mason_sym) = (interner.intern("legacy"), interner.intern("mason"));
        let (legacy1, legacy4) = {
            let mut b = AstBuilder::new(&mut ast);
            let mut ns = |off, prev| {
                b.namespace(
                    DeclHead::new(tu, DeclName::ident(legacy_sym), loc_off(off)),
                    false,
                    prev,
                )
            };
            let legacy1 = ns(10, None);
            (legacy1, ns(32, Some(legacy1)))
        };
        record_namespace_opening(&mut ast, &sm, file, legacy1, (0, 10, 6), (17, 18));
        record_namespace_opening(&mut ast, &sm, file, legacy4, (22, 32, 6), (39, 40));

        let segments =
            [SplitSegment { opening: legacy1, start: None, end: None, side: SplitSide::Moved }];
        let new_split = || {
            OpeningSplit::with_segments_through(&ast, &sm, None, &segments, mason_sym, None)
                .expect("split")
        };
        let legacy = ast.primary_context(legacy1);
        let directive_at = loc_off(21);
        let resolve = |split: OpeningSplit| {
            let mut lookup =
                NamespaceLookupAt::new(&ast, &sm, &NsCounterfactual::NONE).expect("exact lookup");
            lookup.split = Some(Box::new(split));
            lookup.resolve_split_nomination(
                NsRef::Real(tu),
                directive_at,
                false,
                &[legacy_sym],
                true,
            )
        };
        // Without the stub the retained spelling names nothing at line 3.
        assert_eq!(resolve(new_split()), Ok(None));

        let mut split = new_split();
        let mut install = |at: usize, path: &[Symbol]| {
            split.install_retained_stub(&ast, &sm, directive_at, legacy, loc_off(at), path)
        };
        for path in [&[mason_sym][..], &[], &[legacy_sym, legacy_sym]] {
            assert_eq!(install(20, path), Err(S::WrongPath));
        }
        assert_eq!(install(22, &[legacy_sym]), Err(S::AfterDirective));
        assert_eq!(install(0, &[legacy_sym]), Err(S::PrecedesFirstOpening(legacy)));
        assert_eq!(install(18, &[legacy_sym]), Err(S::NotFileScope));
        assert_eq!(install(20, &[legacy_sym]), Ok(vec![legacy]));
        assert_eq!(resolve(split), Ok(Some(NsRef::Real(legacy))));
    }

    /// WP-5433: a stub spells its chain from the global namespace, so a
    /// split whose old root is nested in another namespace has no stub: a
    /// file-scope `namespace legacy {}` would declare a different namespace
    /// ([namespace.def.general]).
    #[test]
    fn retained_stub_needs_an_old_root_in_the_global_namespace() {
        let src = "namespace outer { namespace legacy {} }\n\n\nnamespace outer { namespace legacy {} }\n";
        let path = std::env::temp_dir()
            .join(format!("kiln-retained-stub-nested-{}.cpp", std::process::id()));
        std::fs::write(&path, src).expect("write stub test source");
        let sm = SourceManager::new();
        let file = sm.load_file(&path).expect("load stub test source");
        let _ = std::fs::remove_file(&path);
        let loc_off = |off: usize| sm.loc(file, u32::try_from(off).unwrap());

        let interner = Arc::new(Interner::new());
        let mut ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
        ast.decl_extents.set_on(true);
        let tu = ast.tu;
        let (outer_sym, legacy_sym, mason_sym) =
            (interner.intern("outer"), interner.intern("legacy"), interner.intern("mason"));
        let (outer1, legacy1, outer4, legacy4) = {
            let mut b = AstBuilder::new(&mut ast);
            let mut ns = |ctx, sym, off, prev| {
                b.namespace(DeclHead::new(ctx, DeclName::ident(sym), loc_off(off)), false, prev)
            };
            let outer1 = ns(tu, outer_sym, 10, None);
            let legacy1 = ns(outer1, legacy_sym, 28, None);
            let outer4 = ns(tu, outer_sym, 52, Some(outer1));
            let legacy4 = ns(outer4, legacy_sym, 70, Some(legacy1));
            (outer1, legacy1, outer4, legacy4)
        };
        for (decl, head, braces) in [
            (outer1, (0, 10, 5), (16, 38)),
            (legacy1, (18, 28, 6), (35, 36)),
            (outer4, (42, 52, 5), (58, 80)),
            (legacy4, (60, 70, 6), (77, 78)),
        ] {
            record_namespace_opening(&mut ast, &sm, file, decl, head, braces);
        }

        let segments =
            [SplitSegment { opening: legacy1, start: None, end: None, side: SplitSide::Moved }];
        let mut split = OpeningSplit::with_segments_through(
            &ast,
            &sm,
            Some(legacy1),
            &segments,
            mason_sym,
            None,
        )
        .expect("split");
        let legacy = ast.primary_context(legacy1);
        for path in [&[legacy_sym][..], &[outer_sym, legacy_sym]] {
            assert_eq!(
                split.install_retained_stub(&ast, &sm, loc_off(41), legacy, loc_off(40), path),
                Err(SplitRetainedStubRefusal::WrongPath),
            );
        }
    }

    /// The unit of [`respelled_directive_is_resolved_at_the_directive`]: a
    /// retained and a moved opening of `legacy`, an unrelated `other`, and
    /// `using namespace legacy;` (`directive`, with its written row), a
    /// second declaration of the same text (`copy`, as from a header
    /// delivered twice) and a directive with no written extent
    /// (`unwritten`).
    struct RespelledUnit {
        sm: SourceManager,
        ast: Ast,
        moved: DeclId,
        retained: DeclId,
        directive: DeclId,
        copy: DeclId,
        unwritten: DeclId,
    }

    /// A written `using namespace` of `nominee` at file scope, with its
    /// `(full, name)` extent when it is written in the file.
    fn directive_decl(
        ast: &mut Ast,
        nominee: DeclId,
        extent: Option<(Span, Span)>,
        loc: Loc,
    ) -> DeclId {
        use crate::decl::{DeclMisc, NewDecl, Payload};
        let tu = ast.tu;
        let d = ast.decls.push(
            NewDecl {
                kind: DeclKind::UsingDirective,
                flags: DeclFlags::empty(),
                misc: DeclMisc::default(),
                name: DeclName::EMPTY,
                ctx: Some(tu),
                loc,
                ty: None,
            },
            Payload::None(crate::ids::RawId::raw(nominee)),
        );
        // The unwritten directive is not a member: its unknown text would
        // leave every lookup in the unit unanswerable.
        let Some((full, name)) = extent else { return d };
        if ast.decls.member_list(tu).is_some() {
            ast.decls.append_member(tu, d);
        }
        ast.decl_extents.set(d, DeclExtent { full, name, ..DeclExtent::default() });
        d
    }

    fn respell<'s>(
        directive: DeclId,
        written: &'s [Symbol],
        target: &'s [Symbol],
    ) -> SplitDirectiveRespelling<'s> {
        SplitDirectiveRespelling { directive, written, rooted: true, target }
    }

    fn both<'s>(
        (directive, copy): (DeclId, DeclId),
        written: &'s [Symbol],
        target: &'s [Symbol],
    ) -> [SplitDirectiveRespelling<'s>; 2] {
        [respell(directive, written, target), respell(copy, written, target)]
    }

    fn respelled_unit() -> RespelledUnit {
        use crate::written_refs::{RefLookup, RefQualifier, RefRole, WrittenRef};

        // Every call gets its own file: tests calling this fixture run in
        // parallel in one process, and each removes its file once loaded.
        static SERIAL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let src = concat!(
            "namespace legacy { int keep; }\n",
            "namespace legacy { int moved; }\n",
            "namespace other {}\n",
            "using namespace legacy;\n",
        );
        let serial = SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir()
            .join(format!("kiln-respelled-udir-{}-{serial}.cpp", std::process::id()));
        std::fs::write(&path, src).expect("write respelled test source");
        let sm = SourceManager::new();
        let file = sm.load_file(&path).expect("load respelled test source");
        let _ = std::fs::remove_file(&path);
        let loc_off = |off: usize| sm.loc(file, u32::try_from(off).unwrap());

        let interner = Arc::new(Interner::new());
        let mut ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
        ast.decl_extents.set_on(true);
        ast.written_refs.set_on(true);
        let tu = ast.tu;
        let line = |n: usize| src.split_inclusive('\n').take(n).map(str::len).sum::<usize>();
        let (legacy_sym, other_sym) = (interner.intern("legacy"), interner.intern("other"));
        let (retained, moved, other) = {
            let mut b = AstBuilder::new(&mut ast);
            let mut ns = |sym, off, prev| {
                b.namespace(DeclHead::new(tu, DeclName::ident(sym), loc_off(off)), false, prev)
            };
            let retained = ns(legacy_sym, 10, None);
            let moved = ns(legacy_sym, line(1) + 10, Some(retained));
            let other = ns(other_sym, line(2) + 10, None);
            for (ns, sym, off) in [(retained, "keep", 23), (moved, "moved", line(1) + 23)] {
                b.var(
                    DeclHead::new(ns, DeclName::ident(interner.intern(sym)), loc_off(off)),
                    QualType::INT,
                    VarSpec::new(),
                    None,
                );
            }
            (retained, moved, other)
        };
        for (decl, start, len) in [(retained, 0, 6), (moved, line(1), 6), (other, line(2), 5)] {
            let end = line(if decl == other {
                3
            } else if decl == moved {
                2
            } else {
                1
            }) - 2;
            record_namespace_opening(
                &mut ast,
                &sm,
                file,
                decl,
                (start, start + 10, len),
                (start + 11 + len, end),
            );
        }
        let at = line(3);
        let (name_lo, name_hi) = (loc_off(at + 16), loc_off(at + 22));
        let full = Span::new(loc_off(at), loc_off(at + 23));
        let name = Span::new(name_lo, name_hi);
        let directive = directive_decl(&mut ast, retained, Some((full, name)), name_lo);
        let copy = directive_decl(&mut ast, retained, Some((full, name)), name_lo);
        let unwritten = directive_decl(&mut ast, retained, None, name_lo);
        ast.add_using_directive(tu, retained);
        ast.written_refs.push(WrittenRef {
            range: Span::new(name_lo, name_hi),
            entity: Some(retained),
            found: None,
            enclosing: Some(directive),
            qualifier: RefQualifier::NONE,
            role: RefRole::UsingDirective,
            flags: 0,
            extra_flags: 0,
            how: RefLookup::Unqualified,
        });
        RespelledUnit { sm, ast, moved, retained, directive, copy, unwritten }
    }

    /// WP-5432: a client respelling of a written using-directive is resolved
    /// at the directive, in the projection: its target path must find a
    /// namespace with exactly that path that is a part of the original
    /// nominee, and its written path must find the same namespace. A
    /// directive that is not written in a file, listed twice, or declared
    /// again by the same text without the same respelling is refused.
    #[test]
    fn respelled_directive_is_resolved_at_the_directive() {
        use SplitDirectiveRespellingConflict as C;
        let unit = respelled_unit();
        let (ast, sm) = (&unit.ast, &unit.sm);
        let sym = |s| ast.symbols().intern(s);
        let (acme, legacy, other, nope) =
            ([sym("acme")], [sym("legacy")], [sym("other")], [sym("nope")]);
        let segments =
            [SplitSegment { opening: unit.moved, start: None, end: None, side: SplitSide::Moved }];
        let pair = (unit.directive, unit.copy);
        let build = |respellings: &[SplitDirectiveRespelling<'_>]| {
            NamespaceLookupAt::with_respelled_split_segments(
                ast,
                sm,
                None,
                &segments,
                sym("acme"),
                &[],
                respellings,
            )
        };
        let refused = |respellings: &[SplitDirectiveRespelling<'_>]| {
            let Err(err) = build(respellings) else { panic!("respelling accepted") };
            err
        };
        let invalid = NsViewError::InvalidDirectiveRespelling;

        // Today's reading: the text finds the retained part.
        let plain = build(&[]).unwrap();
        let retained = plain.split_directive_nominee(unit.directive).unwrap();
        assert!(matches!(retained, NsRef::Real(_)), "{retained:?}");
        assert_eq!(plain.split_directive_renamed(unit.directive), Ok(None));
        assert!(!plain.split_directive_respelled(unit.directive));

        // Respelled to the moved part.
        let lookup = build(&both(pair, &acme, &acme)).unwrap();
        let moved = lookup.split_directive_nominee(unit.directive).unwrap();
        assert!(matches!(moved, NsRef::New(_)), "{moved:?}");
        assert_eq!(lookup.path(moved), Ok(Some(acme.to_vec())));
        assert_eq!(lookup.split_directive_renamed(unit.directive), Ok(Some(moved)));
        assert_eq!(lookup.split_directive_nominee(unit.copy), Ok(moved));
        assert!(lookup.split_directive_respelled(unit.directive));
        assert!(!lookup.split_directive_respelled(unit.unwritten));
        // Respelled to its own retained part, by its own path.
        let lookup = build(&both(pair, &legacy, &legacy)).unwrap();
        assert_eq!(lookup.split_directive_nominee(unit.directive), Ok(retained));

        assert_eq!(refused(&both(pair, &nope, &nope)), invalid(C::WrongTarget(unit.directive)));
        assert_eq!(refused(&both(pair, &legacy, &acme)), invalid(C::WrongTarget(unit.directive)));
        assert_eq!(refused(&both(pair, &acme, &legacy)), invalid(C::WrongTarget(unit.directive)));
        assert_eq!(refused(&both(pair, &other, &other)), invalid(C::ForeignTarget(unit.directive)));
        assert_eq!(
            refused(&[respell(unit.retained, &acme, &acme)]),
            invalid(C::NotADirective(unit.retained))
        );
        assert_eq!(
            refused(&[respell(unit.unwritten, &acme, &acme)]),
            invalid(C::MacroWritten(unit.unwritten))
        );
        let twice = [respell(unit.directive, &acme, &acme), respell(unit.directive, &acme, &acme)];
        assert_eq!(refused(&twice), invalid(C::DuplicateDirective(unit.directive)));
        assert_eq!(
            refused(&[respell(unit.directive, &acme, &acme)]),
            invalid(C::UnrespelledCopy(unit.copy))
        );
        let unlike = [respell(unit.directive, &acme, &acme), respell(unit.copy, &legacy, &legacy)];
        assert!(matches!(
            refused(&unlike),
            NsViewError::InvalidDirectiveRespelling(C::UnrespelledCopy(_))
        ));
    }

    /// WP-5435: which of two refused respellings is named does not depend
    /// on the order the client lists them: the one earlier in the unit is.
    /// The composed constructor, like every pair constructor, needs a pair.
    #[test]
    fn respellings_are_taken_in_unit_order() {
        use SplitDirectiveRespellingConflict as C;
        let unit = respelled_unit();
        let (ast, sm) = (&unit.ast, &unit.sm);
        let sym = |s| ast.symbols().intern(s);
        let acme = [sym("acme")];
        let segments =
            [SplitSegment { opening: unit.moved, start: None, end: None, side: SplitSide::Moved }];
        let build = |respellings: &[SplitDirectiveRespelling<'_>]| {
            NamespaceLookupAt::with_respelled_split_segments(
                ast,
                sm,
                None,
                &segments,
                sym("acme"),
                &[],
                respellings,
            )
        };
        let composed = NamespaceLookupAt::with_respelled_split_directive_pairs_and_stubs(
            ast,
            sm,
            &segments,
            sym("acme"),
            &[],
            &[],
            &[],
            &both((unit.directive, unit.copy), &acme, &acme),
        );
        assert_eq!(
            composed.err(),
            Some(NsViewError::InvalidDirectivePairs(SplitDirectivePairConflict::Empty))
        );

        // `moved` (a namespace, not a directive) is declared before the
        // directive whose copy is not written in the file.
        let not_a_directive = respell(unit.moved, &acme, &acme);
        let unwritten = respell(unit.unwritten, &acme, &acme);
        for (i, list) in
            [[not_a_directive, unwritten], [unwritten, not_a_directive]].iter().enumerate()
        {
            assert_eq!(
                build(list).err(),
                Some(NsViewError::InvalidDirectiveRespelling(C::NotADirective(unit.moved))),
                "{i}"
            );
        }
    }

    /// WP-5428 r1 F1: the retained proof is walked once per primary and
    /// reused by every later query (public or internal), until an added
    /// directive changes an input. `nominate` nominates the retained part
    /// of `retained`, whose only evidence is the empty opening `retained`;
    /// `moved` is its moved opening.
    fn retained_proof_is_kept_until_an_input_changes(
        lookup: &mut NamespaceLookupAt<'_, '_>,
        sm: &SourceManager,
        nominate: SplitUsingDirective<'_>,
        (retained, moved): (DeclId, DeclId),
    ) {
        let (walks, held) = lookup.split_retained_proof_walks();
        assert_eq!((walks, held), (1, 1));
        for _ in 0..3 {
            assert_eq!(
                lookup.split_retained_emptiness(retained),
                Ok(SplitNomineeEmptiness::Declaration(retained)),
            );
        }
        let _ = lookup.split_renamed_directive_candidates();
        let (walks, held) = lookup.split_retained_proof_walks();
        assert_eq!(usize::try_from(walks).unwrap(), held, "one walk per primary");
        lookup.add_split_directives(sm, &[nominate]).expect("added directive");
        assert_eq!(
            lookup.split_retained_emptiness(moved),
            Ok(SplitNomineeEmptiness::AddedDirective(SplitDirectiveId::Inserted(0))),
        );
        assert_eq!(lookup.split_retained_proof_walks(), (walks + 1, 1));
    }
}
