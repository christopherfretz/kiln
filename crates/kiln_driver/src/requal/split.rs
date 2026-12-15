//! Ordered in-place wrap segments for namespace-split projection (WP-4710).

use std::collections::{HashMap, HashSet};
use std::fmt;

use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind, NamespaceData};
use kiln_ast::decl_order::tu_cmp;
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::lookup::LookupFlags;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{
    BoundarySide, NamespaceLookupAt, NsCounterfactual, NsRef, NsViewError, SplitDirectivePair,
    SplitNamespaceBinding, SplitOpeningIndependence, SplitSegment, SplitSide, SplitUsingDirective,
    SplitWatchedHead, SplitWatchedQuery, is_split_instantiation_backing, split_decl_file_spans,
};
use kiln_ast::ns_placement::PlacementScope;
use kiln_ast::templates::SpecKind;
use kiln_ast::written_refs::{QualLink, RefRole, WrittenRefId};
use kiln_ast::{Ast, DeclId};
use kiln_lex::{Std, TokKind, is_identifier};
use kiln_parse::keywords::{Keywords, alternative_token};
use kiln_pp::{PpRecord, PpRecordScope};
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, SourceManager, Span};

use crate::placement::{
    AssumedExternalMacros, AssumedObservedArms, PlacementAssumptions, PlacementHazard,
    PlacementHazardReport, PlacementHazardRule, PlacementOptions, PlacementReason, PlacementSite,
    check_placement_config_scope_exempt, collect_placement_config_scope_hazards_exempt,
    placement_admissible_lexical, placement_admissible_with_options, placement_hazards,
    site_of_loc, site_of_span,
};

use super::in_place::{outer_opening, skip_cxx_linkage};
use super::landing::{HeaderPlan, RenamedHeader};
use super::member::check_macro;
pub use super::split_reopen::{SplitReopenChain, SplitReopenComponent, SplitReopenGroup};
use super::split_reopen::{opening_body_bounds, validate_reopen_chain};
use super::{
    AddedUsingDirective, DEFAULT_PLACEMENT_OPTIONS, RequalPlacementState, RequalReason,
    RequalSession, check_namespace_token, check_root_boundary, check_source_site,
    has_redirected_namespace_opening, lex_written_name, lookup_kind, lookup_refusal,
    respell_admissible, scope_set, spelling_path, written_macro, written_name,
};

/// One contiguous half-open wrap segment `[start, end)` within a physical
/// lexical namespace opening of an in-place namespace split.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OpeningWrapSegment {
    /// Physical lexical namespace opening (a top-level opening of the old root,
    /// or a nested namespace opening inside one, including nested-namespace-definition
    /// components and unnamed namespaces).
    pub opening: DeclId,
    /// Start of the segment (`None` = the opening's `{`, `Some(loc)` = close/reopen boundary).
    pub start: Option<Loc>,
    /// End of the segment (`None` = the opening's `}`, `Some(loc)` = close/reopen boundary).
    pub end: Option<Loc>,
    /// Side of the split this segment belongs to.
    pub side: SplitSide,
}

/// Why a segmented in-place namespace split session could not be certified.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SplitSegmentRefusal {
    /// Index of the offending segment in the input `segments` slice, if known.
    pub segment: Option<usize>,
    /// Offending physical lexical namespace opening, if known.
    pub opening: Option<DeclId>,
    /// File location of the refusal, or of the opening when no cut or
    /// directive site is available.
    pub boundary: Option<Loc>,
    /// Offending declaration (for example, a straddling declaration or block), if known.
    pub decl: Option<DeclId>,
    /// Closed refusal reason.
    pub reason: RequalReason,
}

/// A text-owning member whose placement in a cut opening could not be proved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnplacedMember {
    /// Lexical opening whose segments could contain this declaration.
    pub opening: DeclId,
    /// Declaration without a usable extent in this unit.
    pub decl: DeclId,
}

impl SplitSegmentRefusal {
    pub(super) fn new(
        segment: Option<usize>,
        opening: Option<DeclId>,
        boundary: Option<Loc>,
        decl: Option<DeclId>,
        reason: RequalReason,
    ) -> Self {
        Self { segment, opening, boundary, decl, reason }
    }
}

/// Kind of placement site validated during in-place namespace split
/// certification (WP-5302).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SplitPlacementSiteKind {
    /// An explicit close/reopen cut boundary between two segments of `opening`.
    SplitCut {
        /// Input segment index associated with this cut boundary, if known.
        segment: Option<usize>,
        /// Physical lexical namespace opening being cut.
        opening: DeclId,
        /// Side of the segment starting at this boundary.
        next_side: SplitSide,
    },
    /// An explicit [`AddedUsingDirective`] insertion site (0-based index in `added`).
    AddedDirective {
        /// Index into the caller's `added` slice.
        index: usize,
    },
    /// The guarded import insertion site of a [`SplitDirectivePair`].
    GuardDirective,
}

impl fmt::Display for SplitPlacementSiteKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SplitCut { segment, opening, next_side } => {
                write!(f, "SplitCut(opening={opening:?}, seg={segment:?}, next={next_side:?})")
            }
            Self::AddedDirective { index } => write!(f, "AddedDirective({index})"),
            Self::GuardDirective => f.write_str("GuardDirective"),
        }
    }
}

/// One validated opener/closer macro pair proved by the split reopen validator
/// and exempted from step-7 hazards on a cut boundary (WP-5302).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SplitExemptMacroPair {
    /// Written spelling of the opener macro invocation.
    pub opener_macro: String,
    /// Written spelling of the matching closer macro invocation.
    pub closer_macro: String,
    /// Source site of the opener macro invocation, if available.
    pub site: Option<PlacementSite>,
}

impl fmt::Display for SplitExemptMacroPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} / {}", self.opener_macro, self.closer_macro)?;
        if let Some(site) = &self.site {
            write!(f, " at {site}")?;
        }
        Ok(())
    }
}

/// Per-site multi-hazard diagnostic report produced by the split/reopen
/// validator using the exact same opener/closer exemptions it applies during
/// certification (spec/ast.md §4.3.1, WP-5302).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitPlacementSiteHazards {
    /// Which split cut, added directive, or guarded directive site this is.
    pub kind: SplitPlacementSiteKind,
    /// File location of the validated boundary or insertion site.
    pub boundary: Loc,
    /// Physical file location (file name, byte range, 1-based line), if available.
    pub site: Option<PlacementSite>,
    /// Validated opener/closer macro pairs whose step-7 hazards were exempted
    /// on this cut (empty for directive sites and cuts without matched pairs).
    pub exempt_macros: Vec<SplitExemptMacroPair>,
    /// Placement hazard report AFTER applying `exempt_macros` (`None` when a
    /// non-placement pre-check such as `validate_reopen_chain` refused before
    /// step 7).
    pub placement: Option<PlacementHazardReport>,
    /// Step-7 hazards removed by `exempt_macros` (NOT applied and NOT listed in
    /// `placement.hazards`).
    pub exempted_hazards: Vec<PlacementHazard>,
    /// Exact [`SplitSegmentRefusal`] raised at this site, or `None` if certified.
    pub refusal: Option<SplitSegmentRefusal>,
}

impl SplitPlacementSiteHazards {
    /// Iterates over every applied non-waived (blocking) hazard at this site.
    pub fn blocking_hazards(&self) -> impl Iterator<Item = &PlacementHazard> {
        self.placement.iter().flat_map(PlacementHazardReport::blocking_hazards)
    }

    /// Iterates over every applied waived hazard at this site.
    pub fn waived_hazards(&self) -> impl Iterator<Item = &PlacementHazard> {
        self.placement.iter().flat_map(PlacementHazardReport::waived_hazards)
    }
}

impl fmt::Display for SplitPlacementSiteHazards {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.kind)?;
        if let Some(site) = &self.site {
            write!(f, " at {site}")?;
        }
        if let Some(refusal) = &self.refusal {
            write!(f, " -> REFUSED({:?})", refusal.reason)?;
        } else {
            f.write_str(" -> OK")?;
        }
        for pair in &self.exempt_macros {
            write!(f, "\n  exempt_pair: {pair}")?;
        }
        for ex in &self.exempted_hazards {
            write!(f, "\n  exempted: {ex}")?;
        }
        if let Some(report) = &self.placement {
            for h in &report.hazards {
                write!(f, "\n  hazard: {h}")?;
            }
        }
        Ok(())
    }
}

/// Accumulated step-7 certification evidence for a certified split plan
/// (WP-5302).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SplitPlacementEvidence {
    /// Step-7 assumptions relied upon across split cut boundaries.
    pub split_cut_assumptions: PlacementAssumptions,
    /// Step-7 assumptions relied upon across added and guarded directive sites.
    pub directive_assumptions: PlacementAssumptions,
    /// Assumed external macros across split cut boundaries (A5).
    pub split_cut_assumed_external_macros: AssumedExternalMacros,
    /// Assumed external macros across added and guarded directive sites (A5).
    pub directive_assumed_external_macros: AssumedExternalMacros,
    /// Assumed observed non-live arms across split cut boundaries (A6).
    pub split_cut_assumed_observed_arms: AssumedObservedArms,
    /// Assumed observed non-live arms across added and guarded directive sites (A6).
    pub directive_assumed_observed_arms: AssumedObservedArms,
}

/// Full diagnostic-only multi-hazard report for an in-place namespace split
/// validation plan (spec/ast.md §4.3.1, WP-5302).
///
/// Guarantees exact verdict equality with
/// [`RequalSession::with_split_segments_options`],
/// [`RequalSession::with_nested_split_segments_options`], and
/// [`RequalSession::with_split_directive_pair_options`]: `verdict` is `Err(r)`
/// if and only if the validator returns `Err(r)` (with the exact same
/// [`SplitSegmentRefusal`]), and `Ok(evidence)` if and only if the validator
/// succeeds (with identical accumulated step-7 evidence).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitPlacementHazardReport {
    /// Exact split validation verdict matching `RequalSession::with_split_*_options`.
    pub verdict: Result<SplitPlacementEvidence, SplitSegmentRefusal>,
    /// Per-site placement diagnostics for every split cut boundary, added
    /// directive, and guarded directive visited in validator order.
    pub sites: Vec<SplitPlacementSiteHazards>,
}

impl SplitPlacementHazardReport {
    /// Iterates over every applied hazard (blocking or waived) across all sites.
    pub fn applied_hazards(
        &self,
    ) -> impl Iterator<Item = (&SplitPlacementSiteHazards, &PlacementHazard)> {
        self.sites.iter().flat_map(|s| {
            s.placement.iter().flat_map(move |r| r.hazards.iter().map(move |h| (s, h)))
        })
    }

    /// Iterates over every applied non-waived (blocking) hazard across all sites.
    pub fn blocking_hazards(
        &self,
    ) -> impl Iterator<Item = (&SplitPlacementSiteHazards, &PlacementHazard)> {
        self.sites.iter().flat_map(|s| s.blocking_hazards().map(move |h| (s, h)))
    }

    /// Iterates over every applied waived hazard across all sites.
    pub fn waived_hazards(
        &self,
    ) -> impl Iterator<Item = (&SplitPlacementSiteHazards, &PlacementHazard)> {
        self.sites.iter().flat_map(|s| s.waived_hazards().map(move |h| (s, h)))
    }

    /// Iterates over every hazard removed by validated opener/closer exemptions
    /// across all sites.
    pub fn exempted_hazards(
        &self,
    ) -> impl Iterator<Item = (&SplitPlacementSiteHazards, &PlacementHazard)> {
        self.sites.iter().flat_map(|s| s.exempted_hazards.iter().map(move |h| (s, h)))
    }
}

impl fmt::Display for SplitPlacementHazardReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.verdict {
            Ok(_) => write!(
                f,
                "split verdict: OK (sites={}, applied_hazards={}, exempted={})",
                self.sites.len(),
                self.applied_hazards().count(),
                self.exempted_hazards().count(),
            )?,
            Err(r) => write!(
                f,
                "split verdict: REFUSED ({:?}, sites={}, blocking={}, exempted={})",
                r.reason,
                self.sites.len(),
                self.blocking_hazards().count(),
                self.exempted_hazards().count(),
            )?,
        }
        for site in &self.sites {
            write!(f, "\n- {site}")?;
        }
        Ok(())
    }
}

