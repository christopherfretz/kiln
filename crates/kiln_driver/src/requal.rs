//! Exact-site namespace qualifier edits (spec/ast.md §4.3.1).

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt;

pub use kiln_ast::decl::LinkageLang;
use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind, FriendTarget, NamespaceData};
use kiln_ast::decl_extents::DeclEnd;
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::expr::{CastKind, ExprKind};
use kiln_ast::expr_extent::WrittenExtents;
pub use kiln_ast::linkage::{LanguageLinkage, LanguageLinkageRecord};
use kiln_ast::lookup::{LookupKind, NsLookupResult};
use kiln_ast::names::{DeclName, DeclNameKind, DeclNameView};
pub use kiln_ast::ns_lookup::{
    BoundarySide, ProjectedNamespace, SplitDirectiveId, SplitDirectivePair,
    SplitDirectivePairConflict, SplitDirectiveRespelling, SplitDirectiveRespellingConflict,
    SplitGuardedImport, SplitNamespaceBinding, SplitNomination, SplitNomineeEmptiness,
    SplitOpeningIndependence, SplitRedeclaration, SplitRedeclarations, SplitRetainedStub,
    SplitRetainedStubRefusal, SplitSide,
};
use kiln_ast::ns_lookup::{
    DeclarativeOwnership, DeclarativeSpelling, NamespaceLookupAt, NsCounterfactual, NsRef,
    NsViewError, PositionedLookup, RequalTag,
};
use kiln_ast::ns_placement::PlacementIndex;
use kiln_ast::templates::SpecKind;
use kiln_ast::written_refs::{
    QualLink, REF_BUILTIN, REF_DEPENDENT, REF_INEXACT, REF_UNRESOLVED, REF_WOULD_BE_DEPENDENT,
    ROUTES_AMBIGUOUS, RefLookup, RefRole, RouteKind, RouteState, WrittenRef, WrittenRefId,
};
use kiln_ast::{Ast, DeclId, ExprId};
use kiln_lex::{Encoding, LexOptions, Lexer, Punct, Std, TokFlags, TokKind, Token};
use kiln_parse::keywords::{CXX11_KEYWORDS, CXX20_KEYWORDS, Keywords, Kw, alternative_token};
use kiln_pp::{Place, PpRecord, RecordFlags};
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc, SourceManager, Span};

use crate::placement::{
    AssumedExternalMacros, AssumedObservedArms, AssumedPasteProducts, ObservedPlacement,
    PlacementAssumptions, PlacementEvidence, PlacementOptions, ScopeClaim, is_live,
    placement_admissible_with_base_and_options, precedes_line_splice, source_instances,
};

mod adl_call;
mod default_args;
mod dependent_site;
mod dependent_site_respell;
mod forwarder;
mod in_place;
mod introductions;
mod kept_qualified;
mod landing;
mod member;
mod namespace_declarator;
mod object_lookup;
mod operator;
mod position;
mod reason_name;
mod scopes;
mod signature;
pub mod spelling;
mod split;
mod split_reopen;
mod template_id;
pub use dependent_site::{
    AdlScope, DependentLost, DependentRow, DependentSiteRefusal, LostAdl, LostDefinition,
    NoEvidenceReason, dependent_site_admissible,
};
pub use dependent_site_respell::{
    DependentRespellCert, DependentRespellRefusal, DependentRespellSpelling,
    DependentTemplateIdBasis, QualifiedCandidate, dependent_site_respell_admissible,
};
pub use forwarder::{
    ForwarderPlacement, ForwarderPreview, ForwarderReason, ForwarderRefusal, ForwarderUnproved,
    InstalledForwarder, forwarder_admissible,
};
pub use in_place::{
    InPlaceMemberDeclaratorEdit, MacroArgumentEdit, respell_member_declarator_in_place,
    respell_namespace_declarator_in_place, respell_out_of_line_in_place,
};
pub use introductions::{
    NamespaceIntroduction, NamespaceIntroductionKind, NamespaceIntroductionVisibility,
    NamespaceIntroductionsError, NamespacePrimaryVisibility, namespace_introductions,
};
pub use kept_qualified::{
    KeptLookupCandidate, KeptQualifiedRefCheck, KeptQualifiedRefRefusal, KeptQualifiedRefWitness,
};
use kiln_ast::written_ref_coverage::{LocSource, WrittenRefCoverage};
pub use landing::{
    Before, HoldersInexactReason, Landing, LandingReason, MacroDefinitionWitness,
    PlacementCertificate, RenamedHeader, StringizedHolder, StringizedHolders, StringizedKind,
    placement_certificate, respell_stringized_argument_admissible, stringized_argument_certificate,
    stringized_literal_holders, stringized_literal_holders_at, stringized_literal_kind,
    stringized_literal_kind_in,
};
pub use member::{
    MemberDeclaratorEdit, MemberDeclaratorForm, UnchangedDeclarator,
    respell_member_declarator_admissible,
};
#[doc(hidden)]
pub use namespace_declarator::CHECK_SIG_EXPR_ADMITTED_KINDS;
pub use namespace_declarator::respell_namespace_declarator_admissible;
use position::Positions;
use scopes::{Frame, ScopeSet, scope_set};
use signature::SignaturePositions;
pub use split::{
    OpeningWrapSegment, RenameRulePlan, RenameRuleRefusal, RetainedLookupOutcome,
    RetainedNamespaceLookup, SplitReopenChain, SplitReopenComponent, SplitReopenGroup,
    SplitSegmentRefusal, UnplacedMember, rename_rule_plan,
};
pub use template_id::{
    TemplateIdObserver, TemplateIdParseRefusal, TemplateIdSite, template_id_parse_admissible,
};

type RetainedUseCache = HashMap<(DeclId, Vec<DeclId>), Result<(), RequalReason>>;
type OriginalLookupCell<'a> = OnceCell<Result<Box<NamespaceLookupAt<'a, 'static>>, NsViewError>>;
type EditedLookupCell<'a, 'c> = OnceCell<Result<Box<NamespaceLookupAt<'a, 'c>>, NsViewError>>;

#[derive(Default)]
struct BoundaryCache {
    tokens: RefCell<HashMap<Loc, Vec<Token>>>,
    keywords: OnceCell<Option<Box<Keywords>>>,
}

static DEFAULT_PLACEMENT_OPTIONS: PlacementOptions = PlacementOptions::off();
static ASSUMED_EXTERNAL_MACROS_NONE: AssumedExternalMacros = AssumedExternalMacros::None;
static ASSUMED_OBSERVED_ARMS_NONE: AssumedObservedArms = AssumedObservedArms::None;
static ASSUMED_PASTE_PRODUCTS_NONE: AssumedPasteProducts = AssumedPasteProducts::None;

/// Heap-allocated step-7 placement options, A5, A6 and A7 receipts and A8
/// observations kept behind `Option<Box<...>>`
/// so `size_of::<RequalSession>()` stays compact (WP-5278, WP-5282, WP-5415).
#[derive(Clone, Debug, Default)]
struct RequalPlacementState {
    options: PlacementOptions,
    split_cut_or_paste_assumed: AssumedExternalMacros,
    directive_assumed: AssumedExternalMacros,
    split_cut_or_paste_observed_arms: AssumedObservedArms,
    directive_observed_arms: AssumedObservedArms,
    split_cut_or_paste_products: AssumedPasteProducts,
    directive_products: AssumedPasteProducts,
    /// One A8 observation per distinct certified split cut or placement.
    split_cut_or_paste_observed: Vec<ObservedPlacement>,
    /// One A8 observation per distinct certified added directive or guard.
    directive_observed: Vec<ObservedPlacement>,
}

/// Placement evidence accumulated over a set of certified positions (split
/// cuts, placements, or added directives and guards): the step-7
/// assumptions, the A5, A6 and A7 receipts and, under A8, the observation of
/// every certified position (WP-5415).
#[derive(Clone, Debug, Default)]
struct SiteEvidence {
    assumptions: PlacementAssumptions,
    macros: AssumedExternalMacros,
    arms: AssumedObservedArms,
    products: AssumedPasteProducts,
    /// Distinct observations in certification order. Two entries differ in
    /// at least one field (file, offset, instance key, liveness or witness).
    observed: Vec<ObservedPlacement>,
}

impl RequalPlacementState {
    /// The state of a session from the evidence of its split cuts or
    /// placements and of its added directives.
    fn new(options: PlacementOptions, cuts: SiteEvidence, directives: SiteEvidence) -> Self {
        Self {
            options,
            split_cut_or_paste_assumed: cuts.macros,
            directive_assumed: directives.macros,
            split_cut_or_paste_observed_arms: cuts.arms,
            directive_observed_arms: directives.arms,
            split_cut_or_paste_products: cuts.products,
            directive_products: directives.products,
            split_cut_or_paste_observed: cuts.observed,
            directive_observed: directives.observed,
        }
    }
}

impl SiteEvidence {
    /// Adds the evidence of one certified position. Fails closed when an
    /// A8 answer carries no observation, so no position is certified without
    /// being collected.
    fn record(&mut self, ev: PlacementEvidence, options: &PlacementOptions) -> Result<(), ()> {
        match (options.scope, ev.observed) {
            (ScopeClaim::ObservedUnit, Some(observed)) => self.observe(observed),
            (ScopeClaim::Fleet, None) => {}
            _ => return Err(()),
        }
        self.assumptions.insert(ev.assumptions);
        self.macros.merge(&ev.assumed_external_macros);
        self.arms.merge(&ev.assumed_observed_arms);
        self.products.merge(&ev.assumed_paste_products);
        Ok(())
    }

    /// Adds one A8 observation unless an equal one is already present.
    fn observe(&mut self, observed: ObservedPlacement) {
        if !self.observed.contains(&observed) {
            self.observed.push(observed);
        }
    }

    fn merge(&mut self, other: Self) {
        self.assumptions.insert(other.assumptions);
        self.macros.merge(&other.macros);
        self.arms.merge(&other.arms);
        self.products.merge(&other.products);
        for observed in other.observed {
            self.observe(observed);
        }
    }

    /// No receipt and no observation to keep on the session.
    fn is_empty(&self) -> bool {
        self.macros.is_none()
            && self.arms.is_none()
            && self.products.is_none()
            && self.observed.is_empty()
    }
}

/// The finished unit and proposed namespace edits for exact-site spelling
/// queries. All declaration, reference and location IDs belong to this unit.
///
/// On a unit parsed with its namespace layout declined
/// (`FrontEndOptions::ns_layout` off; check
/// `ast.written_refs.ns_layout_declined()`, spec/ast.md §4.3.1, WP-5457),
/// [`Self::new`] still builds a session, but every fallible constructor and
/// every query refuses up front with its type's `LayoutNotRecorded`
/// ([`RequalReason::LayoutNotRecorded`] and its siblings), before any
/// evidence is read. No query answers about the source on such a unit.
pub struct RequalSession<'a, 'c> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    pp: &'a PpRecord,
    cf: &'c NsCounterfactual<'c>,
    opening_split: bool,
    checking_ool_body: Cell<bool>,
    /// When `opening_split` is `true`, step-7 assumptions from split-cut
    /// validation; when `false` (`with_placements_options`), step-7 assumptions
    /// from added-declaration placement validation. Packed with the 1-byte
    /// flags above so `size_of::<RequalSession>()` does not grow.
    split_cut_or_paste_assumptions: PlacementAssumptions,
    directive_assumptions: PlacementAssumptions,
    placement_state: Option<Box<RequalPlacementState>>,
    header_plan: Option<Box<landing::HeaderPlan>>,
    unplaced_members: Box<[UnplacedMember]>,
    split_reopen_chains: Box<[SplitReopenChain]>,
    placements: Vec<(DeclId, Loc)>,
    original: OriginalLookupCell<'a>,
    edited: EditedLookupCell<'a, 'c>,
    installed_forwarders: OnceCell<Vec<InstalledForwarder>>,
    forwarder_failure: OnceCell<ForwarderRefusal>,
    qualifier_successors: OnceCell<Vec<Option<WrittenRefId>>>,
    qualified_frames: OnceCell<Positions<Frame>>,
    /// Qualified frames written inside one macro expansion, by the
    /// expansion's location (KM-3).
    macro_frames: OnceCell<HashMap<Loc, Vec<(Span, Frame)>>>,
    written_template_scopes: OnceCell<Positions<Symbol>>,
    mangled_signature_positions: OnceCell<SignaturePositions>,
    written_ref_coverage: OnceCell<WrittenRefCoverage>,
    sig_memo: RefCell<namespace_declarator::SigMemo>,
    boundary_cache: OnceCell<Box<BoundaryCache>>,
    cast_operand_boundaries: OnceCell<Box<[(Loc, Loc)]>>,
    direct_call_callee_locs: OnceCell<Box<[Loc]>>,
    dependent_member_access_locs: OnceCell<Box<[Loc]>>,
    destructor_rows: OnceCell<Box<[(usize, WrittenRefId)]>>,
    /// Member accesses with a written object, by location (WP-5770).
    member_accesses: OnceCell<Box<[(Loc, ExprId)]>>,
    object_lookup: object_lookup::State,
    retained_use_memo: RefCell<RetainedUseCache>,
    reopened_root: RefCell<Option<Box<in_place::ReopenedRoot<'a, 'c>>>>,
    landing: landing::LandingState,
    dependent_site: OnceCell<Box<dependent_site::DependentSiteState>>,
    #[cfg(test)]
    retained_use_scans: Cell<usize>,
    #[cfg(test)]
    reopened_root_builds: Cell<usize>,
}

impl fmt::Debug for RequalSession<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RequalSession")
            .field("view", self.cf)
            .field("opening_split", &self.opening_split)
            .field("placements", &self.placements)
            .finish_non_exhaustive()
    }
}

impl<'a, 'c> RequalSession<'a, 'c> {
    /// Uses the unit's written references, declaration extents and preprocessing
    /// record. The query refuses when any necessary evidence is unavailable.
    pub fn new(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        cf: &'c NsCounterfactual<'c>,
    ) -> Self {
        Self {
            ast,
            sm,
            pp,
            cf,
            opening_split: false,
            checking_ool_body: Cell::new(false),
            split_cut_or_paste_assumptions: PlacementAssumptions::NONE,
            directive_assumptions: PlacementAssumptions::NONE,
            placement_state: None,
            header_plan: None,
            unplaced_members: Box::default(),
            split_reopen_chains: Box::default(),
            placements: Vec::new(),
            original: OnceCell::new(),
            edited: OnceCell::new(),
            installed_forwarders: OnceCell::new(),
            forwarder_failure: OnceCell::new(),
            qualifier_successors: OnceCell::new(),
            qualified_frames: OnceCell::new(),
            macro_frames: OnceCell::new(),
            written_template_scopes: OnceCell::new(),
            mangled_signature_positions: OnceCell::new(),
            written_ref_coverage: OnceCell::new(),
            sig_memo: RefCell::new(namespace_declarator::SigMemo::default()),
            boundary_cache: OnceCell::new(),
            cast_operand_boundaries: OnceCell::new(),
            direct_call_callee_locs: OnceCell::new(),
            dependent_member_access_locs: OnceCell::new(),
            destructor_rows: OnceCell::new(),
            member_accesses: OnceCell::new(),
            object_lookup: object_lookup::State::default(),
            retained_use_memo: RefCell::new(HashMap::new()),
            reopened_root: RefCell::new(None),
            landing: landing::LandingState::default(),
            dependent_site: OnceCell::new(),
            #[cfg(test)]
            retained_use_scans: Cell::new(0),
            #[cfg(test)]
            reopened_root_builds: Cell::new(0),
        }
    }

    /// Configures caller opt-in [`PlacementOptions`] (such as A5 external
    /// definition neutrality, OFF by default) on this session (WP-5275, WP-5278).
    #[must_use]
    pub fn with_placement_options(mut self, options: PlacementOptions) -> Self {
        if options == DEFAULT_PLACEMENT_OPTIONS && self.placement_state.is_none() {
            return self;
        }
        self.placement_state
            .get_or_insert_with(|| Box::new(RequalPlacementState::default()))
            .options = options;
        self
    }

    /// Returns the [`PlacementOptions`] active on this session (WP-5275, WP-5278).
    #[must_use]
    pub fn placement_options(&self) -> &PlacementOptions {
        self.placement_state.as_deref().map_or(&DEFAULT_PLACEMENT_OPTIONS, |s| &s.options)
    }

    /// Returns the union of all step-7 [`PlacementAssumptions`] relied upon by
    /// placement, split-cut, and added-directive checks during session
    /// construction (WP-5275).
    #[must_use]
    pub const fn placement_assumptions(&self) -> PlacementAssumptions {
        self.split_cut_or_paste_assumptions.union(self.directive_assumptions)
    }

    /// Returns the step-7 [`PlacementAssumptions`] relied upon by split-cut
    /// boundary certification during session construction (WP-5275).
    #[must_use]
    pub const fn split_cut_placement_assumptions(&self) -> PlacementAssumptions {
        if self.opening_split {
            self.split_cut_or_paste_assumptions
        } else {
            PlacementAssumptions::NONE
        }
    }

    /// Returns the step-7 [`PlacementAssumptions`] relied upon by added
    /// using-directive site certification during session construction (WP-5275).
    #[must_use]
    pub const fn directive_placement_assumptions(&self) -> PlacementAssumptions {
        self.directive_assumptions
    }

    /// Returns the complete set of canonical external-macro names assumed
    /// head-neutral under A5 across all placement, split-cut, and
    /// added-directive checks performed during session construction (WP-5278).
    #[must_use]
    pub fn assumed_external_macros(&self) -> AssumedExternalMacros {
        let Some(state) = self.placement_state.as_deref() else {
            return AssumedExternalMacros::None;
        };
        state.split_cut_or_paste_assumed.union(&state.directive_assumed)
    }

    /// Returns the complete set of canonical external-macro names assumed
    /// head-neutral under A5 by split-cut boundary certification during session
    /// construction (WP-5278).
    #[must_use]
    pub fn split_cut_assumed_external_macros(&self) -> &AssumedExternalMacros {
        if !self.opening_split {
            return &ASSUMED_EXTERNAL_MACROS_NONE;
        }
        self.placement_state
            .as_deref()
            .map_or(&ASSUMED_EXTERNAL_MACROS_NONE, |s| &s.split_cut_or_paste_assumed)
    }

    /// Returns the complete set of canonical external-macro names assumed
    /// head-neutral under A5 by added using-directive site certification during
    /// session construction (WP-5278).
    #[must_use]
    pub fn directive_assumed_external_macros(&self) -> &AssumedExternalMacros {
        self.placement_state
            .as_deref()
            .map_or(&ASSUMED_EXTERNAL_MACROS_NONE, |s| &s.directive_assumed)
    }

    /// Returns the complete set of non-live conditional arms and skipped
    /// `#include` sites assumed not taken under A6 across all placement,
    /// split-cut, and added-directive checks performed during session
    /// construction (WP-5282).
    #[must_use]
    pub fn assumed_observed_arms(&self) -> AssumedObservedArms {
        let Some(state) = self.placement_state.as_deref() else {
            return AssumedObservedArms::None;
        };
        state.split_cut_or_paste_observed_arms.union(&state.directive_observed_arms)
    }

    /// Returns the complete set of non-live conditional arms and skipped
    /// `#include` sites assumed not taken under A6 by split-cut boundary
    /// certification during session construction (WP-5282).
    #[must_use]
    pub fn split_cut_assumed_observed_arms(&self) -> &AssumedObservedArms {
        if !self.opening_split {
            return &ASSUMED_OBSERVED_ARMS_NONE;
        }
        self.placement_state
            .as_deref()
            .map_or(&ASSUMED_OBSERVED_ARMS_NONE, |s| &s.split_cut_or_paste_observed_arms)
    }

    /// Returns the complete set of non-live conditional arms and skipped
    /// `#include` sites assumed not taken under A6 by added using-directive
    /// site certification during session construction (WP-5282).
    #[must_use]
    pub fn directive_assumed_observed_arms(&self) -> &AssumedObservedArms {
        self.placement_state
            .as_deref()
            .map_or(&ASSUMED_OBSERVED_ARMS_NONE, |s| &s.directive_observed_arms)
    }

    /// The range form of [`Self::placement_hazards`] with this session's options.
    #[must_use]
    pub fn placement_hazard_cut(&self, file: FileId, offset: u32) -> crate::PlacementHazardCut {
        crate::placement_hazard_cut(
            self.ast,
            self.sm,
            self.pp,
            file,
            offset,
            self.placement_options(),
        )
    }

    /// Diagnostic-only multi-hazard query for a TU-wide placement cut using
    /// this session's configured [`PlacementOptions`] (spec/ast.md §4.3.1,
    /// WP-5294).
    #[must_use]
    pub fn placement_hazards(
        &self,
        file: FileId,
        offset: u32,
    ) -> crate::placement::PlacementHazardReport {
        crate::placement::placement_hazards(
            self.ast,
            self.sm,
            self.pp,
            file,
            offset,
            self.placement_options(),
        )
    }

    /// Diagnostic-only multi-hazard query for a scoped placement cut relative
    /// to `outer` using this session's configured [`PlacementOptions`]
    /// (spec/ast.md §4.3.1, WP-5294).
    #[must_use]
    pub fn placement_hazards_in(
        &self,
        file: FileId,
        offset: u32,
        outer: DeclId,
    ) -> crate::placement::PlacementHazardReport {
        crate::placement::placement_hazards_in(
            self.ast,
            self.sm,
            self.pp,
            file,
            offset,
            outer,
            self.placement_options(),
        )
    }

    /// All plain token-paste products assumed absent under A7 by placement,
    /// split-cut and added using-directive checks during session construction.
    /// A numerical or leaf product can use A7 without adding a name. Consult
    /// [`Self::placement_assumptions`] to check whether A7 was used.
    #[must_use]
    pub fn assumed_paste_products(&self) -> AssumedPasteProducts {
        let Some(state) = &self.placement_state else {
            return AssumedPasteProducts::None;
        };
        let mut products = state.split_cut_or_paste_products.clone();
        products.merge(&state.directive_products);
        products
    }

    /// Plain token-paste products assumed absent under A7 by split cuts only.
    #[must_use]
    pub fn split_cut_assumed_paste_products(&self) -> &AssumedPasteProducts {
        if !self.opening_split {
            return &ASSUMED_PASTE_PRODUCTS_NONE;
        }
        self.placement_state
            .as_deref()
            .map_or(&ASSUMED_PASTE_PRODUCTS_NONE, |state| &state.split_cut_or_paste_products)
    }

    /// Plain token-paste products assumed absent under A7 by added
    /// using-directives, including a split directive pair's guard.
    #[must_use]
    pub fn directive_assumed_paste_products(&self) -> &AssumedPasteProducts {
        self.placement_state
            .as_deref()
            .map_or(&ASSUMED_PASTE_PRODUCTS_NONE, |state| &state.directive_products)
    }

    /// Under A8 ([`ScopeClaim::ObservedUnit`]), the observation of every
    /// position certified during session construction: placements, split
    /// cuts, added using-directives and directive-pair guards, one entry per
    /// distinct [`ObservedPlacement`] (a position seen by two checks is
    /// listed once; two instances of one offset are listed apart), split cuts
    /// and placements first, then directives, each in certification order.
    /// Empty under fleet scope (WP-5415). The caller applies the agreement
    /// rule to these, across every command of its closed build, before it
    /// accepts the edit; an observation is never a fleet claim.
    #[must_use]
    pub fn observed_placements(&self) -> Vec<ObservedPlacement> {
        let Some(state) = self.placement_state.as_deref() else {
            return Vec::new();
        };
        let mut all = SiteEvidence {
            observed: state.split_cut_or_paste_observed.clone(),
            ..SiteEvidence::default()
        };
        for observed in &state.directive_observed {
            all.observe(observed.clone());
        }
        all.observed
    }

    /// Under A8, the observation of every distinct certified split cut, in
    /// certification order. Empty for a session that is not a split and
    /// under fleet scope (WP-5415).
    #[must_use]
    pub fn split_cut_observed_placements(&self) -> &[ObservedPlacement] {
        if !self.opening_split {
            return &[];
        }
        self.placement_state.as_deref().map_or(&[], |s| &s.split_cut_or_paste_observed)
    }

    /// Under A8, the observation of every distinct certified added
    /// using-directive site, including a split directive pair's guard, in
    /// certification order. Empty under fleet scope (WP-5415).
    #[must_use]
    pub fn directive_observed_placements(&self) -> &[ObservedPlacement] {
        self.placement_state.as_deref().map_or(&[], |s| &s.directive_observed)
    }

    /// Uses the actual, independently admissible paste offsets for added
    /// declarations. Each location belongs to the destination opening in
    /// this unit. An addition without a supplied offset may have unknown
    /// visibility at a written site.
    ///
    /// # Errors
    /// A placement is invalid, repeated, or belongs to a different namespace.
    pub fn with_placements(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        cf: &'c NsCounterfactual<'c>,
        placements: &'c [(DeclId, Loc)],
    ) -> Result<Self, RequalReason> {
        Self::with_placements_options(ast, sm, pp, cf, placements, &DEFAULT_PLACEMENT_OPTIONS)
    }

    /// Like [`Self::with_placements`], threading caller opt-in
    /// [`PlacementOptions`] into step-7 placement certification and recording
    /// the relied-upon [`PlacementAssumptions`] and [`AssumedExternalMacros`]
    /// on the returned session, alongside [`Self::assumed_paste_products`].
    ///
    /// # Errors
    /// A placement is invalid, repeated, or belongs to a different namespace.
    pub fn with_placements_options(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        cf: &'c NsCounterfactual<'c>,
        placements: &'c [(DeclId, Loc)],
        options: &PlacementOptions,
    ) -> Result<Self, RequalReason> {
        use RequalReason as R;
        require_layout(ast)?;
        let probe = Self::new(ast, sm, pp, cf).with_placement_options(options.clone());
        let mut canonical = Vec::with_capacity(placements.len());
        let mut actuals = Vec::with_capacity(placements.len());
        let mut evidence = SiteEvidence::default();
        for &(decl, at) in placements {
            let (file, offset) = sm.offset_of(at).ok_or(R::NoEvidence)?;
            let (ev, live_base) =
                placement_admissible_with_base_and_options(ast, sm, pp, file, offset, options)
                    .map_err(|_| R::NoEvidence)?;
            let actual = ev.placement;
            evidence.record(ev, options).map_err(|()| R::NoEvidence)?;
            let passed_base = Loc::from_raw(at.to_raw() - offset);
            // Accept either the exact entered inclusion instance or the
            // buffer's own `SourceManager::loc(file, offset)` range (for
            // included headers, WP-4726), rejecting a dead/skipped inclusion
            // instance. Canonicalize to the unique live instance so TU order
            // and macro history resolve through the `#include` stack.
            if passed_base != live_base && passed_base != sm.loc(file, 0) {
                return Err(R::NoEvidence);
            }
            let live_at = live_base.with_offset(offset);
            check_source_site(&probe, Span::new(live_at, live_at), live_base)?;
            canonical.push((decl, live_at));
            actuals.push((decl, actual));
        }
        let assumptions = evidence.assumptions;
        let placement_state = if *options == DEFAULT_PLACEMENT_OPTIONS && evidence.is_empty() {
            None
        } else {
            Some(Box::new(RequalPlacementState::new(
                options.clone(),
                evidence,
                SiteEvidence::default(),
            )))
        };
        let session = Self {
            placements: canonical,
            split_cut_or_paste_assumptions: assumptions,
            placement_state,
            ..probe
        };
        let lookup = session.edited_lookup()?;
        for (decl, actual) in actuals {
            let expected = cf.add.iter().find(|&&(_, d)| d == decl).ok_or(R::NoEvidence)?.0;
            if lookup.namespace(NsRef::Real(actual.opening)).map_err(|_| R::NoEvidence)?
                != lookup.placement_namespace(expected).map_err(|_| R::NoEvidence)?
            {
                return Err(R::NoEvidence);
            }
        }
        Ok(session)
    }