/// Internal collector threaded into the split validator ONLY in diagnostic mode
/// (`None` on the normal fast path for zero overhead; WP-5302).
struct SplitDiagCollector<'a> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    edited_openings: &'a [DeclId],
    segments: &'a [OpeningWrapSegment],
    sites: Vec<SplitPlacementSiteHazards>,
    first_refusal: Option<SplitSegmentRefusal>,
}

impl<'a> SplitDiagCollector<'a> {
    fn new(
        ast: &'a Ast,
        sm: &'a SourceManager,
        edited_openings: &'a [DeclId],
        segments: &'a [OpeningWrapSegment],
    ) -> Self {
        Self { ast, sm, edited_openings, segments, sites: Vec::new(), first_refusal: None }
    }

    fn locate(&self, refusal: SplitSegmentRefusal) -> SplitSegmentRefusal {
        locate_refusal(self.ast, self.sm, self.edited_openings, self.segments, refusal)
    }

    fn record_refusal(&mut self, refusal: SplitSegmentRefusal) -> SplitSegmentRefusal {
        let located = self.locate(refusal);
        self.first_refusal.get_or_insert(located);
        located
    }
}

/// Extracts `(opener_loc, opener_name, closer_name)` tuples from a validated
/// [`SplitReopenChain`], shared by normal validation and diagnostic reporting.
fn extract_exempt_pairs(chain: &SplitReopenChain) -> Vec<(Loc, &str, &str, Span)> {
    chain
        .groups
        .iter()
        .filter_map(|g| {
            let opener = g.opener_macro.as_deref()?;
            let closer = g.closer_macro.as_deref()?;
            let span = g.opener_macro_span?;
            Some((span.lo, opener, closer, span))
        })
        .collect()
}

pub(super) fn locate_refusal(
    ast: &Ast,
    sm: &SourceManager,
    edited_openings: &[DeclId],
    segments: &[OpeningWrapSegment],
    mut refusal: SplitSegmentRefusal,
) -> SplitSegmentRefusal {
    let first =
        segments.first().map(|seg| seg.opening).or_else(|| edited_openings.first().copied());
    let fallback = first.map(|op| outer_opening(ast, op).map_or(op, |root| root.decl));
    refusal.opening = refusal.opening.or(fallback);
    let file_loc = |loc| {
        let at = sm.expansion_loc(loc);
        (at.is_file() && sm.entry_bounds(at).is_some()).then_some(at)
    };
    refusal.boundary = refusal
        .boundary
        .and_then(file_loc)
        .or_else(|| {
            let opening = ast.namespace_def(refusal.opening?)?;
            file_loc(opening.namespace_kw)
        })
        .or_else(|| file_loc(ast.namespace_def(fallback?)?.namespace_kw));
    refusal
}

/// Exact lookup of the namespace prefix of a retained written name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetainedNamespaceLookup {
    /// Lookup at each written component, stopping on absence or ambiguity.
    pub components: Vec<SplitNamespaceBinding>,
    /// Checked replacement for the namespace prefix, to be written with `::`,
    /// or the reason it could not be certified.
    pub rooted_retained: Result<Vec<Symbol>, RequalReason>,
}

fn written_namespace_prefix(ast: &Ast, mut link: QualLink) -> Result<WrittenRefId, RequalReason> {
    while let QualLink::Entry(prefix) = link {
        let row = ast.written_refs.get(prefix);
        if row.entity.is_some_and(|d| {
            matches!(ast.decls.get(d).kind(), DeclKind::Namespace | DeclKind::NamespaceAlias)
        }) {
            return Ok(prefix);
        }
        link = row.qualifier.link();
    }
    Err(RequalReason::NotNamespaceMember)
}

pub(super) fn retained_namespace_lookup(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
) -> Result<RetainedNamespaceLookup, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let refs = &ast.written_refs;
    if !session.opening_split || id.index() >= refs.len() {
        return Err(R::NoEvidence);
    }
    let terminal = session.written_terminal(id);
    let terminal_row = refs.get(terminal);
    let input = refs.get(id);
    let alias_target = input.role == RefRole::NamespaceAlias;
    let namespace_name = alias_target || input.role == RefRole::Nns;
    let unqualified_member = !namespace_name && input.qualifier.link() == QualLink::None;
    let head = if namespace_name || unqualified_member {
        id
    } else {
        written_namespace_prefix(ast, input.qualifier.link())?
    };
    let row = refs.get(head);
    let original = written_name(session, head, row)?;
    let Some(entity) = row.entity else { return Err(R::NoEvidence) };
    let expected = if unqualified_member {
        session.projected_owner(entity)?
    } else {
        session.original_lookup()?.namespace(NsRef::Real(entity)).map_err(lookup_refusal)?
    };
    let declared = matches!(terminal_row.role, RefRole::Redecl | RefRole::SpecTarget)
        .then(|| refs.declared(terminal))
        .flatten();
    let mut path = original.qualifier;
    path.push(original.terminal);
    let scopes = scope_set(
        session,
        terminal_row,
        declared,
        original.written,
        original.rooted,
        &[(!original.rooted).then_some(path[0])],
    )?;
    let site = (original.start, scopes.first);
    let lookup = session.edited_lookup()?;
    if !matches!(lookup.edit_namespace(site.0, site.1).map_err(lookup_refusal)?, NsRef::Real(_)) {
        return Err(R::QualifierUnstable);
    }
    if !original.rooted && has_redirected_namespace_opening(session, original.start)? {
        return Err(R::NoEvidence);
    }
    let replay = |enclosing| {
        if unqualified_member {
            let (kind, _) = lookup_kind(ast, id, row, false)?;
            lookup
                .split_unqualified_member_binding_at((site.0, enclosing), original.name, kind)
                .map(|binding| vec![binding])
                .map_err(lookup_refusal)
        } else {
            lookup
                .split_namespace_bindings_at(
                    (site.0, enclosing),
                    &path,
                    original.rooted,
                    alias_target,
                )
                .map_err(lookup_refusal)
        }
    };
    let components = replay(scopes.first)?;
    for enclosing in scopes.iter().skip(1) {
        if replay(enclosing)? != components {
            return Err(R::NoEvidence);
        }
    }
    let rooted_retained = (|| {
        if unqualified_member {
            if !matches!(expected, NsRef::Real(_)) {
                return Err(R::QualifierUnstable);
            }
            return respell_admissible(session, id, 0, expected, true);
        }
        let rooted = lookup.path(expected).map_err(lookup_refusal)?.ok_or(R::NotNamespaceMember)?;
        if !original.rooted {
            check_root_boundary(session, original.start, original.start, true)?;
        }
        for &part in &rooted {
            check_macro(session, part, original.start)?;
        }
        if lookup.lookup_namespace_at(site.0, site.1, &rooted, true).map_err(lookup_refusal)?
            != Some(expected)
        {
            return Err(R::QualifierUnstable);
        }
        Ok(rooted)
    })();
    Ok(RetainedNamespaceLookup { components, rooted_retained })
}

pub(super) fn split_directive_pair_independence(
    session: &RequalSession<'_, '_>,
    unresolved_openings: &[DeclId],
    watched_heads: &[WrittenRefId],
) -> SplitOpeningIndependence {
    if !session.opening_split {
        return SplitOpeningIndependence::Unknown;
    }
    let Ok(lookup) = session.edited_lookup() else {
        return SplitOpeningIndependence::Unknown;
    };
    let mut heads = Vec::with_capacity(watched_heads.len());
    for &id in watched_heads {
        let Ok(head) = watched_head_for_independence(session, id) else {
            return SplitOpeningIndependence::Unknown;
        };
        heads.push(head);
    }
    lookup.split_directive_pair_independence(unresolved_openings, &heads)
}

fn watched_head_for_independence(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
) -> Result<SplitWatchedHead, RequalReason> {
    let verdict = retained_namespace_lookup(session, id)?;
    if verdict.components.is_empty() {
        return Err(RequalReason::NoEvidence);
    }
    let ast = session.ast;
    let refs = &ast.written_refs;
    let terminal = session.written_terminal(id);
    let terminal_row = refs.get(terminal);
    let input = refs.get(id);
    let alias_target = input.role == RefRole::NamespaceAlias;
    let namespace_name = alias_target || input.role == RefRole::Nns;
    let unqualified_member = !namespace_name && input.qualifier.link() == QualLink::None;
    let head = if namespace_name || unqualified_member {
        id
    } else {
        written_namespace_prefix(ast, input.qualifier.link())?
    };
    let row = refs.get(head);
    let original = written_name(session, head, row)?;
    let declared = matches!(terminal_row.role, RefRole::Redecl | RefRole::SpecTarget)
        .then(|| refs.declared(terminal))
        .flatten();
    let mut path = original.qualifier;
    path.push(original.terminal);
    if !unqualified_member && verdict.components.len() < path.len() {
        return Err(RequalReason::NoEvidence);
    }
    let scopes = scope_set(
        session,
        terminal_row,
        declared,
        original.written,
        original.rooted,
        &[(!original.rooted).then_some(path[0])],
    )?;
    let query = if unqualified_member {
        let (kind, _) = lookup_kind(ast, id, row, false)?;
        SplitWatchedQuery::UnqualifiedMember { name: original.name, kind }
    } else {
        SplitWatchedQuery::NamespacePath { path, rooted: original.rooted, alias_target }
    };
    Ok(SplitWatchedHead {
        at: original.start,
        scopes: scopes.iter().collect(),
        query,
        rooted_retained: verdict.rooted_retained.ok(),
    })
}

#[derive(Clone, Copy)]
struct IndexedSegment {
    input_idx: Option<usize>,
    start: Option<Loc>,
    end: Option<Loc>,
    side: SplitSide,
}

type OpeningMap = HashMap<DeclId, Vec<IndexedSegment>>;
type DirectiveMeta = HashMap<Loc, (Option<usize>, DeclId)>;

/// A split plan lowered from a namespace rename rule `from` to `to`
/// ([`rename_rule_plan`]), ready to pass to
/// [`RequalSession::with_nested_split_segments`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameRulePlan {
    /// Primary declaration of the renamed root namespace.
    pub root: DeclId,
    /// Replacement identifier for `root`.
    pub new_name: Symbol,
    /// Lexical namespace openings edited by the plan.
    pub edited_openings: Vec<DeclId>,
    /// Wrap segments implementing the rule.
    pub segments: Vec<OpeningWrapSegment>,
}

/// Why a namespace rename rule `from` to `to` cannot be lowered to a split
/// plan ([`rename_rule_plan`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RenameRuleRefusal {
    /// `from` and `to` are identical (no edit).
    Identity,
    /// `from` and `to` have different lengths.
    DepthChanges,
    /// `from` and `to` differ in more than one component.
    SeveralComponents,
    /// Component `i` of `from` finds no namespace (or finds a non-namespace
    /// declaration).
    NotANamespace(usize),
    /// Component `i` of `from` finds a namespace alias.
    AliasComponent(usize),
    /// Component `i` of `from` matches namespaces from more than one inline
    /// namespace set (or collides with another declaration).
    Ambiguous(usize),
}

/// Resolves a namespace rename rule `from` -> `to` (both paths read from the
/// global namespace) against the unit's declaration tables and returns the
/// root, new name, edited openings, and segments for
/// [`RequalSession::with_nested_split_segments`].
///
/// Supports two shapes whose paths have the same length and differ in exactly
/// one component `i`:
/// - `i` is the last component (`outer::legacy` -> `outer::acme`): every
///   opening of the namespace is one whole `Moved` segment.
/// - `i` is an earlier component (`top::a::legacy` -> `top::b::legacy`): the
///   namespace of component `i` is the root and is divided so the openings of
///   the `from` namespace move as text.
///
/// # Errors
/// Returns a [`RenameRuleRefusal`] when the rule shape is unsupported or a
/// component of `from` does not uniquely resolve to a namespace.
pub fn rename_rule_plan(
    ast: &Ast,
    sm: &SourceManager,
    from: &[Symbol],
    to: &[Symbol],
) -> Result<RenameRulePlan, RenameRuleRefusal> {
    if from.len() != to.len() {
        return Err(RenameRuleRefusal::DepthChanges);
    }
    let mut diff_idx = None;
    for (i, (&f, &t)) in from.iter().zip(to).enumerate() {
        if f != t {
            if diff_idx.is_some() {
                return Err(RenameRuleRefusal::SeveralComponents);
            }
            diff_idx = Some(i);
        }
    }
    let Some(diff_idx) = diff_idx else {
        return Err(RenameRuleRefusal::Identity);
    };

    let resolved = resolve_rule_path(ast, from)?;
    let root = resolved[diff_idx];
    let new_name = to[diff_idx];
    let target_ns = *resolved.last().expect("non-empty rule");

    if diff_idx + 1 == from.len() {
        let mut edited_openings = Vec::new();
        let mut segments = Vec::new();
        for def in ast.namespace_defs() {
            if ast.primary_context(def.decl) == root {
                edited_openings.push(def.decl);
                segments.push(OpeningWrapSegment {
                    opening: def.decl,
                    start: None,
                    end: None,
                    side: SplitSide::Moved,
                });
            }
        }
        return Ok(RenameRulePlan { root, new_name, edited_openings, segments });
    }

    let (edited_openings, segments) = plan_divided_rule_segments(ast, sm, root, target_ns);
    Ok(RenameRulePlan { root, new_name, edited_openings, segments })
}

fn resolve_rule_path(ast: &Ast, from: &[Symbol]) -> Result<Vec<DeclId>, RenameRuleRefusal> {
    let mut cur = ast.tu;
    let mut resolved = Vec::with_capacity(from.len());
    for (i, &comp) in from.iter().enumerate() {
        let mut namespaces: Vec<DeclId> = Vec::new();
        let mut saw_alias = false;
        let mut saw_other = false;
        for (entry, flags) in ast.lookup_local(cur, DeclName::ident(comp)).iter_with_flags() {
            if flags.contains(LookupFlags::ADL_ONLY) || ast.decls.get(entry).has(DeclFlags::INVALID)
            {
                continue;
            }
            match ast.decls.get(entry).kind() {
                DeclKind::Namespace => {
                    let primary = ast.primary_context(entry);
                    if !namespaces.contains(&primary) {
                        namespaces.push(primary);
                    }
                }
                DeclKind::NamespaceAlias => saw_alias = true,
                _ => saw_other = true,
            }
        }
        if namespaces.len() > 1 {
            return Err(RenameRuleRefusal::Ambiguous(i));
        }
        if saw_alias {
            return Err(if namespaces.is_empty() && !saw_other {
                RenameRuleRefusal::AliasComponent(i)
            } else {
                RenameRuleRefusal::Ambiguous(i)
            });
        }
        if namespaces.is_empty() {
            return Err(RenameRuleRefusal::NotANamespace(i));
        }
        if saw_other {
            return Err(RenameRuleRefusal::Ambiguous(i));
        }
        cur = namespaces[0];
        resolved.push(cur);
    }
    Ok(resolved)
}

fn plan_divided_rule_segments(
    ast: &Ast,
    sm: &SourceManager,
    root: DeclId,
    target_ns: DeclId,
) -> (Vec<DeclId>, Vec<OpeningWrapSegment>) {
    let mut whole_order: Vec<DeclId> = Vec::new();
    let mut whole_seen: HashSet<DeclId> = HashSet::new();
    let mut cut_order: Vec<DeclId> = Vec::new();
    let mut cut_members: HashMap<DeclId, HashSet<DeclId>> = HashMap::new();

    for def in ast.namespace_defs() {
        if ast.primary_context(def.decl) != target_ns {
            continue;
        }
        let mut group_root = None;
        let mut walk = def;
        loop {
            if ast.primary_context(walk.decl) == root {
                group_root = Some(walk.decl);
                break;
            }
            if walk.component_index == 0 {
                break;
            }
            let Some(prev) = ast.namespace_def(walk.parent) else { break };
            if prev.first_decl != def.first_decl {
                break;
            }
            walk = prev;
        }
        if let Some(root_op) = group_root {
            if whole_seen.insert(root_op) {
                whole_order.push(root_op);
            }
        } else if let Some(first_def) = ast.namespace_def(def.first_decl) {
            let holder = first_def.parent;
            cut_members
                .entry(holder)
                .or_insert_with(|| {
                    cut_order.push(holder);
                    HashSet::new()
                })
                .insert(def.first_decl);
        }
    }

    let mut edited_openings = Vec::new();
    let mut segments = Vec::new();
    for op in whole_order {
        edited_openings.push(op);
        segments.push(OpeningWrapSegment {
            opening: op,
            start: None,
            end: None,
            side: SplitSide::Moved,
        });
    }
    for holder in cut_order {
        append_holder_cut_segments(
            ast,
            sm,
            holder,
            &cut_members[&holder],
            &mut edited_openings,
            &mut segments,
        );
    }
    (edited_openings, segments)
}

fn append_holder_cut_segments(
    ast: &Ast,
    sm: &SourceManager,
    holder: DeclId,
    moving: &HashSet<DeclId>,
    edited_openings: &mut Vec<DeclId>,
    segments: &mut Vec<OpeningWrapSegment>,
) {
    let mut items: Vec<(Loc, Loc, bool)> = Vec::new();
    for m in ast.members(holder) {
        let decl = ast.decls.get(m);
        if decl.kind() == DeclKind::UsingShadow
            || decl.has(DeclFlags::IMPLICIT)
            || is_split_instantiation_backing(ast, m)
        {
            continue;
        }
        if let Some((_, spec)) = ast.spec_info(m)
            && matches!(spec.kind, SpecKind::ImplicitInstantiation | SpecKind::Undeclared)
        {
            continue;
        }
        let Some((lo, hi)) = decl_file_span(ast, sm, m) else { continue };
        items.push((lo, hi, moving.contains(&m)));
    }
    items.sort_by(|a, b| tu_cmp(sm, a.0, b.0).then_with(|| tu_cmp(sm, a.1, b.1)));

    let mut runs: Vec<(Loc, Loc)> = Vec::new();
    let mut active: Option<(Loc, Loc)> = None;
    for (lo, hi, is_moving) in items {
        if is_moving {
            active = Some(match active {
                Some((run_lo, _)) => (run_lo, hi),
                None => (lo, hi),
            });
        } else if let Some(run) = active.take() {
            runs.push(run);
        }
    }
    if let Some(run) = active {
        runs.push(run);
    }

    if runs.is_empty() {
        let mut spans: Vec<(Loc, Loc)> =
            moving.iter().filter_map(|&m| decl_file_span(ast, sm, m)).collect();
        spans.sort_by(|a, b| tu_cmp(sm, a.0, b.0).then_with(|| tu_cmp(sm, a.1, b.1)));
        runs = spans;
    }
    if runs.is_empty() {
        return;
    }

    edited_openings.push(holder);
    let mut cursor: Option<Loc> = None;
    for (lo, hi) in runs {
        segments.push(OpeningWrapSegment {
            opening: holder,
            start: cursor,
            end: Some(lo),
            side: SplitSide::Retained,
        });
        segments.push(OpeningWrapSegment {
            opening: holder,
            start: Some(lo),
            end: Some(hi),
            side: SplitSide::Moved,
        });
        cursor = Some(hi);
    }
    segments.push(OpeningWrapSegment {
        opening: holder,
        start: cursor,
        end: None,
        side: SplitSide::Retained,
    });
}

/// Accumulated step-7 certification evidence for a set of split cuts or
/// directive sites.
type Step7SiteEvidence = (PlacementAssumptions, AssumedExternalMacros, AssumedObservedArms);