    /// Checks retained declarations against an in-place opening split and
    /// using-directives inserted into the resulting namespace layout.
    /// `openings` and `new_root` follow [`respell_out_of_line_in_place`].
    /// Each selected opening (top-level or nested, including a component of a
    /// nested-namespace-definition) resolves to its enclosing top-level opening
    /// and renames that outermost namespace, not the nested namespace itself;
    /// to rename a namespace below the top level, use
    /// [`Self::with_nested_split_segments`] (and [`rename_rule_plan`]).
    /// Each resolved opening lowers to one whole-opening `Moved` segment and
    /// delegates to [`Self::with_split_segments`].
    /// At one insertion offset, directives are written in input order.
    /// Other names in an edited declaration and the remaining edits require
    /// their own checks.
    ///
    /// # Errors
    /// An opening rename, insertion boundary, or directive binding is uncertain.
    pub fn with_retained_openings(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        openings: &[DeclId],
        new_root: Symbol,
        added: &[AddedUsingDirective<'_>],
    ) -> Result<Self, RequalReason> {
        Self::with_retained_openings_options(
            ast,
            sm,
            pp,
            openings,
            new_root,
            added,
            &DEFAULT_PLACEMENT_OPTIONS,
        )
    }

    /// Like [`Self::with_retained_openings`], threading [`PlacementOptions`]
    /// into embedded placement checks and recording [`PlacementAssumptions`]
    /// and A5, A6 and A7 receipts on the returned session.
    ///
    /// # Errors
    /// An opening rename, insertion boundary, or directive binding is uncertain.
    pub fn with_retained_openings_options(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        openings: &[DeclId],
        new_root: Symbol,
        added: &[AddedUsingDirective<'_>],
        options: &PlacementOptions,
    ) -> Result<Self, RequalReason> {
        require_layout(ast)?;
        let mut seen = HashSet::new();
        let mut edited = Vec::with_capacity(openings.len());
        let mut segments = Vec::with_capacity(openings.len());
        for &opening in openings {
            let root = in_place::outer_opening(ast, opening)?;
            if seen.insert(root.decl) {
                edited.push(root.decl);
                segments.push(OpeningWrapSegment {
                    opening: root.decl,
                    start: None,
                    end: None,
                    side: SplitSide::Moved,
                });
            }
        }
        Self::with_split_segments_options(ast, sm, pp, &edited, &segments, new_root, added, options)
            .map_err(|refusal| refusal.reason)
    }

    /// Checks declarations against an in-place namespace split partitioned into
    /// ordered half-open wrap segments `[start, end)` per lexical opening, with
    /// optional inserted using-directives. Every opening in `edited_openings`
    /// must be described by `segments` and vice versa; undescribed openings are
    /// treated as wholly `Retained`.
    ///
    /// # Errors
    /// Returns a [`SplitSegmentRefusal`] naming the offending segment, opening,
    /// boundary location, and declaration whenever the edited-opening set does
    /// not match `segments`, or a segment boundary, nesting invariant, macro
    /// state, or directive site/nomination cannot be certified.
    pub fn with_split_segments(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        edited_openings: &[DeclId],
        segments: &[OpeningWrapSegment],
        new_root: Symbol,
        added: &[AddedUsingDirective<'_>],
    ) -> Result<Self, SplitSegmentRefusal> {
        Self::with_split_segments_options(
            ast,
            sm,
            pp,
            edited_openings,
            segments,
            new_root,
            added,
            &DEFAULT_PLACEMENT_OPTIONS,
        )
    }

    /// Like [`Self::with_split_segments`], threading caller opt-in
    /// [`PlacementOptions`] into every split-cut and added-directive placement
    /// check and exposing the relied-upon [`PlacementAssumptions`] and
    /// [`AssumedExternalMacros`] via [`Self::placement_assumptions`],
    /// [`Self::split_cut_placement_assumptions`],
    /// [`Self::directive_placement_assumptions`],
    /// [`Self::assumed_external_macros`],
    /// [`Self::split_cut_assumed_external_macros`], and
    /// [`Self::directive_assumed_external_macros`]. See also
    /// [`Self::assumed_observed_arms`] and [`Self::assumed_paste_products`].
    ///
    /// # Errors
    /// As [`Self::with_split_segments`].
    #[allow(clippy::too_many_arguments)]
    pub fn with_split_segments_options(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        edited_openings: &[DeclId],
        segments: &[OpeningWrapSegment],
        new_root: Symbol,
        added: &[AddedUsingDirective<'_>],
        options: &PlacementOptions,
    ) -> Result<Self, SplitSegmentRefusal> {
        require_layout(ast).map_err(SplitSegmentRefusal::layout_not_recorded)?;
        split::build_split_session(
            ast,
            sm,
            pp,
            None,
            (edited_openings, segments),
            new_root,
            added,
            split::SplitDirectiveInput::Segments(&[]),
            options,
        )
        .map_err(|refusal| split::locate_refusal(ast, sm, edited_openings, segments, refusal))
    }

    /// [`Self::with_split_segments`] for renaming a namespace `root` at any
    /// depth. `root` is any opening of a named, non-inline namespace; its
    /// lexical openings are the root openings of the plan. In the namespace that
    /// encloses `root`, `new_name` is new, or names an ordinary namespace that
    /// is a direct member (WP-6068). The renamed openings then reopen that
    /// namespace, and the session answers from the members of both. The
    /// destination is a member of that same enclosing namespace: only the name
    /// of `root` changes.
    ///
    /// # Errors
    /// As [`Self::with_split_segments`], with root openings in place of
    /// top-level openings. Also refuses with [`RequalReason::UnsupportedForm`]
    /// naming `root` when `root` is not a namespace, is unnamed, or is inline.
    #[allow(clippy::too_many_arguments)]
    pub fn with_nested_split_segments(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        root: DeclId,
        edited_openings: &[DeclId],
        segments: &[OpeningWrapSegment],
        new_name: Symbol,
        added: &[AddedUsingDirective<'_>],
    ) -> Result<Self, SplitSegmentRefusal> {
        Self::with_nested_split_segments_options(
            ast,
            sm,
            pp,
            root,
            edited_openings,
            segments,
            new_name,
            added,
            &DEFAULT_PLACEMENT_OPTIONS,
        )
    }

    /// Like [`Self::with_nested_split_segments`], threading caller opt-in
    /// [`PlacementOptions`] into every split-cut and added-directive placement
    /// check and exposing the relied-upon [`PlacementAssumptions`] and
    /// A5, A6 and A7 receipts on the returned session.
    ///
    /// # Errors
    /// As [`Self::with_nested_split_segments`].
    #[allow(clippy::too_many_arguments)]
    pub fn with_nested_split_segments_options(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        root: DeclId,
        edited_openings: &[DeclId],
        segments: &[OpeningWrapSegment],
        new_name: Symbol,
        added: &[AddedUsingDirective<'_>],
        options: &PlacementOptions,
    ) -> Result<Self, SplitSegmentRefusal> {
        require_layout(ast).map_err(SplitSegmentRefusal::layout_not_recorded)?;
        let invalid_root = || SplitSegmentRefusal {
            segment: None,
            opening: Some(root),
            boundary: None,
            decl: Some(root),
            reason: RequalReason::UnsupportedForm,
        };
        if (root.index() as usize) >= ast.decls.len()
            || ast.decls.get(root).kind() != DeclKind::Namespace
        {
            return Err(invalid_root());
        }
        let root_primary = ast.primary_context(root);
        if ast.decls.get(root_primary).name().as_ident().is_none()
            || ast.decls.namespace(root_primary).is_some_and(NamespaceData::is_inline)
        {
            return Err(invalid_root());
        }
        split::build_split_session(
            ast,
            sm,
            pp,
            Some(root_primary),
            (edited_openings, segments),
            new_name,
            added,
            split::SplitDirectiveInput::Segments(&[]),
            options,
        )
        .map_err(|refusal| split::locate_refusal(ast, sm, edited_openings, segments, refusal))
    }

    /// One file edit site per root opening whose first segment moves. Two
    /// openings can share a site when a macro supplies their names.
    #[must_use]
    pub fn renamed_headers(&self) -> &[RenamedHeader] {
        self.header_plan.as_ref().map_or(&[], |plan| &plan.edits)
    }

    /// Certifies a macro-written root rename at a file token in this split
    /// session. The result counts delivered copies that name renamed
    /// openings. Zero indicates a valid replacement-list token with no
    /// delivered copy or other fate in this unit.
    ///
    /// # Errors
    /// The session is not a split, the token is not a macro argument or
    /// replacement-list token, or the site and all of its copies cannot
    /// be certified.
    pub fn header_site(&self, site: Loc) -> Result<usize, RequalReason> {
        require_layout(self.ast)?;
        self.require_forwarder_admission()?;
        self.header_plan.as_ref().ok_or(RequalReason::UnsupportedForm)?.query(self, site)
    }

    /// Members in cut openings that could not be placed. Queries that depend
    /// on one of these members refuse with `NoEvidence`.
    #[must_use]
    pub fn unplaced_members(&self) -> &[UnplacedMember] {
        &self.unplaced_members
    }

    /// Constructs one complete alternative of a namespace split with a
    /// checked rooted retained directive and an optional guarded import.
    ///
    /// # Errors
    /// Returns a named split refusal when a segment, insertion site or
    /// either directive nomination fails its exact lookup check.
    pub fn with_split_directive_pair(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        openings: (&[DeclId], &[OpeningWrapSegment]),
        new_root: Symbol,
        added: &[AddedUsingDirective<'_>],
        pair: SplitDirectivePair<'_>,
    ) -> Result<Self, SplitSegmentRefusal> {
        Self::with_split_directive_pair_options(
            ast,
            sm,
            pp,
            openings,
            new_root,
            added,
            pair,
            &DEFAULT_PLACEMENT_OPTIONS,
        )
    }

    /// Like [`Self::with_split_directive_pair`], threading caller opt-in
    /// [`PlacementOptions`] into every split-cut and added-directive placement
    /// check and exposing the relied-upon [`PlacementAssumptions`] and
    /// A5, A6 and A7 receipts on the returned session.
    ///
    /// # Errors
    /// As [`Self::with_split_directive_pair`].
    #[allow(clippy::too_many_arguments)]
    pub fn with_split_directive_pair_options(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        openings: (&[DeclId], &[OpeningWrapSegment]),
        new_root: Symbol,
        added: &[AddedUsingDirective<'_>],
        pair: SplitDirectivePair<'_>,
        options: &PlacementOptions,
    ) -> Result<Self, SplitSegmentRefusal> {
        require_layout(ast).map_err(SplitSegmentRefusal::layout_not_recorded)?;
        let pairs = [pair];
        split::build_split_session(
            ast,
            sm,
            pp,
            None,
            openings,
            new_root,
            added,
            split::SplitDirectiveInput::Pairs(split::SplitDirectivePairsInput {
                pairs: &pairs,
                stubs: &[],
                respellings: &[],
                allow_root_and_empty_dest: false,
            }),
            options,
        )
        .map_err(|refusal| split::locate_refusal(ast, sm, openings.0, openings.1, refusal))
    }

    /// Constructs one complete alternative of a namespace split with several
    /// checked rooted retained directives and their optional guarded imports
    /// (WP-5398).
    ///
    /// # Errors
    /// Returns a named split refusal when `pairs` is empty, repeats a
    /// directive or guard identifier, mixes different openings, or nominates
    /// overlapping namespaces, or when any segment, insertion site, or
    /// directive nomination fails its exact lookup check.
    pub fn with_split_directive_pairs(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        openings: (&[DeclId], &[OpeningWrapSegment]),
        new_root: Symbol,
        added: &[AddedUsingDirective<'_>],
        pairs: &[SplitDirectivePair<'_>],
    ) -> Result<Self, SplitSegmentRefusal> {
        Self::with_split_directive_pairs_options(
            ast,
            sm,
            pp,
            openings,
            new_root,
            added,
            pairs,
            &DEFAULT_PLACEMENT_OPTIONS,
        )
    }

    /// Like [`Self::with_split_directive_pairs`], threading caller opt-in
    /// [`PlacementOptions`] into every split-cut and added-directive placement
    /// check and exposing the relied-upon [`PlacementAssumptions`] and
    /// A5, A6 and A7 receipts on the returned session.
    ///
    /// # Errors
    /// As [`Self::with_split_directive_pairs`].
    #[allow(clippy::too_many_arguments)]
    pub fn with_split_directive_pairs_options(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        openings: (&[DeclId], &[OpeningWrapSegment]),
        new_root: Symbol,
        added: &[AddedUsingDirective<'_>],
        pairs: &[SplitDirectivePair<'_>],
        options: &PlacementOptions,
    ) -> Result<Self, SplitSegmentRefusal> {
        require_layout(ast).map_err(SplitSegmentRefusal::layout_not_recorded)?;
        split::build_split_session(
            ast,
            sm,
            pp,
            None,
            openings,
            new_root,
            added,
            split::SplitDirectiveInput::Pairs(split::SplitDirectivePairsInput {
                pairs,
                stubs: &[],
                respellings: &[],
                allow_root_and_empty_dest: true,
            }),
            options,
        )
        .map_err(|refusal| split::locate_refusal(ast, sm, openings.0, openings.1, refusal))
    }

    /// [`Self::with_split_directive_pairs`] with retained-nominee stubs
    /// (WP-5433). Each [`SplitRetainedStub`] inserts `namespace a { namespace
    /// b {} }` for its pair's original nominee `::a::b` at a file-scope
    /// declaration boundary before the outermost opening that encloses the
    /// pair's directive, so the rooted retained leg nominates the nominee
    /// when every earlier opening of it moves. The stub opens the same
    /// namespaces as every other opening of the chain.
    ///
    /// # Errors
    /// As [`Self::with_split_directive_pairs`], and
    /// [`RequalReason::DirectivePairs`] with
    /// [`SplitDirectivePairConflict::RetainedStub`] naming the directive and
    /// the [`SplitRetainedStubRefusal`] when a stub's site, path or effect on
    /// other lookups cannot be certified.
    #[allow(clippy::too_many_arguments)]
    pub fn with_split_directive_pairs_and_stubs(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        openings: (&[DeclId], &[OpeningWrapSegment]),
        new_root: Symbol,
        added: &[AddedUsingDirective<'_>],
        pairs: &[SplitDirectivePair<'_>],
        stubs: &[SplitRetainedStub<'_>],
    ) -> Result<Self, SplitSegmentRefusal> {
        Self::with_split_directive_pairs_and_stubs_options(
            ast,
            sm,
            pp,
            openings,
            new_root,
            added,
            (pairs, stubs),
            &DEFAULT_PLACEMENT_OPTIONS,
        )
    }

    /// Like [`Self::with_split_directive_pairs_and_stubs`], threading caller
    /// opt-in [`PlacementOptions`] into every placement check, the stub
    /// sites' included.
    ///
    /// # Errors
    /// As [`Self::with_split_directive_pairs_and_stubs`].
    #[allow(clippy::too_many_arguments)]
    pub fn with_split_directive_pairs_and_stubs_options(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        openings: (&[DeclId], &[OpeningWrapSegment]),
        new_root: Symbol,
        added: &[AddedUsingDirective<'_>],
        (pairs, stubs): (&[SplitDirectivePair<'_>], &[SplitRetainedStub<'_>]),
        options: &PlacementOptions,
    ) -> Result<Self, SplitSegmentRefusal> {
        require_layout(ast).map_err(SplitSegmentRefusal::layout_not_recorded)?;
        split::build_split_session(
            ast,
            sm,
            pp,
            None,
            openings,
            new_root,
            added,
            split::SplitDirectiveInput::Pairs(split::SplitDirectivePairsInput {
                pairs,
                stubs,
                respellings: &[],
                allow_root_and_empty_dest: true,
            }),
            options,
        )
        .map_err(|refusal| split::locate_refusal(ast, sm, openings.0, openings.1, refusal))
    }

    /// Like [`Self::with_split_segments_options`], with client respellings
    /// of written using-directives (WP-5432). The session reads each listed
    /// directive's nomination as its respelling: every lookup that reaches
    /// the directive, at any later point of the unit and through any chain
    /// of nominations, is answered against the respelled nomination, so a
    /// name that found something else through it before gets a changed
    /// answer or a refusal from the usual checks. Lookups before the
    /// directive do not see it. Kiln never takes the target on trust: both
    /// `target` (by its rooted path) and `written` are resolved at the
    /// directive in the projection and must find the same namespace, which
    /// must be the retained or moved part of the directive's original
    /// nominee. The respelled text must also certify on the directive's row
    /// ([`respell_admissible_written`] replacing the whole nomination: no
    /// macro-written token, no active macro named like a component, no
    /// glued `::`). Each respelled directive is listed by
    /// [`Self::respelled_directives`]. Directives not listed keep their
    /// reading by text or by an inferred respelling (WP-5136).
    ///
    /// # Errors
    /// As [`Self::with_split_segments`]. A respelling that cannot be
    /// installed or resolved refuses with
    /// [`RequalReason::DirectiveRespelling`] naming the directive (see
    /// [`SplitDirectiveRespellingConflict`]); a respelled text that does not
    /// certify on its row refuses with that check's reason, and the
    /// refusal's `decl` is the directive.
    #[allow(clippy::too_many_arguments)]
    pub fn with_respelled_split_segments(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        openings: (&[DeclId], &[OpeningWrapSegment]),
        new_root: Symbol,
        added: &[AddedUsingDirective<'_>],
        respellings: &[SplitDirectiveRespelling<'_>],
        options: &PlacementOptions,
    ) -> Result<Self, SplitSegmentRefusal> {
        require_layout(ast).map_err(SplitSegmentRefusal::layout_not_recorded)?;
        split::build_split_session(
            ast,
            sm,
            pp,
            None,
            openings,
            new_root,
            added,
            split::SplitDirectiveInput::Segments(respellings),
            options,
        )
        .map_err(|refusal| split::locate_refusal(ast, sm, openings.0, openings.1, refusal))
    }

    /// Like [`Self::with_split_directive_pairs_options`], with client
    /// respellings of written using-directives read as for
    /// [`Self::with_respelled_split_segments`] (WP-5432). A pair's retained
    /// directive cannot also be respelled.
    ///
    /// # Errors
    /// As [`Self::with_split_directive_pairs`] and
    /// [`Self::with_respelled_split_segments`].
    #[allow(clippy::too_many_arguments)]
    pub fn with_respelled_split_directive_pairs(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        openings: (&[DeclId], &[OpeningWrapSegment]),
        new_root: Symbol,
        added: &[AddedUsingDirective<'_>],
        pairs: &[SplitDirectivePair<'_>],
        respellings: &[SplitDirectiveRespelling<'_>],
        options: &PlacementOptions,
    ) -> Result<Self, SplitSegmentRefusal> {
        require_layout(ast).map_err(SplitSegmentRefusal::layout_not_recorded)?;
        split::build_split_session(
            ast,
            sm,
            pp,
            None,
            openings,
            new_root,
            added,
            split::SplitDirectiveInput::Pairs(split::SplitDirectivePairsInput {
                pairs,
                stubs: &[],
                respellings,
                allow_root_and_empty_dest: true,
            }),
            options,
        )
        .map_err(|refusal| split::locate_refusal(ast, sm, openings.0, openings.1, refusal))
    }

    /// [`Self::with_split_directive_pairs`] with retained-nominee stubs
    /// ([`Self::with_split_directive_pairs_and_stubs`], WP-5433) and client
    /// respellings of written using-directives
    /// ([`Self::with_respelled_split_directive_pairs`], WP-5432) in one
    /// session (WP-5435): for a unit that includes a header whose directive
    /// the client retargets and another whose directive it keeps as a pair
    /// with a stub. One projection holds both, so each respelling is
    /// resolved at its directive with the stubs before it, and every lookup,
    /// the pairs' legs included, reads the respelled nominations and the
    /// stubbed namespaces. Either slice may be empty: the session is then
    /// exactly the one the other constructor builds. Stubs and respellings
    /// are taken in translation-unit order of their directives, so the
    /// answer, a refusal included, does not depend on the order they are
    /// listed in.
    ///
    /// # Errors
    /// As [`Self::with_split_directive_pairs_and_stubs`] and
    /// [`Self::with_respelled_split_directive_pairs`]; stubs are checked
    /// before respellings. A pair's retained directive, which every stub
    /// serves, cannot also be respelled: [`RequalReason::DirectiveRespelling`]
    /// with [`SplitDirectiveRespellingConflict::PairDirective`] naming it.
    #[allow(clippy::too_many_arguments)]
    pub fn with_respelled_split_directive_pairs_and_stubs(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        openings: (&[DeclId], &[OpeningWrapSegment]),
        new_root: Symbol,
        added: &[AddedUsingDirective<'_>],
        (pairs, stubs): (&[SplitDirectivePair<'_>], &[SplitRetainedStub<'_>]),
        respellings: &[SplitDirectiveRespelling<'_>],
    ) -> Result<Self, SplitSegmentRefusal> {
        Self::with_respelled_split_directive_pairs_and_stubs_options(
            ast,
            sm,
            pp,
            openings,
            new_root,
            added,
            (pairs, stubs),
            respellings,
            &DEFAULT_PLACEMENT_OPTIONS,
        )
    }

    /// Like [`Self::with_respelled_split_directive_pairs_and_stubs`],
    /// threading caller opt-in [`PlacementOptions`] into every placement
    /// check, the stub sites' included.
    ///
    /// # Errors
    /// As [`Self::with_respelled_split_directive_pairs_and_stubs`].
    #[allow(clippy::too_many_arguments)]
    pub fn with_respelled_split_directive_pairs_and_stubs_options(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        openings: (&[DeclId], &[OpeningWrapSegment]),
        new_root: Symbol,
        added: &[AddedUsingDirective<'_>],
        (pairs, stubs): (&[SplitDirectivePair<'_>], &[SplitRetainedStub<'_>]),
        respellings: &[SplitDirectiveRespelling<'_>],
        options: &PlacementOptions,
    ) -> Result<Self, SplitSegmentRefusal> {
        require_layout(ast).map_err(SplitSegmentRefusal::layout_not_recorded)?;
        split::build_split_session(
            ast,
            sm,
            pp,
            None,
            openings,
            new_root,
            added,
            split::SplitDirectiveInput::Pairs(split::SplitDirectivePairsInput {
                pairs,
                stubs,
                respellings,
                allow_root_and_empty_dest: true,
            }),
            options,
        )
        .map_err(|refusal| split::locate_refusal(ast, sm, openings.0, openings.1, refusal))
    }

    /// Checks whether the prospective moved counterpart of a retained nested
    /// namespace has contents or nominations in this observing unit, across
    /// all directive pairs present in this session.
    ///
    /// # Errors
    /// There is no complete split proof for the namespace in this unit.
    pub fn split_nominee_emptiness(
        &self,
        retained: DeclId,
    ) -> Result<SplitNomineeEmptiness, RequalReason> {
        require_layout(self.ast)?;
        self.edited_lookup()?.split_nominee_emptiness(retained).map_err(lookup_refusal)
    }

    /// Proves that nothing of namespace `nominee` (any opening of it) stays
    /// in its retained part across this observing unit: no forwarder, added
    /// directive, declaration, alias, using-directive or using-declaration,
    /// nested namespace opening, opening, segment or reopening (WP-5428).
    /// `Ok(SplitNomineeEmptiness::Empty)` is the contractual guard for
    /// respelling a written directive to the wholly moved namespace: the
    /// session reads a directive as nominating the moved namespace
    /// ([`Self::respelled_directives`], [`projected_respell_target`]) only
    /// when this answer is `Empty`, by calling the same check.
    ///
    /// # Errors
    /// The session is not a split session, the unit imports a module, an
    /// opening of `nominee` is outside the renamed namespace, or a member's
    /// placement cannot be established.
    pub fn split_retained_emptiness(
        &self,
        nominee: DeclId,
    ) -> Result<SplitNomineeEmptiness, RequalReason> {
        require_layout(self.ast)?;
        self.edited_lookup()?.split_retained_emptiness(nominee).map_err(lookup_refusal)
    }

    /// The number of retained-emptiness walks the edited lookup has run, and
    /// the number of primaries whose proof it holds now. Test support.
    ///
    /// # Errors
    ///
    /// Refuses when the edited lookup cannot be built.
    #[doc(hidden)]
    pub fn split_retained_proof_walks(&self) -> Result<(u32, usize), RequalReason> {
        require_layout(self.ast)?;
        Ok(self.edited_lookup()?.split_retained_proof_walks())
    }

    /// Replays a retained written namespace qualifier or namespace-alias
    /// target in this split alternative, including every winning nomination
    /// and a [`RetainedLookupOutcome`] classification relative to the pre-edit
    /// target.
    ///
    /// # Errors
    /// The row, retained site, or lookup context has no complete evidence.
    pub fn retained_namespace_lookup(
        &self,
        id: WrittenRefId,
    ) -> Result<RetainedNamespaceLookup, RequalReason> {
        require_layout(self.ast)?;
        self.require_forwarder_admission()?;
        split::retained_namespace_lookup(self, id)
    }

    /// Checks whether the supplied `unresolved_openings` cannot change:
    /// 1. the old and new directive nominations of every split directive pair
    ///    in this session;
    /// 2. the binding of any watched retained written head in `watched_heads`;
    /// 3. moved-nominee emptiness of every retained directive's nominee
    ///    anywhere in this translation unit.
    ///
    /// Follows inline namespaces (`[namespace.def.inline]`), namespace aliases
    /// (`[namespace.alias]`), transitive using-directives (`[namespace.udir]`),
    /// and later openings for moved-nominee emptiness. Fails closed with
    /// [`SplitOpeningIndependence::Unknown`] whenever the session was not built
    /// with [`Self::with_split_directive_pair`] or
    /// [`Self::with_split_directive_pairs`] or required evidence is missing.
    #[must_use]
    pub fn split_directive_pair_independence(
        &self,
        unresolved_openings: &[DeclId],
        watched_heads: &[WrittenRefId],
    ) -> SplitOpeningIndependence {
        if self.ast.written_refs.ns_layout_declined() {
            return SplitOpeningIndependence::LayoutNotRecorded;
        }
        split::split_directive_pair_independence(self, unresolved_openings, watched_heads)
    }

    /// Certifies every kept qualified written reference in `file` under this
    /// session's post-edit view, returning one [`KeptQualifiedRefCheck`] per
    /// qualified written reference whose expansion location belongs to `file`,
    /// in deterministic `WrittenRefId` order (WP-5403).
    ///
    /// A row is included iff its expansion location belongs to `file` and its
    /// written qualifier is non-empty (`row.qualifier.link() != QualLink::None`,
    /// covering both named qualifiers `a::b` and rooted global qualifiers
    /// `::b`). Each row's `verdict` certifies (`Ok(())`) iff
    /// [`respell_admissible`]`(self, row, 0, NsRef::Real(ast.tu), false)`
    /// certifies the spelling as written, and otherwise returns a closed
    /// [`KeptQualifiedRefRefusal`] with the exact [`RequalReason`] and an
    /// optional post-edit lookup witness. On a unit whose namespace layout
    /// was declined (WP-5457) every verdict is refused with
    /// [`RequalReason::LayoutNotRecorded`] by [`respell_admissible`]'s own
    /// check.
    #[must_use]
    pub fn check_kept_qualified_refs_in_file(&self, file: FileId) -> Vec<KeptQualifiedRefCheck> {
        kept_qualified::check_kept_qualified_refs_in_file(self, file)
    }

    /// Returns the certified close/reopen plans for every distinct cut boundary
    /// validated when this session was built via [`Self::with_split_segments`],
    /// in deterministic translation-unit order (WP-5178). Reads the validator's
    /// stored result without recomputing; empty for non-split sessions and
    /// whole-opening splits with no cuts.
    #[must_use]
    pub fn split_reopen_chains(&self) -> &[SplitReopenChain] {
        &self.split_reopen_chains
    }

    /// Returns the certified close/reopen plan for cut boundary `boundary`, if
    /// `boundary` is a validated cut boundary of this split session (WP-5178).
    /// Reads the validator's stored result without recomputing.
    #[must_use]
    pub fn split_reopen_chain(&self, boundary: Loc) -> Option<&SplitReopenChain> {
        self.split_reopen_chains.iter().find(|chain| chain.boundary == boundary)
    }

    /// Gives the tag-specific refusal at a file-spelled name location.
    /// A declaring elaborated specifier can have a tag record and no
    /// written reference, because its name introduces a declaration.
    ///
    /// # Errors
    /// The original location or the namespace view lacks usable evidence.
    pub fn tag_refusal_at(&self, at: Loc) -> Result<Option<RequalReason>, RequalReason> {
        require_layout(self.ast)?;
        self.require_forwarder_admission()?;
        let (base, _) = self.sm.entry_bounds(at).ok_or(RequalReason::NoEvidence)?;
        check_source_site(self, Span::new(at, at), base)?;
        tag_hazard(self.edited_lookup()?, at)
    }

    /// Returns the projected semantic namespace (`NsRef::Real` or `NsRef::New`)
    /// that uniquely owns `decl` as a namespace member in this session's edited
    /// program. The returned `NsRef` is read directly from this session's
    /// checked projection, is deterministic for the same inputs, and is scoped
    /// to this session. Pass it directly to [`requal_admissible`] or
    /// [`respell_admissible`].
    ///
    /// # Errors
    /// Returns [`RequalReason::NotNamespaceMember`] when `decl` is not a
    /// namespace-lookupable member (for example, a class member, local
    /// declaration, hidden friend without an ordinary namespace declaration, or
    /// an entity removed from all namespaces), [`RequalReason::QualifierUnstable`]
    /// when declarations of the entity project to more than one namespace, or
    /// [`RequalReason::NoEvidence`] when the declaration or projection lacks
    /// usable evidence.
    pub fn projected_owner(&self, decl: DeclId) -> Result<NsRef, RequalReason> {
        require_layout(self.ast)?;
        self.edited_lookup()?
            .projected_owner(decl)
            .map_err(lookup_refusal)?
            .ok_or(RequalReason::NotNamespaceMember)
    }

    /// The `UsingDirective` rows of the written using-directives this session
    /// reads by a respelling (WP-5136, WP-5160): the directive's text no
    /// longer nominates a part of its nominee, and the session answers every
    /// other query as if the client had respelled it. The client must respell
    /// each of them with a spelling certified on its row; a plan that leaves
    /// one as written is not certified. The directives the client respelled
    /// itself ([`Self::with_respelled_split_segments`], WP-5432) are listed
    /// too, so the same check covers them. Empty for a session that is not a
    /// split session.
    #[must_use]
    pub fn respelled_directives(&self) -> Vec<WrittenRefId> {
        if !self.opening_split {
            return Vec::new();
        }
        let Ok(lookup) = self.edited_lookup() else { return Vec::new() };
        lookup
            .split_renamed_directive_candidates()
            .into_iter()
            .filter(|&(row, directive)| {
                self.ast.written_refs.get(row).role == RefRole::UsingDirective
                    && matches!(lookup.split_directive_renamed(directive), Ok(Some(_)))
            })
            .map(|(row, _)| row)
            .collect()
    }

    /// Returns the canonical identity, immediate parent, name and flags of a namespace
    /// in this session's checked projection. The returned namespace and parent IDs
    /// can be used in further queries on this session.
    ///
    /// # Errors
    /// The target is invalid or its binding or ancestry lacks usable evidence.
    pub fn projected_namespace(&self, target: NsRef) -> Result<ProjectedNamespace, RequalReason> {
        require_layout(self.ast)?;
        self.edited_lookup()?.projected_namespace(target).map_err(lookup_refusal)
    }

    /// Returns the projected semantic namespace of the entity denoted by written
    /// reference `row` in this session's edited program, failing closed when the
    /// reference is invalid, dependent, unresolved, ambiguous, non-namespace, or
    /// its required candidate set spans more than one projected namespace. For a
    /// non-dependent qualified direct call callee (`[over.match.best]`),
    /// qualified function/function-template declarator (`[dcl.meaning]/1`), or
    /// qualified friend function (`[class.friend]/11`), only the selected
    /// route(s) determine ownership; in opening-split sessions or when
    /// qualifying a selected-route reference, namespace `RefRole::Nns` prefix
    /// rows qualifying a non-directive, non-alias member delegate to their
    /// member step (WP-5202). When a lookup route finds a namespace-scope or
    /// translation-unit-scope `UsingShadow` whose target is an enumerator that
    /// is not a namespace member in the original program (scoped or class-scope
    /// enumerator, including under `-std=c++17` extensions; WP-5578), the
    /// answer is the namespace in which the `using`-declarations of that name
    /// and enumerator written in the found shadow's namespace are placed in the
    /// edited view (after rename and re-home; in an opening split, the
    /// namespace of each one's segment): one namespace answers it, more than
    /// one refuses with [`RequalReason::QualifierUnstable`]. In a session with
    /// any `NsCounterfactual::remove` or `add` entry such a row never has an
    /// owner, because removal and addition are not modelled for these names. It
    /// refuses with [`RequalReason::QualifierUnstable`] when its routes, taken
    /// in recorded order, reach two namespaces before one of these shadows
    /// whose own namespace neither a rename nor a re-home moves, when the
    /// declarations its own `using`-declaration introduces have no common
    /// namespace, or when the edited view as a whole refuses with that reason;
    /// and with [`RequalReason::NotNamespaceMember`] otherwise, unless a route
    /// recorded before the first of these shadows refuses, which gives its own
    /// reason (WP-5642). The answer states membership at the end of the
    /// unit, not visibility at the row. Shadows of namespace members keep the
    /// moved-shadow rule of WP-5242 (following the `using`-declaration's
    /// projected semantic namespace when its owning namespace moves with a
    /// renamed, re-homed, or split namespace, and keeping the target's owner
    /// otherwise). When distinct routes find shadows whose own namespace is the
    /// answer in different namespaces, returns
    /// [`RequalReason::QualifierUnstable`]; two routes through unmoved shadows
    /// naming the same namespace member keep that member's namespace.
    ///
    /// # Errors
    /// Returns a closed [`RequalReason`] if `row` cannot be resolved to a unique
    /// projected namespace owner in this session.
    pub fn projected_ref_owner(&self, row: WrittenRefId) -> Result<NsRef, RequalReason> {
        let owner = self.projected_ref_owner_inner(row)?;
        object_lookup::apply(self, || object_lookup::check(self, row))?;
        Ok(owner)
    }

    /// [`Self::projected_ref_owner`] without the check of the object's class
    /// (WP-5770), which only an answer that passes this exit reaches.
    fn projected_ref_owner_inner(&self, row: WrittenRefId) -> Result<NsRef, RequalReason> {
        let mut gated = false;
        // The only exit of a gated row (WP-5642): no owner, and no refusal
        // other than these two, may leave here once a route was marked.
        match self.ref_owner(row, &mut gated) {
            Err(RequalReason::QualifierUnstable) => Err(RequalReason::QualifierUnstable),
            _ if gated => Err(RequalReason::NotNamespaceMember),
            answer => answer,
        }
    }

    /// [`Self::projected_ref_owner_inner`] before its exit. Sets `gated` when
    /// a route of the row finds a `using`-declaration of a
    /// non-namespace-member enumerator in a session with
    /// `NsCounterfactual::remove` or `add` entries; the caller then keeps
    /// nothing of the result but a [`RequalReason::QualifierUnstable`].
    fn ref_owner(&self, row: WrittenRefId, gated: &mut bool) -> Result<NsRef, RequalReason> {
        use RequalReason as R;
        require_layout(self.ast)?;
        self.require_forwarder_admission()?;
        let refs = &self.ast.written_refs;
        if row.index() >= refs.len() {
            return Err(R::NoNameToken);
        }
        if self.is_dependent_member_qualifier(row) {
            return Err(R::DependentMemberQualifier);
        }
        let entry = refs.get(row);
        if closed_qualified_call(self.ast, row, entry) {
            // WP-5132: every element of the closed found set must project
            // to one namespace.
            let mut owner = None;
            for element in refs.found_at_definition(row).map_or(&[][..], |set| set.decls) {
                let element_owner = match self.using_shadow_owner(element.found, gated)? {
                    Some(shadow_owner) => shadow_owner,
                    None => self.projected_owner(element.found)?,
                };
                if owner.is_some_and(|prev| prev != element_owner) {
                    return Err(R::QualifierUnstable);
                }
                owner = Some(element_owner);
            }
            return owner.ok_or(R::NotNamespaceMember);
        }
        if entry.flags & REF_DEPENDENT != 0 || entry.extra_flags & REF_WOULD_BE_DEPENDENT != 0 {
            return Err(R::DependentName);
        }
        if entry.flags & (REF_UNRESOLVED | REF_INEXACT) != 0 {
            return Err(R::NoEvidence);
        }
        match entry.how {
            RefLookup::Injected => return Err(R::InjectedClassName),
            RefLookup::Member => return Err(R::NotNamespaceMember),
            _ => {}
        }
        if refs.route_flags(row) & ROUTES_AMBIGUOUS != 0 {
            return Err(R::NoEvidence);
        }
        if let Some(member_step) = self.namespace_nns_member_step(row)
            && (self.opening_split
                || is_qualified_selected_route_ref(self, member_step, refs.get(member_step)))
        {
            return self.projected_ref_owner_inner(member_step);
        }
        let (mut owner, entity_via_shadow) = self.projected_routes_owner(row, entry, gated)?;
        if let Some(entity) = entry.entity {
            if entity_via_shadow {
                self.check_shadow_target(entity)?;
            } else {
                let entity_owner = self.projected_owner(entity)?;
                if owner.is_some_and(|prev| prev != entity_owner) {
                    return Err(R::QualifierUnstable);
                }
                owner = Some(entity_owner);
            }
        }
        if entry.role == RefRole::UsingDecl
            && let Some(using_decl) = refs.declared(row).or(entry.enclosing)
            && match self.ast.decls.get(using_decl).kind() {
                DeclKind::UsingEnum => true,
                DeclKind::Using => self.ast.using_shadows(using_decl).next().is_some(),
                _ => false,
            }
        {
            if entity_via_shadow {
                self.check_shadow_target(using_decl)?;
            } else {
                let decl_owner = self.projected_owner(using_decl)?;
                if owner.is_some_and(|prev| prev != decl_owner) {
                    return Err(R::QualifierUnstable);
                }
                owner = Some(decl_owner);
            }
        }
        owner.ok_or(match entry.role {
            RefRole::Elaborated => R::FriendDeclares,
            RefRole::SpecTarget | RefRole::Redecl => R::DeclaratorId,
            _ => R::NotNamespaceMember,
        })
    }

    fn projected_routes_owner(
        &self,
        row: WrittenRefId,
        entry: &WrittenRef,
        gated: &mut bool,
    ) -> Result<(Option<NsRef>, bool), RequalReason> {
        use RequalReason as R;
        let refs = &self.ast.written_refs;
        if refs.route_state(row) != RouteState::Complete {
            return Ok((None, false));
        }
        let fn_target = self
            .opening_split
            .then(|| refs.declared(row))
            .flatten()
            .and_then(|declared| declarative_function_target(self.ast, entry, declared));
        let selected_only = is_qualified_selected_route_ref(self, row, entry);
        let entity_target = entry.entity.map(|e| canonical_shadow_target(self.ast, e));
        let mut owner: Option<NsRef> = None;
        let mut entity_via_shadow = false;
        for route in refs.routes(row) {
            if selected_only && !refs.route_selected(row, route) {
                continue;
            }
            if let Some(target) = fn_target {
                let found = canonical_function_target(self.ast, route.found);
                if found != target && is_namespace_function(self.ast, found) {
                    continue;
                }
            }
            let route_owner =
                if matches!(route.kind, RouteKind::Qualified { .. } | RouteKind::Ordinary { .. })
                    && let Some(shadow_owner) = self.using_shadow_owner(route.found, gated)?
                {
                    if entity_target
                        .is_some_and(|e| e == canonical_shadow_target(self.ast, route.found))
                    {
                        entity_via_shadow = true;
                    }
                    shadow_owner
                } else {
                    self.projected_owner(route.found)?
                };
            if owner.is_some_and(|prev| prev != route_owner) {
                return Err(R::QualifierUnstable);
            }
            owner = Some(route_owner);
        }
        Ok((owner, entity_via_shadow))
    }

    /// Returns `(using_decl, ns)` when `found` is a `UsingShadow` owned by a
    /// namespace-scope (or translation-unit-scope) `Using` or `UsingEnum`
    /// declaration. Returns `None` for non-shadows, class-scope or block-scope
    /// using-declarations, or shadows without an owning `Using` / `UsingEnum`.
    fn namespace_scope_using_parent(&self, found: DeclId) -> Option<(DeclId, DeclId)> {
        let ast = self.ast;
        if ast.decls.get(found).kind() != DeclKind::UsingShadow {
            return None;
        }
        let using_decl = ast.shadow_using(found)?;
        if !matches!(ast.decls.get(using_decl).kind(), DeclKind::Using | DeclKind::UsingEnum) {
            return None;
        }
        let ns = in_place::namespace_parent(ast, using_decl, false)?;
        Some((using_decl, ns))
    }

    /// Returns `true` when `decl` (or a `UsingShadow` chain targeting it)
    /// denotes an enumerator that is not itself a namespace member in the
    /// original program: its parent enumeration is scoped (`enum class` /
    /// `enum struct`), or its parent enumeration is not a member of a
    /// namespace or translation unit (for example, a class-scope enumeration).
    ///
    /// Classifies purely from the original AST rather than from an edited-view
    /// refusal, so an unscoped namespace-scope enumerator removed by
    /// `NsCounterfactual::remove` is never mistaken for a non-namespace
    /// enumerator.
    fn is_non_namespace_enum_constant(&self, decl: DeclId) -> bool {
        let ast = self.ast;
        let target = ast.strip_shadow(decl);
        if ast.decls.get(target).kind() != DeclKind::EnumConstant {
            return false;
        }
        let Some(enum_decl) = ast.decls.get(target).ctx() else {
            return false;
        };
        if ast.decls.get(enum_decl).kind() != DeclKind::Enum {
            return false;
        }
        if !ast.is_transparent(enum_decl) {
            return true;
        }
        in_place::namespace_parent(ast, enum_decl, false).is_none()
    }

    /// Projects the semantic namespace of a namespace-scope or
    /// translation-unit-scope `UsingShadow` targeting a non-namespace-member
    /// enumerator in the original program (WP-5578).
    ///
    /// When the session has any `NsCounterfactual::remove` or `add` entry, sets
    /// `gated`, so that the row gets no owner (removal and addition are not
    /// modelled for these names), and consults neither: it returns the edited
    /// namespace of `ns` when a rename or re-home moves it, for the caller to
    /// compare with the row's other routes, and refuses with
    /// [`RequalReason::NotNamespaceMember`] when `ns` stays in place (WP-5642).
    ///
    /// Without entries it collects every
    /// namespace-scope `Using` or `UsingEnum` written in `ns` (across all
    /// openings and `extern "C++"` / `export` blocks) that introduces a shadow
    /// of the same name and canonical target enumerator, maps each to its
    /// edited namespace (after rename and re-home; in an opening split, each
    /// one's segment namespace, cross-checked against `edit_namespace` when
    /// inside a renamed opening), and returns that namespace if unique or
    /// [`RequalReason::QualifierUnstable`] if more than one namespace is
    /// produced. The answer states membership at the end of the unit, not
    /// visibility at the row.
    fn projected_enum_using_owner(
        &self,
        found: DeclId,
        using_decl: DeclId,
        ns: DeclId,
        gated: &mut bool,
    ) -> Result<Option<NsRef>, RequalReason> {
        if !self.cf.remove.is_empty() || !self.cf.add.is_empty() {
            *gated = true;
            // An opening split is built without entries, so a group of
            // `using`-declarations is never on two sides here.
            debug_assert!(!self.opening_split, "an opening split carries no remove or add entry");
            return match self.moved_namespace(ns)? {
                Some(place) => Ok(Some(place)),
                // `Ok(None)` would give the same answer: the caller then asks
                // for the owner of the target enumerator, and the edited view
                // has none for it. It stops at the first declaration whose
                // enclosing scope is no namespace, before it reads any `add`
                // or `remove` entry. The refusal is stated here instead.
                None => Err(RequalReason::NotNamespaceMember),
            };
        }
        let ast = self.ast;
        let edited = self.edited_lookup()?;
        let want_name = ast.decls.get(found).name();
        let want_target = ast.first(ast.strip_shadow(found));
        let mut group: Vec<DeclId> = Vec::new();
        let mut ctxs: Vec<DeclId> = if ast.decls.get(ns).kind() == DeclKind::Namespace {
            ast.redecls_of(ns).collect()
        } else {
            vec![ns]
        };
        while let Some(c) = ctxs.pop() {
            if ast.decls.member_list(c).is_none() {
                continue;
            }
            for m in ast.members(c) {
                match ast.decls.get(m).kind() {
                    DeclKind::UsingShadow
                        if ast.decls.get(m).name() == want_name
                            && ast.first(ast.strip_shadow(m)) == want_target =>
                    {
                        if let Some(u) = ast.shadow_using(m)
                            && matches!(
                                ast.decls.get(u).kind(),
                                DeclKind::Using | DeclKind::UsingEnum
                            )
                            && !group.contains(&u)
                        {
                            group.push(u);
                        }
                    }
                    DeclKind::LinkageSpec | DeclKind::Export => ctxs.push(m),
                    _ => {}
                }
            }
        }
        if !group.contains(&using_decl) {
            group.push(using_decl);
        }

        let mut owner: Option<NsRef> = None;
        for u in group {
            let place = if ns == ast.tu {
                NsRef::Real(ns)
            } else if self.opening_split {
                let Some(raw) = edited.namespace_of_declaration(u).map_err(lookup_refusal)? else {
                    return Err(RequalReason::NoEvidence);
                };
                let place = edited.namespace(raw).map_err(lookup_refusal)?;
                if edited.in_renamed_opening(u).map_err(lookup_refusal)? {
                    let at = self.sm.expansion_loc(
                        ast.decl_extent(u).map_or_else(|| ast.decls.get(u).loc(), |e| e.full.lo),
                    );
                    let moved_ns = edited.edit_namespace(at, u).map_err(lookup_refusal)?;
                    let moved_ns = edited.namespace(moved_ns).map_err(lookup_refusal)?;
                    // Fail-closed guard: cross-check `namespace_of_declaration`
                    // against `edit_namespace` when `u` is in a renamed opening.
                    if moved_ns != place {
                        return Err(RequalReason::NoEvidence);
                    }
                }
                place
            } else {
                edited.namespace(NsRef::Real(ns)).map_err(lookup_refusal)?
            };
            if owner.is_some_and(|prev| prev != place) {
                return Err(RequalReason::QualifierUnstable);
            }
            owner = Some(place);
        }
        match owner {
            Some(place) => Ok(Some(place)),
            None => Err(RequalReason::NotNamespaceMember),
        }
    }

    /// When a lookup route finds a namespace-scope or translation-unit-scope
    /// `UsingShadow` whose target is an enumerator that is not a namespace
    /// member in the original program (WP-5578), delegates to
    /// [`Self::projected_enum_using_owner`] for both moved and unmoved
    /// sessions (which sets `gated` when the session has any
    /// `NsCounterfactual::remove` or `add` entry). For shadows
    /// of namespace members, keeps the moved-shadow rule of WP-5242: returns
    /// the owning `Using` / `UsingEnum`'s projected semantic namespace when
    /// its namespace moves with a renamed, re-homed, or split namespace, after
    /// checking that the target entity itself does not fail closed; returns
    /// `Ok(None)` otherwise (`[namespace.udecl]`, `[basic.lookup.qual]`).
    fn using_shadow_owner(
        &self,
        found: DeclId,
        gated: &mut bool,
    ) -> Result<Option<NsRef>, RequalReason> {
        let ast = self.ast;
        let Some((using_decl, ns)) = self.namespace_scope_using_parent(found) else {
            return Ok(None);
        };
        if self.is_non_namespace_enum_constant(found) {
            return self.projected_enum_using_owner(found, using_decl, ns, gated);
        }
        let edited = self.edited_lookup()?;
        let moved_owner = if ast.decls.get(ns).kind() != DeclKind::Namespace {
            None
        } else if self.opening_split {
            if edited.in_renamed_opening(using_decl).map_err(lookup_refusal)? {
                let at = self.sm.expansion_loc(
                    ast.decl_extent(using_decl)
                        .map_or_else(|| ast.decls.get(using_decl).loc(), |e| e.full.lo),
                );
                let moved_ns = edited.edit_namespace(at, using_decl).map_err(lookup_refusal)?;
                matches!(moved_ns, NsRef::New(_)).then_some(moved_ns)
            } else {
                None
            }
        } else {
            self.moved_namespace(ns)?
        };
        if let Some(shadow_owner) = moved_owner {
            self.check_shadow_target(found)?;
            return Ok(Some(shadow_owner));
        }
        Ok(None)
    }

    /// Returns the edited namespace of `ns` when a rename or re-home of the
    /// session moves it (another namespace, or the same one under another
    /// path), and `None` when it stays in place, as the translation unit always
    /// does. Both comparisons are needed: when a namespace re-homed to the path
    /// of `ns` and a renamed one merge with it, `ns` keeps its path, but
    /// another of the merged namespaces can represent them all in the edited
    /// view, and `ns` has moved into that one. Not for opening splits, where a
    /// side belongs to an opening and not to the namespace.
    ///
    /// # Errors
    /// The edited view as a whole, or the namespace in it, gives no answer.
    fn moved_namespace(&self, ns: DeclId) -> Result<Option<NsRef>, RequalReason> {
        let edited = self.edited_lookup()?;
        if self.ast.decls.get(ns).kind() != DeclKind::Namespace
            || (self.cf.rename_ns.is_empty() && self.cf.rehome_ns.is_empty())
        {
            return Ok(None);
        }
        let original = self.original_lookup()?;
        let orig_path = original.path(NsRef::Real(ns)).map_err(lookup_refusal)?;
        let edited_ns = edited.namespace(NsRef::Real(ns)).map_err(lookup_refusal)?;
        let edited_path = edited.path(edited_ns).map_err(lookup_refusal)?;
        Ok((edited_ns != NsRef::Real(ns) || edited_path != orig_path).then_some(edited_ns))
    }

    fn check_shadow_target(&self, decl: DeclId) -> Result<(), RequalReason> {
        match self.projected_owner(decl) {
            Ok(_) => Ok(()),
            Err(RequalReason::NotNamespaceMember) if self.is_non_namespace_enum_constant(decl) => {
                Ok(())
            }
            Err(RequalReason::NotNamespaceMember)
                if self.ast.decls.get(decl).kind() == DeclKind::Using =>
            {
                // Fail-closed guard: the caller's route loop and
                // `projected_using_owner` already decide every reachable
                // chained `RefRole::UsingDecl` row, so no current path reaches
                // a failing iteration here.
                let mut saw = false;
                for shadow in self.ast.using_shadows(decl) {
                    saw = true;
                    if !self.is_non_namespace_enum_constant(shadow)
                        || self
                            .ast
                            .shadow_named(shadow)
                            .is_none_or(|named| self.namespace_scope_using_parent(named).is_none())
                    {
                        return Err(RequalReason::NotNamespaceMember);
                    }
                }
                if saw { Ok(()) } else { Err(RequalReason::NotNamespaceMember) }
            }
            Err(err) => Err(err),
        }
    }

    /// Returns the split redeclarations on the opposite side of `decl` when
    /// this session is an in-place namespace split (`with_retained_openings` or
    /// `with_split_segments`) and `decl`'s entity has participating
    /// declarations on both `Retained` and `Moved` sides (WP-5198).
    ///
    /// When `decl` itself lies outside the split namespace tree (for example,
    /// an out-of-line qualified definition at translation-unit scope) or spans
    /// both sides, returns all participating declarations across both sides.
    /// Returns [`SplitRedeclarations::NotApplicable`] on a non-split session,
    /// and an empty [`SplitRedeclarations::Opposite`] when the entity is not
    /// split across sides.
    ///
    /// # Errors
    /// Returns [`RequalReason::NoEvidence`] when `decl` is invalid or required
    /// source-span evidence is unavailable in a split session.
    pub fn split_redeclarations(&self, decl: DeclId) -> Result<SplitRedeclarations, RequalReason> {
        require_layout(self.ast)?;
        if !self.opening_split {
            return Ok(SplitRedeclarations::NotApplicable);
        }
        self.edited_lookup()?.split_redeclarations(decl).map_err(lookup_refusal)
    }

    /// Returns the split redeclarations blocking written reference `row` when
    /// this session is an in-place namespace split (`with_retained_openings` or
    /// `with_split_segments`) and an entity referenced or declared by `row` has
    /// participating declarations on both `Retained` and `Moved` sides (WP-5198).
    ///
    /// When `row` lies inside a `Moved` opening/segment, returns the
    /// `Retained` declaration(s); when `row` lies inside a `Retained`
    /// opening/segment of the split namespace tree, returns the `Moved`
    /// declaration(s); when `row` lies outside the split namespace tree (for
    /// example, at translation-unit scope or in an unaffected namespace),
    /// returns all participating declarations across both sides. Results are
    /// ordered deterministically in translation-unit order and use the same
    /// `split_decl_file_spans` placement rule as `decl_scope` and the cut
    /// straddle scan.
    ///
    /// Returns [`SplitRedeclarations::NotApplicable`] on a non-split session,
    /// and an empty [`SplitRedeclarations::Opposite`] when `row` is not refused
    /// by a split redeclaration (including certified rows whose declarations
    /// all move or all stay, non-namespace references, split overload sets of
    /// distinct functions, or refusals for other reasons such as
    /// `QualifierGlues` or `DependentName`).
    ///
    /// # Errors
    /// Returns [`RequalReason::NoNameToken`] when `row` is out of range for
    /// this unit's written-reference table, or [`RequalReason::NoEvidence`]
    /// when required split-session span evidence is unavailable.
    pub fn split_ref_redeclarations(
        &self,
        row: WrittenRefId,
    ) -> Result<SplitRedeclarations, RequalReason> {
        require_layout(self.ast)?;
        self.require_forwarder_admission()?;
        if !self.opening_split {
            return Ok(SplitRedeclarations::NotApplicable);
        }
        let refs = &self.ast.written_refs;
        if row.index() >= refs.len() {
            return Err(RequalReason::NoNameToken);
        }
        let lookup = self.edited_lookup()?;
        let target_row = if refs.get(row).role == RefRole::Nns {
            self.written_member_after_ns(row)
        } else {
            row
        };
        let entry = refs.get(target_row);
        if matches!(entry.role, RefRole::UsingDirective | RefRole::NamespaceAlias) {
            return Ok(SplitRedeclarations::Opposite(Vec::new()));
        }
        let site_side = self.row_split_side(lookup, target_row, entry)?;
        let candidates = self.split_ref_candidates(target_row, entry);
        if candidates.is_empty() {
            return Ok(SplitRedeclarations::Opposite(Vec::new()));
        }
        let mut seen = HashSet::new();
        let mut results = Vec::new();
        for candidate in candidates {
            if !seen.insert(candidate) {
                continue;
            }
            if let SplitRedeclarations::Opposite(decls) = lookup
                .split_redeclarations_from_side(candidate, site_side)
                .map_err(lookup_refusal)?
            {
                results.extend(decls);
            }
        }
        results.sort_by(|a, b| {
            kiln_ast::decl_order::tu_cmp(self.sm, a.span.lo, b.span.lo)
                .then_with(|| kiln_ast::decl_order::tu_cmp(self.sm, a.span.hi, b.span.hi))
                .then_with(|| a.decl.cmp(&b.decl))
                .then_with(|| {
                    let rank = |s| match s {
                        SplitSide::Retained => 0u8,
                        SplitSide::Moved => 1u8,
                    };
                    rank(a.side).cmp(&rank(b.side))
                })
        });
        results.dedup();
        Ok(SplitRedeclarations::Opposite(results))
    }

    fn row_split_side(
        &self,
        lookup: &NamespaceLookupAt<'a, 'c>,
        target_row: WrittenRefId,
        entry: &WrittenRef,
    ) -> Result<Option<SplitSide>, RequalReason> {
        let refs = &self.ast.written_refs;
        if matches!(entry.role, RefRole::Redecl | RefRole::SpecTarget | RefRole::Elaborated)
            && let Some(declared) = refs.declared(target_row)
            && let Some(side) = lookup.split_decl_side(declared).map_err(lookup_refusal)?
        {
            return Ok(Some(side));
        }
        let at = self.sm.expansion_loc(entry.range.lo);
        let enclosing =
            lexical_opening(self, at).unwrap_or_else(|_| entry.enclosing.unwrap_or(self.ast.tu));
        Ok(lookup.split_site_side(at, enclosing))
    }

    fn split_ref_candidates(&self, target_row: WrittenRefId, entry: &WrittenRef) -> Vec<DeclId> {
        let refs = &self.ast.written_refs;
        let mut candidates = Vec::new();
        if closed_qualified_call(self.ast, target_row, entry) {
            for element in refs.found_at_definition(target_row).map_or(&[][..], |set| set.decls) {
                candidates.push(element.found);
            }
            return candidates;
        }
        if entry.flags & (REF_DEPENDENT | REF_UNRESOLVED | REF_INEXACT) != 0
            || entry.extra_flags & REF_WOULD_BE_DEPENDENT != 0
            || matches!(entry.how, RefLookup::Injected | RefLookup::Member)
            || refs.route_flags(target_row) & ROUTES_AMBIGUOUS != 0
        {
            return candidates;
        }
        if let Some(entity) = entry.entity {
            candidates.push(entity);
        }
        if refs.route_state(target_row) == RouteState::Complete {
            for route in refs.routes(target_row) {
                candidates.push(route.found);
            }
        }
        if entry.role == RefRole::UsingDecl
            && let Some(using_decl) = refs.declared(target_row).or(entry.enclosing)
            && matches!(
                self.ast.decls.get(using_decl).kind(),
                DeclKind::Using | DeclKind::UsingEnum
            )
        {
            candidates.push(using_decl);
        }
        if entry.role == RefRole::Elaborated
            && let Some(declared) = refs.declared(target_row)
            && self.ast.decls.get(declared).kind() == DeclKind::Friend
            && let FriendTarget::Decl(target) = self.ast.decls.friend_target(declared)
        {
            candidates.push(target);
        }
        if matches!(entry.role, RefRole::Redecl | RefRole::SpecTarget | RefRole::Elaborated) {
            if let Ok(Some(class_row)) = member_declarator_class(self, target_row, entry)
                && let Some(class_entity) = refs.get(class_row).entity
            {
                candidates.push(class_entity);
            }
            if let Some(declared) = refs.declared(target_row) {
                let mut ctx = self.ast.decls.get(declared).ctx();
                while let Some(c) = ctx.filter(|&d| self.ast.decls.record(d).is_some()) {
                    candidates.push(c);
                    ctx = self.ast.decls.get(c).ctx();
                }
            }
        }
        candidates
    }

    /// Reads the verbatim language-linkage record (`[dcl.link]/1-7`) for
    /// declaration `decl` directly from the unit's `Ast`, without re-parsing
    /// source text.
    pub fn language_linkage_record(&self, decl: DeclId) -> LanguageLinkageRecord {
        self.ast.language_linkage_record(decl)
    }

    fn require_forwarder_admission(&self) -> Result<(), RequalReason> {
        if !self.cf.synthetic.is_empty() {
            self.edited_lookup()?;
        }
        Ok(())
    }

    fn edited_lookup(&self) -> Result<&NamespaceLookupAt<'a, 'c>, RequalReason> {
        self.edited
            .get_or_init(|| {
                let lookup = NamespaceLookupAt::before_synthetic_usings(
                    self.ast,
                    self.sm,
                    self.cf,
                    &self.placements,
                )?;
                self.check_edit_sources()?;
                if self.cf.synthetic.is_empty() {
                    return Ok(Box::new(lookup));
                }
                let (lookup, installed) =
                    forwarder::install(self, lookup, Vec::new(), self.cf.synthetic).map_err(
                        |refusal| {
                            let index = u32::try_from(refusal.index).expect("synthetic index");
                            let _ = self.forwarder_failure.set(refusal);
                            NsViewError::InvalidSynthetic(index)
                        },
                    )?;
                let _ = self.installed_forwarders.set(installed);
                Ok(Box::new(lookup))
            })
            .as_deref()
            .map_err(|&error| lookup_refusal(error))
    }

    fn original_lookup(&self) -> Result<&NamespaceLookupAt<'a, 'static>, RequalReason> {
        self.original
            .get_or_init(|| {
                NamespaceLookupAt::new(self.ast, self.sm, &NsCounterfactual::NONE).map(Box::new)
            })
            .as_deref()
            .map_err(|_| RequalReason::NoEvidence)
    }

    fn source_index(&self) -> Result<&PlacementIndex, RequalReason> {
        let gaps = self.pp.gaps();
        if gaps.contains(RecordFlags::TRUNCATED) || gaps.contains(RecordFlags::LOC_SPACE_EXHAUSTED)
        {
            return Err(RequalReason::NoEvidence);
        }
        self.ast
            .placement_index(self.sm, std::ptr::from_ref(self.pp).addr(), || {
                source_instances(self.sm, self.pp)
            })
            .ok_or(RequalReason::NoEvidence)
    }

    fn check_edit_sources(&self) -> Result<(), NsViewError> {
        let check = |d, loc| {
            let unknown = || NsViewError::Unanswerable(d);
            let (file, _) = self.sm.offset_of(loc).ok_or_else(unknown)?;
            let index = self.source_index().map_err(|_| unknown())?;
            let sources = index.sources.files.get(&file).ok_or_else(unknown)?;
            if sources.precompiled || sources.instances.len() != 1 {
                return Err(unknown());
            }
            Ok(())
        };
        let removals = self.cf.remove.iter().map(|&(_, d)| d);
        let rehomes = self.cf.rehome_ns.iter().flat_map(|&(d, _)| self.ast.redecls_of(d));
        for d in removals.chain(rehomes) {
            let d = self.ast.shadow_using(d).unwrap_or(d);
            if self.ast.decls.get(d).has(DeclFlags::IMPLICIT) {
                continue;
            }
            let extent = self.ast.decl_extent(d).ok_or(NsViewError::Unanswerable(d))?;
            check(d, self.sm.expansion_loc(extent.full.lo))?;
        }
        for &(root, _) in self.cf.rename_ns {
            for d in self.ast.redecls_of(root) {
                if self.ast.decls.get(d).has(DeclFlags::IMPLICIT) {
                    continue;
                }
                let at = self.ast.decl_extent(d).ok_or(NsViewError::Unanswerable(d))?.name.lo;
                check(d, at)?;
            }
        }
        Ok(())
    }

    fn qualifier_successors(&self) -> &[Option<WrittenRefId>] {
        let refs = &self.ast.written_refs;
        self.qualifier_successors.get_or_init(|| {
            let mut successors = vec![None; refs.len()];
            for (id, row) in refs.iter() {
                if refs.is_dtor_companion(id) {
                    continue;
                }
                if let QualLink::Entry(prefix) = row.qualifier.link()
                    && prefix.index() < id.index()
                {
                    let slot: &mut Option<WrittenRefId> = &mut successors[prefix.index()];
                    if slot.is_none_or(|other| refs.get(other).range.hi < row.range.hi) {
                        *slot = Some(id);
                    }
                }
            }
            successors
        })
    }

    /// The raw edit must preserve trivia through the terminal of the same
    /// written name even when the requested lookup is for a prefix row.
    /// Companion destructor `Type` rows belong to their primary destructor
    /// `Member`/`Expr` row (WP-4721) and do not fork qualifier chains.
    fn written_terminal(&self, mut id: WrittenRefId) -> WrittenRefId {
        let successors = self.qualifier_successors();
        while let Some(next) = successors[id.index()] {
            id = next;
        }
        id
    }

    /// Sorted terminal-name locations of explicit member accesses and
    /// pseudo-destructors whose object expression is type-dependent
    /// (`[basic.lookup.qual.general]/2`, `/4`; WP-5497).
    fn dependent_member_access_locs(&self) -> &[Loc] {
        self.dependent_member_access_locs
            .get_or_init(|| {
                let ast = self.ast;
                let mut locs = Vec::new();
                for i in 1..=u32::try_from(ast.exprs.len()).unwrap_or(0) {
                    let e = ExprId::new(i);
                    let n = ast.exprs.get(e);
                    let base = match n.kind() {
                        ExprKind::CXXDependentScopeMemberExpr => ExprId::try_new(n.a()),
                        ExprKind::CXXPseudoDestructorExpr => Some(ast.exprs.pseudo_destructor(e).0),
                        _ => None,
                    };
                    if let Some(base) = base
                        && ast.types.is_dependent(ast.exprs.get(base).ty())
                    {
                        locs.push(n.loc());
                    }
                }
                locs.sort_unstable();
                locs.dedup();
                locs.into_boxed_slice()
            })
            .as_ref()
    }

    /// The rows of destructor names in order, each with the index where the
    /// run of rows with its `enclosing` begins (WP-5770).
    fn destructor_rows(&self) -> &[(usize, WrittenRefId)] {
        self.destructor_rows.get_or_init(|| {
            let refs = &self.ast.written_refs;
            let tildes = refs.leads().iter().filter(|l| l.tilde.is_valid());
            let mut tildes = tildes.map(|l| l.entry).peekable();
            let (mut run, mut enclosing) = (0, None);
            let mut rows = Vec::new();
            for (id, row) in refs.iter() {
                if row.enclosing != enclosing {
                    (run, enclosing) = (id.index(), row.enclosing);
                }
                if tildes.next_if_eq(&id).is_some() {
                    rows.push((run, id));
                }
            }
            rows.into_boxed_slice()
        })
    }

    /// True when `id` is an unrooted member-access qualifier (`Nns`) or
    /// destructor type-name after `.` / `->` whose object is type-dependent:
    /// object-class lookup is deferred to instantiation, so definition-time
    /// namespace lookup cannot certify a respelling (WP-5497).
    fn is_dependent_member_qualifier(&self, id: WrittenRefId) -> bool {
        let refs = &self.ast.written_refs;
        let row = refs.get(id);
        let is_nns_or_dtor = row.role == RefRole::Nns || refs.tilde(id).is_some();
        let is_pseudo_dtor_first = row.role == RefRole::Type && refs.tilde(id).is_none();
        if !is_nns_or_dtor && !is_pseudo_dtor_first {
            return false;
        }
        let mut root = id;
        loop {
            match refs.get(root).qualifier.link() {
                QualLink::None => break,
                QualLink::Entry(q) if q.index() < root.index() => root = q,
                QualLink::Global | QualLink::Specifier | QualLink::Entry(_) => return false,
            }
        }
        let dep_locs = self.dependent_member_access_locs();
        if dep_locs.is_empty() {
            return false;
        }
        if is_nns_or_dtor {
            let terminal = self.written_terminal(id);
            let term_loc = refs.get(terminal).range.lo;
            return dep_locs.binary_search(&term_loc).is_ok();
        }
        // `p->F::~Q()` (or `p->F<args>::~Q()`) on a type-dependent object: `F`
        // is recorded as `RefRole::Type` immediately preceding `::~Q` where
        // `~Q` is a `CXXPseudoDestructorExpr` on a type-dependent base.
        let destructors = self.destructor_rows();
        let next = destructors.partition_point(|&(_, d)| d <= id);
        let Some(&(run, next)) = destructors.get(next) else { return false };
        if run > id.index() || dep_locs.binary_search(&refs.get(next).range.lo).is_err() {
            return false;
        }
        refs.tilde(next)
            .and_then(|tilde| self.sm.span_text(Span::new(row.range.hi, tilde)))
            .is_some_and(|between| {
                between.trim_end().ends_with("::")
                    && !between.contains([';', ',', '(', ')', '{', '}'])
            })
    }

    /// Walks forward from a namespace `RefRole::Nns` prefix row to the first
    /// non-namespace member component in the same qualified name (or the
    /// terminal row). Under an in-place opening split (`opening_split`), a
    /// namespace prefix alone can still resolve on the retained side even when
    /// the member it qualifies moved to the renamed side (WP-4653).
    fn written_member_after_ns(&self, mut id: WrittenRefId) -> WrittenRefId {
        let ast = self.ast;
        let refs = &ast.written_refs;
        let successors = self.qualifier_successors();
        while let Some(next) = successors[id.index()] {
            let cur = refs.get(id);
            let is_ns_nns = cur.role == RefRole::Nns
                && cur.entity.is_some_and(|e| {
                    matches!(
                        ast.decls.get(ast.strip_shadow(e)).kind(),
                        DeclKind::Namespace | DeclKind::NamespaceAlias
                    )
                });
            if !is_ns_nns {
                break;
            }
            id = next;
        }
        id
    }

    /// For a namespace `RefRole::Nns` prefix row qualifying a non-directive,
    /// non-alias, non-destructor member, returns the first non-namespace
    /// member step (or terminal) in its qualifier chain so prefix rows answer
    /// consistently with the member they qualify (WP-5202).
    fn namespace_nns_member_step(&self, row: WrittenRefId) -> Option<WrittenRefId> {
        let refs = &self.ast.written_refs;
        if row.index() >= refs.len() {
            return None;
        }
        if refs.get(row).role != RefRole::Nns {
            return None;
        }
        let member_step = self.written_member_after_ns(row);
        if member_step == row {
            return None;
        }
        let member = refs.get(member_step);
        if matches!(member.role, RefRole::UsingDirective | RefRole::NamespaceAlias)
            || refs.tilde(member_step).is_some()
        {
            return None;
        }
        Some(member_step)
    }

    /// The member step a namespace `RefRole::Nns` prefix row answers as
    /// ([`Self::namespace_nns_member_step`]) for a spelling query: always in
    /// an opening split; otherwise for a declarative query of a
    /// selected-route reference (WP-5202) or of a prefix written in a macro
    /// expansion (WP-5418). A macro-written prefix has no edit of its own
    /// once `replaced` reaches its own components: its edit is the member's
    /// edit of the same leading components, and the member's certificate
    /// checks it at every landing. Shared by the spelling query and the
    /// placement certificate so both certify the same row and agree on
    /// every refusal.
    fn delegated_nns_row(&self, row: WrittenRefId, declarative: bool) -> Option<WrittenRefId> {
        let member_step = self.namespace_nns_member_step(row)?;
        let refs = &self.ast.written_refs;
        (self.opening_split
            || (declarative
                && (is_qualified_selected_route_ref(self, member_step, refs.get(member_step))
                    || !refs.get(row).range.lo.is_file())))
        .then_some(member_step)
    }

    fn rows_covering(&self, decl: DeclId, full: Span) -> Option<Vec<(Loc, WrittenRefId)>> {
        let loc_src = LocSource::Sm(self.sm);
        let index =
            self.written_ref_coverage.get_or_init(|| WrittenRefCoverage::build(self.ast, loc_src));
        index.rows_covering(self.ast, loc_src, decl, full)
    }

    fn boundary_cache(&self) -> &BoundaryCache {
        self.boundary_cache.get_or_init(|| Box::new(BoundaryCache::default()))
    }

    fn keywords(&self) -> Option<&Keywords> {
        self.boundary_cache()
            .keywords
            .get_or_init(|| session_keywords(self.ast).map(Box::new))
            .as_deref()
    }
}

/// One using-directive inserted by an in-place namespace split plan.
#[derive(Clone, Copy, Debug)]
pub struct AddedUsingDirective<'a> {
    /// Insertion point in the original unit at a namespace-scope declaration boundary.
    pub at: Loc,
    /// Components to write after `using namespace`, in source order.
    pub written: &'a [Symbol],
    /// Write `::` before the nominated name.
    pub rooted: bool,
    /// Intended projected namespace's canonical path, from global scope.
    pub target: &'a [Symbol],
    /// Disambiguates an insertion point that coincides with a segment boundary
    /// inside a split opening. Must be `Some(...)` on a segment boundary and
    /// `None` away from any segment boundary.
    pub at_boundary: Option<BoundarySide>,
}

/// Why a namespace qualifier edit could not be certified at the written site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RequalReason {
    /// An insertion needs the leader of an unqualified name.
    NotLeader,
    /// The reference does not have one editable identifier token as its name.
    NoNameToken,
    /// The written name is part of a macro invocation, or the edit's bytes
    /// straddle argument text and a replacement list.
    InsideMacroInvocation,
    /// A landing of an edit written in macro argument text or a
    /// replacement list is refused (KM-3, [`placement_certificate`]).
    Landing(LandingReason),
    /// Lookup depends on substitution or the edit can change the
    /// mangling of a signature expression.
    DependentName,
    /// A member-access qualifier or destructor name after `.` or `->` on a
    /// type-dependent object is looked up in the object's class at
    /// instantiation (`[basic.lookup.qual.general]/2`, `/4`). The same for
    /// an object of a class of a template that has a dependent base or can
    /// be explicitly specialized (spec/ast.md §18.16.10, WP-5770).
    DependentMemberQualifier,
    /// The first name of the member-access qualifier is looked up in the
    /// object's class at each instantiation, and what this unit's
    /// instantiations found differs from the answer of the definition
    /// context, is ambiguous or is not known. Or the object's class has the
    /// first name of the new spelling
    /// (`[basic.lookup.qual.general]/2`, spec/ast.md §18.16.10, WP-5770).
    ObjectClassLookup,
    /// The name denotes an injected class name.
    InjectedClassName,
    /// Namespace lookup cannot find the written entity.
    NotNamespaceMember,
    /// The spelling has argument-dependent candidates that the namespace
    /// lookup cannot certify, even if ordinary lookup supplied the winner.
    HiddenEntity,
    /// The unqualified elaborated type declares a tag.
    DeclaresTag,
    /// Every declaration of the tag comes from a moved elaborated use.
    FindsMovedTag,
    /// The name introduces an entity or its declarative form forbids qualification.
    DeclaratorId,
    /// The name is a friend declaration that introduces an entity.
    FriendDeclares,
    /// A class move does not certify the retained member friend declaration.
    FriendMemberDeclarator,
    /// Another declaration of the moved class stays in its old namespace.
    KeptClassRedeclaration,
    /// The class move or split lacks exact evidence for a member's specialization.
    MemberSpecialization,
    /// The class move cannot certify lookup within a conversion type-id.
    ConversionTypeLookup,
    /// Use the replacement query to certify a declarative reference.
    DeclarativeRow,
    /// The spelling resolves a different name or yields a different found set.
    QualifierUnstable,
    /// A name or construct in the declarator's own signature cannot be proved
    /// to keep its binding under the counterfactual.
    SignatureUnstable,
    /// GCC can reject this qualifier or assign a different entity to the declaration.
    GccPortability,
    /// Adding or removing a leading global qualifier changes the token boundary.
    QualifierGlues,
    /// A qualifier component is an active macro at the edit point.
    QualifierIsMacro(Symbol),
    /// A comment or phase-two line splice lies inside the written name.
    TriviaInExtent,
    /// The source form is outside the supported spelling grammar.
    UnsupportedForm,
    /// The function's written return or declarator cannot be rewritten as a trailing return.
    TrailingReturnForm,
    /// Moving the return text after the declarator-id cannot preserve its name bindings.
    TrailingReturnLookup,
    /// An added using-directive has no exact namespace-scope insertion boundary.
    DirectiveSite,
    /// An added using-directive cannot name its intended projected namespace.
    DirectiveNomination,
    /// A multi-pair split directive set failed validation.
    DirectivePairs(SplitDirectivePairConflict),
    /// A client respelling of a written using-directive failed validation
    /// (WP-5432).
    DirectiveRespelling(SplitDirectiveRespellingConflict),
    /// A synthetic using-declaration failed admission.
    Forwarder,
    /// The unit lacks reliable evidence of the edit position or its lookup.
    NoEvidence,
    /// Not a refusal: keep the declaration exactly as written. No respelling
    /// is certified because none is needed. Given for an unqualified
    /// C-language-linkage definition outside the moved namespace whose name
    /// binds in its own namespace scope: it names the same entity whatever
    /// namespace encloses its other declarations (`[dcl.link]/6-7`), and a
    /// qualified declarator-id would remove its own binding (WP-5408).
    Unchanged(UnchangedDeclarator),
    /// The unit was parsed with its namespace layout declined
    /// (`FrontEndOptions::ns_layout` off, WP-5457;
    /// `ast.written_refs.ns_layout_declined()`): nothing is certified or
    /// refused on its evidence. Says nothing about the source.
    LayoutNotRecorded,
}

fn lookup_refusal(error: NsViewError) -> RequalReason {
    match error {
        NsViewError::InlineNamespaceCollision(_) | NsViewError::SplitRedeclaration(_) => {
            RequalReason::QualifierUnstable
        }
        NsViewError::InvalidAddedDirective(_) => RequalReason::DirectiveNomination,
        NsViewError::InvalidDirectivePairs(conflict) => RequalReason::DirectivePairs(conflict),
        NsViewError::InvalidDirectiveRespelling(conflict) => {
            RequalReason::DirectiveRespelling(conflict)
        }
        NsViewError::InvalidSynthetic(_) => RequalReason::Forwarder,
        _ => RequalReason::NoEvidence,
    }
}

/// Refuses every query of a unit whose namespace layout was declined
/// (spec/ast.md §4.3.1 "Declined layout", WP-5457): the one up-front check
/// of each entry, before any evidence is read.
pub(crate) fn require_layout(ast: &Ast) -> Result<(), RequalReason> {
    if ast.written_refs.ns_layout_declined() {
        return Err(RequalReason::LayoutNotRecorded);
    }
    Ok(())
}

/// [`Ast::macro_state_at_checked`] for the requalification entries: a
/// declined layout is [`RequalReason::LayoutNotRecorded`] (WP-5457).
/// `Ok(None)` means the history is unavailable at `at`; it is not evidence.
pub(crate) fn macro_state(
    ast: &Ast,
    name: Symbol,
    at: Loc,
) -> Result<Option<MacroState>, RequalReason> {
    ast.macro_state_at_checked(name, at).map_err(|error| match error {
        NsViewError::LayoutNotRecorded => RequalReason::LayoutNotRecorded,
        other => lookup_refusal(other),
    })
}

/// Checks insertion of a namespace qualifier before an unqualified written
/// name and returns the components to insert. The caller writes a leading
/// `::` when `rooted` is true, then each component followed by `::`.
/// The inserted root is checked at its token boundary. A declarator-id uses
/// the declarative replacement or form-specific queries.
///
/// # Errors
/// Returns a closed refusal reason if the insertion cannot be certified.
pub fn requal_admissible(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    target: NsRef,
    rooted: bool,
) -> Result<Vec<Symbol>, RequalReason> {
    require_layout(session.ast)?;
    check_spelling(session, row, 0, target, rooted, false, None)
}

/// Checks replacing the first `replaced` named qualifier components of a
/// written name with the returned namespace path. The remaining qualifier
/// components and the terminal name stay in place. A zero-component
/// unrooted replacement with the TU as target tests the spelling as written.
///
/// In an in-place opening split, a rooted request for an unqualified
/// C-language-linkage definition that the split leaves outside every moved
/// opening, and whose name binds in its own namespace scope, returns
/// [`RequalReason::Unchanged`]: keep it as written (`[dcl.link]/6-7`,
/// WP-5408).
///
/// # Errors
/// Returns the first reason why the proposed spelling cannot be certified,
/// or the keep-as-written verdict [`RequalReason::Unchanged`].
pub fn respell_admissible(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    target: NsRef,
    rooted: bool,
) -> Result<Vec<Symbol>, RequalReason> {
    require_layout(session.ast)?;
    check_spelling(session, row, replaced, target, rooted, true, None).map_err(|reason| {
        if rooted
            && let Some(unchanged) =
                in_place::retained_c_linkage_split(session, row, replaced, target)
        {
            RequalReason::Unchanged(unchanged)
        } else {
            reason
        }
    })
}

/// Checks replacing the first `replaced` named qualifier components of `row`
/// using the entity's projected semantic namespace from `session` directly,
/// without requiring the caller to construct or pass an `NsRef`.
///
/// Equivalent to resolving [`projected_respell_target`] and calling
/// [`respell_admissible`] with the resulting target namespace. In a split,
/// a qualifier replacement that keeps the direct name of a split nominee
/// uses the nominee's parent. A qualifier that keeps a namespace alias
/// uses the alias's projected owner. Replacing the whole nomination uses
/// the nominee when the directive is read by a respelling or nominates a
/// moved part.
/// For `RefRole::Operator` and `RefRole::UdSuffix` rows (which cannot accept a
/// qualifier in place), `replaced == 0 && !rooted` checks the spelling as
/// written (`Ok(vec![])` when post-edit lookup preserves the selected function,
/// else a closed refusal reason), while `replaced != 0 || rooted` refuses with
/// [`RequalReason::NoNameToken`].
///
/// # Errors
/// Returns the first reason why the projected target cannot be determined or
/// the proposed spelling cannot be certified.
pub fn respell_admissible_projected(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    rooted: bool,
) -> Result<Vec<Symbol>, RequalReason> {
    require_layout(session.ast)?;
    session.require_forwarder_admission()?;
    let refs = &session.ast.written_refs;
    if row.index() >= refs.len() {
        return Err(RequalReason::NoNameToken);
    }
    if matches!(refs.get(row).role, RefRole::Operator | RefRole::UdSuffix) {
        if replaced != 0 || rooted {
            return Err(RequalReason::NoNameToken);
        }
        return respell_admissible(session, row, 0, NsRef::Real(session.ast.tu), false);
    }
    // `respell_admissible` checks the object's class, after its own refusals.
    let target = projected_respell_target_inner(session, row, replaced)?;
    respell_admissible(session, row, replaced, target, rooted)
}

/// Checks replacing the first `replaced` named qualifier components of a
/// written name with the caller's proposed components `written`, with a
/// leading `::` when `rooted`. The components need not be `target`'s full path
/// from the translation unit: a spelling that starts at an enclosing namespace
/// of the site (`acme::f` inside the namespace that holds `acme`), omits an
/// inline namespace, or keeps a written alias certifies when the edited
/// program's lookup at the site resolves it to `target` and the name keeps its
/// meaning, under the checks of [`respell_admissible`] (including declarator
/// rows `Redecl`, `SpecTarget`, and friend `Elaborated`).
///
/// # Errors
/// Returns [`RequalReason::UnsupportedForm`] when `written` is empty or
/// contains a non-identifier / keyword / alternative token, or the first
/// reason why the proposed spelling cannot be certified.
pub fn respell_admissible_written(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    target: NsRef,
    written: &[Symbol],
    rooted: bool,
) -> Result<(), RequalReason> {
    require_layout(session.ast)?;
    session.require_forwarder_admission()?;
    check_written_components(session, written)?;
    check_spelling(session, row, replaced, target, rooted, true, Some(written)).map(|_| ())
}

/// Returns the target namespace that [`respell_admissible_projected`] uses for
/// `row`, for a caller proposing its own spelling via
/// [`respell_admissible_written`].
///
/// # Errors
/// Returns the first reason why the projected target cannot be determined.
pub fn projected_respell_target(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
) -> Result<NsRef, RequalReason> {
    let target = projected_respell_target_inner(session, row, replaced)?;
    // External callers use Direct mode. Keep the mode-aware path for
    // any future use inside a compound query.
    object_lookup::apply(session, || object_lookup::check(session, row))?;
    Ok(target)
}

fn projected_respell_target_inner(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
) -> Result<NsRef, RequalReason> {
    require_layout(session.ast)?;
    session.require_forwarder_admission()?;
    let refs = &session.ast.written_refs;
    if row.index() >= refs.len() {
        return Err(RequalReason::NoNameToken);
    }
    if matches!(refs.get(row).role, RefRole::Operator | RefRole::UdSuffix) {
        if replaced != 0 {
            return Err(RequalReason::NoNameToken);
        }
        return Ok(NsRef::Real(session.ast.tu));
    }
    match projected_spelling_target(session, row, replaced)? {
        Some(nominee) => Ok(nominee),
        None => session.projected_ref_owner_inner(row),
    }
}

fn check_written_components(
    session: &RequalSession<'_, '_>,
    written: &[Symbol],
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if written.is_empty() {
        return Err(R::UnsupportedForm);
    }
    let Some(keywords) = session.keywords() else {
        return Err(R::NoEvidence);
    };
    let symbols = session.ast.symbols();
    for &sym in written {
        let spelling = sym.as_str(symbols);
        if !kiln_lex::is_identifier(spelling)
            || !keywords.is_ident(sym)
            || alternative_token(spelling).is_some()
        {
            return Err(R::UnsupportedForm);
        }
    }
    Ok(())
}

/// The components a spelling query writes for `target`: the caller's proposal
/// when supplied, or `target`'s full path from the translation unit.
pub(super) fn spelling_path(
    lookup: &NamespaceLookupAt<'_, '_>,
    target: NsRef,
    proposed: Option<&[Symbol]>,
) -> Result<Vec<Symbol>, RequalReason> {
    use RequalReason as R;
    if let Some(written) = proposed {
        return Ok(written.to_vec());
    }
    lookup.path(target).map_err(|_| R::NoEvidence)?.ok_or(R::UnsupportedForm)
}

fn projected_spelling_target(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
) -> Result<Option<NsRef>, RequalReason> {
    use RequalReason as R;
    if session.opening_split
        && let Some(target) = split::directive_target(session, row, replaced)?
    {
        return Ok(Some(target));
    }
    let ast = session.ast;
    let refs = &ast.written_refs;
    if row.index() >= refs.len() {
        return Ok(None);
    }
    if let Some(member_step) = session.namespace_nns_member_step(row)
        && (session.opening_split
            || is_qualified_selected_route_ref(session, member_step, refs.get(member_step)))
    {
        return Ok(None);
    }
    let entry = refs.get(row);
    if entry.role != RefRole::Nns {
        return Ok(None);
    }
    let Some(entity) = entry.entity else {
        return Ok(None);
    };
    let entity = ast.strip_shadow(entity);
    if !matches!(ast.decls.get(entity).kind(), DeclKind::Namespace | DeclKind::NamespaceAlias) {
        return Ok(None);
    }
    let Some(qual_len) = qualifier_component_count(ast, row) else {
        return Ok(None);
    };
    if usize::from(replaced) != qual_len + 1 {
        return Ok(None);
    }
    if entry.flags & REF_DEPENDENT != 0 || entry.extra_flags & REF_WOULD_BE_DEPENDENT != 0 {
        return Err(R::DependentName);
    }
    if entry.flags & (REF_UNRESOLVED | REF_INEXACT) != 0 {
        return Err(R::NoEvidence);
    }
    match entry.how {
        RefLookup::Injected => return Err(R::InjectedClassName),
        RefLookup::Member => return Err(R::NotNamespaceMember),
        _ => {}
    }
    if refs.route_flags(row) & ROUTES_AMBIGUOUS != 0 {
        return Err(R::NoEvidence);
    }
    let lookup = session.edited_lookup()?;
    let target = lookup.projected_namespace_target(entity).map_err(lookup_refusal)?;
    if refs.route_state(row) == RouteState::Complete {
        for route in refs.routes(row) {
            let route_target = lookup
                .projected_namespace_target(ast.strip_shadow(route.found))
                .map_err(lookup_refusal)?;
            if route_target != target {
                return Err(R::QualifierUnstable);
            }
        }
    }
    Ok(Some(target))
}

fn qualifier_component_count(ast: &Ast, id: WrittenRefId) -> Option<usize> {
    let refs = &ast.written_refs;
    let mut count = 0usize;
    let mut current = id;
    loop {
        match refs.get(current).qualifier.link() {
            QualLink::None | QualLink::Global => return Some(count),
            QualLink::Entry(q) if q.index() < current.index() => {
                count += 1;
                current = q;
            }
            QualLink::Specifier | QualLink::Entry(_) => return None,
        }
    }
}

struct WrittenName {
    /// The first token (or the leading `::`); for a name received from a
    /// macro expansion (KM-3), the expansion location of its outermost
    /// invocation, where lookup and rescan ran.
    start: Loc,
    /// The first token as received: `start`, or the location in the macro
    /// expansion (KM-3, inside a query its placement certificate admitted).
    written: Loc,
    /// `written` is in a macro expansion.
    in_macro: bool,
    rooted: bool,
    qualifier: Vec<Symbol>,
    terminal: Symbol,
    name: DeclName,
}

fn check_spelling(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    target: NsRef,
    rooted: bool,
    declarative: bool,
    proposed: Option<&[Symbol]>,
) -> Result<Vec<Symbol>, RequalReason> {
    object_lookup::settled(session, || {
        let query = (replaced, target, rooted, declarative);
        let path = check_spelling_inner(session, id, query, proposed)?;
        object_lookup::apply(session, || {
            object_lookup::check_spelling(session, id, replaced, &path, rooted)
        })?;
        Ok(path)
    })
}

/// [`check_spelling`] without the lookup in the object's class (WP-5770).
fn check_spelling_inner(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    (replaced, target, rooted, declarative): (u8, NsRef, bool, bool),
    proposed: Option<&[Symbol]>,
) -> Result<Vec<Symbol>, RequalReason> {
    session.require_forwarder_admission()?;
    let refs = &session.ast.written_refs;
    if id.index() >= refs.len() {
        return Err(RequalReason::NoNameToken);
    }
    if session.is_dependent_member_qualifier(id) {
        return Err(RequalReason::DependentMemberQualifier);
    }
    if matches!(refs.get(id).role, RefRole::Operator | RefRole::UdSuffix) {
        return operator::check_operator_or_ud_suffix(
            session, id, replaced, target, rooted, proposed,
        );
    }
    if let Some(member_step) = session.delegated_nns_row(id, declarative) {
        if !declarative {
            check_non_declarative_nns_delegation(session, id, member_step)?;
        }
        let query = (replaced, target, rooted, true);
        // The delegated row shares the chain, terminal and object site.
        // The outer call checks that site once.
        return check_spelling_inner(session, member_step, query, proposed);
    }
    let _certified =
        landing::certify(session, id, (replaced, target, rooted, declarative), proposed)?;
    if declarative
        && session.opening_split
        && let Some(path) =
            split::renamed_directive_spelling(session, id, replaced, target, rooted, proposed)?
    {
        return Ok(path);
    }
    let path = check_row_spelling(session, id, replaced, target, rooted, declarative, proposed)?;
    check_nns_member_and_terminal(
        session,
        id,
        (replaced, target, rooted, declarative),
        &path,
        proposed,
    )?;
    check_using_and_mangled_suffix(session, id, replaced, rooted, &path)?;
    Ok(path)
}

fn check_non_declarative_nns_delegation(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    member_step: WrittenRefId,
) -> Result<(), RequalReason> {
    let row = session.ast.written_refs.get(id);
    let written = written_name(session, id, row)?;
    check_namespace_token(session.ast, &written, false)?;
    let member_role = session.ast.written_refs.get(member_step).role;
    if matches!(
        member_role,
        RefRole::UsingDecl
            | RefRole::UsingDirective
            | RefRole::NamespaceAlias
            | RefRole::SpecTarget
            | RefRole::Redecl
    ) {
        return Err(RequalReason::DeclarativeRow);
    }
    Ok(())
}

fn check_nns_member_and_terminal(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    (replaced, target, rooted, declarative): (u8, NsRef, bool, bool),
    path: &[Symbol],
    proposed: Option<&[Symbol]>,
) -> Result<(), RequalReason> {
    let refs = &session.ast.written_refs;
    let row = refs.get(id);
    if row.role != RefRole::Nns {
        return Ok(());
    }
    let terminal = session.written_terminal(id);
    let head = refs.get(terminal);
    let declarator = matches!(head.role, RefRole::SpecTarget | RefRole::Redecl)
        || (head.role == RefRole::Elaborated
            && member_declarator_class(session, terminal, head)?.is_some());
    if declarator || is_friend_function_template(session.ast, terminal) {
        // A qualifier's own lookup does not certify a changed declarator.
        // Keep checking GCC portability and signature stability for friend and identity queries.
        let complete =
            check_row_spelling(session, terminal, replaced, target, rooted, true, proposed);
        if declarator && (replaced != 0 || rooted || !path.is_empty() || session.opening_split)
            || matches!(
                complete,
                Err(RequalReason::GccPortability | RequalReason::SignatureUnstable)
            )
        {
            complete?;
        }
        return Ok(());
    }
    // A namespace `RefRole::Nns` prefix row certifies only if the member step
    // it qualifies certifies from that site (both in split sessions and in
    // non-split rename/merge sessions).
    let member_step = session.written_member_after_ns(id);
    if member_step != id {
        if session.opening_split
            && declarative
            && split::renamed_directive_spelling(
                session,
                member_step,
                replaced,
                target,
                rooted,
                proposed,
            )?
            .is_some()
        {
            return Ok(());
        }
        if refs.tilde(member_step).is_none() {
            check_row_spelling(session, member_step, replaced, target, rooted, true, proposed)?;
        }
    } else if session.opening_split
        && let Some(entity) = row.entity
    {
        let entity = session.ast.strip_shadow(entity);
        if session.ast.decls.get(entity).kind() == DeclKind::Namespace {
            session.edited_lookup()?.projected_namespace_target(entity).map_err(lookup_refusal)?;
        }
    }
    Ok(())
}

fn check_using_and_mangled_suffix(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    rooted: bool,
    path: &[Symbol],
) -> Result<(), RequalReason> {
    let refs = &session.ast.written_refs;
    let row = refs.get(id);
    let terminal = session.written_terminal(id);
    let head = refs.get(terminal);
    if head.role == RefRole::UsingDecl
        && !head.enclosing.is_some_and(|d| session.ast.decls.get(d).kind() == DeclKind::UsingEnum)
        && !rooted
        && path.is_empty()
        && replaced != 0
        && !using_qualifier_remains(session.ast, head, replaced)
    {
        return Err(RequalReason::UnsupportedForm);
    }
    // A dependent call held by a type that can be mangled (spec/ast.md
    // §18.12.8) keeps its spelling, as a mangled signature position does:
    // the unresolved name's mangling encodes the written qualifier (WP-5132).
    if (replaced != 0 || rooted || !path.is_empty())
        && !qualified_function_symbol_is_stable(session.ast, terminal, head)
        && (head.held_by_mangled_type() == Some(true)
            || session
                .mangled_signature_positions
                .get_or_init(|| SignaturePositions::new(session.ast, session.sm))
                .contains(session.sm, session.sm.expansion_loc(head.range.lo)))
    {
        let written = written_name(session, id, row)?;
        let same_spelling = if let Some(suffix) = written.qualifier.get(usize::from(replaced)..) {
            path.iter().chain(suffix).eq(&written.qualifier)
        } else {
            path.iter().eq(written.qualifier.iter().chain(std::iter::once(&written.terminal)))
        };
        if rooted != written.rooted || !same_spelling {
            return Err(RequalReason::DependentName);
        }
    }
    Ok(())
}

/// The using-declarator's qualification comes from its linked components,
/// including template-ids in the suffix outside the edited namespace prefix.
fn using_qualifier_remains(ast: &Ast, head: &WrittenRef, replaced: u8) -> bool {
    let refs = &ast.written_refs;
    let mut qualifier = head.qualifier.link();
    for _ in 0..replaced {
        let QualLink::Entry(id) = qualifier else { break };
        qualifier = refs.get(id).qualifier.link();
    }
    matches!(qualifier, QualLink::Entry(_) | QualLink::Specifier)
}

fn qualified_function_symbol_is_stable(ast: &Ast, id: WrittenRefId, row: &WrittenRef) -> bool {
    // A resolved qualified reference to one ordinary function mangles
    // by declaration. This proof does not apply to overloads, explicit
    // template arguments or unqualified calls that can use ADL.
    row.role == RefRole::Expr
        && row.how == RefLookup::Qualified
        && row.flags & (REF_DEPENDENT | REF_UNRESOLVED | REF_INEXACT) == 0
        && row.extra_flags & REF_WOULD_BE_DEPENDENT == 0
        && ast.written_refs.template_args(id).is_none()
        && ast.written_refs.route_state(id) == RouteState::Complete
        && ast.written_refs.routes(id).len() == 1
        && row
            .entity
            .is_some_and(|d| ast.decls.get(d).kind().is_function() && ast.spec_info(d).is_none())
}

/// WP-5132: the callee of a dependent call whose name is qualified in a
/// non-dependent namespace (`sys::f(t)`, `::f(t)`, `ns::operator+(a, b)`).
/// A qualified name suppresses argument-dependent lookup
/// ([basic.lookup.argdep]/1) and is not a dependent name
/// ([temp.dep.general]/2, [temp.dep.candidate]), so the set its qualified
/// lookup found at the definition ([basic.lookup.qual], [namespace.qual]) is
/// every candidate any instantiation sees: the found set is closed (no
/// `ADL`, no dependent base, no dependent using-declarator; spec/ast.md
/// §18.12.2). Each qualifier component is a resolved namespace or namespace
/// alias, and the name is written in file text.
fn closed_qualified_call(ast: &Ast, id: WrittenRefId, row: &WrittenRef) -> bool {
    let refs = &ast.written_refs;
    let unknown = REF_UNRESOLVED | REF_INEXACT;
    if row.role != RefRole::Expr
        || row.flags & REF_DEPENDENT == 0
        || row.flags & unknown != 0
        || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0
        || row.entity.is_some()
        || row.held_by_mangled_type().is_none()
        || !row.range.lo.is_file()
        || !row.range.hi.is_file()
        || !matches!(row.qualifier.link(), QualLink::Entry(_) | QualLink::Global)
        || refs.adl_set(id).is_some()
        || !refs.found_at_definition(id).is_some_and(|set| {
            set.is_closed() && set.how == RefLookup::Qualified && !set.is_empty()
        })
    {
        return false;
    }
    let mut current = id;
    loop {
        match refs.get(current).qualifier.link() {
            QualLink::None | QualLink::Global => return true,
            QualLink::Entry(q) if q.index() < current.index() => {
                let qualifier = refs.get(q);
                if qualifier.role != RefRole::Nns
                    || qualifier.flags & (REF_DEPENDENT | unknown) != 0
                    || qualifier.extra_flags & REF_WOULD_BE_DEPENDENT != 0
                    || refs.template_args(q).is_some()
                    || !qualifier.entity.is_some_and(|d| {
                        matches!(
                            ast.decls.get(d).kind(),
                            DeclKind::Namespace | DeclKind::NamespaceAlias
                        )
                    })
                {
                    return false;
                }
                current = q;
            }
            QualLink::Specifier | QualLink::Entry(_) => return false,
        }
    }
}

fn check_row_spelling(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    target: NsRef,
    rooted: bool,
    declarative: bool,
    proposed: Option<&[Symbol]>,
) -> Result<Vec<Symbol>, RequalReason> {
    if id.index() >= session.ast.written_refs.len() {
        return Err(RequalReason::NoNameToken);
    }
    if declarative {
        let terminal = session.written_terminal(id);
        let row = session.ast.written_refs.get(terminal);
        if id == terminal
            && row.entity.is_some_and(|d| {
                let ast = session.ast;
                ast.decls.get(ast.strip_shadow(d)).name().kind() == DeclNameKind::Conversion
            })
            && (!session.opening_split && session.cf.is_empty()
                || !written_builtin_conversion_type(session, row)?)
        {
            return check_namespace_spelling(session, id, replaced, target, rooted, true, proposed);
        }
        if let Some(class) = member_declarator_class(session, terminal, row)?
            && id.index() >= class.index()
        {
            if written_definition_kind(session, terminal, row).is_some_and(is_tag_definition_kind) {
                let unchanged =
                    replaced == 0 && proposed.is_none() && target == NsRef::Real(session.ast.tu);
                if rooted
                    || (unchanged
                        && written_name(session, class, session.ast.written_refs.get(class))?
                            .rooted)
                {
                    return Err(RequalReason::GccPortability);
                }
            }
            let member = (!session.cf.is_empty()
                && matches!(row.role, RefRole::Redecl | RefRole::SpecTarget))
            .then(|| session.ast.written_refs.declared(terminal))
            .flatten()
            .filter(|&d| is_member_declarator_kind(session.ast.decls.get(d).kind()));
            let path = check_namespace_spelling_impl(
                session,
                class,
                replaced,
                target,
                rooted,
                NamespaceSpelling::Member { member, boundary: true },
                proposed,
            )?;
            check_split_moving_ool_body(session, terminal, row)?;
            return Ok(path);
        }
    }
    check_namespace_spelling(session, id, replaced, target, rooted, declarative, proposed)
}

fn check_namespace_spelling(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    target: NsRef,
    rooted: bool,
    declarative: bool,
    proposed: Option<&[Symbol]>,
) -> Result<Vec<Symbol>, RequalReason> {
    if declarative
        && replaced == 0
        && !rooted
        && proposed.is_none()
        && target == NsRef::Real(session.ast.tu)
        && namespace_declarator::try_unchanged_c_language_linkage(session, id, replaced, target)?
            .is_some()
    {
        return Ok(Vec::new());
    }
    check_namespace_spelling_impl(
        session,
        id,
        replaced,
        target,
        rooted,
        NamespaceSpelling::Ordinary { declarative },
        proposed,
    )
}

#[derive(Clone, Copy)]
enum NamespaceSpelling {
    Ordinary {
        declarative: bool,
    },
    /// A surrounding syntax edit can supply its own root token boundary.
    Member {
        member: Option<DeclId>,
        boundary: bool,
    },
    /// An explicit form keeps the requested rootedness. A parenthesized
    /// declarator or synthesized `auto` supplies its own root boundary.
    ShapedNamespace {
        boundary: bool,
    },
}

#[allow(
    clippy::too_many_lines,
    reason = "one spelling check; argument-dependent calls share its scope walk"
)]
fn check_namespace_spelling_impl(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    target: NsRef,
    rooted: bool,
    spelling: NamespaceSpelling,
    proposed: Option<&[Symbol]>,
) -> Result<Vec<Symbol>, RequalReason> {
    use RequalReason as R;
    let (declarative, member, check_boundary, keep_root) = match spelling {
        NamespaceSpelling::Ordinary { declarative } => (declarative, None, true, true),
        NamespaceSpelling::Member { member, boundary } => (true, member, boundary, true),
        NamespaceSpelling::ShapedNamespace { boundary } => (true, None, boundary, false),
    };
    let refs = &session.ast.written_refs;
    let row = refs.slice(id.index()..id.index() + 1).first().ok_or(R::NoNameToken)?;
    let original = written_name(session, id, row)?;
    check_in_expansion(
        session,
        &original,
        row.range.hi,
        row.enclosing,
        replaced,
        target,
        rooted,
        proposed,
    )?;
    if matches!(session.ast.names.view(original.name), DeclNameView::Conversion(_)) {
        if !declarative {
            return Err(R::DeclarativeRow);
        }
        return check_conversion_spelling(
            session, row, &original, replaced, target, rooted, proposed,
        );
    }
    // Compare candidates when the written call ran argument-dependent lookup.
    let found_kind = lookup_kind(session.ast, id, row, declarative);
    let adl_call = matches!(found_kind, Err(R::HiddenEntity))
        && adl_call::is_adl_call(session, row, &original);
    let (mut kind, needs_ownership) =
        if adl_call { (LookupKind::Ordinary, false) } else { found_kind? };
    check_namespace_token(session.ast, &original, declarative)?;
    let nns_namespace = row.role == RefRole::Nns
        && row.entity.is_some_and(|e| {
            matches!(
                session.ast.decls.get(session.ast.strip_shadow(e)).kind(),
                DeclKind::Namespace | DeclKind::NamespaceAlias
            )
        });
    let whole_nns =
        declarative && nns_namespace && usize::from(replaced) == original.qualifier.len() + 1;
    let suffix = if whole_nns {
        &[][..]
    } else {
        original.qualifier.get(usize::from(replaced)..).ok_or(R::UnsupportedForm)?
    };
    let lookup = session.edited_lookup()?;
    if row.role == RefRole::Type
        && (lookup.is_elaborated_at(row.range.lo).map_err(|_| R::NoEvidence)?
            || is_elaborated_tag_use(session, row, &original))
    {
        kind = LookupKind::Elaborated;
    }
    let path = spelling_path(lookup, target, proposed)?;
    if whole_nns && path.is_empty() {
        return Err(R::UnsupportedForm);
    }
    let unchanged = replaced == 0 && path.is_empty() && !rooted && (keep_root || !original.rooted);
    let rooted = rooted || (unchanged && original.rooted);
    let adl_as_written = adl_call && !rooted && path.is_empty();
    let definition =
        if rooted || needs_ownership { written_definition_kind(session, id, row) } else { None };
    if rooted && definition.is_some_and(is_tag_definition_kind) {
        return Err(R::GccPortability);
    }
    if !unchanged && let Some(reason) = tag_hazard(lookup, row.range.lo)? {
        return Err(reason);
    }
    let (qualifier, name): (Vec<_>, DeclName) = if whole_nns {
        let (&last, prefix) = path.split_last().ok_or(R::UnsupportedForm)?;
        (prefix.to_vec(), DeclName::ident(last))
    } else {
        (path.iter().chain(suffix).copied().collect(), original.name)
    };
    if whole_nns && original.in_macro {
        let orig_leader = (!original.rooted).then(|| original.qualifier.first().copied()).flatten();
        let new_leader = (!rooted).then(|| qualifier.first().copied()).flatten();
        landing::check_expansion_order(
            session,
            Span::new(original.written, row.range.hi),
            row.enclosing,
            &qualifier,
            &[orig_leader, new_leader],
            name,
        )?;
    }
    if !rooted && qualifier.is_empty() && closed_qualified_call(session.ast, id, row) {
        // Unqualified, the callee becomes a dependent name: lookup at each
        // instantiation adds argument-dependent candidates
        // ([temp.dep.candidate], [basic.lookup.argdep]/1).
        return Err(R::DependentName);
    }
    let site_qualifier = if whole_nns { path.as_slice() } else { qualifier.as_slice() };
    let forward_class = namespace_forward_class_head(session.ast, id, row);
    let declared_head = matches!(row.role, RefRole::SpecTarget | RefRole::Redecl)
        .then(|| refs.declared(id))
        .flatten()
        .or(forward_class.map(|(decl, _)| decl));
    let scopes = check_edit_site_with_boundary(
        session,
        declared_head,
        row,
        &original,
        site_qualifier,
        &path,
        rooted,
        check_boundary,
    )?;
    if let Some((_, entity)) = forward_class {
        // A standalone declaration's target scope is its own namespace
        // ([dcl.type.elab]/1, [class.name]). An import can make the old
        // class visible without making this declaration a redeclaration.
        // Type lookup includes primary class templates in the ownership check.
        for view in [session.original_lookup()?, lookup] {
            for enclosing in scopes.iter() {
                if !view
                    .owns_at(
                        original.start,
                        enclosing,
                        None,
                        entity,
                        LookupKind::Type,
                        DeclarativeSpelling::Ordinary,
                    )
                    .map_err(lookup_refusal)?
                {
                    return Err(R::QualifierUnstable);
                }
            }
        }
        lookup.check_added_conflicts().map_err(lookup_refusal)?;
        return Ok(path);
    }
    if adl_as_written {
        if !scopes.is_only(row.enclosing.unwrap_or(session.ast.tu)) {
            return Err(R::HiddenEntity);
        }
        adl_call::check_unqualified_call(session, (id, row), &original, scopes.first)?;
        lookup.check_added_conflicts().map_err(lookup_refusal)?;
        return Ok(path);
    }
    let original_lookup = session.original_lookup()?;
    let expected = if adl_call {
        OriginalFound {
            candidates: adl_call::selection_keys(session, original_lookup, id)?,
            selected: None,
        }
    } else {
        original_found_set_with_selection(session, id, row, &original, (scopes.first, kind))?
    };
    if expected.candidates.is_empty() {
        return Err(R::QualifierUnstable);
    }
    // An unqualified `friend struct S;` searches only the enclosing namespace
    // (ignoring using-directives and outer namespaces, [basic.lookup.elab]/2),
    // declaring a new tag there if none is directly owned.
    let unqualified_friend_tag = row.role == RefRole::Elaborated
        && !rooted
        && qualifier.is_empty()
        && session.ast.written_refs.declared(id).is_some_and(|d| {
            session.ast.decls.get(d).kind() == DeclKind::Friend
                && row.entity.is_some_and(|e| {
                    matches!(
                        session.ast.decls.get(session.ast.strip_shadow(e)).kind(),
                        DeclKind::CXXRecord | DeclKind::Enum
                    )
                })
        });
    let ownership = if needs_ownership || unqualified_friend_tag {
        let entity = row.entity.ok_or(R::DeclaratorId)?;
        Some((entity, declarative_spelling(session.ast, id, row, unchanged, rooted, &qualifier)))
    } else {
        None
    };
    let recorded_scope = scopes.is_only(row.enclosing.unwrap_or(session.ast.tu));
    for (i, enclosing) in scopes.iter().enumerate() {
        if !recorded_scope && (i == 0 || !original.rooted) {
            if adl_call {
                return Err(R::HiddenEntity);
            }
            check_original_namespace_found(
                session.ast,
                original_lookup,
                &original,
                enclosing,
                kind,
                &expected.candidates,
            )?;
        }
        if i != 0 && rooted {
            continue;
        }
        let after = lookup_edited_namespace(
            (session.ast, lookup),
            (original.start, enclosing),
            &qualifier,
            rooted,
            (name, kind),
            member,
            (&path, suffix.is_empty(), whole_nns, target),
            !original.qualifier.is_empty() && !qualifier.is_empty() && !rooted,
        )
        .map_err(|reason| member_lookup_refusal(session.ast, member, reason))?;
        default_args::check_default_argument_scope(session, (id, row), name, &after)?;
        if adl_call {
            adl_call::check_qualified_candidates(
                session,
                lookup,
                (id, original.start, enclosing, name),
                &after,
                &expected.candidates,
            )?;
            continue;
        }
        check_after_lookup_and_ownership(
            session.ast,
            lookup,
            session.opening_split,
            (id, row, kind, member, definition),
            (original.start, enclosing, &qualifier),
            &after,
            &expected,
            ownership,
        )?;
        if refs.is_reflect_operand(id) {
            check_reflect_operand(
                session.ast,
                lookup,
                row,
                (original.start, enclosing),
                (&qualifier, rooted, name),
                !original.qualifier.is_empty() && !qualifier.is_empty() && !rooted,
                &after,
            )?;
        }
    }
    lookup.check_added_conflicts().map_err(lookup_refusal)?;
    namespace_declarator::check_declarator_own_signature(session, lookup, member, id, row)?;
    check_split_moving_ool_body(session, id, row)?;
    Ok(path)
}

/// In a split session (`opening_split`), when an out-of-line qualified
/// declarator moves from its written namespace to a renamed projected owner
/// (`NsRef::New(_)`), C++ `[basic.lookup.unqual]` looks up every unqualified
/// name after its declarator-id (parameters, default arguments, trailing
/// return, exception/requires clauses, initializers, member-initializers,
/// body, and nested local/class scopes) starting from that projected owner.
///
/// Certify the declarator only when every such unqualified (or unrooted
/// relative-qualified leader) reference resolves identically as-written from
/// the projected owner; otherwise — or if extent/coverage evidence is missing
/// or any interior reference is unanswerable — refuse so a moving declarator
/// never silently rebinds an interior name (WP-5205).
pub(super) fn check_split_moving_ool_body(
    session: &RequalSession<'_, '_>,
    terminal: WrittenRefId,
    row: &WrittenRef,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if !session.opening_split
        || !matches!(row.role, RefRole::Redecl | RefRole::SpecTarget | RefRole::Elaborated)
        || row.qualifier.link() == QualLink::None
    {
        return Ok(());
    }
    let ast = session.ast;
    let sm = session.sm;
    let Some(declared) = ast.written_refs.declared(terminal) else {
        return Ok(());
    };
    let scope_decl = if ast.decls.get(declared).kind() == DeclKind::Friend {
        match ast.decls.friend_target(declared) {
            FriendTarget::Decl(target) => target,
            FriendTarget::Type { .. } => return Ok(()),
        }
    } else if row.role == RefRole::Elaborated {
        return Ok(());
    } else {
        declared
    };
    let Some(extent) = split_ool_decl_extent(ast, sm, declared, row) else {
        return Err(R::NoEvidence);
    };
    if !extent.qual.is_valid() {
        return Ok(());
    }
    if !extent.full.is_valid() || !extent.name.is_valid() {
        return Err(R::NoEvidence);
    }
    let name_hi = sm.expansion_loc(extent.name.hi);
    if !name_hi.is_file() {
        return Err(R::NoEvidence);
    }
    let lookup = session.edited_lookup()?;
    let projected = lookup.edit_namespace(name_hi, scope_decl).map_err(lookup_refusal)?;
    if !matches!(projected, NsRef::New(_)) {
        return Ok(());
    }
    if session.checking_ool_body.replace(true) {
        return Ok(());
    }
    let result = verify_split_ool_body_rows(session, (terminal, row, declared), extent, name_hi);
    session.checking_ool_body.set(false);
    result
}

fn split_ool_decl_extent(
    ast: &Ast,
    sm: &SourceManager,
    declared: DeclId,
    row: &WrittenRef,
) -> Option<kiln_ast::decl_extents::DeclExtent> {
    let find = |d: DeclId| {
        ast.decl_extents
            .rows_of(d)
            .find(|e| e.name.lo == row.range.lo)
            .or_else(|| {
                ast.decl_extents.rows_of(d).find(|e| position::contains(sm, e.name, row.range.lo))
            })
            .copied()
    };
    let with_template = |d: DeclId| {
        find(d)
            .or_else(|| ast.described_template(d).and_then(find))
            .or_else(|| ast.template_info(d).and_then(|t| t.pattern).and_then(find))
    };
    with_template(declared).or_else(|| {
        (ast.decls.get(declared).kind() == DeclKind::Friend)
            .then(|| match ast.decls.friend_target(declared) {
                FriendTarget::Decl(target) => with_template(target),
                FriendTarget::Type { .. } => None,
            })
            .flatten()
    })
}

fn verify_split_ool_body_rows(
    session: &RequalSession<'_, '_>,
    (terminal, row, declared): (WrittenRefId, &WrittenRef, DeclId),
    extent: kiln_ast::decl_extents::DeclExtent,
    name_hi: Loc,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let sm = session.sm;
    let refs = &ast.written_refs;
    let Some(rows) = session.rows_covering(declared, extent.full) else {
        return Err(R::NoEvidence);
    };
    let decl_name_lo = sm.expansion_loc(row.range.lo);
    let tu = NsRef::Real(ast.tu);
    for (exp_lo, row_id) in rows {
        if row_id == terminal
            || exp_lo == decl_name_lo
            || is_before_in_tu(sm, exp_lo, name_hi)
            || refs.declared(row_id) == Some(declared)
        {
            continue;
        }
        let interior = refs.get(row_id);
        if interior.qualifier.link() != QualLink::None
            || matches!(interior.role, RefRole::Member | RefRole::Designator | RefRole::Label)
            || interior.how == RefLookup::Builtin
            || interior.flags & REF_BUILTIN != 0
            || is_local_or_class_scoped_ref(ast, interior)
        {
            continue;
        }
        match respell_admissible(session, row_id, 0, tu, false) {
            Ok(_) => {}
            Err(R::DependentName) if dependent_body_row_unchanged(session, row_id) => {}
            Err(_) => return Err(R::QualifierUnstable),
        }
    }
    Ok(())
}

/// A dependent unqualified call or dependent operator expression in a moving
/// out-of-line body binds by unqualified lookup in the template definition
/// context plus argument-dependent lookup at each instantiation
/// (`[temp.dep.candidate]/1`, `[temp.res.general]/1`). The as-written query
/// cannot certify it (`DependentName`). It keeps its meaning when the
/// dependent-site check, whose definition lookup starts from the projected
/// owner, loses and gains no candidate under every template-id parse mode
/// (WP-5426). Anything else, including missing keys, refuses.
fn dependent_body_row_unchanged(session: &RequalSession<'_, '_>, row_id: WrittenRefId) -> bool {
    [TemplateIdObserver::CXX17, TemplateIdObserver::CXX20].into_iter().all(|observer| {
        dependent_site_admissible(session, row_id, observer).is_ok_and(|lost| lost.is_empty())
    })
}

fn is_local_or_class_scoped_ref(ast: &Ast, row: &WrittenRef) -> bool {
    if row.flags & (REF_UNRESOLVED | REF_INEXACT) != 0 {
        return false;
    }
    if matches!(row.how, RefLookup::Member | RefLookup::Injected) {
        return true;
    }
    let Some(raw_entity) = row.entity else {
        return false;
    };
    let entity = ast.strip_shadow(raw_entity);
    let kind = ast.decls.get(entity).kind();
    if matches!(
        kind,
        DeclKind::TemplateTypeParm | DeclKind::NonTypeTemplateParm | DeclKind::TemplateTemplateParm
    ) || is_local_var_or_param(ast, entity)
    {
        return true;
    }
    if ast.is_block_scope_extern(entity) {
        return false;
    }
    let mut ctx = ast.decls.get(entity).ctx();
    for _ in 0..64 {
        let Some(c) = ctx else { break };
        if ast.decls.record(c).is_some() {
            if !ast.is_anonymous_record(c) {
                return true;
            }
            ctx = ast.decls.get(c).ctx();
            continue;
        }
        let c_kind = ast.decls.get(c).kind();
        if c_kind.is_function()
            || matches!(c_kind, DeclKind::RequiresExprBody | DeclKind::ConstevalBlock)
        {
            return true;
        }
        if matches!(c_kind, DeclKind::Namespace | DeclKind::TranslationUnit) {
            return false;
        }
        ctx = ast.decls.get(c).ctx();
    }
    false
}

/// KM-3: the lookup of a name received from a macro expansion runs at the
/// outermost invocation, where what the same expansion wrote before the
/// name is not visible ([`landing::check_expansion_order`]).
#[expect(clippy::too_many_arguments, reason = "forwards written-name span and query parameters")]
fn check_in_expansion(
    session: &RequalSession<'_, '_>,
    original: &WrittenName,
    written_hi: Loc,
    enclosing: Option<DeclId>,
    replaced: u8,
    target: NsRef,
    rooted: bool,
    proposed: Option<&[Symbol]>,
) -> Result<(), RequalReason> {
    if !original.in_macro {
        return Ok(());
    }
    let added = match proposed {
        Some(written) => written.to_vec(),
        None => session.edited_lookup()?.path(target).ok().flatten().unwrap_or_default(),
    };
    let suffix = original.qualifier.get(usize::from(replaced)..).unwrap_or_default();
    let components: Vec<_> = original.qualifier.iter().chain(&added).copied().collect();
    let orig_leader = (!original.rooted).then(|| original.qualifier.first().copied()).flatten();
    let new_leader = (!rooted).then(|| added.first().or_else(|| suffix.first()).copied()).flatten();
    landing::check_expansion_order(
        session,
        Span::new(original.written, written_hi),
        enclosing,
        &components,
        &[orig_leader, new_leader],
        original.name,
    )
}

/// The operand of `^^` has the entry of the name without it, but its
/// lookup is that of [expr.reflect] (spec/ast.md §18.4.1, WP-5560):
///
/// - a using-declaration is not reflected (/5). A real one is another
///   declaration to every row; a synthetic one is not admitted in a unit
///   with reflection (`ForwarderUnproved::Observer`);
/// - lookup of a namespace operand is not restricted to namespaces, classes
///   and enumerations as that of a qualifier is: a function or variable of
///   that name is found first (`namespace q { namespace n { } int n(); }`:
///   `^^q::n` is the function, `q::n::x` names the namespace);
/// - a namespace alias is another reflection than its namespace.
fn check_reflect_operand(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    row: &WrittenRef,
    (at, enclosing): (Loc, DeclId),
    (qualifier, rooted, name): (&[Symbol], bool, DeclName),
    allow_block_directives: bool,
    after: &PositionedLookup,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if row.role != RefRole::Nns {
        return Ok(());
    }
    let entity = row.entity.ok_or(R::NoEvidence)?;
    let is_alias = |d: DeclId| ast.decls.get(d).kind() == DeclKind::NamespaceAlias;
    let kind = LookupKind::Ordinary;
    let ordinary = if allow_block_directives {
        lookup.lookup_with_block_directives(at, enclosing, qualifier, false, name, kind)
    } else {
        lookup.lookup(at, enclosing, qualifier, rooted, name, kind)
    }
    .map_err(lookup_refusal)?
    .ok_or(R::QualifierUnstable)?;
    for positioned in [after, &ordinary] {
        let same_kind = match &positioned.found {
            NsLookupResult::Ambiguous(_) => false,
            NsLookupResult::NotFound => !positioned.new_namespaces.is_empty() && !is_alias(entity),
            NsLookupResult::Found(entries) => entries.iter().all(|e| {
                if is_alias(entity) {
                    ast.first(e.found) == ast.first(entity)
                } else {
                    ast.decls.get(e.found).kind() == DeclKind::Namespace
                }
            }),
        };
        if !same_kind {
            return Err(R::QualifierUnstable);
        }
    }
    Ok(())
}

/// Checks that `after` matches `expected` (or satisfies
/// `selected ⊆ after ⊆ expected` for a direct non-UDL call callee,
/// WP-5199 / WP-5202, or drops only distinct sibling namespace-scope functions
/// for a declarative function reference in a split session, WP-5205, or differs
/// for a namespace function declarator only by added functions/templates that
/// cannot match, WP-4726), then checks declarative ownership when required.
#[expect(clippy::too_many_arguments, reason = "exact post-edit lookup and ownership check")]
fn check_after_lookup_and_ownership(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    opening_split: bool,
    (id, row, kind, member, definition): (
        WrittenRefId,
        &WrittenRef,
        LookupKind,
        Option<DeclId>,
        Option<DeclKind>,
    ),
    (start, enclosing, qualifier): (Loc, DeclId, &[Symbol]),
    after: &PositionedLookup,
    expected: &OriginalFound,
    ownership: Option<(DeclId, DeclarativeSpelling)>,
) -> Result<(), RequalReason> {
    check_after_found_set(
        ast,
        lookup,
        (kind, member, ownership.is_some(), opening_split),
        (id, row),
        after,
        expected,
    )?;
    if let Some((entity, spelling)) = ownership {
        check_declarative_ownership(
            ast,
            lookup,
            (start, enclosing),
            (after.namespace, qualifier),
            entity,
            kind,
            (spelling, definition, row.qualifier.link()),
        )?;
    }
    Ok(())
}

/// Checks that `after` matches `expected`, or satisfies
/// `selected ⊆ after ⊆ expected` when the reference is the direct callee
/// (postfix-expression) of a non-UDL `CallExpr` (`[over.match.best]`,
/// WP-5199 / WP-5202), or in a split session (`opening_split`) for a
/// namespace-scope function or function-template declarative reference
/// (`RefRole::Redecl`, `RefRole::SpecTarget`, or qualified `friend` function
/// `RefRole::Elaborated`) retains the declarator's own directly-found target
/// entity while dropping only distinct sibling namespace-scope
/// functions/function templates and gaining no new candidates (WP-5205), or in
/// a non-split counterfactual differs for a namespace function declarator
/// (`RefRole::Redecl`) only by directly-added functions (or function templates,
/// for a non-template declarator) that cannot match the declarator (WP-4726).
/// Non-callee uses of an overload set (arguments, initializers, `&f`, template
/// arguments) always require `after == expected` because dropping an overload
/// can change template argument deduction (`[temp.deduct.call]/6`).
fn check_after_found_set(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    (kind, member, needs_ownership, opening_split): (LookupKind, Option<DeclId>, bool, bool),
    (id, row): (WrittenRefId, &WrittenRef),
    after: &PositionedLookup,
    expected: &OriginalFound,
) -> Result<(), RequalReason> {
    let candidates = expected.candidates.as_slice();
    let after_set = positioned_found_set(ast, lookup, kind, after)
        .and_then(|keys| forwarded_found_set(keys, row.role, needs_ownership));
    if let Some(after_set) = after_set.as_deref()
        && found_set_matches(lookup, kind, after_set, candidates)
    {
        return Ok(());
    }
    if let (Some(after_set), Some(selected)) = (after_set.as_deref(), expected.selected.as_deref())
    {
        let keeps_selected = selected.iter().all(|key| after_set.contains(key));
        let no_new_candidates = after_set.iter().all(|key| candidates.contains(key));
        if keeps_selected && no_new_candidates {
            return Ok(());
        }
        if !(needs_ownership
            && member.is_none()
            && kind == LookupKind::Ordinary
            && row.role == RefRole::Redecl
            && keeps_selected)
        {
            return Err(RequalReason::QualifierUnstable);
        }
    }
    if !needs_ownership
        || member.is_some()
        || kind != LookupKind::Ordinary
        || !after.new_namespaces.is_empty()
    {
        return Err(RequalReason::QualifierUnstable);
    }
    let Some(after_set) = after_set else {
        return Err(RequalReason::QualifierUnstable);
    };
    let Some(declared) = ast.written_refs.declared(id) else {
        return Err(RequalReason::QualifierUnstable);
    };
    if opening_split {
        let Some(target_entity) = declarative_function_target(ast, row, declared) else {
            return Err(RequalReason::QualifierUnstable);
        };
        let target_key = FoundKey::Decl(target_entity, target_entity);
        if !candidates.contains(&target_key) || !after_set.contains(&target_key) {
            return Err(RequalReason::QualifierUnstable);
        }
        let dropped_only_other_functions = candidates.iter().all(|key| {
            after_set.contains(key)
                || key
                    .entity_decl()
                    .is_some_and(|decl| decl != target_entity && is_namespace_function(ast, decl))
        });
        let no_new_candidates = after_set.iter().all(|key| candidates.contains(key));
        return (dropped_only_other_functions && no_new_candidates)
            .then_some(())
            .ok_or(RequalReason::QualifierUnstable);
    }
    let required = expected.selected.as_deref().unwrap_or(candidates);
    if row.role != RefRole::Redecl || !required.iter().all(|item| after_set.contains(item)) {
        return Err(RequalReason::QualifierUnstable);
    }
    let NsLookupResult::Found(entries) = &after.found else {
        return Err(RequalReason::QualifierUnstable);
    };
    let ok =
        entries.iter().filter(|e| !after.forwarded.iter().any(|f| f.decl == e.decl)).all(|e| {
            found_key(ast, lookup, kind, e.decl, e.found).is_some_and(|key| {
                candidates.contains(&key)
                    || lookup.added_cannot_match_fn_declarator(
                        e.decl,
                        e.found,
                        after.namespace,
                        declared,
                    )
            })
        });
    ok.then_some(()).ok_or(RequalReason::QualifierUnstable)
}

fn is_namespace_function(ast: &Ast, decl: DeclId) -> bool {
    matches!(ast.decls.get(decl).kind(), DeclKind::Function | DeclKind::FunctionTemplate)
        && in_place::namespace_parent(ast, decl, false).is_some()
}

fn canonical_function_target(ast: &Ast, decl: DeclId) -> DeclId {
    let decl = ast.strip_shadow(decl);
    let decl = ast.described_template(decl).unwrap_or(decl);
    let decl = ast.first(decl);
    let decl = ast.described_template(decl).unwrap_or(decl);
    let decl = ast.spec_info(decl).map_or(decl, |(_, info)| info.template);
    ast.first(decl)
}

fn canonical_shadow_target(ast: &Ast, decl: DeclId) -> DeclId {
    let decl = ast.strip_shadow(decl);
    let decl = ast.indirect_field_leaf(decl).unwrap_or(decl);
    let decl = ast.described_template(decl).unwrap_or(decl);
    let decl = ast.first(decl);
    let decl = ast.described_template(decl).unwrap_or(decl);
    let decl = ast
        .spec_info(decl)
        .map(|(_, info)| info.template)
        .or_else(|| ast.partial_spec_info(decl).map(|(_, info)| info.template))
        .unwrap_or(decl);
    ast.first(decl)
}

/// Returns the canonical function or primary function-template entity for a
/// namespace-scope declarative reference (`RefRole::Redecl`,
/// `RefRole::SpecTarget`, or qualified `friend` function `RefRole::Elaborated`)
/// whose declaration matching selects that single entity
/// (`[dcl.meaning.general]/2`, `[namespace.memdef]/2`, `[temp.expl.spec]`,
/// `[class.friend]`; WP-5205).
///
/// In a split session, removing a distinct sibling overload from the lookup
/// set cannot alter declaration matching when the target entity remains
/// directly found and no new candidate is gained.
fn declarative_function_target(ast: &Ast, row: &WrittenRef, declared: DeclId) -> Option<DeclId> {
    let row_entity = row.entity?;
    match row.role {
        RefRole::Redecl => {
            let decl = ast.decls.get(declared);
            if decl.kind() == DeclKind::Friend
                || decl.misc().friend() != FriendKind::None
                || ast.spec_info(declared).is_some()
            {
                return None;
            }
            let target = ast.first(ast.described_template(declared).unwrap_or(declared));
            let row_target = canonical_function_target(ast, row_entity);
            (row_target == target && is_namespace_function(ast, target)).then_some(target)
        }
        RefRole::SpecTarget => {
            let decl_template = ast
                .spec_info(declared)
                .or_else(|| ast.spec_info(ast.first(declared)))
                .map(|(_, info)| ast.first(info.template))?;
            let row_target = canonical_function_target(ast, row_entity);
            (row_target == decl_template
                && ast.decls.get(decl_template).kind() == DeclKind::FunctionTemplate
                && in_place::namespace_parent(ast, decl_template, false).is_some())
            .then_some(decl_template)
        }
        RefRole::Elaborated => {
            if ast.decls.get(declared).kind() != DeclKind::Friend {
                return None;
            }
            let FriendTarget::Decl(friend_target) = ast.decls.friend_target(declared) else {
                return None;
            };
            let target = canonical_function_target(ast, friend_target);
            let row_target = canonical_function_target(ast, row_entity);
            (row_target == target && is_namespace_function(ast, target)).then_some(target)
        }
        _ => None,
    }
}

fn member_lookup_refusal(ast: &Ast, member: Option<DeclId>, reason: RequalReason) -> RequalReason {
    if reason == RequalReason::NoEvidence
        && member
            .and_then(|d| ast.member_spec_info(d))
            .is_some_and(|(_, info)| info.kind == SpecKind::ExplicitSpecialization)
    {
        RequalReason::MemberSpecialization
    } else {
        reason
    }
}

fn check_namespace_token(
    ast: &Ast,
    written: &WrittenName,
    declarative: bool,
) -> Result<(), RequalReason> {
    if macro_state(ast, written.terminal, written.start)?.is_none() {
        return Err(RequalReason::NoEvidence);
    }
    if !declarative && (written.rooted || !written.qualifier.is_empty()) {
        return Err(RequalReason::NotLeader);
    }
    Ok(())
}

fn lookup_written_original(
    lookup: &NamespaceLookupAt<'_, '_>,
    original: &WrittenName,
    enclosing: DeclId,
    kind: LookupKind,
) -> Result<Option<PositionedLookup>, NsViewError> {
    if !original.qualifier.is_empty() && !original.rooted {
        lookup.lookup_with_block_directives(
            original.start,
            enclosing,
            &original.qualifier,
            false,
            original.name,
            kind,
        )
    } else {
        lookup.lookup(
            original.start,
            enclosing,
            &original.qualifier,
            original.rooted,
            original.name,
            kind,
        )
    }
}

fn check_original_namespace_found(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    original: &WrittenName,
    enclosing: DeclId,
    kind: LookupKind,
    expected: &[FoundKey],
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let before = lookup_written_original(lookup, original, enclosing, kind)
        .map_err(|_| R::NoEvidence)?
        .ok_or(R::QualifierUnstable)?;
    if positioned_found_set(ast, lookup, kind, &before).as_deref() != Some(expected) {
        return Err(R::QualifierUnstable);
    }
    Ok(())
}

#[expect(clippy::too_many_arguments, reason = "exact post-edit lookup helper")]
fn lookup_edited_namespace(
    (ast, lookup): (&Ast, &NamespaceLookupAt<'_, '_>),
    (at, enclosing): (Loc, DeclId),
    qualifier: &[Symbol],
    rooted: bool,
    (name, kind): (DeclName, LookupKind),
    member: Option<DeclId>,
    (path, no_suffix, whole_nns, target): (&[Symbol], bool, bool, NsRef),
    allow_block_directives: bool,
) -> Result<PositionedLookup, RequalReason> {
    let after = match member {
        Some(member) => {
            lookup.lookup_member_declarator(member, at, enclosing, qualifier, rooted, name)
        }
        None if allow_block_directives => {
            lookup.lookup_with_block_directives(at, enclosing, qualifier, false, name, kind)
        }
        None => lookup.lookup(at, enclosing, qualifier, rooted, name, kind),
    }
    .map_err(lookup_refusal)?
    .ok_or(RequalReason::QualifierUnstable)?;
    if whole_nns {
        let expected = lookup.namespace(target).map_err(|_| RequalReason::NoEvidence)?;
        let after_set = positioned_found_set(ast, lookup, kind, &after)
            .ok_or(RequalReason::QualifierUnstable)?;
        if after_set.as_slice() != [FoundKey::Namespace(expected)] {
            return Err(RequalReason::QualifierUnstable);
        }
    } else {
        check_target_namespace(
            lookup,
            (at, enclosing),
            path,
            no_suffix,
            target,
            rooted,
            after.namespace,
        )?;
    }
    Ok(after)
}

/// A member declarator keeps its class qualifier and every later component.
/// Certify the changed namespace prefix at the first class component.
fn member_declarator_class(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    row: &WrittenRef,
) -> Result<Option<WrittenRefId>, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let refs = &ast.written_refs;
    let Some(declared) = refs.declared(id) else { return Ok(None) };
    let (member, friend) = match row.role {
        RefRole::Redecl | RefRole::SpecTarget => (declared, false),
        RefRole::Elaborated if ast.decls.get(declared).kind() == DeclKind::Friend => {
            let FriendTarget::Decl(target) = ast.decls.friend_target(declared) else {
                return Ok(None);
            };
            if !is_function_name(ast.decls.get(target).kind()) {
                return Ok(None);
            }
            (target, true)
        }
        _ => return Ok(None),
    };
    if ast.decls.get(member).ctx().is_none_or(|d| ast.decls.record(d).is_none()) {
        return Ok(None);
    }
    let QualLink::Entry(mut class) = row.qualifier.link() else { return Ok(None) };
    if row.entity.is_none() || row.flags & (REF_UNRESOLVED | REF_INEXACT) != 0 {
        return Err(R::NoEvidence);
    }
    if row.flags & REF_DEPENDENT != 0 || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0 {
        return Err(R::DependentName);
    }
    while let QualLink::Entry(parent) = refs.get(class).qualifier.link() {
        let entity = refs.get(parent).entity.ok_or(R::NoEvidence)?;
        if matches!(ast.decls.get(entity).kind(), DeclKind::Namespace | DeclKind::NamespaceAlias) {
            break;
        }
        if parent.index() >= class.index() {
            return Err(R::NoEvidence);
        }
        class = parent;
    }
    let at = refs.get(class).range.lo;
    if !at.is_file() && !session.landing.active() {
        return Err(
            written_macro(session, at).map_or(R::InsideMacroInvocation, R::QualifierIsMacro)
        );
    }
    if session.opening_split || !session.cf.is_empty() {
        let at = session.sm.expansion_loc(at);
        check_member_class_placement(session, (member, class), at, friend)?;
    }
    Ok(Some(class))
}

fn check_split_member_class_placement(
    session: &RequalSession<'_, '_>,
    lookup: &NamespaceLookupAt<'_, '_>,
    owner: DeclId,
    member_and_class: (DeclId, WrittenRefId),
    at: Loc,
    friend: bool,
) -> Result<NsRef, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    if friend {
        return Err(R::FriendMemberDeclarator);
    }
    let record = in_place::owning_class(session, owner, at, true)?;
    let mut any_carried = false;
    let mut any_retained = false;
    for d in ast.redecls_of(record.declaration) {
        if ast.decls.get(d).has(DeclFlags::INVALID) {
            continue;
        }
        let lex_ns = ast.enclosing_namespace_by_ctx(ast.decls.lexical_ctx(d).unwrap_or(ast.tu));
        if lex_ns != record.namespace {
            continue;
        }
        if lookup.in_renamed_opening(d).map_err(lookup_refusal)? {
            any_carried = true;
        } else {
            any_retained = true;
        }
    }
    if any_carried && any_retained {
        return Err(R::KeptClassRedeclaration);
    }
    let namespace = lookup
        .projected_owner(record.declaration)
        .map_err(lookup_refusal)?
        .ok_or(R::QualifierUnstable)?;
    // Split projection checks every written specialization against the
    // primary's projected owner. Separately prove that the untouched class
    // suffix still selects this particular specialization.
    if ast.spec_info(record.declaration).is_some()
        || ast.partial_spec_info(record.declaration).is_some()
    {
        member::check_specialized_owner(
            session,
            member_and_class,
            record.declaration,
            namespace != NsRef::Real(record.namespace),
        )?;
    }
    for &d in &record.definitions {
        let def_start = session.sm.expansion_loc(ast.decl_extent(d).ok_or(R::NoEvidence)?.full.lo);
        let def_lex = lexical_opening(session, def_start)?;
        let def_ns = lookup.edit_namespace(def_start, def_lex).map_err(lookup_refusal)?;
        if !lookup.namespace_encloses(def_ns, namespace).map_err(lookup_refusal)? {
            return Err(R::QualifierUnstable);
        }
    }
    let lexical = lexical_opening(session, at)?;
    let edited = lookup.edit_namespace(at, lexical).map_err(lookup_refusal)?;
    lookup
        .namespace_encloses(edited, namespace)
        .map_err(lookup_refusal)?
        .then_some(namespace)
        .ok_or(R::QualifierUnstable)
}

fn check_member_class_placement(
    session: &RequalSession<'_, '_>,
    member_and_class: (DeclId, WrittenRefId),
    at: Loc,
    friend: bool,
) -> Result<NsRef, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let owner = ast.decls.get(member_and_class.0).ctx().ok_or(R::DeclaratorId)?;
    let lookup = session.edited_lookup()?;
    if session.opening_split {
        return check_split_member_class_placement(
            session,
            lookup,
            owner,
            member_and_class,
            at,
            friend,
        );
    }
    let mut owner_ns = NsRef::Real(ast.enclosing_namespace_by_ctx(owner));
    let mut scope = Some(owner);
    while let Some(ctx) = scope.filter(|&d| ast.decls.record(d).is_some()) {
        let rec = ast.first(ctx);
        let template = ast
            .described_template(ctx)
            .or_else(|| ast.spec_info(ctx).map(|(_, info)| info.template))
            .or_else(|| ast.partial_spec_info(ctx).map(|(_, info)| info.template))
            .map(|t| ast.first(t));
        let matches = |d| {
            let d = ast.first(d);
            d == rec || Some(d) == template
        };
        if session.cf.add.iter().chain(session.cf.remove).any(|&(_, d)| matches(d)) {
            if friend {
                return Err(R::FriendMemberDeclarator);
            }
            let mut places = session.cf.add.iter().filter(|&&(_, d)| matches(d));
            let &(to, moved) = places.next().ok_or(R::NoEvidence)?;
            if !session.cf.remove.iter().any(|&(_, d)| matches(d)) {
                return Err(R::NoEvidence);
            }
            if ast.redecls_of(moved).any(|d| !session.cf.remove.iter().any(|&(_, r)| r == d)) {
                return Err(R::KeptClassRedeclaration);
            }
            let pattern = match ast.spec_info(ctx) {
                None => ctx,
                Some((_, s))
                    if matches!(s.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation)
                        && s.from_args.is_none() =>
                {
                    ast.template_info(s.template)
                        .and_then(|t| t.pattern)
                        .ok_or(R::MemberSpecialization)?
                }
                Some(_) => return Err(R::MemberSpecialization),
            };
            let definition = ast.definition(pattern).ok_or(R::NoEvidence)?;
            let extent = ast.decl_extent(definition).ok_or(R::NoEvidence)?;
            owner_ns = lookup.namespace(to).map_err(|_| R::NoEvidence)?;
            if places.any(|&(to, _)| lookup.namespace(to) != Ok(owner_ns)) {
                return Err(R::NoEvidence);
            }
            let pasted = lookup.edit_site(extent.full.lo, definition).map_err(|_| R::NoEvidence)?;
            if lookup.edit_namespace(extent.full.lo, definition).map_err(|_| R::NoEvidence)?
                != owner_ns
                || pasted != at && !is_before_in_tu(session.sm, pasted, at)
            {
                return Err(R::QualifierUnstable);
            }
        }
        scope = ast.decls.get(ctx).ctx();
    }
    if !friend {
        let lexical = lexical_opening(session, at)?;
        let edited = lookup.edit_namespace(at, lexical).map_err(|_| R::NoEvidence)?;
        if !lookup.namespace_encloses(edited, owner_ns).map_err(|_| R::NoEvidence)? {
            return Err(R::QualifierUnstable);
        }
    }
    Ok(owner_ns)
}

/// Finds an unqualified standalone class forward redeclaration and its
/// namespace member. The written row can be owned by the template pattern.
fn namespace_forward_class_head(
    ast: &Ast,
    id: WrittenRefId,
    row: &WrittenRef,
) -> Option<(DeclId, DeclId)> {
    if row.role != RefRole::Elaborated || row.qualifier.link() != QualLink::None {
        return None;
    }
    let decl = ast.written_refs.declared(id)?;
    let head = ast.decls.get(decl);
    if row.enclosing != Some(decl)
        || !matches!(head.kind(), DeclKind::CXXRecord | DeclKind::ClassTemplate)
        || head.loc() != row.range.lo
        || head.has(DeclFlags::INVALID)
    {
        return None;
    }
    let lexical = in_place::namespace_parent(ast, decl, true)?;
    if in_place::namespace_parent(ast, decl, false)? != ast.primary_context(lexical)
        || !ast.decl_extents.rows_of(decl).any(|extent| {
            extent.name.lo == row.range.lo
                && extent.end == DeclEnd::Semi
                && !extent.body.is_valid()
                && !extent.qual.is_valid()
        })
    {
        return None;
    }
    let canonical = |d| ast.first(ast.described_template(d).unwrap_or(d));
    let entity = canonical(row.entity?);
    (entity == canonical(decl)).then_some((decl, entity))
}

/// Proves that the edit site, preprocessing context and lookup scopes
/// provide enough evidence for the proposed spelling.
#[expect(clippy::too_many_arguments, reason = "all inputs belong to this exact spelling check")]
fn check_edit_site_with_boundary(
    session: &RequalSession<'_, '_>,
    declared_head: Option<DeclId>,
    row: &WrittenRef,
    original: &WrittenName,
    qualifier: &[Symbol],
    path: &[Symbol],
    rooted: bool,
    check_boundary: bool,
) -> Result<ScopeSet, RequalReason> {
    use RequalReason as R;
    let first = |parts: &[Symbol]| parts.first().copied().unwrap_or(original.terminal);
    let leaders = [
        (!original.rooted).then(|| first(&original.qualifier)),
        (!rooted).then(|| first(qualifier)),
    ];
    let scopes = scope_set(
        session,
        row,
        declared_head,
        original.written,
        original.rooted && rooted,
        &leaders,
    )?;
    // An opaque enum or standalone tag declaration (`enum E : int;`,
    // `struct S;`) records its name as an elaborated row owned by the tag
    // declaration itself; it cannot gain a nested-name-specifier
    // ([dcl.enum]/3, [dcl.type.elab]/1).
    let standalone_tag = row.role == RefRole::Elaborated
        && row.enclosing.is_some_and(|d| {
            let decl = session.ast.decls.get(d);
            matches!(decl.kind(), DeclKind::Enum | DeclKind::CXXRecord | DeclKind::ClassTemplate)
                && decl.loc() == row.range.lo
        });
    if (rooted || !qualifier.is_empty())
        && (standalone_tag
            || is_deduction_guide_name(session, row, original.start)?
            || declared_head.is_some() && session.ast.decls.get(scopes.first).kind().is_function())
    {
        return Err(R::DeclaratorId);
    }
    let edit_at = session
        .edited_lookup()?
        .edit_site(original.start, scopes.first)
        .map_err(|_| R::NoEvidence)?;
    if (!rooted && has_redirected_namespace_opening(session, edit_at)?)
        || (!original.rooted
            && (rooted || edit_at != original.start)
            && has_redirected_namespace_opening(session, original.start)?)
    {
        return Err(R::NoEvidence);
    }
    // A name received from a macro: its placement certificate checked the
    // boundary at the site and at every landing (KM-3).
    if check_boundary && rooted != original.rooted && !original.in_macro {
        check_root_boundary(session, original.start, edit_at, rooted)?;
    }
    for &component in path {
        match macro_state(session.ast, component, edit_at)? {
            Some(MacroState::Defined(_)) => return Err(R::QualifierIsMacro(component)),
            Some(MacroState::Undefined) => {}
            None => return Err(R::NoEvidence),
        }
    }
    if !rooted && qualifier.is_empty() && can_unqualify_to_adl(session, original, row) {
        return Err(R::HiddenEntity);
    }
    Ok(scopes)
}

/// A conversion is a class member. Certify the namespace edit at the
/// class-name component and retain the class lookup and type-id together.
fn check_conversion_spelling(
    session: &RequalSession<'_, '_>,
    row: &WrittenRef,
    original: &WrittenName,
    replaced: u8,
    target: NsRef,
    rooted: bool,
    proposed: Option<&[Symbol]>,
) -> Result<Vec<Symbol>, RequalReason> {
    use RequalReason as R;
    if row.role != RefRole::Redecl || usize::from(replaced) >= original.qualifier.len() {
        return Err(R::UnsupportedForm);
    }
    // An edited namespace could change a name inside the retained type-id.
    // The class lookup alone proves stability only with the original namespace view.
    if session.opening_split || !session.cf.is_empty() {
        return Err(R::ConversionTypeLookup);
    }
    let ast = session.ast;
    let refs = &ast.written_refs;
    let QualLink::Entry(class_ref) = row.qualifier.link() else { return Err(R::UnsupportedForm) };
    let entity = row.entity.ok_or(R::NoEvidence)?;
    let class = ast.decls.get(entity).ctx().ok_or(R::NotNamespaceMember)?;
    let qualifier = refs.get(class_ref).entity.ok_or(R::NoEvidence)?;
    let named_class = ast.decls.get(qualifier).ty().and_then(|ty| ast.types.as_record(ty));
    if named_class.is_none_or(|d| ast.first(d) != ast.first(class))
        || !ast
            .lookup_local(class, original.name)
            .iter_ordinary()
            .any(|d| ast.first(d) == ast.first(entity))
    {
        return Err(R::NoEvidence);
    }
    check_row_spelling(session, class_ref, replaced, target, rooted, true, proposed)
}

fn written_builtin_conversion_type(
    session: &RequalSession<'_, '_>,
    row: &WrittenRef,
) -> Result<bool, RequalReason> {
    let ast = session.ast;
    let tokens = lex_written_name(session, row.range, row.range.hi)?;
    Ok(tokens.len() > 1
        && tokens[1..].iter().all(|t| match t.kind {
            TokKind::Identifier(word) => {
                builtin_type_word(word.as_str(ast.symbols()))
                    && ast.macro_state_at_checked(word, t.span.lo)
                        == Ok(Some(MacroState::Undefined))
            }
            TokKind::Punct(Punct::Star | Punct::Amp | Punct::AmpAmp) => true,
            _ => false,
        }))
}

fn builtin_type_word(word: &str) -> bool {
    matches!(
        word,
        "void"
            | "bool"
            | "char"
            | "char8_t"
            | "char16_t"
            | "char32_t"
            | "wchar_t"
            | "short"
            | "int"
            | "long"
            | "signed"
            | "unsigned"
            | "float"
            | "double"
            | "const"
            | "volatile"
    )
}

fn is_deduction_guide_name(
    session: &RequalSession<'_, '_>,
    row: &WrittenRef,
    start: Loc,
) -> Result<bool, RequalReason> {
    use RequalReason as R;
    let Some(owner) = row.enclosing.filter(|_| row.role == RefRole::Template) else {
        return Ok(false);
    };
    let ast = session.ast;
    let pattern = ast.template_info(owner).and_then(|t| t.pattern).unwrap_or(owner);
    let decl = ast.decls.get(pattern);
    if decl.kind() != DeclKind::CXXDeductionGuide {
        return Ok(false);
    }
    if decl.loc() == row.range.lo {
        return Ok(true);
    }
    let DeclNameView::DeductionGuide(template) = ast.names.view(decl.name()) else {
        return Err(R::NoEvidence);
    };
    if row.entity.is_none_or(|entity| ast.first(entity) != ast.first(template)) {
        return Ok(false);
    }
    if !row.range.lo.is_file() {
        return Err(R::NoEvidence);
    }
    // The result's simple-template-id starts after `->`. A nested template
    // name can denote the same template but starts at a different token.
    let (_, prev) = written_token_neighbors(session, start)?;
    let prev = prev.ok_or(R::NoEvidence)?;
    let source = session.source_index()?;
    if source.macro_position(prev.span.lo) != source.macro_position(start) {
        return Err(R::NoEvidence);
    }
    Ok(prev.kind == TokKind::Punct(Punct::Arrow))
}

fn check_target_namespace(
    lookup: &NamespaceLookupAt<'_, '_>,
    (at, enclosing): (Loc, DeclId),
    path: &[Symbol],
    no_suffix: bool,
    target: NsRef,
    rooted: bool,
    found: Option<NsRef>,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if !path.is_empty() || rooted && no_suffix {
        let expected = lookup.namespace(target).map_err(|_| R::NoEvidence)?;
        if no_suffix {
            if found != Some(expected) {
                return Err(R::QualifierUnstable);
            }
        } else {
            let resolved =
                lookup.lookup_namespace_at(at, enclosing, path, rooted).map_err(lookup_refusal)?;
            if resolved != Some(expected) {
                return Err(R::QualifierUnstable);
            }
        }
    }
    Ok(())
}

fn written_definition_kind(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    row: &WrittenRef,
) -> Option<DeclKind> {
    let ast = session.ast;
    let refs = &ast.written_refs;
    let terminal = if row.role == RefRole::Nns { session.written_terminal(id) } else { id };
    let row = refs.get(terminal);
    if !matches!(row.role, RefRole::Redecl | RefRole::SpecTarget) {
        return None;
    }
    let declared = refs.declared(terminal)?;
    ast.decl_extents
        .rows_of(declared)
        .any(|extent| extent.name.lo == row.range.lo && extent.body.is_valid())
        .then(|| ast.decls.get(declared).kind())
}

fn check_tag_definition_namespace(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    (at, enclosing): (Loc, DeclId),
    written: QualLink,
    proposed: Option<NsRef>,
    (kind, entity): (DeclKind, DeclId),
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let lexical = lookup.edit_namespace(at, enclosing).map_err(lookup_refusal)?;
    if kind != DeclKind::Enum && proposed == Some(lexical) {
        return Err(R::GccPortability);
    }
    let written = match written {
        QualLink::None => lexical,
        QualLink::Global => NsRef::Real(ast.tu),
        QualLink::Entry(q) => {
            let ns_entity = ast.written_refs.get(q).entity.ok_or(R::NoEvidence)?;
            lookup.namespace(NsRef::Real(ns_entity)).map_err(lookup_refusal)?
        }
        QualLink::Specifier => return Err(R::NoEvidence),
    };
    let written = lookup.split_tag_definition_owner(written, entity).map_err(lookup_refusal)?;
    // Clang can attach the definition to the named namespace even when
    // the previous tag was found through that namespace's inline set.
    if proposed.unwrap_or(lexical) != written {
        return Err(R::QualifierUnstable);
    }
    Ok(())
}

fn is_tag_definition_kind(kind: DeclKind) -> bool {
    matches!(
        kind,
        DeclKind::Enum
            | DeclKind::CXXRecord
            | DeclKind::ClassTemplate
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
    )
}

fn declarative_spelling(
    ast: &Ast,
    id: WrittenRefId,
    row: &WrittenRef,
    unchanged: bool,
    rooted: bool,
    qualifier: &[Symbol],
) -> DeclarativeSpelling {
    if row.role == RefRole::Elaborated {
        return if is_friend_function_template(ast, id) {
            DeclarativeSpelling::FriendFunctionTemplate
        } else {
            DeclarativeSpelling::Friend
        };
    }
    if row.role == RefRole::Redecl {
        let Some(declared) = ast.written_refs.declared(id) else {
            return DeclarativeSpelling::Ordinary;
        };
        let template = ast.described_template(declared).unwrap_or(declared);
        return match ast.decls.get(template).kind() {
            DeclKind::FunctionTemplate => DeclarativeSpelling::FunctionTemplateRedeclaration,
            DeclKind::VarTemplate => DeclarativeSpelling::VariableTemplateRedeclaration,
            _ => DeclarativeSpelling::Ordinary,
        };
    }
    if row.role != RefRole::SpecTarget {
        return DeclarativeSpelling::Ordinary;
    }
    if !rooted && qualifier.is_empty() {
        return if unchanged {
            DeclarativeSpelling::KeepUnqualifiedSpecialization
        } else {
            DeclarativeSpelling::Ordinary
        };
    }
    let specialization = ast.written_refs.declared(id).is_some_and(|d| {
        // Explicit instantiation directive redeclarations (WP-4738) carry
        // their own written location while sharing the canonical entity's
        // `SpecInfo`, so exclude them before checking `ExplicitSpecialization`.
        let misc = ast.decls.get(d).misc();
        !misc.expl_inst_directive()
            && misc.expl_inst_dump_kind().is_none()
            && ast.decls.get(d).loc() == row.range.lo
            && (ast.partial_spec_info(d).is_some()
                || ast
                    .spec_info(d)
                    .or_else(|| ast.spec_info(ast.first(d)))
                    .is_some_and(|(_, info)| info.kind == SpecKind::ExplicitSpecialization))
    });
    if specialization {
        DeclarativeSpelling::QualifiedSpecialization { rooted }
    } else {
        DeclarativeSpelling::QualifiedInstantiation
    }
}

fn is_friend_function_template(ast: &Ast, id: WrittenRefId) -> bool {
    ast.written_refs.declared(id).is_some_and(|friend| {
        ast.decls.get(friend).kind() == DeclKind::Friend
            && matches!(
                ast.decls.friend_target(friend),
                FriendTarget::Decl(target) if ast.decls.get(target).kind() == DeclKind::FunctionTemplate
            )
    })
}

fn check_declarative_ownership(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    (at, enclosing): (Loc, DeclId),
    (namespace, qualifier): (Option<NsRef>, &[Symbol]),
    entity: DeclId,
    kind: LookupKind,
    (spelling, definition, written): (DeclarativeSpelling, Option<DeclKind>, QualLink),
) -> Result<(), RequalReason> {
    use DeclarativeSpelling::{QualifiedInstantiation, QualifiedSpecialization};
    use RequalReason as R;
    if spelling == DeclarativeSpelling::Ordinary
        && let Some(tag @ (DeclKind::CXXRecord | DeclKind::ClassTemplate | DeclKind::Enum)) =
            definition
    {
        check_tag_definition_namespace(
            ast,
            lookup,
            (at, enclosing),
            written,
            namespace,
            (tag, entity),
        )?;
    }
    let entity_kind = ast.decls.get(ast.first(ast.strip_shadow(entity))).kind();
    let ordinary_function_definition = matches!(
        spelling,
        DeclarativeSpelling::Ordinary | DeclarativeSpelling::FunctionTemplateRedeclaration
    ) && definition.is_some_and(is_function_name);
    let spelling = if ordinary_function_definition {
        DeclarativeSpelling::OrdinaryFunctionDefinition
    } else {
        spelling
    };
    match lookup
        .declarative_ownership_at(at, enclosing, namespace, entity, kind, spelling)
        .map_err(lookup_refusal)?
    {
        DeclarativeOwnership::Owned => {}
        DeclarativeOwnership::SemanticNamespaceOnly
            if spelling == QualifiedInstantiation
                && matches!(entity_kind, DeclKind::ClassTemplate | DeclKind::CXXRecord) =>
        {
            // GCC accepts a class instantiation through the inline
            // parent. The exact spelling still requires enclosure.
            return Err(R::QualifierUnstable);
        }
        DeclarativeOwnership::SemanticNamespaceOnly => return Err(R::GccPortability),
        DeclarativeOwnership::Unowned => return Err(R::QualifierUnstable),
    }
    let template_directive =
        matches!(spelling, QualifiedSpecialization { .. } | QualifiedInstantiation);
    if let Some(namespace) = namespace {
        // Unqualified ownership tests direct membership in the edited view.
        // GCC accepts an unrooted enum definition naming actual namespaces.
        // A spelling that reaches the same owner through an alias can fail.
        if matches!(
            spelling,
            DeclarativeSpelling::Ordinary
                | DeclarativeSpelling::OrdinaryFunctionDefinition
                | DeclarativeSpelling::VariableTemplateRedeclaration
        ) && lookup
            .owns_at(at, enclosing, None, entity, kind, spelling)
            .map_err(lookup_refusal)?
            && (definition != Some(DeclKind::Enum)
                || !uses_namespace_names(ast, lookup, at, enclosing, qualifier)?)
        {
            return Err(R::GccPortability);
        }
        if template_directive
            && gcc_rejects_template_qualification(
                entity_kind,
                spelling,
                definition.is_some_and(is_tag_definition_kind),
                lookup.edit_namespace(at, enclosing).map_err(lookup_refusal)? == namespace,
            )
        {
            return Err(R::GccPortability);
        }
    }
    Ok(())
}

fn uses_namespace_names(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    at: Loc,
    enclosing: DeclId,
    qualifier: &[Symbol],
) -> Result<bool, RequalReason> {
    for (i, &part) in qualifier.iter().enumerate() {
        let Some(found) = lookup
            .lookup(
                at,
                enclosing,
                &qualifier[..i],
                false,
                DeclName::ident(part),
                LookupKind::Nested,
            )
            .map_err(|_| RequalReason::NoEvidence)?
        else {
            return Ok(false);
        };
        let ok = match (&found.found, found.new_namespaces.as_slice()) {
            (NsLookupResult::NotFound, [NsRef::New(_)]) => true,
            (NsLookupResult::Found(entries), []) => {
                entries.iter().all(|e| ast.decls.get(e.decl).kind() == DeclKind::Namespace)
            }
            _ => false,
        };
        if !ok {
            return Ok(false);
        }
    }
    Ok(true)
}

fn gcc_rejects_template_qualification(
    kind: DeclKind,
    spelling: DeclarativeSpelling,
    tag_definition: bool,
    local: bool,
) -> bool {
    match kind {
        DeclKind::ClassTemplate => {
            local
                && tag_definition
                && matches!(spelling, DeclarativeSpelling::QualifiedSpecialization { .. })
        }
        DeclKind::VarTemplate => local,
        _ => false,
    }
}

/// True when a `RefRole::Type` row naming a tag is preceded by `struct`,
/// `class`, `union`, or `enum` at the same macro position, so `[dcl.type.elab]`
/// performs tag lookup (ignoring non-type names) even for qualified or
/// block-scope elaborated-type-specifiers absent from `NsLayout::uses`.
fn is_elaborated_tag_use(
    session: &RequalSession<'_, '_>,
    row: &WrittenRef,
    original: &WrittenName,
) -> bool {
    if !original.start.is_file() {
        return false;
    }
    let Some(entity) = row.entity else { return false };
    if !matches!(
        session.ast.decls.get(session.ast.strip_shadow(entity)).kind(),
        DeclKind::CXXRecord | DeclKind::Enum
    ) {
        return false;
    }
    let Ok((_, Some(prev))) = written_token_neighbors(session, original.start) else {
        return false;
    };
    let TokKind::Identifier(word) = prev.kind else { return false };
    let Some(kw) = session.keywords().and_then(|kws| kws.get(word)) else { return false };
    let Ok(source) = session.source_index() else { return false };
    source.macro_position(prev.span.lo) == source.macro_position(original.start)
        && session.ast.macro_state_at_checked(word, prev.span.lo) == Ok(Some(MacroState::Undefined))
        && matches!(kw, Kw::Struct | Kw::Class | Kw::Union | Kw::Enum)
}

fn tag_hazard(
    lookup: &NamespaceLookupAt<'_, '_>,
    at: Loc,
) -> Result<Option<RequalReason>, RequalReason> {
    Ok(lookup.tag_at(at).map_err(|_| RequalReason::NoEvidence)?.map(|tag| match tag {
        RequalTag::DeclaresTag => RequalReason::DeclaresTag,
        RequalTag::FindsMovedTag => RequalReason::FindsMovedTag,
    }))
}

struct OriginalFound {
    candidates: Vec<FoundKey>,
    selected: Option<Vec<FoundKey>>,
}

fn original_found_set(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    row: &WrittenRef,
    original: &WrittenName,
    scope_and_kind: (DeclId, LookupKind),
) -> Result<Vec<FoundKey>, RequalReason> {
    original_found_set_with_selection(session, id, row, original, scope_and_kind)
        .map(|found| found.candidates)
}

fn original_found_set_with_selection(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    row: &WrittenRef,
    original: &WrittenName,
    (enclosing, kind): (DeclId, LookupKind),
) -> Result<OriginalFound, RequalReason> {
    use RequalReason as R;

    let ast = session.ast;
    let refs = &ast.written_refs;
    let lookup = session.original_lookup()?;
    if closed_qualified_call(ast, id, row) {
        let candidates = closed_call_found_set(session, id, original, (enclosing, kind))?;
        return Ok(OriginalFound { candidates, selected: None });
    }
    let entity = row.entity.ok_or(match row.role {
        RefRole::Elaborated => R::FriendDeclares,
        RefRole::SpecTarget | RefRole::Redecl => R::DeclaratorId,
        _ => R::NotNamespaceMember,
    })?;
    match refs.route_state(id) {
        RouteState::Complete => {
            if refs.route_flags(id) & ROUTES_AMBIGUOUS != 0 {
                return Err(R::NoEvidence);
            }
            let mut recorded = Vec::new();
            let mut all_namespace_ordinary = true;
            for route in refs.routes(id) {
                if !matches!(route.kind, RouteKind::Ordinary { .. } | RouteKind::Qualified { .. }) {
                    return Err(R::HiddenEntity);
                }
                all_namespace_ordinary &= matches!(
                    route.kind,
                    RouteKind::Ordinary { scope, .. }
                        if matches!(
                            ast.decls.get(scope).kind(),
                            DeclKind::Namespace | DeclKind::TranslationUnit
                        )
                );
                let decl = ast.strip_shadow(route.found);
                recorded
                    .push(found_key(ast, lookup, kind, decl, route.found).ok_or(R::NoEvidence)?);
            }
            recorded.sort_unstable();
            recorded.dedup();
            if !recorded.is_empty()
                && all_namespace_ordinary
                && row.role == RefRole::Expr
                && !original.rooted
                && original.qualifier.is_empty()
                && is_function_name(ast.decls.get(ast.strip_shadow(entity)).kind())
            {
                return unqualified_function_found_set(
                    session,
                    lookup,
                    row,
                    original,
                    (enclosing, kind),
                    recorded,
                );
            }
            if is_qualified_selected_route_ref(session, id, row) {
                let selected = qualified_selected_route_keys(ast, lookup, id, kind)?;
                return Ok(OriginalFound { candidates: recorded, selected: Some(selected) });
            }
            Ok(OriginalFound { candidates: recorded, selected: None })
        }
        RouteState::Incomplete if original.name.kind() == DeclNameKind::Identifier => {
            Err(R::NoEvidence)
        }
        RouteState::Incomplete | RouteState::NotInScope => {
            let before = lookup_written_original(lookup, original, enclosing, kind)
                .map_err(|_| R::NoEvidence)?
                .ok_or(R::NoEvidence)?;
            let original_set =
                positioned_found_set(ast, lookup, kind, &before).ok_or(R::NoEvidence)?;
            let entity_key = found_key(ast, lookup, kind, entity, entity).ok_or(R::NoEvidence)?;
            let found_entity = match entity_key {
                FoundKey::Namespace(ns) => original_set.contains(&FoundKey::Namespace(ns)),
                FoundKey::Forwarded(..) => false,
                FoundKey::Decl(entity, _) => {
                    let template = ast.spec_info(entity).map(|(_, spec)| spec.template);
                    original_set.iter().any(|key| {
                        matches!(
                            *key,
                            FoundKey::Decl(decl, _) if decl == entity || Some(decl) == template
                        )
                    })
                }
            };
            if !found_entity {
                return Err(R::NotNamespaceMember);
            }
            Ok(OriginalFound { candidates: original_set, selected: None })
        }
    }
}

/// WP-5199: for an unqualified non-member function or function-template
/// expression, `refs.routes(id)` records only the routes to the selected
/// overload (§18.16.4), not the losing candidates in the same overload set.
/// Reconstruct the complete pre-edit unqualified lookup set `before` under the
/// unedited view (`[basic.lookup.unqual]`):
/// - When the reference is directly the callee (postfix-expression) of a
///   non-UDL `CallExpr`, record `selected` so `check_after_found_set` can
///   certify any subset `selected ⊆ after ⊆ before` (`[over.match.best]`).
///   If pre-edit lookup is unanswerable (for example, due to a block-scope
///   `using`-directive, `[namespace.udir]`), keep `candidates = recorded` and
///   `selected = None` so only the single selected overload certifies.
/// - For any non-callee use of an overload-set name (function or template
///   argument, initializer, `&f`, etc.), `selected` stays `None` so full-set
///   equality `after == before` is required (`[temp.deduct.call]/6`,
///   `[over.over]`); if pre-edit lookup is unanswerable, fail closed with
///   `NoEvidence` rather than assuming `before == recorded`.
fn unqualified_function_found_set(
    session: &RequalSession<'_, '_>,
    lookup: &NamespaceLookupAt<'_, '_>,
    row: &WrittenRef,
    original: &WrittenName,
    (enclosing, kind): (DeclId, LookupKind),
    recorded: Vec<FoundKey>,
) -> Result<OriginalFound, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let direct_callee = is_direct_call_callee(session, row.range.lo);
    let Ok(before) = lookup.lookup(original.start, enclosing, &[], false, original.name, kind)
    else {
        return if direct_callee {
            Ok(OriginalFound { candidates: recorded, selected: None })
        } else {
            Err(R::NoEvidence)
        };
    };
    let before = before.ok_or(R::QualifierUnstable)?;
    let original_set =
        positioned_found_set(ast, lookup, kind, &before).ok_or(R::QualifierUnstable)?;
    if !recorded.iter().all(|key| original_set.contains(key)) {
        return Err(R::QualifierUnstable);
    }
    let selected = direct_callee.then_some(recorded);
    Ok(OriginalFound { candidates: original_set, selected })
}

/// WP-5202: whether `row` is a non-dependent qualified reference whose
/// semantic match is determined by its selected route(s) rather than the full
/// sibling overload set: either a direct non-UDL `CallExpr` callee
/// (`[over.match.best]`) or a qualified function/function-template declarator
/// (`Redecl`, `SpecTarget`, `[dcl.meaning]/1`) or qualified friend function
/// (`Elaborated`, `[class.friend]/11`).
fn is_qualified_selected_route_ref(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    entry: &WrittenRef,
) -> bool {
    is_qualified_direct_call_callee(session, row, entry)
        || is_qualified_function_declarator_or_friend(session.ast, row, entry)
}

/// WP-5202: whether `row` is a non-dependent qualified `RefRole::Expr` naming a
/// function or function template that is directly the callee
/// (postfix-expression) of a non-UDL `CallExpr`, with a complete unambiguous
/// route set whose routes are all `RouteKind::Qualified` and include at least
/// one selected route.
///
/// For such a call, `refs.routes(row)` records every overload candidate found
/// by qualified lookup (§18.16.4), whereas `[over.match.best]` guarantees that
/// removing non-selected losing overloads cannot change which viable function
/// is selected. Non-callee uses (`&f`, function/template arguments, `using`-
/// declarations) and dependent calls (`closed_qualified_call`) keep requiring
/// the full overload set.
fn is_qualified_direct_call_callee(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    entry: &WrittenRef,
) -> bool {
    let ast = session.ast;
    let refs = &ast.written_refs;
    entry.role == RefRole::Expr
        && entry.how == RefLookup::Qualified
        && entry.flags & (REF_DEPENDENT | REF_UNRESOLVED | REF_INEXACT) == 0
        && entry.extra_flags & REF_WOULD_BE_DEPENDENT == 0
        && refs.route_state(row) == RouteState::Complete
        && refs.route_flags(row) & ROUTES_AMBIGUOUS == 0
        && entry.entity.is_some_and(|e| is_function_name(ast.decls.get(ast.strip_shadow(e)).kind()))
        && is_direct_call_callee(session, entry.range.lo)
        && {
            let routes = refs.routes(row);
            !routes.is_empty()
                && routes.iter().all(|rt| matches!(rt.kind, RouteKind::Qualified { .. }))
                && routes.iter().any(|rt| refs.route_selected(row, rt))
        }
}

/// WP-5202: whether `row` is a non-dependent qualified function or
/// function-template declarator (`Redecl`, `SpecTarget`, `[dcl.meaning]/1`) or
/// qualified friend function/function-template (`Elaborated`,
/// `[class.friend]/11`), with a complete unambiguous `RouteKind::Qualified`
/// route set whose candidates are all functions or function templates and
/// include at least one selected route.
fn is_qualified_function_declarator_or_friend(
    ast: &Ast,
    row: WrittenRefId,
    entry: &WrittenRef,
) -> bool {
    let refs = &ast.written_refs;
    let matching_role = match entry.role {
        RefRole::Redecl | RefRole::SpecTarget => true,
        RefRole::Elaborated => {
            refs.declared(row).is_some_and(|d| ast.decls.get(d).kind() == DeclKind::Friend)
        }
        _ => false,
    };
    matching_role
        && entry.how == RefLookup::Qualified
        && entry.flags & (REF_DEPENDENT | REF_UNRESOLVED | REF_INEXACT) == 0
        && entry.extra_flags & REF_WOULD_BE_DEPENDENT == 0
        && refs.route_state(row) == RouteState::Complete
        && refs.route_flags(row) & ROUTES_AMBIGUOUS == 0
        && entry.entity.is_some_and(|e| is_function_name(ast.decls.get(ast.strip_shadow(e)).kind()))
        && {
            let routes = refs.routes(row);
            !routes.is_empty()
                && routes.iter().all(|rt| {
                    matches!(rt.kind, RouteKind::Qualified { .. })
                        && is_function_name(ast.decls.get(ast.strip_shadow(rt.found)).kind())
                })
                && routes.iter().any(|rt| refs.route_selected(row, rt))
        }
}

fn qualified_selected_route_keys(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    id: WrittenRefId,
    kind: LookupKind,
) -> Result<Vec<FoundKey>, RequalReason> {
    let refs = &ast.written_refs;
    let mut selected = Vec::new();
    for route in refs.routes(id) {
        if refs.route_selected(id, route) {
            let decl = ast.strip_shadow(route.found);
            selected.push(
                found_key(ast, lookup, kind, decl, route.found).ok_or(RequalReason::NoEvidence)?,
            );
        }
    }
    selected.sort_unstable();
    selected.dedup();
    Ok(selected)
}

/// Whether every `DeclRefExpr` at `loc` in the unit is directly the callee
/// (postfix-expression) of a non-UDL `CallExpr`, peeling only `ParenExpr` and
/// `ImplicitCastExpr(FunctionToPointerDecay)`.
fn is_direct_call_callee(session: &RequalSession<'_, '_>, loc: Loc) -> bool {
    session
        .direct_call_callee_locs
        .get_or_init(|| direct_call_callee_locs(session.ast))
        .binary_search(&loc)
        .is_ok()
}

fn direct_call_callee_locs(ast: &Ast) -> Box<[Loc]> {
    let exprs = &ast.exprs;
    let count = exprs.len();
    let mut is_callee = vec![false; count + 1];
    for idx in 1..=count {
        let Ok(raw) = u32::try_from(idx) else { break };
        let call = ExprId::new(raw);
        let node = exprs.get(call);
        if node.kind() != ExprKind::CallExpr || ast.is_udl_call(call) {
            continue;
        }
        let mut cur = exprs.callee(call);
        for _ in 0..64 {
            match exprs.get(cur).kind() {
                ExprKind::ParenExpr => cur = exprs.operand(cur),
                ExprKind::ImplicitCastExpr
                    if exprs.cast_kind(cur) == CastKind::FunctionToPointerDecay =>
                {
                    cur = exprs.operand(cur);
                }
                ExprKind::DeclRefExpr => {
                    if let Some(slot) = is_callee.get_mut(cur.index() as usize) {
                        *slot = true;
                    }
                    break;
                }
                _ => break,
            }
        }
    }
    let mut callee_locs = Vec::new();
    let mut non_callee_locs = HashSet::new();
    for (idx, &callee) in is_callee.iter().enumerate().skip(1) {
        let Ok(raw) = u32::try_from(idx) else { break };
        let e = ExprId::new(raw);
        let node = exprs.get(e);
        if node.kind() != ExprKind::DeclRefExpr {
            continue;
        }
        let loc = node.loc();
        if !loc.is_valid() {
            continue;
        }
        if callee {
            callee_locs.push(loc);
        } else {
            non_callee_locs.insert(loc);
        }
    }
    callee_locs.retain(|loc| !non_callee_locs.contains(loc));
    callee_locs.sort_unstable();
    callee_locs.dedup();
    callee_locs.into_boxed_slice()
}

/// WP-5132: the found set of a [`closed_qualified_call`] (spec/ast.md
/// §18.12), which every instantiation selects from. It must agree with the
/// recorded routes, when complete, and with qualified lookup re-run at the
/// written site under the original view, so the set the edited spelling is
/// compared with is the one the definition saw: declarations after the
/// definition are in neither ([temp.res.general]/1, [temp.nondep]).
fn closed_call_found_set(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    original: &WrittenName,
    (enclosing, kind): (DeclId, LookupKind),
) -> Result<Vec<FoundKey>, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let refs = &ast.written_refs;
    let lookup = session.original_lookup()?;
    let set = refs.found_at_definition(id).ok_or(R::DependentName)?;
    let mut recorded: Vec<_> = set
        .decls
        .iter()
        .map(|e| found_key(ast, lookup, kind, e.decl, e.found))
        .collect::<Option<_>>()
        .ok_or(R::NoEvidence)?;
    recorded.sort_unstable();
    recorded.dedup();
    match refs.route_state(id) {
        RouteState::Complete => {
            if refs.route_flags(id) & ROUTES_AMBIGUOUS != 0 {
                return Err(R::NoEvidence);
            }
            let mut routed = Vec::new();
            for route in refs.routes(id) {
                if !matches!(route.kind, RouteKind::Qualified { .. }) {
                    return Err(R::HiddenEntity);
                }
                let decl = ast.strip_shadow(route.found);
                routed.push(found_key(ast, lookup, kind, decl, route.found).ok_or(R::NoEvidence)?);
            }
            routed.sort_unstable();
            routed.dedup();
            if routed != recorded {
                return Err(R::NoEvidence);
            }
        }
        RouteState::Incomplete | RouteState::NotInScope => {}
    }
    let before = lookup_written_original(lookup, original, enclosing, kind)
        .map_err(|_| R::NoEvidence)?
        .ok_or(R::NoEvidence)?;
    if positioned_found_set(ast, lookup, kind, &before).as_deref() != Some(recorded.as_slice()) {
        return Err(R::NoEvidence);
    }
    Ok(recorded)
}

fn lexical_opening(session: &RequalSession<'_, '_>, at: Loc) -> Result<DeclId, RequalReason> {
    let ast = session.ast;
    let sm = session.sm;
    let at = sm.expansion_loc(at);
    let index = session.source_index()?;
    let mut site = at;
    while site.is_valid() {
        if let Some(opening) = index.lexical_opening_at(site) {
            // A header inherits its includer's scope, but it can close an
            // opening before the directive being queried. Check the actual
            // braces in TU order before using that opening or an ancestor.
            let mut scope = Some(opening);
            while let Some(d) = scope.filter(|&d| d != ast.tu) {
                let (lo, hi) = if let Some(ns) = ast.namespace_def(d) {
                    (ns.lbrace, ns.rbrace.ok_or(RequalReason::NoEvidence)?)
                } else {
                    let extent = ast.decl_extent(d).ok_or(RequalReason::NoEvidence)?;
                    (extent.body.lo, extent.body.hi)
                };
                if is_before_in_tu(sm, lo, at) && is_before_in_tu(sm, at, hi) {
                    return Ok(d);
                }
                scope = ast.decls.lexical_ctx(d);
            }
        }
        site = sm.include_loc(site);
    }
    Ok(ast.tu)
}

/// A namespace reopening can find a child through an omitted inline
/// namespace. Clang searches the written parent rather than the omitted
/// namespace for unqualified names in that opening.
fn has_redirected_namespace_opening(
    session: &RequalSession<'_, '_>,
    at: Loc,
) -> Result<bool, RequalReason> {
    let ast = session.ast;
    let mut current = Some(lexical_opening(session, at)?);
    while let Some(d) = current.filter(|&d| d != ast.tu) {
        if let Some(opening) = ast.namespace_def(d) {
            let first = ast.first(d);
            if first != d
                && let Some(parent) = ast.decls.get(first).ctx()
                && ast.enclosing_namespace_by_ctx(parent)
                    != ast.enclosing_namespace_by_ctx(opening.parent)
            {
                return Ok(true);
            }
            current = Some(opening.parent);
        } else {
            current = ast.decls.lexical_ctx(d);
        }
    }
    Ok(false)
}

fn lookup_kind(
    ast: &Ast,
    id: WrittenRefId,
    row: &WrittenRef,
    declarative: bool,
) -> Result<(LookupKind, bool), RequalReason> {
    use RequalReason as R;
    if (row.flags & REF_DEPENDENT != 0 || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0)
        && !closed_qualified_call(ast, id, row)
    {
        return Err(R::DependentName);
    }
    if row.flags & (REF_UNRESOLVED | REF_INEXACT) != 0 {
        return Err(R::NoEvidence);
    }
    match row.how {
        RefLookup::Injected => return Err(R::InjectedClassName),
        RefLookup::Adl | RefLookup::Both => return Err(R::HiddenEntity),
        RefLookup::Member => return Err(R::NotNamespaceMember),
        _ => {}
    }
    if row.role == RefRole::Expr
        && row.entity.is_some_and(|entity| is_local_var_or_param(ast, entity))
    {
        return Err(R::NotNamespaceMember);
    }
    let friend_kind = ast.written_refs.declared(id).and_then(|d| {
        let entity = row.entity?;
        (ast.decls.get(d).kind() == DeclKind::Friend).then(|| ast.decls.get(entity).kind())
    });
    let friend_function = friend_kind.is_some_and(is_function_name);
    let needs_ownership = matches!(row.role, RefRole::Redecl | RefRole::SpecTarget)
        || friend_function
        || friend_kind == Some(DeclKind::ClassTemplate);
    let kind = match row.role {
        RefRole::Expr | RefRole::Type | RefRole::Template | RefRole::Concept => {
            LookupKind::Ordinary
        }
        RefRole::Base => LookupKind::Type,
        RefRole::Nns => LookupKind::Nested,
        RefRole::Elaborated if friend_function => LookupKind::Ordinary,
        RefRole::Elaborated => LookupKind::Tag,
        RefRole::UsingDecl if declarative => LookupKind::All,
        RefRole::UsingDirective | RefRole::NamespaceAlias if declarative => LookupKind::Namespace,
        RefRole::SpecTarget | RefRole::Redecl if declarative => LookupKind::Ordinary,
        RefRole::UsingDecl
        | RefRole::UsingDirective
        | RefRole::NamespaceAlias
        | RefRole::SpecTarget
        | RefRole::Redecl => return Err(R::DeclarativeRow),
        RefRole::Operator | RefRole::UdSuffix => return Err(R::NoNameToken),
        _ => return Err(R::UnsupportedForm),
    };
    if ast.written_refs.adl_set(id).is_some_and(|set| {
        !set.namespaces().is_empty() || !set.classes().is_empty() || !set.enums().is_empty()
    }) {
        return Err(R::HiddenEntity);
    }
    Ok((kind, needs_ownership))
}

fn written_name(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    terminal: &WrittenRef,
) -> Result<WrittenName, RequalReason> {
    use RequalReason as R;
    let refs = &session.ast.written_refs;
    let mut qualifier_spans = Vec::new();
    let mut current = id;
    let mut dependent = false;
    let mut inexact = false;
    let (start, rooted) = loop {
        let row = refs.get(current);
        dependent |= (row.flags & REF_DEPENDENT != 0
            || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0)
            && !(current == id && closed_qualified_call(session.ast, id, row));
        inexact |= row.flags & (REF_UNRESOLVED | REF_INEXACT) != 0;
        if refs.tilde(current).is_some() {
            return Err(R::NoNameToken);
        }
        if (!row.range.lo.is_file() || !row.range.hi.is_file()) && !session.landing.active() {
            return Err(if current == id && row.role != RefRole::Nns {
                R::InsideMacroInvocation
            } else {
                written_macro(session, row.range.lo)
                    .map_or(R::InsideMacroInvocation, R::QualifierIsMacro)
            });
        }
        match row.qualifier.link() {
            QualLink::None => break (row.range.lo, false),
            QualLink::Global => break (refs.global_colon(current).ok_or(R::NoEvidence)?, true),
            QualLink::Specifier => return Err(R::UnsupportedForm),
            QualLink::Entry(q) if q.index() < current.index() => {
                current = q;
                qualifier_spans.push(refs.get(q).range);
            }
            QualLink::Entry(_) => return Err(R::NoEvidence),
        }
    };
    let end = if terminal.role == RefRole::Nns {
        refs.get(session.written_terminal(id)).range.hi
    } else {
        terminal.range.hi
    };
    let raw = if start.is_file() && end.is_file() {
        lex_written_name(session, Span::new(start, end), terminal.range.hi)?
    } else {
        // KM-3: the placement certificate checked the edited bytes; the
        // name's tokens are read one row at a time at their spellings.
        macro_written_name(session, id, rooted.then_some(start), &qualifier_spans)?
    };
    if dependent {
        return Err(R::DependentName);
    }
    if inexact {
        return Err(R::NoEvidence);
    }
    let mut raw = raw.as_slice();
    if rooted {
        raw = after_colon_colon(raw)?;
    }
    let mut qualifier = Vec::new();
    for span in qualifier_spans.into_iter().rev() {
        let [token, rest @ ..] = raw else { return Err(R::UnsupportedForm) };
        let TokKind::Identifier(name) = token.kind else { return Err(R::NoNameToken) };
        if span != token.span {
            return Err(R::UnsupportedForm);
        }
        qualifier.push(name);
        raw = after_colon_colon(rest)?;
    }
    let (name, terminal) = written_terminal_name(session.ast, id, terminal, raw)?;
    let (written, in_macro) = (start, !start.is_file());
    let start = session.sm.expansion_loc(start);
    Ok(WrittenName { start, written, in_macro, rooted, qualifier, terminal, name })
}

/// The tokens of a written name whose rows are received from a macro
/// expansion (inside a certified query, KM-3): the leading `::`, each
/// component and its `::`, and the terminal name (an identifier, or a
/// namespace `using`-declarator's operator-function-id or
/// literal-operator-id).
fn macro_written_name(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    colon: Option<Loc>,
    qualifier_spans: &[Span],
) -> Result<Vec<Token>, RequalReason> {
    use RequalReason as R;
    let refs = &session.ast.written_refs;
    let colon_colon = |at: Loc| Token {
        kind: TokKind::Punct(Punct::ColonColon),
        span: Span::new(at, at),
        flags: TokFlags::default(),
    };
    let mut raw = Vec::new();
    if let Some(at) = colon {
        raw.push(colon_colon(at));
    }
    for (i, &span) in qualifier_spans.iter().rev().enumerate() {
        if i > 0 {
            raw.push(colon_colon(span.lo));
        }
        raw.push(macro_ident_token(session, span)?.ok_or(R::UnsupportedForm)?);
    }
    let row = refs.get(id);
    if !qualifier_spans.is_empty() {
        raw.push(colon_colon(row.range.lo));
    }
    if let Some(token) = macro_ident_token(session, row.range)? {
        raw.push(token);
    } else if is_namespace_using_decl(session.ast, row) {
        raw.extend(macro_operator_tokens(session, row.range)?);
    } else {
        return Err(R::UnsupportedForm);
    }
    Ok(raw)
}

fn macro_ident_token(
    session: &RequalSession<'_, '_>,
    span: Span,
) -> Result<Option<Token>, RequalReason> {
    let token = landing::lex_at(session, span.lo).ok_or(RequalReason::NoEvidence)?;
    let len = token.span.hi.to_raw() - token.span.lo.to_raw();
    if matches!(token.kind, TokKind::Identifier(_))
        && session.sm.same_entry_distance(span.lo, span.hi) == Some(len)
    {
        Ok(Some(Token { span, ..token }))
    } else {
        Ok(None)
    }
}

/// Lexes a macro-received multi-token operator-function-id or
/// literal-operator-id terminal from its exact written run (KM-3), refusing
/// comments, line splices, macro invocations, or token pastes inside the
/// terminal.
fn macro_operator_tokens(
    session: &RequalSession<'_, '_>,
    span: Span,
) -> Result<Vec<Token>, RequalReason> {
    use RequalReason as R;
    let site = session.pp.written_range(session.sm, span).map_err(landing::written_refusal)?;
    let site = landing::with_leading_splices(session, site, span.lo);
    if site.place == Place::File {
        return Err(R::InsideMacroInvocation);
    }
    let dist = session.sm.same_entry_distance(span.lo, span.hi).ok_or(R::UnsupportedForm)?;
    let spelling_lo = session.sm.spelling_loc(span.lo);
    let (file, lo) = session.sm.offset_of(spelling_lo).ok_or(R::NoEvidence)?;
    let hi = lo.checked_add(dist).ok_or(R::NoEvidence)?;
    if (file, lo, hi) != (site.file, site.lo, site.hi) {
        return Err(R::UnsupportedForm);
    }
    let opts = session.ast.placement_lex_options.ok_or(R::NoEvidence)?;
    let bytes = session.sm.text(file).get(lo as usize..hi as usize).ok_or(R::NoEvidence)?;
    if bytes
        .match_indices(['\r', '\n'])
        .any(|(o, _)| precedes_line_splice(bytes, o, opts.trigraphs))
    {
        return Err(R::TriviaInExtent);
    }
    let base = Loc::from_raw(spelling_lo.to_raw() - lo);
    let mut lexer =
        Lexer::new_in_range(session.sm, session.ast.symbols(), file, lo..hi, base, opts);
    lexer.set_record_comments(true);
    lexer.set_keep_comments(false);
    let mut tokens = Vec::new();
    loop {
        let token = lexer.next();
        if token.kind == TokKind::Eof {
            break;
        }
        let tok_lo = span.lo.with_offset(token.span.lo.to_raw() - spelling_lo.to_raw());
        let tok_hi = span.lo.with_offset(token.span.hi.to_raw() - spelling_lo.to_raw());
        tokens.push(Token { span: Span::new(tok_lo, tok_hi), ..token });
    }
    if !lexer.take_comments().is_empty() {
        return Err(R::TriviaInExtent);
    }
    Ok(tokens)
}

fn is_namespace_using_decl(ast: &Ast, row: &WrittenRef) -> bool {
    if row.role != RefRole::UsingDecl {
        return false;
    }
    match row.qualifier.link() {
        QualLink::Global => true,
        QualLink::Entry(q) => ast.written_refs.get(q).entity.is_some_and(|e| {
            matches!(
                ast.decls.get(ast.strip_shadow(e)).kind(),
                DeclKind::Namespace | DeclKind::NamespaceAlias
            )
        }),
        QualLink::None | QualLink::Specifier => false,
    }
}

fn after_colon_colon(raw: &[Token]) -> Result<&[Token], RequalReason> {
    match raw {
        [first, rest @ ..] if first.kind == TokKind::Punct(Punct::ColonColon) => Ok(rest),
        _ => Err(RequalReason::UnsupportedForm),
    }
}

fn written_terminal_name(
    ast: &Ast,
    id: WrittenRefId,
    row: &WrittenRef,
    raw: &[Token],
) -> Result<(DeclName, Symbol), RequalReason> {
    use RequalReason as R;
    let [first, rest @ ..] = raw else { return Err(R::NoNameToken) };
    let TokKind::Identifier(lead) = first.kind else { return Err(R::NoNameToken) };
    if first.span == row.range && rest.is_empty() {
        return Ok((DeclName::ident(lead), lead));
    }
    let closed_call = closed_qualified_call(ast, id, row);
    let ns_using_decl = is_namespace_using_decl(ast, row);
    if lead.as_str(ast.symbols()) != "operator"
        || first.span.lo != row.range.lo
        || rest.last().is_none_or(|last| last.span.hi != row.range.hi)
        || !(matches!(row.role, RefRole::Redecl | RefRole::SpecTarget)
            || closed_call
            || ns_using_decl)
    {
        return Err(R::UnsupportedForm);
    }
    if closed_call {
        // WP-5132: a qualified operator-function-id or literal-operator-id
        // callee (`ns::operator+(a, b)`) names what every element of its
        // closed found set is named; its tokens are retained verbatim.
        let set = ast.written_refs.found_at_definition(id).ok_or(R::NoEvidence)?;
        let mut names = set.decls.iter().map(|e| ast.decls.get(e.decl).name());
        let name = names.next().ok_or(R::NoEvidence)?;
        if names.any(|other| other != name) {
            return Err(R::NoEvidence);
        }
        return match ast.names.view(name) {
            DeclNameView::Operator(_) | DeclNameView::LiteralOperator(_) => Ok((name, lead)),
            _ => Err(R::NoNameToken),
        };
    }
    if ns_using_decl {
        // WP-5230: a namespace-qualified using-declarator naming an
        // operator-function-id or literal-operator-id retains its terminal
        // tokens verbatim and compares the complete overload set under the
        // recorded typed name ([namespace.udecl]/1, [over.oper],
        // [over.literal]).
        let using_name = row
            .enclosing
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Using)
            .map(|d| ast.decls.get(d).name());
        let entity_name = row.entity.map(|d| ast.decls.get(ast.strip_shadow(d)).name());
        if let (Some(u), Some(e)) = (using_name, entity_name)
            && u != e
        {
            return Err(R::NoEvidence);
        }
        let name = using_name.or(entity_name).ok_or(R::NoEvidence)?;
        let refs = &ast.written_refs;
        if refs.route_state(id) == RouteState::Complete
            && refs
                .routes(id)
                .iter()
                .any(|r| ast.decls.get(ast.strip_shadow(r.found)).name() != name)
        {
            return Err(R::NoEvidence);
        }
        return match ast.names.view(name) {
            DeclNameView::Operator(_) | DeclNameView::LiteralOperator(_) => Ok((name, lead)),
            DeclNameView::Conversion(_) => Err(R::UnsupportedForm),
            _ => Err(R::NoNameToken),
        };
    }
    // The full terminal spelling is retained verbatim. A specialization
    // target names the selected entity, while a redeclaration can use the
    // exact declaration that wrote it.
    let declared = ast.written_refs.declared(id);
    let entity = row.entity.map(|d| ast.strip_shadow(d));
    let name =
        if row.role == RefRole::SpecTarget { entity.or(declared) } else { declared.or(entity) }
            .map(|d| ast.decls.get(d).name())
            .ok_or(R::NoEvidence)?;
    match ast.names.view(name) {
        DeclNameView::Operator(_)
        | DeclNameView::LiteralOperator(_)
        | DeclNameView::Conversion(_) => Ok((name, lead)),
        _ => Err(R::NoNameToken),
    }
}

fn lex_written_name(
    session: &RequalSession<'_, '_>,
    extent: Span,
    lookup_end: Loc,
) -> Result<Vec<Token>, RequalReason> {
    use RequalReason as R;
    if !extent.lo.is_file() || !extent.hi.is_file() {
        return Err(R::InsideMacroInvocation);
    }
    let (file, lo, hi) = session.sm.editable_file_range(extent).ok_or(R::NoNameToken)?;
    let bytes = session.sm.text(file).get(lo as usize..hi as usize).ok_or(R::NoNameToken)?;
    let base = Loc::from_raw(extent.lo.to_raw() - lo);
    check_source_site(session, extent, base)?;
    let opts = session.ast.placement_lex_options.ok_or(R::NoEvidence)?;
    if bytes
        .match_indices(['\r', '\n'])
        .any(|(o, _)| precedes_line_splice(bytes, o, opts.trigraphs))
    {
        return Err(R::TriviaInExtent);
    }
    let mut lexer =
        Lexer::new_in_range(session.sm, session.ast.symbols(), file, lo..hi, base, opts);
    lexer.set_record_comments(true);
    lexer.set_keep_comments(false);
    let mut raw = Vec::new();
    loop {
        let token = lexer.next();
        if token.kind == TokKind::Eof {
            break;
        }
        if token.span.lo < lookup_end {
            raw.push(token);
        }
    }
    if !lexer.take_comments().is_empty() {
        return Err(R::TriviaInExtent);
    }
    Ok(raw)
}

fn written_macro(session: &RequalSession<'_, '_>, at: Loc) -> Option<Symbol> {
    let spelling = session.sm.expansion_loc(at);
    let (file, lo) = session.sm.offset_of(spelling)?;
    let hi = session.sm.file_len(file)?;
    let base = Loc::from_raw(spelling.to_raw() - lo);
    let opts = session.ast.placement_lex_options?;
    let token =
        Lexer::new_in_range(session.sm, session.ast.symbols(), file, lo..hi, base, opts).next();
    let TokKind::Identifier(name) = token.kind else { return None };
    matches!(session.ast.macro_state_at_checked(name, spelling), Ok(Some(MacroState::Defined(_))))
        .then_some(name)
}

fn is_local_var_or_param(ast: &Ast, decl: DeclId) -> bool {
    let target = ast.strip_shadow(decl);
    match ast.decls.get(target).kind() {
        DeclKind::ParmVar | DeclKind::ImplicitParam => true,
        DeclKind::Var | DeclKind::Binding if !ast.is_block_scope_extern(target) => {
            ast.decls.get(target).ctx().is_some_and(|ctx| {
                let kind = ast.decls.get(ctx).kind();
                kind.is_function()
                    || matches!(kind, DeclKind::RequiresExprBody | DeclKind::ConstevalBlock)
            })
        }
        _ => false,
    }
}

fn is_function_name(kind: DeclKind) -> bool {
    kind.is_function() || kind == DeclKind::FunctionTemplate
}

fn is_member_declarator_kind(kind: DeclKind) -> bool {
    is_function_name(kind) || kind == DeclKind::Var
}

fn can_unqualify_to_adl(
    session: &RequalSession<'_, '_>,
    original: &WrittenName,
    row: &WrittenRef,
) -> bool {
    (original.rooted || !original.qualifier.is_empty())
        && row.role == RefRole::Expr
        && row.entity.is_some_and(|d| is_function_name(session.ast.decls.get(d).kind()))
        && can_activate_adl(session, row.range.hi)
}

/// Whether the `^^` operand that `row` names is read as a type-id. A bare
/// template name is not ([expr.reflect]/6); one in a macro body, whose next
/// token is not looked for, is taken to be bare.
fn reflects_type_id(session: &RequalSession<'_, '_>, row: &WrittenRef) -> bool {
    match row.role {
        RefRole::Type | RefRole::Elaborated => true,
        RefRole::Template => {
            let end = row.range.hi;
            let Some((file, lo)) = session.sm.offset_of(end) else { return false };
            let Some(hi) = session.sm.file_len(file) else { return false };
            let Some(opts) = session.ast.placement_lex_options else { return false };
            let base = Loc::from_raw(end.to_raw() - lo);
            Lexer::new_in_range(session.sm, session.ast.symbols(), file, lo..hi, base, opts)
                .next()
                .kind
                == TokKind::Punct(Punct::Less)
        }
        _ => false,
    }
}

fn can_activate_adl(session: &RequalSession<'_, '_>, end: Loc) -> bool {
    let Some((file, lo)) = session.sm.offset_of(end) else { return true };
    let Some(hi) = session.sm.file_len(file) else { return true };
    let Some(opts) = session.ast.placement_lex_options else { return true };
    let base = Loc::from_raw(end.to_raw() - lo);
    let mut lexer =
        Lexer::new_in_range(session.sm, session.ast.symbols(), file, lo..hi, base, opts);
    let next = lexer.next();
    match next.kind {
        TokKind::Punct(Punct::LParen) => lexer.next().kind != TokKind::Punct(Punct::RParen),
        TokKind::Punct(Punct::Less | Punct::Hash) => true,
        TokKind::Eof => session.sm.include_loc(end).is_valid(),
        TokKind::Identifier(name) => !matches!(
            session.ast.macro_state_at_checked(name, next.span.lo),
            Ok(Some(MacroState::Undefined))
        ),
        _ => false,
    }
}

fn check_source_site(
    session: &RequalSession<'_, '_>,
    extent: Span,
    base: Loc,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let sm = session.sm;
    let pp = session.pp;
    let index = session.source_index()?;
    let (file, offset) = sm.offset_of(extent.lo).ok_or(R::NoEvidence)?;
    let sources = index.sources.files.get(&file).ok_or(R::NoEvidence)?;
    let mut live = sources.instances.iter().copied().filter(|&b| {
        !sm.is_snapshot_prefix_loc(b)
            && !sm.is_partial_entry(b)
            && is_live(sm, pp, b, b.with_offset(offset))
    });
    if sources.precompiled || live.next() != Some(base) || live.next().is_some() {
        return Err(R::NoEvidence);
    }
    let (a, inside) = index.macro_position(extent.lo);
    let (b, end_inside) = index.macro_position(extent.hi);
    if inside || end_inside || a != b {
        return Err(R::InsideMacroInvocation);
    }
    Ok(())
}

fn check_root_boundary(
    session: &RequalSession<'_, '_>,
    start: Loc,
    edit_at: Loc,
    adding: bool,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let (current, prev) = written_token_neighbors(session, start)?;
    let separated = current.has(TokFlags::LEADING_SPACE) || current.has(TokFlags::START_OF_LINE);
    if !adding && separated {
        return Ok(());
    }
    let prev = prev.ok_or(R::NoEvidence)?;
    if adding
        && prev.kind == TokKind::Punct(Punct::RParen)
        && rparen_boundary_admissible(session, prev, start)?
    {
        return Ok(());
    }
    if adding
        && prev.kind == TokKind::Punct(Punct::RSquare)
        && rsquare_boundary_admissible(session, start, edit_at)?
    {
        return Ok(());
    }
    check_boundary_token(session, Some(prev), separated, adding, false, Some(edit_at))
}

/// Proves from the parse whether a file-spelled `)` closes a construct after
/// which an added leading `::` cannot glue (`if`/`switch`/`while`/`for`/
/// range-`for` headers, placement-`new` argument lists, C-style cast type-ids,
/// `requires`-clauses, `alignas(...)`, and GNU `__attribute__((...))`), with
/// no macro invocation owning `)` or intervening before `start` (WP-5204).
fn rparen_boundary_admissible(
    session: &RequalSession<'_, '_>,
    prev: Token,
    start: Loc,
) -> Result<bool, RequalReason> {
    if !prev.span.lo.is_file() {
        return Ok(false);
    }
    let source = session.source_index()?;
    if source.macro_position(prev.span.lo) != source.macro_position(start) {
        return Ok(false);
    }
    if session.ast.non_gluing_rparens.contains(&prev.span.lo) {
        return Ok(true);
    }
    Ok(session
        .cast_operand_boundaries
        .get_or_init(|| cast_operand_boundaries(session.ast))
        .binary_search(&(prev.span.lo, start))
        .is_ok())
}

/// Proves from the file's cached boundary token stream whether a preceding `]`
/// (or digraph `:>`) closes a macro-free C++11 attribute-specifier (`[[...]]`)
/// or array-delete expression (`delete[]`), the only constructs where an added
/// leading `::` after `]`/`:>` cannot glue (unlike C++26
/// `pack-index-specifier` `Ts...[0]::`, `Ts...<:0:>::`, or `Ts...[arr[0]]::`).
fn rsquare_boundary_admissible(
    session: &RequalSession<'_, '_>,
    start: Loc,
    edit_at: Loc,
) -> Result<bool, RequalReason> {
    use RequalReason as R;
    let (_, offset) = session.sm.offset_of(start).ok_or(R::NoEvidence)?;
    let base = Loc::from_raw(start.to_raw() - offset);
    let source = session.source_index()?;
    let start_macro = source.macro_position(start);
    let cache = session.boundary_cache().tokens.borrow();
    let Some(tokens) = cache.get(&base) else {
        return Err(R::NoEvidence);
    };
    let pos = tokens.partition_point(|t| t.span.lo < start);
    if pos == 0 || tokens.get(pos).is_none_or(|t| t.span.lo != start) {
        return Err(R::NoEvidence);
    }
    let live_tok = |i: usize| -> Option<Token> {
        let t = *tokens.get(i)?;
        (t.kind != TokKind::Eod && is_live(session.sm, session.pp, base, t.span.lo)).then_some(t)
    };
    let Some(outer_r) = live_tok(pos - 1) else {
        return Ok(false);
    };
    if outer_r.kind != TokKind::Punct(Punct::RSquare) {
        return Ok(false);
    }

    // Case 1: `delete[]` (including `delete []` and `delete<::>`): `[` before
    // `]`, preceded by the active keyword `delete` with no intervening macro
    // invocation and `delete` not defined as a macro at either site.
    if pos >= 3
        && let Some(lsq) = live_tok(pos - 2)
        && lsq.kind == TokKind::Punct(Punct::LSquare)
        && let Some(del) = live_tok(pos - 3)
        && !del.has(TokFlags::HAS_UCN)
        && let TokKind::Identifier(word) = del.kind
        && session.keywords().is_some_and(|kw| kw.get(word) == Some(Kw::Delete))
        && source.macro_position(del.span.lo) == start_macro
    {
        for at in [del.span.lo, edit_at] {
            match macro_state(session.ast, word, at)? {
                Some(MacroState::Undefined) => {}
                Some(MacroState::Defined(_)) => return Ok(false),
                None => return Err(R::NoEvidence),
            }
        }
        return Ok(true);
    }

    // Case 2: C++11 attribute-specifier `[[ ... ]]` ([dcl.attr.grammar]).
    Ok(attribute_rsquare_open(pos, &live_tok)
        .is_some_and(|outer_l| source.macro_position(outer_l.span.lo) == start_macro))
}

/// If `tokens[pos - 1]` closes a balanced primary-bracket C++11
/// attribute-specifier `[[ ... ]]` (not preceded by `...`, with all scanned
/// tokens live and directive-free), returns its outer opening `[` token.
fn attribute_rsquare_open(pos: usize, live_tok: &impl Fn(usize) -> Option<Token>) -> Option<Token> {
    let outer_r = live_tok(pos - 1)?;
    if outer_r.has(TokFlags::DIGRAPH) || pos < 4 {
        return None;
    }
    let inner_r = live_tok(pos - 2)?;
    if inner_r.kind != TokKind::Punct(Punct::RSquare) || inner_r.has(TokFlags::DIGRAPH) {
        return None;
    }
    let mut depth: u32 = 2;
    let mut i = pos - 2;
    while i > 0 {
        i -= 1;
        let tok = live_tok(i)?;
        match tok.kind {
            TokKind::Punct(Punct::RSquare) => depth = depth.saturating_add(1),
            TokKind::Punct(Punct::LSquare) => {
                depth -= 1;
                if depth == 1 {
                    if tok.has(TokFlags::DIGRAPH) || i == 0 {
                        return None;
                    }
                    let outer_l = live_tok(i - 1)?;
                    if outer_l.kind != TokKind::Punct(Punct::LSquare)
                        || outer_l.has(TokFlags::DIGRAPH)
                    {
                        return None;
                    }
                    if i >= 2
                        && live_tok(i - 2)
                            .is_some_and(|b| b.kind == TokKind::Punct(Punct::Ellipsis))
                    {
                        return None;
                    }
                    return Some(outer_l);
                }
            }
            _ => {}
        }
    }
    None
}

/// Checks whether adding or removing a leading `::` immediately after `prev`
/// is free of lexical merging and grammatical gluing.
///
/// - `separated`: whitespace or a newline separates `prev` from the edit point.
/// - `adding`: `true` when inserting `::`, `false` when removing `::`.
/// - `landing`: `true` when `prev` is a delivered predecessor at a macro
///   landing (`Before::Token`): tokens are already separated and a delivered
///   keyword is no longer subject to macro expansion.
/// - `edit_at`: for file-spelled sites, the real edit location (which may
///   differ from `prev.span.lo` when a declaration moves); macro state of an
///   admitted keyword or alternative token is verified at both `prev.span.lo`
///   and `edit_at`.
pub(super) fn check_boundary_token(
    session: &RequalSession<'_, '_>,
    prev: Option<Token>,
    separated: bool,
    adding: bool,
    landing: bool,
    edit_at: Option<Loc>,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if !adding && (separated || landing) {
        return Ok(());
    }
    let Some(prev) = prev else { return Ok(()) };
    let opts = session.ast.placement_lex_options.ok_or(R::NoEvidence)?;
    if !adding {
        return match prev.kind {
            TokKind::Identifier(_)
            | TokKind::PpNumber
            | TokKind::CharLit(_)
            | TokKind::StringLit(_)
            | TokKind::RawStringLit(_)
            | TokKind::Punct(Punct::Hash | Punct::HashHash) => Err(R::QualifierGlues),
            TokKind::Punct(_) => Ok(()),
            TokKind::Other(_)
            | TokKind::Unknown
            | TokKind::HeaderName
            | TokKind::Comment
            | TokKind::Eod
            | TokKind::Eof => Err(R::NoEvidence),
        };
    }
    match prev.kind {
        TokKind::Punct(Punct::RParen)
            if landing
                && prev.span.lo.is_file()
                && session.ast.non_gluing_rparens.contains(&prev.span.lo) =>
        {
            Ok(())
        }
        TokKind::Punct(punct) => check_root_punct(punct, opts, separated || landing),
        TokKind::Identifier(word) => {
            check_root_identifier(session, prev, word, opts, landing, edit_at)
        }
        // Linkage-specification string literal (`extern "C" ::ns::T f();`):
        // cannot merge with `::` or start a nested-name-specifier.
        TokKind::StringLit(Encoding::Ordinary) => Ok(()),
        TokKind::PpNumber
        | TokKind::CharLit(_)
        | TokKind::StringLit(_)
        | TokKind::RawStringLit(_) => Err(R::QualifierGlues),
        TokKind::Other(_)
        | TokKind::Unknown
        | TokKind::HeaderName
        | TokKind::Comment
        | TokKind::Eod
        | TokKind::Eof => Err(R::NoEvidence),
    }
}

/// Exhaustive punctuator classification for adding a leading `::` immediately
/// after `punct` (no wildcard arm).
fn check_root_punct(punct: Punct, opts: LexOptions, separated: bool) -> Result<(), RequalReason> {
    use RequalReason as R;
    match punct {
        // Punctuators that can end a `nested-name-specifier`
        // (`simple-template-id`, `decltype-specifier`, C++26
        // `pack-index-specifier` including digraph `:>`, C++26
        // `splice-specifier`), or that cannot legally precede a leading `::`
        // (`::`, `#`/`%:`, `##`/`%:%:`): always refuse.
        Punct::Greater
        | Punct::GreaterGreater
        | Punct::RParen
        | Punct::RSquare
        | Punct::SpliceClose
        | Punct::ColonColon
        | Punct::Hash
        | Punct::HashHash => Err(R::QualifierGlues),

        // `:` + `::` lexes as `::` `:` when adjacent; `[:` + `::` produces
        // `[:::` when adjacent.
        Punct::Colon | Punct::SpliceOpen => {
            if separated {
                Ok(())
            } else {
                Err(R::QualifierGlues)
            }
        }

        // `%` + `::` lexes as digraph `%:` (`#`) + `:` when adjacent and
        // digraphs are enabled ([lex.digraph]).
        Punct::Percent => {
            if separated || !opts.digraphs {
                Ok(())
            } else {
                Err(R::QualifierGlues)
            }
        }

        // `<` + `::` lexes as digraph `<:` (`[`) + `:` before C++11 when
        // adjacent and digraphs are enabled ([lex.pptoken]/3.2).
        Punct::Less => {
            if separated || !opts.digraphs || opts.std >= Std::Cxx11 {
                Ok(())
            } else {
                Err(R::QualifierGlues)
            }
        }

        Punct::LBrace
        | Punct::RBrace
        | Punct::LSquare
        | Punct::LParen
        | Punct::Semi
        | Punct::Ellipsis
        | Punct::Question
        | Punct::Period
        | Punct::PeriodStar
        | Punct::Arrow
        | Punct::ArrowStar
        | Punct::Tilde
        | Punct::Exclaim
        | Punct::Plus
        | Punct::Minus
        | Punct::Star
        | Punct::Slash
        | Punct::Caret
        | Punct::Amp
        | Punct::Pipe
        | Punct::Equal
        | Punct::PlusEqual
        | Punct::MinusEqual
        | Punct::StarEqual
        | Punct::SlashEqual
        | Punct::PercentEqual
        | Punct::CaretEqual
        | Punct::AmpEqual
        | Punct::PipeEqual
        | Punct::EqualEqual
        | Punct::ExclaimEqual
        | Punct::LessEqual
        | Punct::GreaterEqual
        | Punct::Spaceship
        | Punct::AmpAmp
        | Punct::PipePipe
        | Punct::LessLess
        | Punct::LessLessEqual
        | Punct::GreaterGreaterEqual
        | Punct::PlusPlus
        | Punct::MinusMinus
        | Punct::Comma
        | Punct::CaretCaret => Ok(()),
    }
}

fn check_root_identifier(
    session: &RequalSession<'_, '_>,
    prev: Token,
    word: Symbol,
    opts: LexOptions,
    landing: bool,
    edit_at: Option<Loc>,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if prev.has(TokFlags::HAS_UCN) {
        return Err(R::QualifierGlues);
    }
    let symbols = session.ast.symbols();
    // Alternative operator tokens ([lex.digraph]/2) are reserved operators in
    // C++, never identifiers; in C mode they are ordinary identifiers.
    if !(opts.c.is_none() && alternative_token(word.as_str(symbols)).is_some()) {
        let keywords = session.keywords().ok_or(R::NoEvidence)?;
        let kw = keywords.get(word).ok_or(R::QualifierGlues)?;
        check_root_keyword(kw)?;
    }
    // For a file-spelled site, an active macro spelled like a keyword can
    // expand to a namespace/class name or empty, changing the boundary.
    if !landing && let Some(edit_at) = edit_at {
        for at in [prev.span.lo, edit_at] {
            match macro_state(session.ast, word, at)? {
                Some(MacroState::Undefined) => {}
                Some(MacroState::Defined(_)) => return Err(R::QualifierGlues),
                None => return Err(R::NoEvidence),
            }
        }
    }
    Ok(())
}

/// Builds the translation unit's language-mode keyword table, failing closed
/// on keywords whose active state depends on flags outside [`LexOptions`]
/// (`char8_t` under `-fno-char8_t`, `contract_assert` under `-fno-contracts`).
fn session_keywords(ast: &Ast) -> Option<Keywords> {
    let opts = ast.placement_lex_options?;
    let symbols = ast.symbols();
    let cxx11 = opts.std >= Std::Cxx11;
    let compat = if opts.clang19 { 19 } else { 22 };
    let mut kw = Keywords::with_std(symbols, opts.gnu, cxx11, false, compat);
    kw.remove(symbols, "char8_t");
    if opts.std < Std::Cxx20 {
        for k in CXX20_KEYWORDS {
            kw.remove(symbols, k);
        }
    }
    if let Some(c) = opts.c {
        kw.for_c(symbols, c, opts.gnu);
    } else if !cxx11 {
        for k in CXX11_KEYWORDS {
            kw.remove(symbols, k);
        }
    }
    Some(kw)
}

/// A leading `::` can start the operand of a C-style cast ([expr.cast]).
/// Compare the exact file locations of both sides of the parsed boundary.
fn cast_operand_boundaries(ast: &Ast) -> Box<[(Loc, Loc)]> {
    let extents = OnceCell::new();
    let mut boundaries: Vec<_> = ast
        .exprs
        .c_style_cast_type_closes()
        .filter(|&(_, close)| close.is_file())
        .filter_map(|(cast, close)| {
            let operand = ast.exprs.operand(cast);
            let (start, _) = extents.get_or_init(|| WrittenExtents::new(ast)).get(operand)?;
            start.is_file().then_some((close, start))
        })
        .collect();
    boundaries.sort_unstable();
    boundaries.dedup();
    boundaries.into_boxed_slice()
}

/// Exhaustive classification of every [`Kw`] (no wildcard arm): returns `Ok(())`
/// only for keywords after which an added leading `::` starts a new qualified
/// name without extending a `nested-name-specifier` or forming an ill-formed
/// construct. Contextual keywords (`final`, `override`, `import`, `module`,
/// `pre`, `post`, ...) and revertible/builtin traits are not in [`Kw`] and are
/// refused before reaching this match.
#[allow(clippy::too_many_lines, reason = "exhaustive match over every Kw variant")]
fn check_root_keyword(kw: Kw) -> Result<(), RequalReason> {
    match kw {
        // Decl-specifiers, storage-class, function, cv-qualifiers, access
        // specifiers, and declaration introducers that can precede a type,
        // base-specifier, using-directive nominee, or declarator-id and cannot
        // precede `::` as part of a nested-name-specifier.
        Kw::Auto
        | Kw::GnuAutoType
        | Kw::Const
        | Kw::Consteval
        | Kw::Constexpr
        | Kw::Constinit
        | Kw::Explicit
        | Kw::Export
        | Kw::Extern
        | Kw::Friend
        | Kw::Inline
        | Kw::Mutable
        | Kw::Namespace
        | Kw::Noreturn
        | Kw::Private
        | Kw::Protected
        | Kw::Public
        | Kw::Register
        | Kw::Restrict
        | Kw::Static
        | Kw::ThreadLocal
        | Kw::Typedef
        | Kw::Using
        | Kw::Virtual
        | Kw::Volatile
        | Kw::Extension
        // Elaborated type specifiers and `typename`: a written reference
        // immediately following these keywords opens a type or using-declarator
        // name whose `nested-name-specifier` accepts a leading `::`
        // ([dcl.type.elab], [temp.res.general], [namespace.udecl]).
        | Kw::Class
        | Kw::Enum
        | Kw::Struct
        | Kw::Typename
        | Kw::Union
        // Builtin simple-type-specifier keywords that can serve as a return or
        // variable type before a qualified declarator-id (`int ::ns::f()`).
        // `char8_t` is excluded (can be an identifier under `-fno-char8_t`).
        | Kw::Bool
        | Kw::Char
        | Kw::Char16
        | Kw::Char32
        | Kw::Double
        | Kw::Float
        | Kw::Int
        | Kw::Long
        | Kw::Short
        | Kw::Signed
        | Kw::Unsigned
        | Kw::Void
        | Kw::WChar
        // Statement, expression, constraint, and operator keywords that
        // directly introduce a type-id, expression, or conversion-type-id
        // accepting a leading `::`:
        // - `operator`: `::` is not overloadable ([over.oper]), so
        //   `operator ::ns::T()` and `operator::ns::T()` parse cleanly.
        // - `new` / `delete`: `new ::ns::T` and `delete ::ns::p` parse cleanly
        //   ([expr.new], [expr.delete]).
        | Kw::Case
        | Kw::CoAwait
        | Kw::CoReturn
        | Kw::CoYield
        | Kw::Delete
        | Kw::Do
        | Kw::Else
        | Kw::New
        | Kw::Operator
        | Kw::Requires
        | Kw::Return
        | Kw::Sizeof
        | Kw::Throw
        | Kw::GnuAlignof
        | Kw::Real
        | Kw::Imag => Ok(()),

        // Keywords that can glue or are ill-formed before `::` (`template`
        // disambiguator `x.template ::ns::f()`, `decltype` specifier), never
        // legally precede a bare qualified name, or depend on flags outside
        // `LexOptions`: fail closed.
        Kw::Template
        | Kw::Decltype
        | Kw::Alignas
        | Kw::Alignof
        | Kw::DataSizeof
        | Kw::Asm
        | Kw::Atomic
        | Kw::BitInt
        | Kw::Break
        | Kw::Catch
        | Kw::Char8
        | Kw::Concept
        | Kw::ConstCast
        | Kw::Continue
        | Kw::ContractAssert
        | Kw::Default
        | Kw::DynamicCast
        | Kw::False
        | Kw::Float128
        | Kw::Float16
        | Kw::Float32
        | Kw::Float64
        | Kw::StdFloat128
        | Kw::Float32x
        | Kw::Float64x
        | Kw::Bf16
        | Kw::ExtInt
        | Kw::Fp16
        | Kw::For
        | Kw::Goto
        | Kw::If
        | Kw::Int128
        | Kw::Noexcept
        | Kw::Nullptr
        | Kw::Nonnull
        | Kw::Nullable
        | Kw::NullUnspecified
        | Kw::NullableResult
        | Kw::GnuNull
        | Kw::ReinterpretCast
        | Kw::StaticAssert
        | Kw::StaticCast
        | Kw::Switch
        | Kw::This
        | Kw::True
        | Kw::Try
        | Kw::Typeid
        | Kw::Typeof
        | Kw::TypeofUnqual
        | Kw::While
        | Kw::Attribute
        | Kw::Declspec
        | Kw::Label
        | Kw::Complex
        | Kw::Imaginary
        | Kw::Decimal32
        | Kw::Decimal64
        | Kw::Decimal128
        | Kw::BuiltinOffsetof
        | Kw::BuiltinChooseExpr
        | Kw::Generic
        | Kw::BuiltinBitCast
        | Kw::BuiltinVaArg
        | Kw::BuiltinConvertVector
        | Kw::BuiltinHasAttribute
        | Kw::BuiltinFile
        | Kw::BuiltinFileName
        | Kw::BuiltinFunction
        | Kw::Func
        | Kw::FunctionName
        | Kw::PrettyFunction
        | Kw::BuiltinLine
        | Kw::BuiltinColumn
        | Kw::BuiltinSourceLocation
        | Kw::ArmStreaming
        | Kw::ArmStreamingCompatible
        | Kw::ArmIn
        | Kw::ArmOut
        | Kw::ArmInout
        | Kw::ArmPreserves
        | Kw::ArmAgnostic
        | Kw::ArmLocallyStreaming
        | Kw::ArmNew => Err(RequalReason::QualifierGlues),
    }
}

/// Finds the edit token and, when the file proves it, its preceding token.
fn written_token_neighbors(
    session: &RequalSession<'_, '_>,
    start: Loc,
) -> Result<(Token, Option<Token>), RequalReason> {
    use RequalReason as R;
    let (file, offset) = session.sm.offset_of(start).ok_or(R::NoEvidence)?;
    let base = Loc::from_raw(start.to_raw() - offset);
    let len = session.sm.file_len(file).ok_or(R::NoEvidence)?;
    let opts = session.ast.placement_lex_options.ok_or(R::NoEvidence)?;
    let mut cache = session.boundary_cache().tokens.borrow_mut();
    let tokens =
        cache.entry(base).or_insert_with(|| lex_boundary_tokens(session, file, base, len, opts));
    let pos = tokens.partition_point(|t| t.span.lo < start);
    let current = tokens.get(pos).filter(|t| t.span.lo == start).ok_or(R::NoEvidence)?;
    // Even at the start of the main buffer, a forced include can supply
    // the preceding token.
    let prev = pos.checked_sub(1).and_then(|i| tokens.get(i)).filter(|t| {
        t.span.hi <= start
            && t.kind != TokKind::Eod
            && is_live(session.sm, session.pp, base, t.span.lo)
    });
    Ok((*current, prev.copied()))
}

fn lex_boundary_tokens(
    session: &RequalSession<'_, '_>,
    file: FileId,
    base: Loc,
    len: u32,
    opts: LexOptions,
) -> Vec<Token> {
    let mut lex = Lexer::new_in_range(session.sm, session.ast.symbols(), file, 0..len, base, opts);
    lex.set_keep_comments(false);
    let mut tokens = Vec::new();
    loop {
        let token = lex.next();
        match token.kind {
            TokKind::Eof => break,
            TokKind::Punct(Punct::Hash) if token.has(TokFlags::START_OF_LINE) => {
                lex.set_in_directive(true);
                while !matches!(lex.next().kind, TokKind::Eod | TokKind::Eof) {}
                lex.set_in_directive(false);
                // An include or a conditional can change the previous token.
                tokens.push(Token { kind: TokKind::Eod, ..token });
            }
            _ => tokens.push(token),
        }
    }
    tokens
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum FoundKey {
    /// A real declaration pair `(canonical_entity, found_decl)`.
    Decl(DeclId, DeclId),
    /// An entity contributed exclusively by an installed synthetic using-declaration.
    Forwarded(DeclId, u32),
    /// A canonical namespace (`NsRef::Real` or `NsRef::New`) resolved by
    /// `LookupKind::Nested`, or a projected `NsRef::New` namespace encountered
    /// in any lookup.
    Namespace(NsRef),
}

impl FoundKey {
    pub(super) fn entity_decl(self) -> Option<DeclId> {
        match self {
            Self::Decl(decl, _) | Self::Forwarded(decl, _) | Self::Namespace(NsRef::Real(decl)) => {
                Some(decl)
            }
            Self::Namespace(NsRef::New(_)) => None,
        }
    }

    pub(super) fn direct_real(self) -> Option<DeclId> {
        match self {
            Self::Decl(decl, found) if decl == found => Some(decl),
            Self::Namespace(NsRef::Real(decl)) => Some(decl),
            _ => None,
        }
    }
}

fn found_set(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    kind: LookupKind,
    found: &NsLookupResult,
) -> Option<Vec<FoundKey>> {
    let NsLookupResult::Found(entries) = found else { return None };
    let mut result: Vec<_> = entries
        .iter()
        .map(|e| found_key(ast, lookup, kind, e.decl, e.found))
        .collect::<Option<_>>()?;
    result.sort_unstable();
    result.dedup();
    Some(result)
}

fn positioned_found_set(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    kind: LookupKind,
    positioned: &PositionedLookup,
) -> Option<Vec<FoundKey>> {
    let mut result = match &positioned.found {
        NsLookupResult::Ambiguous(_) => return None,
        NsLookupResult::NotFound => Vec::new(),
        NsLookupResult::Found(entries) => entries
            .iter()
            .map(|e| {
                if let Some(mark) = positioned.forwarded.iter().find(|mark| mark.decl == e.decl) {
                    return Some(FoundKey::Forwarded(
                        canonical_shadow_target(ast, e.decl),
                        mark.forwarder,
                    ));
                }
                found_key(ast, lookup, kind, e.decl, e.found)
            })
            .collect::<Option<Vec<_>>>()?,
    };
    for &ns in &positioned.new_namespaces {
        result.push(FoundKey::Namespace(ns));
    }
    if result.is_empty() {
        return None;
    }
    result.sort_unstable();
    result.dedup();
    Some(result)
}

fn forwarded_found_set(
    mut keys: Vec<FoundKey>,
    role: RefRole,
    declarative: bool,
) -> Option<Vec<FoundKey>> {
    if !keys.iter().any(|key| matches!(key, FoundKey::Forwarded(..))) {
        return Some(keys);
    }
    if role == RefRole::UsingDecl {
        return None;
    }
    if declarative || matches!(role, RefRole::Redecl | RefRole::SpecTarget) {
        keys.retain(|key| !matches!(key, FoundKey::Forwarded(..)));
    } else {
        for key in &mut keys {
            if let FoundKey::Forwarded(entity, _) = *key {
                *key = FoundKey::Decl(entity, entity);
            }
        }
        keys.sort_unstable();
        keys.dedup();
    }
    (!keys.is_empty()).then_some(keys)
}

fn found_set_matches(
    lookup: &NamespaceLookupAt<'_, '_>,
    kind: LookupKind,
    after_set: &[FoundKey],
    expected: &[FoundKey],
) -> bool {
    if after_set == expected {
        return true;
    }
    match (kind, expected, after_set) {
        (
            LookupKind::Nested,
            [FoundKey::Namespace(NsRef::Real(orig))],
            [FoundKey::Namespace(after_ns)],
        ) => namespace_matches_original(lookup, *orig, *after_ns),
        (LookupKind::Namespace, [FoundKey::Decl(orig, found)], [FoundKey::Namespace(after_ns)])
            if orig == found =>
        {
            lookup.projected_namespace_target(*orig) == Ok(*after_ns)
        }
        _ => false,
    }
}

fn namespace_matches_original(
    lookup: &NamespaceLookupAt<'_, '_>,
    orig: DeclId,
    after_ns: NsRef,
) -> bool {
    if after_ns == NsRef::Real(orig) {
        return true;
    }
    if lookup.split_namespace_contains(after_ns, orig) {
        return true;
    }
    matches!(after_ns, NsRef::Real(_)) && lookup.namespace(NsRef::Real(orig)) == Ok(after_ns)
}

fn found_key(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    kind: LookupKind,
    decl: DeclId,
    found: DeclId,
) -> Option<FoundKey> {
    let found_kind = ast.decls.get(found).kind();
    if kind == LookupKind::Nested
        && matches!(found_kind, DeclKind::Namespace | DeclKind::NamespaceAlias)
    {
        let target = lookup.namespace(NsRef::Real(found)).ok()?;
        return Some(FoundKey::Namespace(target));
    }
    let decl = ast.indirect_field_leaf(decl).unwrap_or(decl);
    let raw = match found_kind {
        DeclKind::UsingShadow | DeclKind::NamespaceAlias => found,
        DeclKind::IndirectField => ast.first(ast.indirect_field_leaf(found).unwrap_or(found)),
        _ => ast.first(found),
    };
    Some(FoundKey::Decl(ast.first(decl), raw))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::front_end::{FrontEndOptions, run_front_end};

    #[test]
    fn written_terminal_skips_dtor_companions_and_keeps_pseudo_dtor() {
        let src = concat!(
            "namespace legacy::detail { struct Item { ~Item() {} }; }\n",
            "namespace legacy {\n",
            "  struct Wrapper {\n",
            "    detail::Item member;\n",
            "    void destroy() { member.detail::Item::~Item(); }\n",
            "  };\n",
            "}\n",
            "namespace qual_ns {\n",
            "  struct Node { ~Node() {} };\n",
            "  using NodeAlias = Node;\n",
            "}\n",
            "namespace scalar_ns { using ScalarAlias = int; }\n",
            "void f(qual_ns::Node *np, int *ip) {\n",
            "  np->qual_ns::Node::~NodeAlias();\n",
            "  ip->scalar_ns::ScalarAlias::~ScalarAlias();\n",
            "}\n",
        );
        let dir =
            std::env::temp_dir().join(format!("kiln-requal-dtor-comp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.cpp");
        std::fs::write(&path, src).unwrap();
        let args = [
            "-std=c++17".to_owned(),
            "-fsyntax-only".to_owned(),
            path.to_str().unwrap().to_owned(),
        ];
        let opts = FrontEndOptions {
            written_refs: true,
            decl_extents: true,
            pp_record: true,
            ..FrontEndOptions::default()
        };
        let rep = run_front_end("kiln++", &args, opts, |fe| {
            let ast = fe.ast;
            let refs = &ast.written_refs;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let at = |needle: &str| {
                let off = u32::try_from(src.find(needle).unwrap()).unwrap();
                fe.sm.loc(fe.main_file.unwrap(), off)
            };
            let find_row = |loc: Loc, role: RefRole| {
                refs.iter()
                    .find(|(_, r)| r.range.lo == loc && r.role == role)
                    .map_or_else(|| panic!("missing {role:?} row at {loc:?}"), |(id, _)| id)
            };

            // 1. Repro: member.detail::Item::~Item()
            let detail_nns = find_row(at("detail::Item::~Item"), RefRole::Nns);
            let item_nns = find_row(at("Item::~Item"), RefRole::Nns);
            let item_mem = find_row(at("::~Item()").with_offset(3), RefRole::Member);
            let item_comp = find_row(at("::~Item()").with_offset(3), RefRole::Type);
            assert_eq!(refs.dtor_primary(item_comp), Some(item_mem));
            assert_eq!(refs.dtor_companion(item_mem), Some(item_comp));
            assert_eq!(session.written_terminal(detail_nns), item_mem);
            assert_eq!(session.written_terminal(item_nns), item_mem);
            assert_eq!(session.written_terminal(item_mem), item_mem);

            // 2. Alias-qualified class dtor with InPrefix companion:
            // np->qual_ns::Node::~NodeAlias()
            let qns_nns = find_row(at("qual_ns::Node::~NodeAlias"), RefRole::Nns);
            let node_nns = find_row(at("Node::~NodeAlias"), RefRole::Nns);
            let alias_mem = find_row(at("~NodeAlias").with_offset(1), RefRole::Member);
            let alias_comp = find_row(at("~NodeAlias").with_offset(1), RefRole::Type);
            assert_eq!(refs.dtor_primary(alias_comp), Some(alias_mem));
            assert_eq!(refs.get(alias_comp).qualifier.link(), QualLink::Entry(qns_nns));
            // Must follow qual_ns -> Node -> member(~NodeAlias), NOT jump to companion type.
            assert_eq!(session.written_terminal(qns_nns), alias_mem);
            assert_eq!(session.written_terminal(node_nns), alias_mem);

            // 3. Genuine scalar pseudo-destructor:
            // ip->scalar_ns::ScalarAlias::~ScalarAlias()
            let sns_nns = find_row(at("scalar_ns::ScalarAlias::~ScalarAlias"), RefRole::Nns);
            let pseudo_tilde = find_row(at("~ScalarAlias").with_offset(1), RefRole::Type);
            assert_eq!(refs.dtor_primary(pseudo_tilde), None);
            assert!(!refs.is_dtor_companion(pseudo_tilde));
            assert_eq!(session.written_terminal(sns_nns), pseudo_tilde);
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(rep.errors, 0, "{:?}", rep.first_error);
    }

    #[test]
    fn fn_and_var_directive_after_explicit_spec_classify_as_instantiation() {
        let src = concat!(
            "namespace outer {\n",
            "  template<class T> void fn(T) {}\n",
            "  template<class T> int vt = 0;\n",
            "}\n",
            "template<> void outer::fn<int>(int) {}\n",
            "template void outer::fn<int>(int);\n",
            "template<> int outer::vt<int> = 1;\n",
            "template int outer::vt<int>;\n",
        );
        let dir = std::env::temp_dir().join(format!("kiln-requal-fn-dir-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.cpp");
        std::fs::write(&path, src).unwrap();
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            path.to_str().unwrap().to_owned(),
        ];
        let opts = FrontEndOptions {
            written_refs: true,
            decl_extents: true,
            pp_record: true,
            ..FrontEndOptions::default()
        };
        let rep = run_front_end("kiln++", &args, opts, |fe| {
            let ast = fe.ast;
            let refs = &ast.written_refs;
            let outer = ast.symbols().intern("outer");
            let find_spec = |needle: &str| {
                let off = u32::try_from(src.find(needle).unwrap() + "outer::".len()).unwrap();
                let loc = fe.sm.loc(fe.main_file.unwrap(), off);
                refs.iter()
                    .find(|(_, r)| r.range.lo == loc && r.role == RefRole::SpecTarget)
                    .unwrap_or_else(|| panic!("missing SpecTarget for {needle}"))
            };
            let (fn_spec_id, fn_spec_row) = find_spec("outer::fn<int>(int) {}");
            let (fn_dir_id, fn_dir_row) = find_spec("outer::fn<int>(int);");
            let (vt_spec_id, vt_spec_row) = find_spec("outer::vt<int> = 1;");
            let (vt_dir_id, vt_dir_row) = find_spec("outer::vt<int>;");

            assert!(ast.decls.get(refs.declared(fn_dir_id).unwrap()).misc().expl_inst_directive());
            assert!(ast.decls.get(refs.declared(vt_dir_id).unwrap()).misc().expl_inst_directive());
            assert_eq!(
                declarative_spelling(ast, fn_spec_id, fn_spec_row, false, false, &[outer]),
                DeclarativeSpelling::QualifiedSpecialization { rooted: false }
            );
            assert_eq!(
                declarative_spelling(ast, fn_dir_id, fn_dir_row, false, false, &[outer]),
                DeclarativeSpelling::QualifiedInstantiation
            );
            assert_eq!(
                declarative_spelling(ast, vt_spec_id, vt_spec_row, false, false, &[outer]),
                DeclarativeSpelling::QualifiedSpecialization { rooted: false }
            );
            assert_eq!(
                declarative_spelling(ast, vt_dir_id, vt_dir_row, false, false, &[outer]),
                DeclarativeSpelling::QualifiedInstantiation
            );
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(rep.errors, 0, "{:?}", rep.first_error);
    }

    #[test]
    fn root_punct_and_keyword_tables_cover_digraphs_splices_and_standards() {
        let cxx26 = LexOptions::new(Std::Cxx26);
        let cxx98 = LexOptions::new(Std::Cxx98);
        let mut no_dg = LexOptions::new(Std::Cxx98);
        no_dg.digraphs = false;

        // Always refused when adding `::` (even when separated):
        for punct in [
            Punct::Greater,
            Punct::GreaterGreater,
            Punct::RParen,
            Punct::RSquare,
            Punct::SpliceClose,
            Punct::ColonColon,
            Punct::Hash,
            Punct::HashHash,
        ] {
            assert_eq!(
                check_root_punct(punct, cxx26, true),
                Err(RequalReason::QualifierGlues),
                "{punct:?} separated"
            );
            assert_eq!(
                check_root_punct(punct, cxx26, false),
                Err(RequalReason::QualifierGlues),
                "{punct:?} adjacent"
            );
        }

        // Adjacent-only lexical glue cases:
        assert_eq!(check_root_punct(Punct::Colon, cxx26, false), Err(RequalReason::QualifierGlues));
        assert_eq!(check_root_punct(Punct::Colon, cxx26, true), Ok(()));
        assert_eq!(
            check_root_punct(Punct::SpliceOpen, cxx26, false),
            Err(RequalReason::QualifierGlues)
        );
        assert_eq!(check_root_punct(Punct::SpliceOpen, cxx26, true), Ok(()));
        assert_eq!(
            check_root_punct(Punct::Percent, cxx26, false),
            Err(RequalReason::QualifierGlues)
        );
        assert_eq!(check_root_punct(Punct::Percent, cxx26, true), Ok(()));
        assert_eq!(check_root_punct(Punct::Percent, no_dg, false), Ok(()));
        assert_eq!(check_root_punct(Punct::Less, cxx98, false), Err(RequalReason::QualifierGlues));
        assert_eq!(check_root_punct(Punct::Less, cxx98, true), Ok(()));
        assert_eq!(check_root_punct(Punct::Less, cxx26, false), Ok(()));
        assert_eq!(check_root_punct(Punct::Less, no_dg, false), Ok(()));

        // Key keyword classifications:
        for ok in [
            Kw::Friend,
            Kw::Constexpr,
            Kw::Consteval,
            Kw::Constinit,
            Kw::Public,
            Kw::Protected,
            Kw::Private,
            Kw::Operator,
            Kw::New,
            Kw::Delete,
            Kw::Typename,
            Kw::Requires,
            Kw::CoAwait,
            Kw::CoReturn,
            Kw::CoYield,
        ] {
            assert_eq!(check_root_keyword(ok), Ok(()), "{ok:?}");
        }
        for glued in [
            Kw::Template,
            Kw::Decltype,
            Kw::Char8,
            Kw::ContractAssert,
            Kw::Concept,
            Kw::Alignof,
            Kw::Noexcept,
            Kw::This,
            Kw::True,
            Kw::False,
            Kw::Nullptr,
            Kw::Goto,
        ] {
            assert_eq!(check_root_keyword(glued), Err(RequalReason::QualifierGlues), "{glued:?}");
        }
    }
}