/// Validates every explicit cut boundary on every explicitly segmented opening,
/// returning one certified close/reopen plan per distinct boundary alongside
/// accumulated split-cut assumptions, assumed external macro names, and assumed
/// non-live conditional arms.
fn validate_cut_boundaries(
    session: &RequalSession<'_, '_>,
    opts: kiln_lex::LexOptions,
    order: &[DeclId],
    by_opening: &OpeningMap,
    roots: (DeclId, Symbol, Symbol),
    mut diag: Option<&mut SplitDiagCollector<'_>>,
) -> Result<(Vec<SplitReopenChain>, Step7SiteEvidence), SplitSegmentRefusal> {
    let mut reopen_chains = Vec::new();
    let mut seen_boundaries = HashSet::new();
    let mut split_cut_assumptions = PlacementAssumptions::NONE;
    let mut split_cut_assumed = AssumedExternalMacros::None;
    let mut split_cut_arms = AssumedObservedArms::None;
    for &op in order {
        let segs = &by_opening[&op];
        for pair in segs.windows(2) {
            let b = pair[1].start.expect("validated cut boundary");
            let offending = pair[0].input_idx.or(pair[1].input_idx);
            let Some((chain, (cut_assumptions, cut_assumed, cut_arms))) = validate_cut_boundary(
                session,
                opts,
                op,
                (b, pair[1].side),
                roots,
                offending,
                diag.as_deref_mut(),
            )?
            else {
                continue;
            };
            split_cut_assumptions.insert(cut_assumptions);
            split_cut_assumed.merge(&cut_assumed);
            split_cut_arms.merge(&cut_arms);
            if seen_boundaries.insert(b) {
                reopen_chains.push(chain);
            }
        }
    }
    Ok((reopen_chains, (split_cut_assumptions, split_cut_assumed, split_cut_arms)))
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(super) fn build_split_session<'a, 'c>(
    ast: &'a Ast,
    sm: &'a SourceManager,
    pp: &'a PpRecord,
    root: Option<DeclId>,
    (edited_openings, segments): (&[DeclId], &[OpeningWrapSegment]),
    new_root: Symbol,
    added: &[AddedUsingDirective<'_>],
    pair: Option<SplitDirectivePair<'_>>,
    placement_options: &PlacementOptions,
) -> Result<RequalSession<'a, 'c>, SplitSegmentRefusal> {
    build_split_session_inner(
        ast,
        sm,
        pp,
        root,
        (edited_openings, segments),
        new_root,
        added,
        pair,
        placement_options,
        None,
    )
    .map(|(session, _)| session)
}

/// Diagnostic-only single-pass split validator sharing the exact same
/// validation and opener/closer exemption code path as [`build_split_session`]
/// (spec/ast.md §4.3.1, WP-5302).
#[allow(clippy::too_many_arguments)]
pub(super) fn collect_split_session_hazards(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    root: Option<DeclId>,
    (edited_openings, segments): (&[DeclId], &[OpeningWrapSegment]),
    new_root: Symbol,
    added: &[AddedUsingDirective<'_>],
    pair: Option<SplitDirectivePair<'_>>,
    placement_options: &PlacementOptions,
) -> SplitPlacementHazardReport {
    let mut collector = SplitDiagCollector::new(ast, sm, edited_openings, segments);
    let res = build_split_session_inner(
        ast,
        sm,
        pp,
        root,
        (edited_openings, segments),
        new_root,
        added,
        pair,
        placement_options,
        Some(&mut collector),
    );
    let verdict = match res {
        Ok((_, evidence)) => match collector.first_refusal {
            Some(refusal) => Err(refusal),
            None => Ok(evidence),
        },
        Err(refusal) => Err(collector.first_refusal.unwrap_or_else(|| collector.locate(refusal))),
    };
    SplitPlacementHazardReport { verdict, sites: collector.sites }
}

/// Diagnostic-only cut-boundary hazard report for an already-constructed split
/// [`RequalSession`], replaying every stored [`SplitReopenChain`] with its
/// validated opener/closer exemptions (WP-5302).
#[allow(clippy::too_many_lines)]
pub(super) fn collect_session_split_cut_hazards(
    session: &RequalSession<'_, '_>,
) -> Vec<SplitPlacementSiteHazards> {
    let ast = session.ast;
    let sm = session.sm;
    let pp = session.pp;
    let mut out = Vec::with_capacity(session.split_reopen_chains.len());
    for chain in &session.split_reopen_chains {
        let b = chain.boundary;
        let opening =
            chain.groups.last().and_then(|g| g.components.last()).map_or(ast.tu, |c| c.opening);
        let kind =
            SplitPlacementSiteKind::SplitCut { segment: None, opening, next_side: chain.side };
        let site = site_of_loc(sm, b);
        let Some((file, offset)) = sm.offset_of(b) else {
            out.push(SplitPlacementSiteHazards {
                kind,
                boundary: b,
                site,
                exempt_macros: Vec::new(),
                placement: None,
                exempted_hazards: Vec::new(),
                refusal: Some(SplitSegmentRefusal::new(
                    None,
                    Some(opening),
                    Some(b),
                    None,
                    RequalReason::NoEvidence,
                )),
            });
            continue;
        };
        let (placement, live_base, live_at, gap_lo) =
            match placement_admissible_lexical(ast, sm, pp, file, offset) {
                Ok(v) => v,
                Err(reason) => {
                    let report = PlacementHazardReport {
                        verdict: Err(reason),
                        hazards: vec![PlacementHazard {
                            reason,
                            rule: PlacementHazardRule::GapOrBoundary,
                            chain_opener: site.clone(),
                            arms: Vec::new(),
                            a5_macros: AssumedExternalMacros::None,
                            a5_unknown_reason: None,
                            a6_receipt: AssumedObservedArms::None,
                            waived_by: PlacementAssumptions::NONE,
                        }],
                    };
                    out.push(SplitPlacementSiteHazards {
                        kind,
                        boundary: b,
                        site,
                        exempt_macros: Vec::new(),
                        placement: Some(report),
                        exempted_hazards: Vec::new(),
                        refusal: Some(SplitSegmentRefusal::new(
                            None,
                            Some(opening),
                            Some(b),
                            None,
                            RequalReason::UnsupportedForm,
                        )),
                    });
                    continue;
                }
            };
        let raw_pairs = extract_exempt_pairs(chain);
        let exempt_pairs: Vec<(Loc, &str, &str)> =
            raw_pairs.iter().map(|&(loc, o, c, _)| (loc, o, c)).collect();
        let (report, exempted_hazards, matched_indices) =
            collect_placement_config_scope_hazards_exempt(
                ast,
                sm,
                pp,
                placement,
                gap_lo,
                live_base,
                live_at,
                &exempt_pairs,
                session.placement_options(),
            );
        let exempt_macros = matched_indices
            .into_iter()
            .map(|idx| {
                let (_, opener, closer, span) = raw_pairs[idx];
                SplitExemptMacroPair {
                    opener_macro: opener.to_owned(),
                    closer_macro: closer.to_owned(),
                    site: site_of_span(sm, span.lo, span.hi),
                }
            })
            .collect();
        let refusal = report.verdict.as_ref().err().map(|_| {
            SplitSegmentRefusal::new(
                None,
                Some(opening),
                Some(b),
                None,
                RequalReason::UnsupportedForm,
            )
        });
        out.push(SplitPlacementSiteHazards {
            kind,
            boundary: b,
            site,
            exempt_macros,
            placement: Some(report),
            exempted_hazards,
            refusal,
        });
    }
    out
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn build_split_session_inner<'a, 'c>(
    ast: &'a Ast,
    sm: &'a SourceManager,
    pp: &'a PpRecord,
    root: Option<DeclId>,
    (edited_openings, segments): (&[DeclId], &[OpeningWrapSegment]),
    new_root: Symbol,
    added: &[AddedUsingDirective<'_>],
    pair: Option<SplitDirectivePair<'_>>,
    placement_options: &PlacementOptions,
    mut diag: Option<&mut SplitDiagCollector<'_>>,
) -> Result<(RequalSession<'a, 'c>, SplitPlacementEvidence), SplitSegmentRefusal> {
    use RequalReason as R;

    let mut session = RequalSession {
        opening_split: true,
        ..RequalSession::new(ast, sm, pp, &NsCounterfactual::NONE)
            .with_placement_options(placement_options.clone())
    };
    validate_edited_openings(ast, root, edited_openings, segments)?;

    let opts = ast
        .placement_lex_options
        .ok_or_else(|| SplitSegmentRefusal::new(None, None, None, None, R::NoEvidence))?;

    let (old_root_primary, old_root, order, by_opening) =
        collect_and_propagate_segments(ast, sm, pp, opts, root, segments)?;
    validate_new_root(ast, opts, old_root_primary, new_root)?;

    let headers = certify_header_renames(
        &session,
        old_root_primary,
        old_root,
        new_root,
        &order,
        &by_opening,
    )?;
    session.header_plan = Some(Box::new(headers));

    let (mut reopen_chains, (split_cut_assumptions, split_cut_assumed, split_cut_arms)) =
        validate_cut_boundaries(
            &session,
            opts,
            &order,
            &by_opening,
            (old_root_primary, old_root, new_root),
            diag.as_deref_mut(),
        )?;

    let (effective, segmented_openings) =
        build_effective_segments(ast, sm, opts, old_root_primary, &by_opening)?;

    let mut unplaced_members = Vec::new();
    for op in segmented_openings {
        if let Err(err) = validate_no_straddle(ast, sm, op, &effective[&op], &mut unplaced_members)
        {
            if let Some(collector) = diag.as_deref_mut() {
                collector.record_refusal(err);
            } else {
                return Err(err);
            }
        }
    }

    let (
        directives,
        mut directive_meta,
        (mut directive_assumptions, mut directive_assumed, mut directive_arms),
    ) = validate_added_directives(
        &session,
        added,
        &effective,
        |index| SplitPlacementSiteKind::AddedDirective { index },
        diag.as_deref_mut(),
    )?;
    if let Some(pair) = pair {
        let (guard_assumptions, guard_assumed, guard_arms) = validate_directive_pair(
            &session,
            pair,
            &effective,
            &mut directive_meta,
            diag.as_deref_mut(),
        )?;
        directive_assumptions.insert(guard_assumptions);
        directive_assumed.merge(&guard_assumed);
        directive_arms.merge(&guard_arms);
    }

    // In diagnostic mode, if any earlier step already recorded a refusal, skip
    // constructing the edited lookup view so we return the exact first refusal
    // alongside every collected site's diagnostics.
    if let Some(collector) = diag.as_deref()
        && let Some(first) = collector.first_refusal
    {
        return Err(first);
    }

    let lowered: Vec<_> = segments
        .iter()
        .map(|s| SplitSegment { opening: s.opening, start: s.start, end: s.end, side: s.side })
        .collect();
    let build_lookup = || match pair {
        Some(pair) => NamespaceLookupAt::with_split_directive_pair(
            ast,
            sm,
            &lowered,
            new_root,
            &directives,
            pair,
        ),
        None => NamespaceLookupAt::with_rooted_split_segments(
            ast,
            sm,
            Some(old_root_primary),
            &lowered,
            new_root,
            &directives,
        ),
    };
    let lookup =
        build_lookup().map_err(|err| map_view_error(ast, sm, err, &effective, &directive_meta))?;

    finalize_reopen_chains(ast, sm, &lookup, &mut reopen_chains);
    let evidence = SplitPlacementEvidence {
        split_cut_assumptions,
        directive_assumptions,
        split_cut_assumed_external_macros: split_cut_assumed.clone(),
        directive_assumed_external_macros: directive_assumed.clone(),
        split_cut_assumed_observed_arms: split_cut_arms.clone(),
        directive_assumed_observed_arms: directive_arms.clone(),
    };
    let placement_state = if *placement_options == DEFAULT_PLACEMENT_OPTIONS
        && split_cut_assumed.is_none()
        && directive_assumed.is_none()
        && split_cut_arms.is_none()
        && directive_arms.is_none()
    {
        None
    } else {
        Some(Box::new(RequalPlacementState {
            options: placement_options.clone(),
            split_cut_or_paste_assumed: split_cut_assumed,
            directive_assumed,
            split_cut_or_paste_observed_arms: split_cut_arms,
            directive_observed_arms: directive_arms,
        }))
    };
    let session = RequalSession {
        opening_split: true,
        split_cut_or_paste_assumptions: split_cut_assumptions,
        directive_assumptions,
        placement_state,
        header_plan: session.header_plan.take(),
        split_reopen_chains: reopen_chains.into_boxed_slice(),
        unplaced_members: unplaced_members.into_boxed_slice(),
        ..RequalSession::new(ast, sm, pp, &NsCounterfactual::NONE)
    };
    session.edited.set(Ok(Box::new(lookup))).expect("new requalification session");
    let session = resolve_dangling_directives(session, build_lookup, |err| {
        map_view_error(ast, sm, err, &effective, &directive_meta)
    })?;
    Ok((session, evidence))
}

fn resolve_dangling_directives<'a, 'c>(
    mut session: RequalSession<'a, 'c>,
    build_lookup: impl Fn() -> Result<NamespaceLookupAt<'a, 'c>, NsViewError>,
    map_err: impl Fn(NsViewError) -> SplitSegmentRefusal,
) -> Result<RequalSession<'a, 'c>, SplitSegmentRefusal> {
    // A projected designation that changes the written spelling needs a
    // certified respelling. Marking an entry as dangling can invalidate
    // another's respelling, so repeat to a fixed point.
    let mut dangling = HashSet::new();
    loop {
        let found = uncertifiable_renamed_directives(&session);
        if found.is_empty() {
            return Ok(session);
        }
        dangling.extend(found);
        let lookup = build_lookup()
            .map(|lookup| lookup.with_dangling_directives(dangling.iter().copied()))
            .map_err(&map_err)?;
        let chains = std::mem::take(&mut session.split_reopen_chains);
        let split_cut_or_paste_assumptions = session.split_cut_or_paste_assumptions;
        let directive_assumptions = session.directive_assumptions;
        let placement_state = session.placement_state.take();
        session = RequalSession {
            opening_split: true,
            split_cut_or_paste_assumptions,
            directive_assumptions,
            placement_state,
            header_plan: session.header_plan.take(),
            unplaced_members: std::mem::take(&mut session.unplaced_members),
            split_reopen_chains: chains,
            ..RequalSession::new(session.ast, session.sm, session.pp, &NsCounterfactual::NONE)
        };
        session.edited.set(Ok(Box::new(lookup))).expect("new requalification session");
    }
}

fn validate_directive_pair(
    session: &RequalSession<'_, '_>,
    pair: SplitDirectivePair<'_>,
    effective: &OpeningMap,
    meta: &mut DirectiveMeta,
    mut diag: Option<&mut SplitDiagCollector<'_>>,
) -> Result<Step7SiteEvidence, SplitSegmentRefusal> {
    use RequalReason as R;
    let ast = session.ast;
    let refs = &ast.written_refs;
    let retained = pair.retained_directive;
    let refuse = |reason| SplitSegmentRefusal::new(None, None, None, Some(retained), reason);
    let retained_check = (|| -> Result<(), SplitSegmentRefusal> {
        let (id, row) = refs
            .iter()
            .find(|&(_, row)| {
                row.role == RefRole::UsingDirective && row.enclosing == Some(retained)
            })
            .ok_or_else(|| refuse(R::DirectiveNomination))?;
        let original = written_name(session, id, row).map_err(refuse)?;
        check_namespace_token(ast, &original, true).map_err(refuse)?;
        if !original.rooted {
            check_root_boundary(session, original.start, original.start, true).map_err(refuse)?;
        }
        for &part in pair.retained {
            check_macro(session, part, original.start).map_err(refuse)?;
        }
        Ok(())
    })();
    if let Err(err) = retained_check {
        if let Some(collector) = diag.as_deref_mut() {
            collector.record_refusal(err);
        } else {
            return Err(err);
        }
    }
    let mut assumptions = PlacementAssumptions::NONE;
    let mut assumed_macros = AssumedExternalMacros::None;
    let mut assumed_arms = AssumedObservedArms::None;
    if let Some(guard) = pair.guard {
        let (validated, sites, (guard_assumptions, guard_assumed, guard_arms)) =
            validate_added_directives(
                session,
                &[AddedUsingDirective {
                    at: guard.at,
                    written: guard.target,
                    rooted: true,
                    target: guard.target,
                    at_boundary: None,
                }],
                effective,
                |_| SplitPlacementSiteKind::GuardDirective,
                diag.as_deref_mut(),
            )?;
        if let Some(first) = validated.first() {
            if first.opening != ast.tu {
                let err = SplitSegmentRefusal::new(
                    None,
                    Some(first.opening),
                    Some(guard.at),
                    None,
                    R::DirectiveSite,
                );
                if let Some(collector) = diag {
                    let located = collector.record_refusal(err);
                    if let Some(last) = collector.sites.last_mut()
                        && last.refusal.is_none()
                    {
                        last.refusal = Some(located);
                    }
                } else {
                    return Err(err);
                }
            }
            meta.extend(sites);
            assumptions.insert(guard_assumptions);
            assumed_macros.merge(&guard_assumed);
            assumed_arms.merge(&guard_arms);
        }
    }
    Ok((assumptions, assumed_macros, assumed_arms))
}

fn finalize_reopen_chains(
    ast: &Ast,
    sm: &SourceManager,
    lookup: &NamespaceLookupAt<'_, '_>,
    chains: &mut [SplitReopenChain],
) {
    for chain in chains.iter_mut() {
        for group in &mut chain.groups {
            for comp in &mut group.components {
                let primary = ast.primary_context(comp.opening);
                comp.namespace = match chain.side {
                    SplitSide::Retained => NsRef::Real(primary),
                    SplitSide::Moved => {
                        lookup.split_moved_namespace(primary).unwrap_or(NsRef::Real(primary))
                    }
                };
            }
        }
    }
    chains.sort_by(|a, b| {
        tu_cmp(sm, a.boundary, b.boundary).then_with(|| a.boundary.cmp(&b.boundary))
    });
}

/// The written using-directive or namespace alias for a row, if any.
fn directive_decl(ast: &Ast, id: WrittenRefId) -> Option<DeclId> {
    let refs = &ast.written_refs;
    if id.index() >= refs.len() {
        return None;
    }
    let row = refs.get(id);
    let kind = match row.role {
        RefRole::UsingDirective => DeclKind::UsingDirective,
        RefRole::NamespaceAlias => DeclKind::NamespaceAlias,
        _ => return None,
    };
    row.enclosing.filter(|&d| ast.decls.get(d).kind() == kind)
}

/// The written directive or alias and its target when the projection reads
/// it by a respelling or the written text designates a moved part.
fn renamed_directive(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
) -> Result<Option<(DeclId, NsRef)>, RequalReason> {
    let Some(directive) = directive_decl(session.ast, id) else { return Ok(None) };
    let lookup = session.edited_lookup()?;
    // WP-5160: a directive the projection reads by its respelling to the
    // retained part of its nominee is checked the same way.
    let respelled = lookup.split_directive_renamed(directive).ok().flatten();
    let nominee = respelled.or_else(|| {
        lookup.split_directive_nominee(directive).ok().filter(|ns| matches!(ns, NsRef::New(_)))
    });
    Ok(nominee.map(|nominee| (directive, nominee)))
}

/// Uses the projected target for a whole-nomination respelling. On a using
/// directive, a qualifier replacement that keeps the direct name of a split
/// nominee uses that nominee's parent. Other qualifiers use written ownership.
pub(super) fn directive_target(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
) -> Result<Option<NsRef>, RequalReason> {
    let ast = session.ast;
    let Some(directive) = directive_decl(ast, id) else { return Ok(None) };
    let row = ast.written_refs.get(id);
    let renamed = renamed_directive(session, id)?;
    if let Some((_, nominee)) = renamed {
        let original = written_name(session, id, row)?;
        if original.qualifier.len() + 1 == usize::from(replaced) {
            return Ok(Some(nominee));
        }
    }

    // Qualifiers of alias declarations and names that denote aliases keep
    // the written name's owner.
    if row.role != RefRole::UsingDirective
        || row
            .entity
            .is_some_and(|d| ast.decls.get(ast.strip_shadow(d)).kind() == DeclKind::NamespaceAlias)
    {
        return Ok(None);
    }
    let lookup = session.edited_lookup()?;
    // The written nomination can still find the retained half directly.
    if renamed.is_none()
        && !matches!(lookup.split_directive_nominee(directive), Ok(NsRef::Real(primary))
            if lookup.split_moved_namespace(primary).is_some())
    {
        return Ok(None);
    }
    Ok(lookup.split_directive_owner(directive).ok())
}

/// Certifies a directive or alias that designates a moved part or that the
/// projection reads by a respelling. Replaces the first `replaced` qualifier
/// components with `proposed` or `target`'s full path. One more than the
/// qualifier's length replaces the whole nomination. A spelling that fails
/// to find the projected target at the declaration gives `QualifierUnstable`.
/// Returns `None` for rows outside this check.
pub(super) fn renamed_directive_spelling(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    target: NsRef,
    rooted: bool,
    proposed: Option<&[Symbol]>,
) -> Result<Option<Vec<Symbol>>, RequalReason> {
    use RequalReason as R;
    let Some((directive, nominee)) = renamed_directive(session, id)? else {
        return Ok(None);
    };
    let ast = session.ast;
    let row = ast.written_refs.get(id);
    let lookup = session.edited_lookup()?;
    let original = written_name(session, id, row)?;
    if original.in_macro || !row.range.lo.is_file() {
        return Err(written_macro(session, row.range.lo)
            .map_or(R::InsideMacroInvocation, R::QualifierIsMacro));
    }
    check_namespace_token(ast, &original, true)?;
    let path = spelling_path(lookup, target, proposed)?;
    let replaced = usize::from(replaced);
    let whole_replaced = replaced == original.qualifier.len() + 1;
    let spelling: Vec<_> = if let Some(suffix) = original.qualifier.get(replaced..) {
        path.iter().chain(suffix).copied().chain(std::iter::once(original.terminal)).collect()
    } else if whole_replaced && !path.is_empty() {
        path.clone()
    } else {
        return Err(R::UnsupportedForm);
    };
    let rooted = rooted || (replaced == 0 && path.is_empty() && original.rooted);
    if rooted != original.rooted {
        check_root_boundary(session, original.start, original.start, rooted)?;
    }
    for &component in &path {
        check_macro(session, component, original.start)?;
    }
    if proposed.is_some() {
        let expected = lookup.namespace(target).map_err(|_| R::NoEvidence)?;
        if whole_replaced {
            if expected != nominee {
                return Err(R::QualifierUnstable);
            }
        } else if !path.is_empty() {
            let prefix_ns = lookup
                .split_directive_respelling(directive, &path, rooted)
                .map_err(lookup_refusal)?;
            if prefix_ns != Some(expected) {
                return Err(R::QualifierUnstable);
            }
        }
    }
    let nominated =
        lookup.split_directive_respelling(directive, &spelling, rooted).map_err(lookup_refusal)?;
    if nominated != Some(nominee) {
        return Err(R::QualifierUnstable);
    }
    Ok(Some(path))
}

/// Directives and namespace aliases read by a respelling whose whole
/// nomination has no certified spelling. For a moved target, a visible
/// relative tail can also certify.
fn uncertifiable_renamed_directives(session: &RequalSession<'_, '_>) -> Vec<DeclId> {
    let Ok(lookup) = session.edited_lookup() else { return Vec::new() };
    let mut dangling = Vec::new();
    for (id, directive) in lookup.split_renamed_directive_candidates() {
        let Ok(Some(nominee)) = lookup.split_directive_renamed(directive) else { continue };
        let row = session.ast.written_refs.get(id);
        let replaced = written_name(session, id, row)
            .ok()
            .and_then(|original| u8::try_from(original.qualifier.len() + 1).ok());
        let has_full_path = matches!(lookup.path(nominee), Ok(Some(_)));
        let tail = if matches!(nominee, NsRef::New(_)) {
            lookup.tail_path(nominee).unwrap_or_default()
        } else {
            Vec::new()
        };
        let tail_start = usize::from(has_full_path);
        let certified = replaced.is_some_and(|replaced| {
            [true, false]
                .into_iter()
                .any(|rooted| respell_admissible(session, id, replaced, nominee, rooted).is_ok())
                || (tail_start..tail.len()).any(|start| {
                    super::respell_admissible_written(
                        session,
                        id,
                        replaced,
                        nominee,
                        &tail[start..],
                        false,
                    )
                    .is_ok()
                })
        });
        if !certified {
            dangling.push(directive);
        }
    }
    dangling
}

/// The root opening that holds `opening`: the enclosing opening of namespace
/// `root`, or the outermost enclosing opening when no root is named.
fn root_opening(
    ast: &Ast,
    opening: DeclId,
    root: Option<DeclId>,
) -> Result<kiln_ast::decl_extents::NamespaceDef, RequalReason> {
    let Some(root) = root else { return outer_opening(ast, opening) };
    let mut def = ast.namespace_def(opening).ok_or(RequalReason::UnsupportedForm)?;
    loop {
        if ast.primary_context(def.decl) == root {
            let group_parent =
                ast.namespace_def(def.first_decl).map_or(def.parent, |first| first.parent);
            let parent = skip_cxx_linkage(ast, group_parent);
            if parent != ast.tu && ast.namespace_def(parent).is_none() {
                return Err(RequalReason::UnsupportedForm);
            }
            return Ok(def);
        }
        let parent = skip_cxx_linkage(ast, def.parent);
        def = ast.namespace_def(parent).ok_or(RequalReason::UnsupportedForm)?;
    }
}

fn validate_edited_openings(
    ast: &Ast,
    root: Option<DeclId>,
    edited_openings: &[DeclId],
    segments: &[OpeningWrapSegment],
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    let mut edited_set = HashSet::with_capacity(edited_openings.len());
    for &op in edited_openings {
        if ast.namespace_def(op).is_none() {
            return Err(SplitSegmentRefusal::new(None, Some(op), None, None, R::UnsupportedForm));
        }
        edited_set.insert(op);
    }
    if segments.is_empty() {
        let missing = edited_openings.first().copied();
        return Err(SplitSegmentRefusal::new(None, missing, None, None, R::UnsupportedForm));
    }
    let mut supplied_openings = HashSet::new();
    for (idx, seg) in segments.iter().enumerate() {
        let covered = edited_set.contains(&seg.opening)
            || root_opening(ast, seg.opening, root)
                .is_ok_and(|root| edited_set.contains(&root.decl));
        if !covered {
            return Err(SplitSegmentRefusal::new(
                Some(idx),
                Some(seg.opening),
                seg.start.or(seg.end),
                enclosing_linkage_or_export(ast, seg.opening),
                R::UnsupportedForm,
            ));
        }
        supplied_openings.insert(seg.opening);
    }
    for &op in edited_openings {
        if !supplied_openings.contains(&op) {
            return Err(SplitSegmentRefusal::new(None, Some(op), None, None, R::UnsupportedForm));
        }
    }
    Ok(())
}

fn collect_and_propagate_segments(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    opts: kiln_lex::LexOptions,
    named_root: Option<DeclId>,
    segments: &[OpeningWrapSegment],
) -> Result<(DeclId, Symbol, Vec<DeclId>, OpeningMap), SplitSegmentRefusal> {
    use RequalReason as R;
    let mut order = Vec::new();
    let mut by_opening: OpeningMap = HashMap::new();
    let mut old_root_info: Option<(DeclId, Symbol)> = None;
    for (idx, seg) in segments.iter().enumerate() {
        let seg_err = |reason| {
            SplitSegmentRefusal::new(
                Some(idx),
                Some(seg.opening),
                seg.start.or(seg.end),
                None,
                reason,
            )
        };
        let def = ast.namespace_def(seg.opening).ok_or_else(|| seg_err(R::UnsupportedForm))?;
        let root = root_opening(ast, seg.opening, named_root).map_err(|reason| {
            SplitSegmentRefusal::new(
                Some(idx),
                Some(seg.opening),
                seg.start.or(seg.end),
                enclosing_linkage_or_export(ast, seg.opening),
                reason,
            )
        })?;
        let root_name = ast
            .decls
            .get(root.decl)
            .name()
            .as_ident()
            .ok_or_else(|| seg_err(R::UnsupportedForm))?;
        let root_primary = ast.primary_context(root.decl);
        if ast.decls.namespace(root_primary).is_some_and(NamespaceData::is_inline)
            || root.rbrace.is_none()
            || def.rbrace.is_none()
        {
            return Err(seg_err(R::UnsupportedForm));
        }
        if let Some((expected_primary, expected_name)) = old_root_info {
            if expected_primary != root_primary || expected_name != root_name {
                return Err(seg_err(R::UnsupportedForm));
            }
        } else {
            old_root_info = Some((root_primary, root_name));
        }
        let entry = by_opening.entry(seg.opening).or_insert_with(|| {
            order.push(seg.opening);
            Vec::new()
        });
        entry.push(IndexedSegment {
            input_idx: Some(idx),
            start: seg.start,
            end: seg.end,
            side: seg.side,
        });
    }
    let (old_root_primary, old_root) = old_root_info.expect("non-empty segments");
    for &op in &order {
        let def = ast.namespace_def(op).expect("validated opening");
        validate_opening_tiling(ast, sm, pp, opts, def, &by_opening[&op])?;
    }
    propagate_nested_groups(ast, old_root_primary, &mut order, &mut by_opening)?;
    Ok((old_root_primary, old_root, order, by_opening))
}

fn propagate_nested_groups(
    ast: &Ast,
    old_root_primary: DeclId,
    order: &mut Vec<DeclId>,
    by_opening: &mut OpeningMap,
) -> Result<(), SplitSegmentRefusal> {
    let mut group_members: HashMap<DeclId, Vec<DeclId>> = HashMap::new();
    for def in ast.namespace_defs() {
        if root_opening(ast, def.decl, Some(old_root_primary)).is_ok() {
            group_members.entry(def.first_decl).or_default().push(def.decl);
        }
    }
    for members in group_members.values() {
        let mut canonical: Option<&Vec<IndexedSegment>> = None;
        for &decl in members {
            if let Some(segs) = by_opening.get(&decl) {
                if let Some(prev) = canonical {
                    if !same_tiling(prev, segs) {
                        let first = segs[0];
                        return Err(SplitSegmentRefusal::new(
                            first.input_idx,
                            Some(decl),
                            first.start.or(first.end),
                            None,
                            RequalReason::UnsupportedForm,
                        ));
                    }
                } else {
                    canonical = Some(segs);
                }
            }
        }
        if let Some(segs) = canonical.cloned() {
            for &decl in members {
                by_opening.entry(decl).or_insert_with(|| {
                    order.push(decl);
                    segs.clone()
                });
            }
        }
    }
    Ok(())
}

fn build_effective_segments(
    ast: &Ast,
    sm: &SourceManager,
    opts: kiln_lex::LexOptions,
    old_root_primary: DeclId,
    by_opening: &OpeningMap,
) -> Result<(OpeningMap, Vec<DeclId>), SplitSegmentRefusal> {
    use RequalReason as R;
    let mut affected = HashSet::new();
    let mut effective: OpeningMap = HashMap::new();
    let mut segmented_openings = Vec::new();
    for def in ast.namespace_defs() {
        let lexical = lexical_namespace(ast, def.parent);
        let is_root = ast.primary_context(def.decl) == old_root_primary;
        if !is_root && !affected.contains(&lexical) {
            continue;
        }
        affected.insert(def.decl);

        let segs = if let Some(explicit) = by_opening.get(&def.decl) {
            if !is_root && def.first_decl == def.decl {
                validate_child_alignment(
                    ast,
                    sm,
                    opts,
                    def,
                    (lexical, &effective[&lexical]),
                    explicit,
                )?;
            }
            explicit.clone()
        } else if is_root {
            vec![IndexedSegment {
                input_idx: None,
                start: None,
                end: None,
                side: SplitSide::Retained,
            }]
        } else {
            let parent_segs = &effective[&lexical];
            if parent_segs.len() == 1 {
                vec![IndexedSegment {
                    input_idx: parent_segs[0].input_idx,
                    start: None,
                    end: None,
                    side: parent_segs[0].side,
                }]
            } else {
                let Some((lo, hi)) = decl_file_span(ast, sm, def.first_decl) else {
                    return Err(SplitSegmentRefusal::new(
                        parent_segs[0].input_idx,
                        Some(lexical),
                        None,
                        Some(def.first_decl),
                        R::NoEvidence,
                    ));
                };
                if let Some((seg_idx, b)) = straddled_boundary(sm, parent_segs, lo, hi) {
                    return Err(SplitSegmentRefusal::new(
                        seg_idx,
                        Some(lexical),
                        Some(b),
                        Some(def.first_decl),
                        R::UnsupportedForm,
                    ));
                }
                let entry = segment_at_entry(sm, parent_segs, lo);
                vec![IndexedSegment {
                    input_idx: entry.input_idx,
                    start: None,
                    end: None,
                    side: entry.side,
                }]
            }
        };
        if segs.len() > 1 {
            segmented_openings.push(def.decl);
        }
        effective.insert(def.decl, segs);
    }
    Ok((effective, segmented_openings))
}

#[allow(clippy::too_many_lines)]
fn validate_added_directives<'d>(
    session: &RequalSession<'_, '_>,
    added: &[AddedUsingDirective<'d>],
    effective: &OpeningMap,
    site_kind: impl Fn(usize) -> SplitPlacementSiteKind,
    mut diag: Option<&mut SplitDiagCollector<'_>>,
) -> Result<(Vec<SplitUsingDirective<'d>>, DirectiveMeta, Step7SiteEvidence), SplitSegmentRefusal> {
    use RequalReason as R;
    let ast = session.ast;
    let sm = session.sm;
    let pp = session.pp;
    let mut directives = Vec::with_capacity(added.len());
    let mut directive_meta: DirectiveMeta = HashMap::new();
    let mut assumptions = PlacementAssumptions::NONE;
    let mut assumed_macros = AssumedExternalMacros::None;
    let mut assumed_arms = AssumedObservedArms::None;
    for (idx, directive) in added.iter().enumerate() {
        let at = directive.at;
        let kind = site_kind(idx);
        let site_err =
            |seg, op| SplitSegmentRefusal::new(seg, op, Some(at), None, R::DirectiveSite);
        let pre = (|| -> Result<(kiln_source::FileId, u32), SplitSegmentRefusal> {
            let (file, offset) = sm.offset_of(at).ok_or_else(|| site_err(None, None))?;
            let (base, _) = sm.entry_bounds(at).ok_or_else(|| site_err(None, None))?;
            check_source_site(session, Span::new(at, at), base)
                .map_err(|_| site_err(None, None))?;
            Ok((file, offset))
        })();
        let (file, offset) = match pre {
            Ok(v) => v,
            Err(err) => {
                if let Some(collector) = diag.as_deref_mut() {
                    let located = collector.record_refusal(err);
                    collector.sites.push(SplitPlacementSiteHazards {
                        kind,
                        boundary: at,
                        site: site_of_loc(sm, at),
                        exempt_macros: Vec::new(),
                        placement: None,
                        exempted_hazards: Vec::new(),
                        refusal: Some(located),
                    });
                    continue;
                }
                return Err(err);
            }
        };

        let (ev, placement_report) = if let Some(collector) = diag.as_deref_mut() {
            let report = placement_hazards(ast, sm, pp, file, offset, session.placement_options());
            if let Ok(ev) = report.verdict.clone() {
                (ev, Some(report))
            } else {
                let located = collector.record_refusal(site_err(None, None));
                collector.sites.push(SplitPlacementSiteHazards {
                    kind,
                    boundary: at,
                    site: site_of_loc(sm, at),
                    exempt_macros: Vec::new(),
                    placement: Some(report),
                    exempted_hazards: Vec::new(),
                    refusal: Some(located),
                });
                continue;
            }
        } else {
            let ev = placement_admissible_with_options(
                ast,
                sm,
                pp,
                file,
                offset,
                session.placement_options(),
            )
            .map_err(|_| site_err(None, None))?;
            (ev, None)
        };

        let placement = ev.placement;
        assumptions.insert(ev.assumptions);
        assumed_macros.merge(&ev.assumed_external_macros);
        assumed_arms.merge(&ev.assumed_observed_arms);

        let post = (|| -> Result<Option<usize>, SplitSegmentRefusal> {
            let seg_idx = if let Some(segs) = effective.get(&placement.opening) {
                if let Some(pair) = segs.windows(2).find(|pair| pair[1].start == Some(at)) {
                    match directive.at_boundary {
                        None => {
                            return Err(site_err(
                                pair[0].input_idx.or(pair[1].input_idx),
                                Some(placement.opening),
                            ));
                        }
                        Some(BoundarySide::EndsSegment) => pair[0].input_idx,
                        Some(BoundarySide::StartsSegment) => pair[1].input_idx,
                    }
                } else {
                    let containing = segment_at_entry(sm, segs, at).input_idx;
                    if directive.at_boundary.is_some() {
                        return Err(site_err(containing, Some(placement.opening)));
                    }
                    containing
                }
            } else {
                if directive.at_boundary.is_some() {
                    return Err(site_err(None, Some(placement.opening)));
                }
                None
            };
            for word in [ast.symbols().intern("using"), ast.symbols().intern("namespace")]
                .into_iter()
                .chain(directive.written.iter().copied())
            {
                check_macro(session, word, at).map_err(|reason| {
                    SplitSegmentRefusal::new(
                        seg_idx,
                        Some(placement.opening),
                        Some(at),
                        None,
                        reason,
                    )
                })?;
            }
            Ok(seg_idx)
        })();

        match post {
            Ok(seg_idx) => {
                if let Some(collector) = diag.as_deref_mut() {
                    collector.sites.push(SplitPlacementSiteHazards {
                        kind,
                        boundary: at,
                        site: site_of_loc(sm, at),
                        exempt_macros: Vec::new(),
                        placement: placement_report,
                        exempted_hazards: Vec::new(),
                        refusal: None,
                    });
                }
                directive_meta.entry(at).or_insert((seg_idx, placement.opening));
                directives.push(SplitUsingDirective {
                    at,
                    opening: placement.opening,
                    written: directive.written,
                    rooted: directive.rooted,
                    target: directive.target,
                    at_boundary: directive.at_boundary,
                });
            }
            Err(err) => {
                if let Some(collector) = diag.as_deref_mut() {
                    let located = collector.record_refusal(err);
                    collector.sites.push(SplitPlacementSiteHazards {
                        kind,
                        boundary: at,
                        site: site_of_loc(sm, at),
                        exempt_macros: Vec::new(),
                        placement: placement_report,
                        exempted_hazards: Vec::new(),
                        refusal: Some(located),
                    });
                    continue;
                }
                return Err(err);
            }
        }
    }
    Ok((directives, directive_meta, (assumptions, assumed_macros, assumed_arms)))
}

fn validate_new_root(
    ast: &Ast,
    opts: kiln_lex::LexOptions,
    old_root_primary: DeclId,
    new_root: Symbol,
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    let spelling = new_root.as_str(ast.symbols());
    let keywords = Keywords::with_std(
        ast.symbols(),
        opts.gnu,
        opts.std >= Std::Cxx11,
        opts.std >= Std::Cxx26,
        22,
    );
    if !is_identifier(spelling)
        || !keywords.is_ident(new_root)
        || alternative_token(spelling).is_some()
    {
        return Err(SplitSegmentRefusal::new(None, None, None, None, R::UnsupportedForm));
    }
    // The new name must be fresh in the namespace that encloses the renamed
    // one, including its inline namespace set, hidden friends
    // ([namespace.memdef]/3, [temp.friend]/1), and block-scope `extern`
    // variable or function declarations targeting that scope ([basic.link]/6,
    // [dcl.meaning.general]/3.5, [namespace.def.general]/2, [basic.scope.scope]):
    // `namespace new_root {` there would otherwise reopen or collide with that
    // declaration.
    let enclosing = super::in_place::namespace_parent(ast, old_root_primary, false)
        .ok_or_else(|| SplitSegmentRefusal::new(None, None, None, None, R::NoEvidence))?;
    if ast.lookup_local(enclosing, DeclName::ident(new_root)).iter().next().is_some()
        || has_block_scope_extern_collision(ast, enclosing, new_root)
    {
        return Err(SplitSegmentRefusal::new(None, None, None, None, R::QualifierUnstable));
    }
    Ok(())
}

pub(super) fn has_block_scope_extern_collision(
    ast: &Ast,
    enclosing: DeclId,
    new_root: Symbol,
) -> bool {
    let mut enclosing_set = HashSet::new();
    let mut work = vec![ast.primary_context(enclosing)];
    while let Some(ns) = work.pop() {
        let ns = ast.primary_context(ns);
        if enclosing_set.insert(ns) {
            for &child in ast.lookup.inline_children(ns) {
                work.push(ast.primary_context(child));
            }
        }
    }
    let target_name = DeclName::ident(new_root);
    ast.decls.ids().any(|d| {
        let decl = ast.decls.get(d);
        if decl.name() != target_name || decl.has(DeclFlags::INVALID) {
            return false;
        }
        if ast.is_block_scope_extern(d) {
            return enclosing_set.contains(&block_scope_extern_target_namespace(ast, d));
        }
        // A friend class template declared in a dependent class is left out of
        // its enclosing namespace's lookup table until instantiation
        // ([temp.friend]/1), yet introducing a namespace of the same name in
        // that scope still collides with it.
        decl.kind() == DeclKind::ClassTemplate
            && decl.misc().friend() == FriendKind::Undeclared
            && decl.ctx().is_some_and(|c| {
                enclosing_set.contains(&ast.primary_context(ast.redecl_context(c)))
            })
    })
}

fn block_scope_extern_target_namespace(ast: &Ast, mut cur: DeclId) -> DeclId {
    for _ in 0..10_000 {
        if matches!(ast.decls.get(cur).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
            return ast.primary_context(cur);
        }
        if let Some(owner) = ast.closure_owner(cur) {
            cur = owner;
            continue;
        }
        match ast.decls.get(cur).ctx() {
            Some(c) => cur = c,
            None => return ast.tu,
        }
    }
    ast.tu
}

fn validate_opening_tiling(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    opts: kiln_lex::LexOptions,
    def: kiln_ast::decl_extents::NamespaceDef,
    segs: &[IndexedSegment],
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    let err = |idx, b, r| SplitSegmentRefusal::new(idx, Some(def.decl), b, None, r);
    if let Some(start) = segs[0].start {
        return Err(err(segs[0].input_idx, Some(start), R::UnsupportedForm));
    }
    if let Some(last) = segs.last()
        && let Some(end) = last.end
    {
        return Err(err(last.input_idx, Some(end), R::UnsupportedForm));
    }
    if segs.len() == 1 {
        return Ok(());
    }
    let full_pp = pp.scope() == PpRecordScope::Full;
    if def.lbrace.is_macro() && !full_pp {
        return Err(err(segs[0].input_idx, Some(def.lbrace), R::InsideMacroInvocation));
    }
    let rbrace = def.rbrace.expect("validated rbrace");
    if rbrace.is_macro() && !full_pp {
        return Err(err(
            segs.last().and_then(|s| s.input_idx),
            Some(rbrace),
            R::InsideMacroInvocation,
        ));
    }
    if def.lbrace.is_macro()
        && rbrace.is_macro()
        && sm.expansion_span(def.lbrace) == sm.expansion_span(rbrace)
    {
        return Err(err(segs[0].input_idx, Some(def.lbrace), R::InsideMacroInvocation));
    }
    let (body_lo, body_hi) = opening_body_bounds(ast, sm, opts, def)
        .ok_or_else(|| err(segs[0].input_idx, Some(def.lbrace), R::UnsupportedForm))?;
    let mut prev_cut = None;
    for pair in segs.windows(2) {
        let (a, b_seg) = (pair[0], pair[1]);
        let b1 = a.end.ok_or_else(|| err(a.input_idx, None, R::UnsupportedForm))?;
        let b2 = b_seg.start.ok_or_else(|| err(b_seg.input_idx, None, R::UnsupportedForm))?;
        if b1 != b2 {
            return Err(err(b_seg.input_idx, Some(b2), R::UnsupportedForm));
        }
        if b1.is_macro() {
            return Err(err(a.input_idx, Some(b1), R::InsideMacroInvocation));
        }
        if sm.same_entry_distance(body_lo, b1).is_none()
            || sm.same_entry_distance(b1, body_hi).is_none()
            || prev_cut.is_some_and(|p| p >= b1)
        {
            return Err(err(a.input_idx, Some(b1), R::UnsupportedForm));
        }
        prev_cut = Some(b1);
    }
    Ok(())
}

fn certify_header_renames(
    session: &RequalSession<'_, '_>,
    old_root_primary: DeclId,
    old_root: Symbol,
    new_root: Symbol,
    order: &[DeclId],
    by_opening: &OpeningMap,
) -> Result<HeaderPlan, SplitSegmentRefusal> {
    let ast = session.ast;
    let renamed: Vec<_> = order
        .iter()
        .filter_map(|&op| {
            let def = ast.namespace_def(op).expect("validated opening");
            let first = by_opening[&op][0];
            (ast.primary_context(def.decl) == old_root_primary && first.side == SplitSide::Moved)
                .then_some((def, first.input_idx))
        })
        .collect();
    let mut headers = HeaderPlan::new(old_root, new_root, renamed.iter().map(|(def, _)| def.decl));
    for (def, idx) in renamed {
        let site = validate_renamed_root_header(session, def, old_root, new_root, &headers, idx)?;
        headers.edits.push(RenamedHeader { opening: def.decl, site });
    }
    Ok(headers)
}

fn validate_renamed_root_header(
    session: &RequalSession<'_, '_>,
    root: kiln_ast::decl_extents::NamespaceDef,
    old_root: Symbol,
    new_root: Symbol,
    headers: &HeaderPlan,
    seg_idx: Option<usize>,
) -> Result<Loc, SplitSegmentRefusal> {
    use RequalReason as R;
    let refuse =
        |at, decl, reason| SplitSegmentRefusal::new(seg_idx, Some(root.decl), at, decl, reason);
    let name = root.name.ok_or_else(|| refuse(None, None, R::UnsupportedForm))?;
    if name.lo.is_macro() || name.hi.is_macro() {
        return headers.certify_name(session, name).map_err(|failure| {
            let boundary = failure.at.or_else(|| Some(session.sm.expansion_loc(name.lo)));
            refuse(boundary, failure.opening, failure.reason)
        });
    }
    let raw = lex_written_name(session, name, name.hi)
        .map_err(|reason| refuse(Some(name.lo), None, reason))?;
    if !matches!(raw.as_slice(), [token] if token.kind == TokKind::Identifier(old_root) && token.span == name)
    {
        return Err(refuse(Some(name.lo), None, R::UnsupportedForm));
    }
    match session.ast.macro_state_at(new_root, name.lo) {
        Some(MacroState::Defined(_)) => {
            Err(refuse(Some(name.lo), None, R::QualifierIsMacro(new_root)))
        }
        Some(MacroState::Undefined) => Ok(name.lo),
        None => Err(refuse(Some(name.lo), None, R::NoEvidence)),
    }
}

#[allow(clippy::too_many_lines)]
fn validate_cut_boundary(
    session: &RequalSession<'_, '_>,
    opts: kiln_lex::LexOptions,
    op: DeclId,
    (b, next_side): (Loc, SplitSide),
    (root, old_root, new_root): (DeclId, Symbol, Symbol),
    seg_idx: Option<usize>,
    mut diag: Option<&mut SplitDiagCollector<'_>>,
) -> Result<Option<(SplitReopenChain, Step7SiteEvidence)>, SplitSegmentRefusal> {
    use RequalReason as R;
    let ast = session.ast;
    let sm = session.sm;
    let pp = session.pp;
    let refuse = |decl, reason| SplitSegmentRefusal::new(seg_idx, Some(op), Some(b), decl, reason);
    let kind = SplitPlacementSiteKind::SplitCut { segment: seg_idx, opening: op, next_side };

    let pre = (|| -> Result<(kiln_source::FileId, u32, Loc), SplitSegmentRefusal> {
        let (file, offset) = sm.offset_of(b).ok_or_else(|| refuse(None, R::NoEvidence))?;
        let (base, _) = sm.entry_bounds(b).ok_or_else(|| refuse(None, R::NoEvidence))?;
        check_source_site(session, Span::new(b, b), base).map_err(|reason| refuse(None, reason))?;
        Ok((file, offset, base))
    })();
    let (file, offset, base) = match pre {
        Ok(v) => v,
        Err(err) => {
            if let Some(collector) = diag.as_deref_mut() {
                let located = collector.record_refusal(err);
                collector.sites.push(SplitPlacementSiteHazards {
                    kind,
                    boundary: b,
                    site: site_of_loc(sm, b),
                    exempt_macros: Vec::new(),
                    placement: None,
                    exempted_hazards: Vec::new(),
                    refusal: Some(located),
                });
                return Ok(None);
            }
            return Err(err);
        }
    };

    let map_placement_err = |err: PlacementReason| match err {
        PlacementReason::InsideMacroInvocation => refuse(None, R::InsideMacroInvocation),
        PlacementReason::NotMemberBoundary => {
            let decl = session.source_index().ok().and_then(|index| {
                let actual = match index.scope_at(b) {
                    Some(PlacementScope::Namespace(opening, _)) => opening,
                    _ => ast.tu,
                };
                index.neighbours(actual, base, b).0.map(|m| m.decl)
            });
            refuse(decl, R::UnsupportedForm)
        }
        PlacementReason::InsideLinkageOrExport => {
            let decl = session.source_index().ok().and_then(|index| {
                let lexical = index.lexical_opening_at(b)?;
                enclosing_linkage_or_export(ast, lexical).or(Some(lexical))
            });
            refuse(decl, R::UnsupportedForm)
        }
        PlacementReason::OpeningSpansFiles
        | PlacementReason::InsideDirective
        | PlacementReason::InsideComment
        | PlacementReason::UnknownText
        | PlacementReason::ConditionalArmChangesScope { .. }
        | PlacementReason::OuterNotEnclosing
        | PlacementReason::ConditionalEntry { .. }
        | PlacementReason::SystemIncludesUserText => refuse(None, R::UnsupportedForm),
        PlacementReason::NotInUnit
        | PlacementReason::NotEditable
        | PlacementReason::MultipleInstances
        | PlacementReason::OutsideIncludeGuard
        | PlacementReason::SkippedGroup
        | PlacementReason::NoRecord => refuse(None, R::NoEvidence),
    };

    let (placement, live_base, live_at, gap_lo) =
        match placement_admissible_lexical(ast, sm, pp, file, offset) {
            Ok(v) => v,
            Err(reason) => {
                let mapped = map_placement_err(reason);
                if let Some(collector) = diag.as_deref_mut() {
                    let located = collector.record_refusal(mapped);
                    let site = site_of_loc(sm, b);
                    let report = PlacementHazardReport {
                        verdict: Err(reason),
                        hazards: vec![PlacementHazard {
                            reason,
                            rule: PlacementHazardRule::GapOrBoundary,
                            chain_opener: site.clone(),
                            arms: Vec::new(),
                            a5_macros: AssumedExternalMacros::None,
                            a5_unknown_reason: None,
                            a6_receipt: AssumedObservedArms::None,
                            waived_by: PlacementAssumptions::NONE,
                        }],
                    };
                    collector.sites.push(SplitPlacementSiteHazards {
                        kind,
                        boundary: b,
                        site,
                        exempt_macros: Vec::new(),
                        placement: Some(report),
                        exempted_hazards: Vec::new(),
                        refusal: Some(located),
                    });
                    return Ok(None);
                }
                return Err(mapped);
            }
        };

    if !is_opening_or_descendant(ast, placement.opening, op) {
        let err = refuse(None, R::UnsupportedForm);
        if let Some(collector) = diag.as_deref_mut() {
            let located = collector.record_refusal(err);
            collector.sites.push(SplitPlacementSiteHazards {
                kind,
                boundary: b,
                site: site_of_loc(sm, b),
                exempt_macros: Vec::new(),
                placement: None,
                exempted_hazards: Vec::new(),
                refusal: Some(located),
            });
            return Ok(None);
        }
        return Err(err);
    }
    let chain = match validate_reopen_chain(
        session,
        opts,
        (op, placement.opening),
        (b, next_side),
        (root, old_root, new_root),
        seg_idx,
    ) {
        Ok(chain) => chain,
        Err(err) => {
            if let Some(collector) = diag.as_deref_mut() {
                let located = collector.record_refusal(err);
                collector.sites.push(SplitPlacementSiteHazards {
                    kind,
                    boundary: b,
                    site: site_of_loc(sm, b),
                    exempt_macros: Vec::new(),
                    placement: None,
                    exempted_hazards: Vec::new(),
                    refusal: Some(located),
                });
                return Ok(None);
            }
            return Err(err);
        }
    };
    // Enclosing nested namespace openings proved by `validate_reopen_chain` to
    // close and reopen via a pure paired opener/closer macro are re-emitted as
    // written (preserving conditional macro configurations across splits),
    // provided every read definition (live and skipped) of both macros is pure
    // opener/rbrace or empty and untainted by open/prefix/undef/push-pop.
    let raw_pairs = extract_exempt_pairs(&chain);
    let exempt_pairs: Vec<(Loc, &str, &str)> =
        raw_pairs.iter().map(|&(loc, o, c, _)| (loc, o, c)).collect();

    if let Some(collector) = diag {
        let (report, exempted_hazards, matched_indices) =
            collect_placement_config_scope_hazards_exempt(
                ast,
                sm,
                pp,
                placement,
                gap_lo,
                live_base,
                live_at,
                &exempt_pairs,
                session.placement_options(),
            );
        let exempt_macros = matched_indices
            .into_iter()
            .map(|idx| {
                let (_, opener, closer, span) = raw_pairs[idx];
                SplitExemptMacroPair {
                    opener_macro: opener.to_owned(),
                    closer_macro: closer.to_owned(),
                    site: site_of_span(sm, span.lo, span.hi),
                }
            })
            .collect();
        let (res, refusal) = match &report.verdict {
            Ok(ev) => (
                Some((
                    chain,
                    (
                        ev.assumptions,
                        ev.assumed_external_macros.clone(),
                        ev.assumed_observed_arms.clone(),
                    ),
                )),
                None,
            ),
            Err(err) => (None, Some(collector.record_refusal(map_placement_err(*err)))),
        };
        collector.sites.push(SplitPlacementSiteHazards {
            kind,
            boundary: b,
            site: site_of_loc(sm, b),
            exempt_macros,
            placement: Some(report),
            exempted_hazards,
            refusal,
        });
        return Ok(res);
    }

    let cut_ev = check_placement_config_scope_exempt(
        ast,
        sm,
        pp,
        placement.opening,
        gap_lo,
        live_base,
        live_at,
        &exempt_pairs,
        session.placement_options(),
    )
    .map_err(map_placement_err)?;
    Ok(Some((chain, cut_ev)))
}

fn validate_child_alignment(
    ast: &Ast,
    sm: &SourceManager,
    opts: kiln_lex::LexOptions,
    child: kiln_ast::decl_extents::NamespaceDef,
    (parent_opening, parent_segs): (DeclId, &[IndexedSegment]),
    child_segs: &[IndexedSegment],
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    let Some((lo, hi)) = decl_file_span(ast, sm, child.decl) else {
        return Err(SplitSegmentRefusal::new(
            child_segs[0].input_idx,
            Some(child.decl),
            None,
            Some(child.decl),
            R::NoEvidence,
        ));
    };
    let Some((body_lo, body_hi)) = opening_body_bounds(ast, sm, opts, child) else {
        return Err(SplitSegmentRefusal::new(
            child_segs[0].input_idx,
            Some(child.decl),
            None,
            Some(child.decl),
            R::NoEvidence,
        ));
    };

    // No parent cut may split the child's header or closing brace.
    for pair in parent_segs.windows(2) {
        let cut = pair[1].start.expect("validated cut");
        if (loc_lt(sm, lo, cut) && loc_lt(sm, cut, body_lo))
            || (loc_lt(sm, body_hi, cut) && loc_lt(sm, cut, hi))
        {
            return Err(SplitSegmentRefusal::new(
                pair[0].input_idx.or(pair[1].input_idx),
                Some(parent_opening),
                Some(cut),
                Some(child.decl),
                R::UnsupportedForm,
            ));
        }
    }

    // Nested split stack invariant: entry side and exit side must agree with the parent.
    let entry_side = segment_at_entry(sm, parent_segs, lo).side;
    if child_segs[0].side != entry_side {
        return Err(SplitSegmentRefusal::new(
            child_segs[0].input_idx,
            Some(child.decl),
            child_segs[0].start,
            Some(child.decl),
            R::UnsupportedForm,
        ));
    }
    let exit_side = segment_at_exit(sm, parent_segs, hi).side;
    let last = child_segs.last().expect("non-empty segments");
    if last.side != exit_side {
        return Err(SplitSegmentRefusal::new(
            last.input_idx,
            Some(child.decl),
            last.start,
            Some(child.decl),
            R::UnsupportedForm,
        ));
    }

    // Inner cuts listed on parent inside child's body must either be empty (case ii)
    // or match child's cuts & side transitions identically (case i).
    validate_inner_cuts(
        sm,
        (body_lo, body_hi),
        child.decl,
        (parent_opening, parent_segs),
        child_segs,
    )
}

fn validate_inner_cuts(
    sm: &SourceManager,
    (body_lo, body_hi): (Loc, Loc),
    child_decl: DeclId,
    (parent_opening, parent_segs): (DeclId, &[IndexedSegment]),
    child_segs: &[IndexedSegment],
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    let parent_inner: Vec<_> = parent_segs
        .windows(2)
        .filter_map(|pair| {
            let cut = pair[1].start?;
            (loc_le(sm, body_lo, cut) && loc_le(sm, cut, body_hi)).then_some((
                cut,
                pair[0].side,
                pair[1].side,
                pair[0].input_idx.or(pair[1].input_idx),
            ))
        })
        .collect();
    if parent_inner.is_empty() {
        return Ok(());
    }
    let child_cuts: Vec<_> = child_segs
        .windows(2)
        .filter_map(|pair| {
            let cut = pair[1].start?;
            Some((cut, pair[0].side, pair[1].side, pair[0].input_idx.or(pair[1].input_idx)))
        })
        .collect();
    for i in 0..parent_inner.len().max(child_cuts.len()) {
        if let Some(&(p_cut, p_before, p_after, p_seg)) = parent_inner.get(i) {
            let matches = child_cuts.get(i).is_some_and(|&(c_cut, c_before, c_after, _)| {
                p_cut == c_cut && p_before == c_before && p_after == c_after
            });
            if !matches {
                return Err(SplitSegmentRefusal::new(
                    p_seg,
                    Some(parent_opening),
                    Some(p_cut),
                    Some(child_decl),
                    R::UnsupportedForm,
                ));
            }
        } else {
            let &(c_cut, _, _, c_seg) = &child_cuts[i];
            return Err(SplitSegmentRefusal::new(
                c_seg,
                Some(child_decl),
                Some(c_cut),
                Some(child_decl),
                R::UnsupportedForm,
            ));
        }
    }
    Ok(())
}

fn validate_no_straddle(
    ast: &Ast,
    sm: &SourceManager,
    op: DeclId,
    segs: &[IndexedSegment],
    unplaced: &mut Vec<UnplacedMember>,
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    for d in ast.members(op) {
        let decl = ast.decls.get(d);
        if decl.kind() == DeclKind::UsingShadow
            || decl.kind() == DeclKind::Namespace
            || decl.has(DeclFlags::IMPLICIT)
            || is_split_instantiation_backing(ast, d)
        {
            continue;
        }
        if let Some((_, spec)) = ast.spec_info(d)
            && matches!(spec.kind, SpecKind::ImplicitInstantiation | SpecKind::Undeclared)
        {
            continue;
        }
        if ast.modules.owner(d).unit != 0 {
            unplaced.push(UnplacedMember { opening: op, decl: d });
            continue;
        }
        let spans = split_decl_file_spans(ast, sm, d);
        let mut placement_unknown = spans.is_empty();
        for span in spans {
            let Some((lo, hi)) = span else {
                placement_unknown = true;
                continue;
            };
            if let Some((seg_idx, b)) = straddled_boundary(sm, segs, lo, hi) {
                return Err(SplitSegmentRefusal::new(
                    seg_idx,
                    Some(op),
                    Some(b),
                    Some(d),
                    R::UnsupportedForm,
                ));
            }
        }
        if placement_unknown {
            unplaced.push(UnplacedMember { opening: op, decl: d });
        }
    }
    Ok(())
}

fn map_view_error(
    ast: &Ast,
    sm: &SourceManager,
    err: NsViewError,
    effective: &HashMap<DeclId, Vec<IndexedSegment>>,
    directive_meta: &HashMap<Loc, (Option<usize>, DeclId)>,
) -> SplitSegmentRefusal {
    let reason = lookup_refusal(err);
    match err {
        NsViewError::InvalidAddedDirective(at) => {
            let (seg, op) = directive_meta.get(&at).map_or((None, None), |&(s, o)| (s, Some(o)));
            SplitSegmentRefusal::new(seg, op, Some(at), None, reason)
        }
        NsViewError::SplitRedeclaration(d)
        | NsViewError::InlineNamespaceCollision(d)
        | NsViewError::Unanswerable(d) => {
            let (seg, op) = decl_segment_context(ast, sm, d, effective);
            SplitSegmentRefusal::new(seg, op, None, Some(d), reason)
        }
        _ => SplitSegmentRefusal::new(None, None, None, None, reason),
    }
}

fn decl_segment_context(
    ast: &Ast,
    sm: &SourceManager,
    d: DeclId,
    effective: &HashMap<DeclId, Vec<IndexedSegment>>,
) -> (Option<usize>, Option<DeclId>) {
    if let Some(segs) = effective.get(&d) {
        return (segs[0].input_idx, Some(d));
    }
    let op = lexical_namespace(ast, ast.decls.lexical_ctx(d).unwrap_or(ast.tu));
    let Some(segs) = effective.get(&op) else { return (None, None) };
    let seg_idx = decl_file_span(ast, sm, d)
        .map_or(segs[0].input_idx, |(lo, _)| segment_at_entry(sm, segs, lo).input_idx);
    (seg_idx, Some(op))
}

fn same_tiling(a: &[IndexedSegment], b: &[IndexedSegment]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| x.start == y.start && x.end == y.end && x.side == y.side)
}

fn is_opening_or_descendant(ast: &Ast, mut cur: DeclId, ancestor: DeclId) -> bool {
    loop {
        if cur == ancestor {
            return true;
        }
        let Some(def) = ast.namespace_def(cur) else {
            return false;
        };
        if def.parent == ast.tu {
            return false;
        }
        cur = def.parent;
    }
}

fn enclosing_linkage_or_export(ast: &Ast, mut d: DeclId) -> Option<DeclId> {
    if d >= ast.decls.next_id() {
        return None;
    }
    loop {
        if matches!(ast.decls.get(d).kind(), DeclKind::LinkageSpec | DeclKind::Export) {
            return Some(d);
        }
        let parent = ast.decls.lexical_ctx(d)?;
        if parent == d {
            return None;
        }
        d = parent;
    }
}

fn lexical_namespace(ast: &Ast, mut d: DeclId) -> DeclId {
    while !matches!(ast.decls.get(d).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
        let Some(parent) = ast.decls.lexical_ctx(d) else { return ast.tu };
        d = parent;
    }
    d
}

fn straddled_boundary(
    sm: &SourceManager,
    segs: &[IndexedSegment],
    lo: Loc,
    hi: Loc,
) -> Option<(Option<usize>, Loc)> {
    for pair in segs.windows(2) {
        let b = pair[1].start?;
        if loc_lt(sm, lo, b) && loc_lt(sm, b, hi) {
            return Some((pair[0].input_idx.or(pair[1].input_idx), b));
        }
    }
    None
}

fn segment_at_entry(sm: &SourceManager, segs: &[IndexedSegment], at: Loc) -> IndexedSegment {
    let mut idx = 0;
    for (i, seg) in segs.iter().enumerate().skip(1) {
        if let Some(b) = seg.start
            && loc_le(sm, b, at)
        {
            idx = i;
        } else {
            break;
        }
    }
    segs[idx]
}

fn segment_at_exit(sm: &SourceManager, segs: &[IndexedSegment], hi: Loc) -> IndexedSegment {
    let mut idx = 0;
    for (i, seg) in segs.iter().enumerate().skip(1) {
        if let Some(b) = seg.start
            && loc_lt(sm, b, hi)
        {
            idx = i;
        } else {
            break;
        }
    }
    segs[idx]
}

fn decl_file_span(ast: &Ast, sm: &SourceManager, d: DeclId) -> Option<(Loc, Loc)> {
    split_decl_file_spans(ast, sm, d).into_iter().next().flatten()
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
