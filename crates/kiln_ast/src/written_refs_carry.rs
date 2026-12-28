//! Stage 5: the written-reference table in snapshots (spec/ast.md
//! §18.10.1, §17).
//!
//! The table is written after the AST as one length-prefixed section, so
//! a restoring compilation that does not record skips it without decoding
//! anything. Recording off at the snapshot writes the empty section (its
//! length, 0: one byte), and the snapshot is otherwise the one a compiler
//! without the table writes.
//!
//! | field | class |
//! |---|---|
//! | `entries`, `pending`, `extra`, `adl_sets`, `udir_cache`, `designators` | state: the main table, its pending patches and provenance |
//! | `route_sets`, `route_names`, `route_items`, `udir_chains`, `udir_chain_items`, `qual_paths` | state: interned lookup routes and their directive and namespace paths (§18.16.4) |
//! | `single_route_index`, `empty_route_index`, `route_index`, `udir_chain_index`, `qual_path_index` | rebuilt from the route and path pools |
//! | `route_selection_keys` | rebuilt from the declaration arena when the translation unit is finished |
//! | `specs` (dropped rows included, so `SpecRefId`s stay), `spec_nodes`, `spec_udirs`, `pattern_udir_paths` | state: the per-specialization table, its pattern nodes and their using-directive provenance |
//! | `unrecorded` | state |
//! | `spec_misses` | state: the rows no recording site could place (§18.9.4 "Misses", WP-3919) |
//! | `selection.suspended_instantiations` | state: the instantiations and cache fills made in quiet windows (§18.19, WP-5165), added to by the consumer |
//! | `selection.image_entries` | state: entry runs imported from module declaration images (§18.19, WP-5165) |
//! | `selection.arg_lists` | state: parsed template argument list spans `(head, lo, hi)` (§18.19, WP-5165) |
//! | `selection.quiet_depth` | transient: the open quiet windows, none at rest |
//! | `selection.unit_errors` | transient: set when the consumer's unit is finished (§18.19) |
//! | `instantiation` | transient: restored observers start with an artifact gap (§18.20) |
//! | `leads` | state: the leading `::` and `~` tokens (WP-2326), the closing `]`/`)` of an `operator` entry (WP-2820) and a friend specialization's `<` and `>` (WP-3008) |
//! | `reflect_operands` | state: the entries that name the operand of a `^^` (§18.4.1, WP-5560) |
//! | `dtor_companions` | state: companion destructor `Type` rows linked to their primary destructor `Member`/`Expr` rows (§18.4, WP-4721) |
//! | `elaborated_tags` | state: the `Type` rows without a route set that name the tag of an elaborated-type-specifier (§18.16.1, WP-5689) |
//! | `pseudo_dtors` | state: the written qualifier and destroyed type's name of each qualified `CXXPseudoDestructorExpr` (§18.11.1, WP-5579) |
//! | `formed.rows`, `formed.classes`, `formed.reasons` (as `formed_rows`, `formed_classes`, `formed_reasons`) | state: what each class or alias template-id row formed (§18.12.10 (b), WP-5450) |
//! | `formed.max_decl` | rebuilt from `formed.classes` |
//! | `candidates.rows`, `candidates.token_less` (as `candidate_rows`, `candidate_token_less`) | state: the ordinary candidates of the resolved calls and operators (§18.13.11, WP-5763); token-less ids follow the compaction. The argument-dependent part is in `adl_sets` |
//! | `udir_candidates`, `token_less_udir_candidates` | state: the candidate routes through using-directives of the ordinary lookups of non-dependent calls, operators and literal operators (§18.16.7, WP-5417); token-less ids follow the compaction |
//! | `def_only` | state: the definition-only routes of member-access qualifier components (§18.16.9, WP-5764) |
//! | `object_lookups.sites` (as `object_sites`) | state: what instantiations find in the object's class for the first name of a member-access qualifier (§18.16.10, WP-5770), added to by the consumer |
//! | `object_lookups.members`, `object_lookups.seen` | rebuilt from the entries and the rows of `object_sites` |
//! | `found_rows`, `found_sets`, `found_decls` | state: the found sets of the dependent entries (§18.12, WP-2472) |
//! | `groups`, `group_decls` | state: the declarator groups that share an entry (§18.3.1, WP-3144) |
//! | `proto_param_owners` | state: canonical text-owning declarations of function-prototype `ParmVar`s (§18.3.2, WP-4702) |
//! | `member_default_spec_owners` | state: specialization row owners of instantiated member template NTTP defaults (§18.11.1, §18.16, WP-5037) |
//! | `pending_proto_params` | transient: parse-time unclaimed function-prototype `ParmVar`s inside non-owning lexical scopes; never carried (§18.3.2) |
//! | `search.pool`, `search.rows`, `search.spec_rows` (as `search_pool`, `search_rows`, `spec_search_rows`) | state: the operator name searches (§18.13.10, WP-3849) |
//! | `subst.on` (as `keys_on`), `subst.keys`, `subst.rows`, `subst.root_spans`, `subst.root_slots`, `subst.expanded_nodes` | state: the substitution keys, their rows and their roots (§18.14, WP-3540, WP-3541); `keys_on` records whether the producer recorded keys |
//! | `marks.on`, `marks.rows`, `marks.spec_rows`, `marks.inst_decls` (as `marks_on`, `marks`, `spec_marks`, `inst_decls`) | state: the lookup-time marks (§18.17, WP-3918); `marks_on` records whether the producer recorded them |
//! | `marks.directives`, `marks.block` | rebuilt from the declaration arena when the parse ends |
//! | `subst.deduction_passed` (as `subst_deduction_passed`) | state: the `Deduction` step identities some attempt substituted without failure (§18.14.12, WP-5001), so that a consumer's failed attempt at one of them is `diverged` |
//! | `subst.deduction_failed_regions` (as `subst_deduction_failed_regions`) | state: the regions the carried `Deduce`-step `Failed` keys failed in (§18.14.12, WP-5001), so that a consumer's pass contradicts a key only when it substituted one of them |
//! | `subst.judged_checks` (as `subst_judged_checks`) | state: the completed constraint checks found to select nothing without a token, trivial or with a key that an image left out (§18.14.4, WP-6214) |
//! | `subst.key_skips`, `subst.skipped_names`, `subst.skip_stops`, `subst.key_exempt` (as `subst_key_skips`, `subst_skipped_names`, `subst_skip_stops`, `subst_key_exempt`) | state: what each key skipped and behind which failed requirement, could not record or reached at an exempt place (§18.14.11, §18.14.15, WP-5745, WP-6249) |
//! | `subst.inst_caller_events` (as `subst_inst_caller_events`) | state: the attempt events each instantiation gave its caller, which a reuse gives its own (§18.9.3, WP-4987) |
//! | `subst.attempts` | rebuilt from the closures' owners at the first use after a restore (§18.14.3, WP-5613) |
//! | `subst.not_completed`, `subst.withheld_defaults`, `subst.withheld_runs`, `subst.inert_key_commits`, `subst.dependent_no_account_commits`, `subst.failed_run_no_remark`, `subst.extent_charges`, `subst.conserved_certified`, `subst.late_charges`, `subst.late_work` | the parse's own counts, not carried (a restore starts at 0) |
//! | `adl_index`, `spec_seen`, `spec_miss_seen`, `found_index`, `subst.index`, `search.index` | rebuilt from `adl_sets`, the live rows of `specs`, `found_sets`, `subst.keys` and `search.pool` |
//! | `dependent_type_qualifiers` | not carried: the parse-time qualifier links proven to denote dependent types. The set only grows within a translation unit (a rollback drops the links of the entries it truncates), no snapshot serializes it, and its keys are never reused by a later parse |
//! | `inst_target`, `spec_pending`, `spec_last`, `spec_key`, `last_naming`, `last_found`, `colons`, `subst.pending`, `subst.last` | transient: scratch of one declaration or one instantiation, empty at rest |
//! | `on` | the restoring compilation's own option |

use std::collections::HashMap;

use kiln_snap::{Reader, SnapError, Writer};
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::candidates::CandidateTable;
use super::formed::FormedTable;
use super::made_by::MadeBy;
use super::object_lookup::ObjectLookupTable;
use super::pseudo_dtor::{PseudoDtorLink, links_ok};
use super::search::SearchTable;
use super::skips::{KeySkipRec, stops_ok};
use super::template_id::TemplateIdTable;
use super::{
    AdlReach, AdlSet, AdlSetId, CallerEvent, CauseIndices, DeclGroupRec, DeduceRegion,
    DeduceRegions, DeductionExtra, DeductionInput, DeductionInputId, DeductionParamInput,
    DeductionParamKind, DefOnlyRoutes, DelegationRole, ExemptReach, ExtentChargeEvent,
    ExtentDropDeclKind, ExtentDropHolder, FOUND_INCOMPLETE_UNSEARCHED, FailReason, FoundDecl,
    FoundKey, FoundSetId, FoundSetRec, InstReach, KeySpelling, KnownDivergence, ObjectSite,
    OperSearch, OperSearchId, OuterBoundEntry, PatternNode, PlaceIncomplete, QualLink, QualPath,
    QualStep, REF_ADL_REACH_MASK, REF_CALL_HELD, REF_DEPENDENT, REF_DEPENDENT_CALL,
    REF_DEPENDENT_TYPE_MEMBER, REF_EXTRA_MASK, REF_FOLDED_OPERAND, REF_GROUP,
    REF_WOULD_BE_DEPENDENT, ROUTES_AMBIGUOUS, ROUTES_COMPLETE, RefExtra, RefLead, RefRole,
    RefUdirPath, RegionSpan, RootSlot, RootTag, Route, RouteKind, RouteSetId, RouteSetKey,
    RouteSetRec, SPEC_DEAD, SelectionCoverageState, SelectionPlace, SkipStop, SkippedName,
    SmallIds, SpecMiss, SpecRef, SpecRefId, SubstDelegation, SubstFail, SubstKey, SubstKeyId,
    SubstKind, SubstOutcome, SubstRef, SubstTable, TID_FLAGS_MASK, TOKEN_LESS_DEAD,
    TOKEN_LESS_DEPENDENT, TemplateIdRecognition, TokenLessCause, TokenLessId, TokenLessKey,
    TokenLessSelection, UdirChainId, UdirChainRec, UdirPath, Unrecorded, WrittenRef, WrittenRefId,
    WrittenRefs,
};
use crate::Ast;
use crate::decl::DeclKind;
use crate::ids::{ArgListId, DeclId, ExprId, StmtId, TemplateParamListId};
use crate::names::{DeclName, DeclNameKind};

/// The snapshot form of a recorded table: its state fields, each map as
/// its entries sorted by key (so the bytes do not depend on hashing).
#[derive(Clone, Debug, Default, kiln_snap::Snap)]
pub struct WrittenRefsSection {
    entries: Vec<WrittenRef>,
    declared: Vec<(WrittenRefId, DeclId)>,
    pending: Vec<(ExprId, WrittenRefId)>,
    extra: Vec<(WrittenRefId, RefExtra)>,
    adl_sets: Vec<AdlSet>,
    route_sets: Vec<RouteSetRec>,
    route_names: Vec<DeclName>,
    route_items: Vec<Route>,
    udir_chains: Vec<UdirChainRec>,
    udir_chain_items: Vec<DeclId>,
    qual_paths: Vec<Box<[QualStep]>>,
    udir_cache: Vec<((DeclId, DeclId), Option<DeclId>)>,
    designators: Vec<(Loc, WrittenRefId)>,
    specs: Vec<SpecRef>,
    spec_nodes: Vec<(PatternNode, WrittenRefId)>,
    spec_udirs: Vec<((WrittenRefId, DeclId), DeclId)>,
    pattern_udir_paths: Vec<((WrittenRefId, DeclId), RefUdirPath)>,
    spec_ord_routes: Vec<((WrittenRefId, DeclId), RouteSetId)>,
    /// The candidate routes through using-directives of non-dependent
    /// calls and operators, sorted by entry (§18.16.7, WP-5417).
    udir_candidates: Vec<(WrittenRefId, RouteSetId)>,
    /// The same for live token-less selections, by their carried ids.
    token_less_udir_candidates: Vec<(TokenLessId, RouteSetId)>,
    /// The definition-only routes of member-access qualifier components,
    /// strictly sorted by entry (§18.16.9, WP-5764).
    def_only: Vec<(WrittenRefId, DefOnlyRoutes)>,
    /// The sites of the object-class lookups and their rows, strictly
    /// sorted by entry (§18.16.10, WP-5770).
    object_sites: Vec<(WrittenRefId, ObjectSite)>,
    unrecorded: Vec<Unrecorded>,
    leads: Vec<RefLead>,
    /// Companion destructor `Type` rows linked to their primary destructor
    /// `Member`/`Expr` rows, strictly sorted by `(companion, primary)` with
    /// `primary < companion` (§18.4, WP-4721).
    dtor_companions: Vec<(WrittenRefId, WrittenRefId)>,
    /// The `Type` rows without a route set that name the tag of an
    /// elaborated-type-specifier, strictly sorted (§18.16.1, WP-5689).
    elaborated_tags: Vec<WrittenRefId>,
    /// The written qualifier and destroyed type's name of each qualified
    /// `CXXPseudoDestructorExpr`, strictly sorted by expression
    /// (§18.11.1, WP-5579).
    pub(super) pseudo_dtors: Vec<(ExprId, PseudoDtorLink)>,
    reflect_operands: Vec<WrittenRefId>,
    /// The class or alias template-id rows, one bit per row (bit `i` of
    /// word `i / 64`, no trailing zero word; §18.12.10 (b), WP-5450).
    formed_rows: Vec<u64>,
    /// The class or enumeration each formed, strictly sorted by row.
    formed_classes: Vec<(WrittenRefId, DeclId)>,
    /// The rows that formed no class (0) or failed (1), strictly sorted
    /// by row. A marked row in neither list formed a dependent type.
    formed_reasons: Vec<(WrittenRefId, u8)>,
    /// The ordinary candidates of the resolved calls and operators, strictly
    /// sorted by row (§18.13.11, WP-5763).
    candidate_rows: Vec<(WrittenRefId, FoundSetId)>,
    /// The same for live token-less selections, by their carried ids.
    candidate_token_less: Vec<(TokenLessId, FoundSetId)>,
    found_rows: Vec<(WrittenRefId, FoundSetId)>,
    found_sets: Vec<FoundSetRec>,
    found_decls: Vec<FoundDecl>,
    groups: Vec<DeclGroupRec>,
    group_decls: Vec<DeclId>,
    /// The producer recorded substitution keys (§18.14).
    keys_on: bool,
    subst_keys: Vec<SubstKey>,
    subst_rows: Vec<SubstRef>,
    /// Per key, its root's run of `subst_root_slots` (§18.14.10).
    subst_root_spans: Vec<(u32, u32)>,
    subst_root_slots: Vec<RootSlot>,
    /// Per key, its delegations' run of `subst_delegations` (WP-4245 D1a).
    subst_delegation_spans: Vec<(u32, u32)>,
    subst_delegations: Vec<SubstDelegation>,
    /// Per-delegation role tag parallel to `subst_delegations` (§18.14.12, WP-5479).
    subst_delegation_roles: Vec<DelegationRole>,
    /// Parse-time region spans per written declaration (sorted by `DeclId`).
    subst_regions: Vec<(DeclId, (u32, u16))>,
    subst_region_spans: Vec<RegionSpan>,
    /// Explicit outer-bound records per member partial (sorted by `DeclId`,
    /// WP-4245 D7).
    subst_outer_bound: Vec<(DeclId, (u32, u32))>,
    subst_outer_bound_entries: Vec<OuterBoundEntry>,
    /// Sparse per-key region declaration overrides (sorted by `SubstKeyId`).
    subst_key_region_decl: Vec<(SubstKeyId, DeclId)>,
    /// Sparse per-key spelling records (sorted by `SubstKeyId`; §18.14.13,
    /// WP-5118).
    subst_key_spelling: Vec<(SubstKeyId, KeySpelling)>,
    /// Sparse per-key foreign row counts (sorted by `SubstKeyId`).
    subst_key_foreign: Vec<(SubstKeyId, u16)>,
    /// Sparse per-key miss counts (sorted by `SubstKeyId`).
    subst_key_misses: Vec<(SubstKeyId, u16)>,
    /// Failed attempts, sorted by key id.
    subst_key_failures: Vec<(SubstKeyId, SubstFail)>,
    /// Keys whose recorded attempts diverged, sorted by key id.
    subst_key_diverged: Vec<SubstKeyId>,
    /// `Deduction` step identities some attempt substituted without failure,
    /// strictly sorted (§18.14.12, WP-5001).
    subst_deduction_passed: Vec<SubstDelegation>,
    /// The regions `Deduce`-step `Failed` keys failed in, as tagged
    /// identities, strictly sorted (§18.14.12, WP-5001).
    subst_deduction_failed_regions: Vec<SubstDelegation>,
    /// The completed constraint checks found to select nothing without a
    /// token, whose answer no key has, strictly sorted (§18.14.4, WP-6214).
    subst_judged_checks: Vec<(DeclId, ArgListId)>,
    /// After-failure suffix lengths of not-reached runs, sorted by key id.
    subst_key_after_failure: Vec<(SubstKeyId, u32)>,
    /// Sparse per-key not-reached runs (sorted by `SubstKeyId`).
    subst_key_not_reached_spans: Vec<(SubstKeyId, (u32, u32))>,
    subst_key_not_reached: Vec<WrittenRefId>,
    /// Sparse per-key reach-short runs (sorted by `SubstKeyId`, WP-4245 D8).
    subst_key_reach_short_spans: Vec<(SubstKeyId, (u32, u32))>,
    subst_key_reach_short: Vec<WrittenRefId>,
    /// What each key skipped or could not record, sorted by key id, and the
    /// pool of the skipped places, tiled by the records (§18.14.15, WP-5745).
    subst_key_skips: Vec<(SubstKeyId, KeySkipRec)>,
    subst_skipped_names: Vec<SkippedName>,
    /// The failed requirements some of those places stand behind, tiled by
    /// the same records (WP-6249).
    subst_skip_stops: Vec<SkipStop>,
    /// The keys each key reached at a place its certificate leaves out,
    /// sorted by key id (§18.14.11, WP-5745).
    subst_key_exempt: Vec<(SubstKeyId, Vec<ExemptReach>)>,
    /// Selection-place to key links, strictly sorted by `(place, key)`
    /// (§18.14.12, WP-4790, WP-4981).
    subst_place_attempts: Vec<(SelectionPlace, SubstKeyId)>,
    /// Per-link [`DelegationRole`] parallel to `subst_place_attempts`
    /// (§18.14.12, WP-5479).
    subst_place_attempt_roles: Vec<DelegationRole>,
    /// Function-template deduction-input provenance records, live records only,
    /// compacted (§18.14.12, WP-5232).
    subst_deduction_inputs: Vec<DeductionInput>,
    /// Per-parameter provenance pool referenced by `subst_deduction_inputs`.
    subst_deduction_input_params: Vec<DeductionParamInput>,
    /// Operand `ExprId` pool referenced by `subst_deduction_input_params`.
    subst_deduction_input_operands: Vec<ExprId>,
    /// Carried `PLACE_INCOMPLETE` flags per `Deduction`/`PartialMatch` key,
    /// strictly sorted by `SubstKeyId`, stored as raw wire bytes so unknown
    /// reason tags fail closed to [`PlaceIncomplete::Unplaced`] (§18.14.12,
    /// WP-4790).
    subst_place_incomplete: Vec<(SubstKeyId, u8)>,
    /// The made-by links of template-keyed `specs()` rows (kind bits and
    /// sorted makers), live rows only, strictly sorted by row (§18.14.12,
    /// WP-5087).
    subst_spec_made_by: Vec<(SpecRefId, MadeBy)>,
    /// The made-by links of template-held token-less rows (kind bits,
    /// `unkeyed` marks and sorted makers), by live token-less index,
    /// strictly sorted (§18.14.12, WP-5087).
    subst_token_less_made_by: Vec<(TokenLessId, MadeBy)>,
    /// Carried AST/token head locations for pattern-place nodes, strictly
    /// sorted by `PatternNode` (§18.14.12, WP-4790).
    subst_pattern_heads: Vec<(PatternNode, Loc)>,
    /// The caller events of each instantiation, strictly sorted by
    /// `(entity, reach)`, each list non-empty and in the order given, an
    /// edge at most once (§18.9.3, WP-4987).
    subst_inst_caller_events: Vec<((DeclId, InstReach), Vec<CallerEvent>)>,
    /// Produced substitution keys handed on by each function template
    /// specialization's signature substitution, strictly sorted by
    /// specialization `DeclId`, each list non-empty and duplicate-free
    /// (§18.14.12, WP-5479).
    subst_fn_sig_keys: Vec<(DeclId, Vec<SubstKeyId>)>,
    /// Sorted.
    expanded_nodes: Vec<PatternNode>,
    /// Token-less selections (§18.15, WP-3706), live rows only.
    token_less: Vec<TokenLessSelection>,
    /// Definition-context ordinary lookup routes of dependent range-for
    /// statements, sorted by `(pattern_stmt, candidate_first_decl)`
    /// (§18.15.2, WP-4786).
    stmt_ord_routes: Vec<((StmtId, DeclId), RouteSetId)>,
    /// Using-directives of dependent range-for definition-context candidates,
    /// sorted by `(pattern_stmt, candidate_first_decl)` (§18.15.2, WP-4786).
    stmt_udirs: Vec<((StmtId, DeclId), DeclId)>,
    /// Still-dependent rebuilt range-for statement origins, sorted by rebuilt
    /// `StmtId` (§18.15.2, WP-4786).
    stmt_pattern_origins: Vec<(StmtId, StmtId)>,
    /// Unit-level known deliberate divergences from Clang, in recording order
    /// (§18.15.6, WP-3824 / WP-4786).
    known_divergences: Vec<KnownDivergence>,
    /// Friend template-head written-reference ranges (`(head, start, len)`,
    /// sorted by `TemplateParamListId`; §23.4, WP-3782).
    friend_head_refs: Vec<(TemplateParamListId, u32, u32)>,
    /// Canonical text-owning declarations for function-prototype `ParmVar`s,
    /// strictly sorted by parameter `DeclId` (§18.3.2, WP-4702).
    proto_param_owners: Vec<(DeclId, DeclId)>,
    /// Specialization row owners for instantiated member template non-type
    /// parameters whose default expression was deferred (`(param, owner)`,
    /// strictly sorted by `param`; §18.11.1, §18.16, WP-5037).
    member_default_spec_owners: Vec<(DeclId, DeclId)>,
    /// The operator name search records (§18.13.10, WP-3849), by
    /// `OperSearchId` index.
    search_pool: Vec<OperSearch>,
    /// The main table's search rows, sorted by entry.
    search_rows: Vec<(WrittenRefId, OperSearchId)>,
    /// The per-specialization search rows, sorted by row.
    spec_search_rows: Vec<(SpecRefId, OperSearchId)>,
    /// The rows no recording site could place (§18.9.4 "Misses"), in
    /// recording order, each once.
    spec_misses: Vec<SpecMiss>,
    /// The producer recorded lookup-time marks (§18.17, WP-3918).
    marks_on: bool,
    /// One stored mark per entry, with `marks_on`.
    marks: Vec<u32>,
    /// One stored argument-dependent lookup mark per per-specialization
    /// row, with `marks_on`.
    spec_marks: Vec<u32>,
    /// The runs of declarations instantiations made, with `marks_on`.
    inst_decls: Vec<(u32, u32)>,
    /// Per-written template-id recognition records (§18.18), with `keys_on`.
    template_ids: Vec<TemplateIdRecognition>,
    /// Flat declaration pool referenced by `template_ids`, with `keys_on`.
    template_id_decls: Vec<DeclId>,
    /// The instantiations and cache fills made in quiet windows (§18.19).
    suspended_instantiations: u32,
    /// Entry index runs imported from module declaration images (§18.19).
    image_entries: Vec<(u32, u32)>,
    /// Parsed template argument list spans `(head, lo, hi)` (§18.19).
    arg_lists: Vec<(Loc, u32, u32)>,
}

/// The schema hash of the section's payload, which `Sema`'s snapshot root
/// folds after the AST's.
pub const CARRY_SCHEMA_HASH: u64 = <WrittenRefsSection as kiln_snap::Snap>::SCHEMA_HASH;

fn sorted<K: Ord + Copy, V: Copy, S>(m: &HashMap<K, V, S>) -> Vec<(K, V)> {
    let mut v: Vec<(K, V)> = m.iter().map(|(&k, &v)| (k, v)).collect();
    v.sort_unstable_by_key(|&(k, _)| k);
    v
}

/// The declarator groups of a section (§18.3.1): by first declaration,
/// once each, two or more declarations each, every shared entry's
/// `enclosing` a group's first declaration.
fn groups_ok(s: &WrittenRefsSection) -> bool {
    let run = |g: &DeclGroupRec| {
        let lo = g.start as usize;
        s.group_decls.get(lo..lo.saturating_add(g.len as usize)).filter(|r| r.len() >= 2)
    };
    let Some(firsts) = s.groups.iter().map(|g| run(g).map(|r| r[0])).collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    firsts.windows(2).all(|w| w[0] < w[1])
        && s.entries
            .iter()
            .filter(|r| r.flags & REF_GROUP != 0)
            .all(|r| r.enclosing.is_some_and(|d| firsts.binary_search(&d).is_ok()))
}

impl WrittenRefs {
    /// The skip records by key id, and their pools in the same order.
    fn skips_section(&self) -> (Vec<(SubstKeyId, KeySkipRec)>, Vec<SkippedName>, Vec<SkipStop>) {
        let mut records = sorted(&self.subst.key_skips);
        let mut names = Vec::with_capacity(self.subst.skipped_names.len());
        let mut stops = Vec::with_capacity(self.subst.skip_stops.len());
        for (id, r) in &mut records {
            r.lo = names.len() as u32;
            names.extend_from_slice(self.subst_key_places(*id));
            let run = self.subst_skip_stops(*id);
            r.stop_lo = stops.len() as u32;
            stops.extend_from_slice(run);
        }
        (records, names, stops)
    }

    #[allow(clippy::too_many_lines, reason = "packs all written-reference table sections")]
    pub(super) fn section(&self) -> WrittenRefsSection {
        let (marks_on, marks, spec_marks, inst_decls) = self.marks_section();
        let mut token_less = Vec::with_capacity(self.token_less_len());
        let mut tl_remap = if self.subst.attempts_by_place.is_empty()
            && self.subst.token_less_made_by.is_empty()
            && self.subst.deduction_inputs.is_empty()
            && self.token_less_udir_candidates.is_empty()
            && self.candidates.token_less.is_empty()
        {
            Vec::new()
        } else {
            vec![None; self.token_less.len()]
        };
        for (i, r) in self.token_less.iter().enumerate() {
            if r.flags & TOKEN_LESS_DEAD == 0 {
                let new_idx = token_less.len();
                token_less.push(*r);
                if !tl_remap.is_empty() {
                    tl_remap[i] = Some(TokenLessId::from_index(new_idx));
                }
            }
        }
        let (subst_key_skips, subst_skipped_names, subst_skip_stops) = self.skips_section();
        let mut subst_place_attempts = Vec::new();
        let mut subst_place_attempt_roles: Vec<DelegationRole> = Vec::new();
        if !self.subst.attempts_by_place.is_empty() {
            let mut pairs: Vec<(SelectionPlace, SubstKeyId, DelegationRole)> = Vec::new();
            for (place, key, role) in self.selection_attempt_links_with_roles() {
                let mapped = match place {
                    SelectionPlace::TokenLess(id) => {
                        let Some(new_id) = tl_remap.get(id.index()).copied().flatten() else {
                            continue;
                        };
                        SelectionPlace::TokenLess(new_id)
                    }
                    other => other,
                };
                pairs.push((mapped, key, role));
            }
            pairs.sort_unstable_by_key(|&(place, key, _)| (place, key));
            for (place, key, role) in pairs {
                if subst_place_attempts.last() == Some(&(place, key)) {
                    if let Some(last_role) = subst_place_attempt_roles.last_mut() {
                        *last_role = last_role.join(role);
                    }
                } else {
                    subst_place_attempts.push((place, key));
                    subst_place_attempt_roles.push(role);
                }
            }
        }
        let mut subst_deduction_inputs = Vec::new();
        let mut subst_deduction_input_params = Vec::new();
        let mut subst_deduction_input_operands = Vec::new();
        if !self.subst.deduction_inputs.is_empty() {
            for (_, d) in self.subst_deduction_inputs() {
                let mapped_place = match d.place {
                    SelectionPlace::TokenLess(id) => {
                        let Some(new_id) = tl_remap.get(id.index()).copied().flatten() else {
                            continue;
                        };
                        SelectionPlace::TokenLess(new_id)
                    }
                    other => other,
                };
                let pstart = subst_deduction_input_params.len() as u32;
                let params = self.subst_deduction_input_params(d);
                for p in params {
                    let ostart = subst_deduction_input_operands.len() as u32;
                    let ops = self.subst_deduction_param_operands(p);
                    subst_deduction_input_operands.extend_from_slice(ops);
                    subst_deduction_input_params.push(DeductionParamInput {
                        kind: p.kind,
                        operands: (ostart, ops.len() as u32),
                    });
                }
                subst_deduction_inputs.push(DeductionInput {
                    place: mapped_place,
                    template: d.template,
                    key: d.key,
                    spec: d.spec,
                    complete: d.complete,
                    live: true,
                    params: (pstart, params.len() as u32),
                });
            }
        }
        let (subst_spec_made_by, subst_token_less_made_by) =
            self.made_by_section(&|id| tl_remap.get(id.index()).copied().flatten());
        WrittenRefsSection {
            entries: self.entries.clone(),
            declared: sorted(&self.declared),
            pending: sorted(&self.pending),
            extra: sorted(&self.extra),
            adl_sets: self.adl_sets.clone(),
            route_sets: self.route_sets.clone(),
            route_names: self.route_names.clone(),
            route_items: self.route_items.clone(),
            udir_chains: self.udir_chains.clone(),
            udir_chain_items: self.udir_chain_items.clone(),
            qual_paths: self.qual_paths.clone(),
            udir_cache: sorted(&self.udir_cache),
            designators: sorted(&self.designators),
            specs: self.specs.clone(),
            spec_nodes: {
                let mut v: Vec<(PatternNode, WrittenRefId)> = self.pattern_nodes().collect();
                v.sort_unstable_by_key(|&(k, _)| k);
                v
            },
            spec_udirs: sorted(&self.spec_udirs),
            pattern_udir_paths: sorted(&self.pattern_udir_paths),
            spec_ord_routes: sorted(&self.spec_ord_routes),
            udir_candidates: sorted(&self.udir_candidates),
            token_less_udir_candidates: {
                let mut v: Vec<(TokenLessId, RouteSetId)> = self
                    .token_less_udir_candidates
                    .iter()
                    .filter_map(|(&id, &rs)| Some((tl_remap.get(id.index()).copied()??, rs)))
                    .collect();
                v.sort_unstable_by_key(|&(k, _)| k);
                v
            },
            def_only: self.def_only_entries().map(|(id, set)| (id, set.clone())).collect(),
            object_sites: self.object_sites().map(|(id, site)| (id, site.clone())).collect(),
            unrecorded: self.unrecorded.clone(),
            leads: self.leads.clone(),
            dtor_companions: self.dtor_companions.clone(),
            elaborated_tags: self.elaborated_tags.clone(),
            pseudo_dtors: self.pseudo_dtors.clone(),
            reflect_operands: self.reflect_operands.clone(),
            formed_rows: self.formed.rows.clone(),
            formed_classes: self.formed.classes.clone(),
            formed_reasons: self.formed.reasons.clone(),
            candidate_rows: self.candidates.rows.clone(),
            // The compaction keeps the order.
            candidate_token_less: self
                .candidates
                .token_less
                .iter()
                .filter_map(|&(id, s)| Some((tl_remap.get(id.index()).copied()??, s)))
                .collect(),
            found_rows: self.found_rows.clone(),
            found_sets: self.found_sets.clone(),
            found_decls: self.found_decls.clone(),
            groups: self.groups.clone(),
            group_decls: self.group_decls.clone(),
            keys_on: self.subst_keys_on(),
            subst_keys: self.subst.keys.clone(),
            subst_rows: self.subst.rows.clone(),
            subst_root_spans: self.subst.root_spans.clone(),
            subst_root_slots: self.subst.root_slots.clone(),
            subst_delegation_spans: self.subst.delegation_spans.clone(),
            subst_delegations: self.subst.delegations.clone(),
            subst_delegation_roles: self.subst.delegation_roles.clone(),
            subst_regions: sorted(&self.subst.regions),
            subst_region_spans: self.subst.region_spans.clone(),
            subst_outer_bound: sorted(&self.subst.outer_bound),
            subst_outer_bound_entries: self.subst.outer_bound_entries.clone(),
            subst_key_region_decl: sorted(&self.subst.key_region_decl),
            subst_key_spelling: sorted(&self.subst.key_spelling),
            subst_key_foreign: sorted(&self.subst.key_foreign),
            subst_key_misses: sorted(&self.subst.key_misses),
            subst_key_failures: sorted(&self.subst.key_failures),
            subst_key_diverged: {
                let mut keys: Vec<_> = self.subst.key_diverged.iter().copied().collect();
                keys.sort_unstable();
                keys
            },
            subst_deduction_passed: self.deduction_passed_sorted(),
            subst_deduction_failed_regions: self.deduction_failed_regions_sorted(),
            subst_judged_checks: self.judged_checks_sorted(),
            subst_key_after_failure: sorted(&self.subst.key_after_failure),
            subst_key_not_reached_spans: sorted(&self.subst.key_not_reached_spans),
            subst_key_not_reached: self.subst.key_not_reached.clone(),
            subst_key_reach_short_spans: sorted(&self.subst.key_reach_short_spans),
            subst_key_reach_short: self.subst.key_reach_short.clone(),
            subst_key_skips,
            subst_skipped_names,
            subst_skip_stops,
            subst_key_exempt: {
                let mut keys: Vec<_> =
                    self.subst.key_exempt.iter().map(|(&id, r)| (id, r.to_vec())).collect();
                keys.sort_unstable_by_key(|&(id, _)| id);
                keys
            },
            subst_place_attempts,
            subst_place_attempt_roles,
            subst_deduction_inputs,
            subst_deduction_input_params,
            subst_deduction_input_operands,
            subst_place_incomplete: self
                .sorted_place_incomplete()
                .into_iter()
                .map(|(k, r)| (k, r as u8))
                .collect(),
            subst_spec_made_by,
            subst_token_less_made_by,
            subst_pattern_heads: self.sorted_pattern_heads(),
            subst_inst_caller_events: self.sorted_inst_caller_events(),
            subst_fn_sig_keys: self.sorted_fn_sig_keys(),
            expanded_nodes: {
                let mut v: Vec<PatternNode> = self.subst.expanded_nodes.iter().copied().collect();
                v.sort_unstable();
                v
            },
            token_less,
            stmt_ord_routes: sorted(&self.stmt_ord_routes),
            stmt_udirs: sorted(&self.stmt_udirs),
            stmt_pattern_origins: sorted(&self.stmt_pattern_origins),
            known_divergences: self.known_divergences.clone(),
            friend_head_refs: self.friend_head_refs.clone(),
            proto_param_owners: self.proto_param_owners.clone(),
            member_default_spec_owners: self.member_default_spec_owners.clone(),
            search_pool: self.search.pool.clone(),
            search_rows: self.search.rows.clone(),
            spec_search_rows: self.search.spec_rows.clone(),
            spec_misses: self.spec_misses.clone(),
            marks_on,
            marks,
            spec_marks,
            inst_decls,
            template_ids: if self.subst_keys_on() {
                self.template_ids.recs.clone()
            } else {
                Vec::new()
            },
            template_id_decls: if self.subst_keys_on() {
                self.template_ids.decls.clone()
            } else {
                Vec::new()
            },
            suspended_instantiations: self.suspended_instantiations(),
            image_entries: self.image_entry_ranges().to_vec(),
            arg_lists: self.arg_lists().to_vec(),
        }
    }

    /// The keyed table a section decodes to (§18.14.5), checked against
    /// itself: the keys' runs tile the rows in order, an identity is
    /// interned once, `Unsatisfied` only on a satisfaction key, every row
    /// of a `DEPENDENT` entry in range with a known set, every expanded
    /// node a pattern node.
    #[allow(clippy::too_many_lines, reason = "validates all keyed-table sections on restore")]
    fn subst_from_section(s: &mut WrittenRefsSection) -> Result<SubstTable, &'static str> {
        let n = s.entries.len();
        let mut end = 0usize;
        for k in &s.subst_keys {
            if k.rows.0 as usize != end {
                return Err("a substitution key's rows out of order or overlapping");
            }
            end = end.saturating_add(k.rows.1 as usize);
            if end > s.subst_rows.len() {
                return Err("a substitution key's rows out of range");
            }
            if !k.outcome.allows(k.kind) {
                return Err("a substitution key has an outcome incompatible with its kind");
            }
        }
        if end != s.subst_rows.len() {
            return Err("a keyed row of no substitution key");
        }
        // Roots (§18.14.10): one span per key, the spans tiling the slots
        // in key order. Partial match roots end with NTTP type slots.
        if s.subst_root_spans.len() != s.subst_keys.len() {
            return Err("a substitution key without its root");
        }
        let mut end = 0usize;
        for (k, &(lo, len)) in s.subst_keys.iter().zip(&s.subst_root_spans) {
            if lo as usize != end {
                return Err("a root's slots out of order or overlapping");
            }
            end = end.saturating_add(len as usize);
            let Some(slots) = s.subst_root_slots.get(lo as usize..end) else {
                return Err("a root's slots out of range");
            };
            if k.kind == SubstKind::Deduction && (!slots.is_empty() || k.unaccounted().is_none()) {
                return Err("a deduction key has a root or no account");
            }
            // The slots after one that trapped an error but returned a result
            // are substituted, so `Failed` can stand before or between the
            // argument slots of a failed match (WP-5603).
            let failed_ok =
                |x: &RootSlot| x.tag == RootTag::Failed && k.outcome == SubstOutcome::Failed;
            if k.kind == SubstKind::PartialMatch
                && slots
                    .iter()
                    .skip_while(|x| x.tag == RootTag::Args || failed_ok(x))
                    .any(|x| !matches!(x.tag, RootTag::Type | RootTag::NotReached) && !failed_ok(x))
            {
                return Err(
                    "a partial specialization match's argument or parameter type slots are invalid",
                );
            }
            if k.kind != SubstKind::Satisfaction
                && slots.iter().any(|x| x.short_circuited_lookups() != 0)
            {
                return Err("short-circuit lookup counts on a non-satisfaction key");
            }
        }
        if end != s.subst_root_slots.len() {
            return Err("a root slot of no substitution key");
        }
        let nsets = s.adl_sets.len();
        let nroutes = s.route_sets.len();
        let rows_ok = s.subst_rows.iter().all(|r| {
            r.entry.index() < n
                && r.adl.is_none_or(|a| (a.0.get() as usize) <= nsets)
                && r.routes.is_none_or(|rt| (rt.0.get() as usize) <= nroutes)
        });
        if !rows_ok {
            return Err("a keyed row of an entry out of range");
        }
        let mut index = HashMap::with_capacity(s.subst_keys.len());
        for (i, k) in s.subst_keys.iter().enumerate() {
            if index.insert(k.identity(), SubstKeyId::from_index(i)).is_some() {
                return Err("a substitution key interned twice");
            }
        }
        let nodes: std::collections::HashSet<PatternNode> =
            s.spec_nodes.iter().map(|&(x, _)| x).collect();
        if !s.expanded_nodes.iter().all(|x| nodes.contains(x)) {
            return Err("an expanded node that is no pattern node");
        }
        // Delegations (WP-4245 D1a): one span per key, tiling `subst_delegations`.
        if s.subst_delegation_spans.len() != s.subst_keys.len() {
            return Err("a substitution key without its delegations");
        }
        let mut end = 0usize;
        for &(lo, len) in &s.subst_delegation_spans {
            if lo as usize != end {
                return Err("a delegation span out of order or overlapping");
            }
            end = end.saturating_add(len as usize);
            if end > s.subst_delegations.len() {
                return Err("a delegation span out of range");
            }
        }
        if end != s.subst_delegations.len() {
            return Err("a delegation of no substitution key");
        }
        if s.subst_delegation_roles.len() != s.subst_delegations.len() {
            return Err("delegation roles do not match delegations");
        }
        // Regions: sorted by DeclId, spans within `subst_region_spans`, each
        // span `lo <= hi <= entries.len()`.
        if !s.subst_regions.windows(2).all(|w| w[0].0 < w[1].0) {
            return Err("substitution regions out of order or duplicate");
        }
        for &(_, (lo, len)) in &s.subst_regions {
            let hi = (lo as usize).saturating_add(len as usize);
            if hi > s.subst_region_spans.len() {
                return Err("a substitution region span run out of range");
            }
        }
        if !s.subst_region_spans.iter().all(|sp| sp.lo <= sp.hi && sp.hi as usize <= n) {
            return Err("a substitution region span out of range");
        }
        if !s.image_entries.iter().all(|&(lo, hi)| lo < hi && hi as usize <= n) {
            return Err("an imported module-image entry run out of range");
        }
        if !s.arg_lists.iter().all(|&(_, lo, hi)| lo < hi && hi as usize <= n) {
            return Err("a template argument-list span out of range");
        }
        // Outer-bound records (WP-4245 D7): sorted by DeclId, non-empty runs
        // within `subst_outer_bound_entries`, every entry in range.
        if !s.subst_outer_bound.windows(2).all(|w| w[0].0 < w[1].0) {
            return Err("substitution outer_bound out of order or duplicate");
        }
        for &(_, (lo, len)) in &s.subst_outer_bound {
            let hi = (lo as usize).saturating_add(len as usize);
            if len == 0 || hi > s.subst_outer_bound_entries.len() {
                return Err("a substitution outer_bound run empty or out of range");
            }
        }
        if !s.subst_outer_bound_entries.iter().all(|e| e.entry.index() < n) {
            return Err("a substitution outer_bound entry out of range");
        }
        // Sparse per-key account metadata.
        let nkeys = s.subst_keys.len();
        let key_ok = |id: SubstKeyId| id.index() < nkeys;
        if !s.subst_key_region_decl.windows(2).all(|w| w[0].0 < w[1].0)
            || !s.subst_key_region_decl.iter().all(|&(id, _)| key_ok(id))
        {
            return Err("a substitution key region_decl out of order or out of range");
        }
        if !s.subst_key_spelling.windows(2).all(|w| w[0].0 < w[1].0)
            || !s
                .subst_key_spelling
                .iter()
                .all(|&(id, x)| key_ok(id) && x.run_start as usize <= id.index())
        {
            return Err("a substitution key spelling out of order or out of range");
        }
        if !s.subst_key_foreign.windows(2).all(|w| w[0].0 < w[1].0)
            || !s.subst_key_foreign.iter().all(|&(id, f)| key_ok(id) && f != 0)
        {
            return Err("a substitution key foreign count out of order, zero or out of range");
        }
        if !s.subst_key_misses.windows(2).all(|w| w[0].0 < w[1].0)
            || !s.subst_key_misses.iter().all(|&(id, m)| key_ok(id) && m != 0)
        {
            return Err("a substitution key miss count out of order, zero or out of range");
        }
        if !s.subst_key_not_reached_spans.windows(2).all(|w| w[0].0 < w[1].0)
            || !s.subst_key_not_reached_spans.iter().all(|&(id, (lo, len))| {
                key_ok(id)
                    && len != 0
                    && (lo as usize).saturating_add(len as usize) <= s.subst_key_not_reached.len()
            })
            || !s.subst_key_not_reached.iter().all(|e| e.index() < n)
        {
            return Err("a substitution key not-reached run out of order or out of range");
        }
        if !s.subst_key_reach_short_spans.windows(2).all(|w| w[0].0 < w[1].0)
            || !s.subst_key_reach_short_spans.iter().all(|&(id, (lo, len))| {
                key_ok(id)
                    && len != 0
                    && (lo as usize).saturating_add(len as usize) <= s.subst_key_reach_short.len()
            })
            || !s.subst_key_reach_short.iter().all(|e| e.index() < n)
        {
            return Err("a substitution key reach-short run out of order or out of range");
        }
        Self::check_subst_attempts(s)?;
        Self::check_subst_skips(s)?;
        if !s.keys_on && !s.subst_place_attempts.is_empty() {
            return Err("selection attempt links present while substitution keys are off");
        }
        if s.subst_place_attempt_roles.len() != s.subst_place_attempts.len() {
            return Err("selection attempt role count disagrees with selection attempt link count");
        }
        if !s.subst_place_attempts.windows(2).all(|w| w[0] < w[1]) {
            return Err("selection attempt links out of order or duplicate");
        }
        let mut attempts_by_place: FxHashMap<SelectionPlace, SmallIds<SubstKeyId>> =
            FxHashMap::default();
        let mut places_by_attempt: FxHashMap<SubstKeyId, SmallIds<SelectionPlace>> =
            FxHashMap::default();
        let mut produced_place_links: FxHashSet<(SelectionPlace, SubstKeyId)> =
            FxHashSet::default();
        for (&(place, key), &role) in
            s.subst_place_attempts.iter().zip(s.subst_place_attempt_roles.iter())
        {
            if key.index() >= s.subst_keys.len() {
                return Err("a selection attempt link names a key out of range");
            }
            if place == SelectionPlace::Subst(key) {
                return Err("a selection attempt link references itself");
            }
            let place_ok = match place {
                SelectionPlace::Written(id) => id.index() < n,
                SelectionPlace::Spec(id) => {
                    s.specs.get(id.index()).is_some_and(|r| r.flags & SPEC_DEAD == 0)
                }
                SelectionPlace::TokenLess(id) => id.index() < s.token_less.len(),
                SelectionPlace::Subst(parent) => parent.index() < nkeys,
                SelectionPlace::SpecEntry { entry, .. } => entry.index() < n,
            };
            if !place_ok {
                return Err("a selection attempt link names a dead or out-of-range place");
            }
            attempts_by_place
                .entry(place)
                .and_modify(|list| list.push_unchecked(key))
                .or_insert(SmallIds::One(key));
            places_by_attempt
                .entry(key)
                .and_modify(|list| list.push_unchecked(place))
                .or_insert(SmallIds::One(place));
            if role == DelegationRole::Produced {
                produced_place_links.insert((place, key));
            }
        }
        if !s.keys_on
            && (!s.subst_deduction_inputs.is_empty()
                || !s.subst_deduction_input_params.is_empty()
                || !s.subst_deduction_input_operands.is_empty())
        {
            return Err("deduction-input provenance present while substitution keys are off");
        }
        let mut deduction_inputs_by_place: FxHashMap<SelectionPlace, SmallIds<DeductionInputId>> =
            FxHashMap::default();
        let mut deduction_inputs_by_key: FxHashMap<SubstKeyId, SmallIds<DeductionInputId>> =
            FxHashMap::default();
        let nparams_pool = s.subst_deduction_input_params.len();
        let nops_pool = s.subst_deduction_input_operands.len();
        for (idx, d) in s.subst_deduction_inputs.iter().enumerate() {
            if !d.live {
                return Err("a deduction-input record is not live");
            }
            let place_ok = match d.place {
                SelectionPlace::Written(id) => id.index() < n,
                SelectionPlace::Spec(id) => {
                    s.specs.get(id.index()).is_some_and(|r| r.flags & SPEC_DEAD == 0)
                }
                SelectionPlace::TokenLess(id) => id.index() < s.token_less.len(),
                SelectionPlace::Subst(parent) => parent.index() < nkeys,
                SelectionPlace::SpecEntry { entry, .. } => entry.index() < n,
            };
            if !place_ok {
                return Err("a deduction-input record names a dead or out-of-range place");
            }
            if let Some(k) = d.key {
                if k.index() >= nkeys {
                    return Err("a deduction-input record names a key out of range");
                }
                if d.place == SelectionPlace::Subst(k) {
                    return Err("a deduction-input record references itself");
                }
            }
            let (plo, plen) = d.params;
            let pend = (plo as usize).saturating_add(plen as usize);
            if pend > nparams_pool {
                return Err("a deduction-input parameter span out of range");
            }
            for p in &s.subst_deduction_input_params[plo as usize..pend] {
                let (olo, olen) = p.operands;
                let oend = (olo as usize).saturating_add(olen as usize);
                if oend > nops_pool {
                    return Err("a deduction-input operand span out of range");
                }
                if p.kind == DeductionParamKind::Deduced && olen == 0 {
                    return Err("a deduced parameter has no operand expressions");
                }
                if d.complete
                    && !matches!(p.kind, DeductionParamKind::Deduced | DeductionParamKind::Explicit)
                {
                    return Err(
                        "a complete deduction-input record contains an incomplete parameter",
                    );
                }
            }
            let did = DeductionInputId::from_index(idx);
            deduction_inputs_by_place
                .entry(d.place)
                .and_modify(|list| list.push_unchecked(did))
                .or_insert(SmallIds::One(did));
            if let Some(k) = d.key {
                deduction_inputs_by_key
                    .entry(k)
                    .and_modify(|list| list.push_unchecked(did))
                    .or_insert(SmallIds::One(did));
            }
        }
        if !s.keys_on && !s.subst_place_incomplete.is_empty() {
            return Err("place-incomplete flags present while substitution keys are off");
        }
        if !s.subst_place_incomplete.windows(2).all(|w| w[0].0 < w[1].0) {
            return Err("place-incomplete flags out of order or duplicate");
        }
        for &(key, _) in &s.subst_place_incomplete {
            if key.index() >= s.subst_keys.len() {
                return Err("a place-incomplete flag names a key out of range");
            }
        }
        // A bare missing place is in the account (WP-5838), beside the charge
        // of the skipped places (WP-5745). An unknown reason fails closed to a
        // bare missing place, so its key is charged here.
        for &(key, byte) in &s.subst_place_incomplete {
            let skipped = s
                .subst_key_skips
                .binary_search_by_key(&key, |r| r.0)
                .map_or(0, |i| s.subst_key_skips[i].1.charged);
            let k = &mut s.subst_keys[key.index()];
            if k.unaccounted() != Some(skipped)
                || PlaceIncomplete::from_u8_fail_closed(byte).is_exempt()
            {
                continue;
            }
            if PlaceIncomplete::from_u8(byte).is_some() {
                return Err("a key without a place has a zero account");
            }
            k.unaccounted = skipped.saturating_add(1).min(super::SUBST_UNACCOUNTED_MAX);
        }
        let key_place_incomplete: FxHashMap<SubstKeyId, PlaceIncomplete> = s
            .subst_place_incomplete
            .drain(..)
            .map(|(k, b)| (k, PlaceIncomplete::from_u8_fail_closed(b)))
            .collect();
        if !s.keys_on && !s.subst_pattern_heads.is_empty() {
            return Err("pattern head locations present while substitution keys are off");
        }
        if !s.subst_pattern_heads.windows(2).all(|w| w[0].0 < w[1].0) {
            return Err("pattern head locations out of order or duplicate");
        }
        let pattern_heads: FxHashMap<PatternNode, Loc> = s.subst_pattern_heads.drain(..).collect();
        if !s.keys_on && !s.subst_inst_caller_events.is_empty() {
            return Err("instantiation caller events present while substitution keys are off");
        }
        if !s.subst_inst_caller_events.windows(2).all(|w| w[0].0 < w[1].0) {
            return Err("instantiation caller events out of order or duplicate");
        }
        let mut inst_caller_seen: FxHashMap<(DeclId, InstReach), FxHashSet<CallerEvent>> =
            FxHashMap::default();
        for (key, events) in &s.subst_inst_caller_events {
            if events.is_empty() {
                return Err("instantiation caller events empty");
            }
            let mut seen = FxHashSet::default();
            for &ev in events {
                if !seen.insert(ev) {
                    return Err("instantiation caller events with a repeated event");
                }
                if let CallerEvent::Inst(target, reach) = ev {
                    let target_key = (target, reach);
                    if target_key == *key {
                        return Err("instantiation caller events with a self link");
                    }
                    if s.subst_inst_caller_events
                        .binary_search_by_key(&target_key, |x| x.0)
                        .is_err()
                    {
                        return Err("instantiation caller events with a dangling link");
                    }
                }
            }
            if events.len() > super::INST_CALLER_HASH_THRESHOLD {
                inst_caller_seen.insert(*key, seen);
            }
        }
        let inst_caller_events = s.subst_inst_caller_events.drain(..).collect();
        if !s.keys_on && !s.subst_fn_sig_keys.is_empty() {
            return Err("function signature keys present while substitution keys are off");
        }
        if !s.subst_fn_sig_keys.windows(2).all(|w| w[0].0 < w[1].0) {
            return Err("function signature keys out of order or duplicate");
        }
        for (_, keys) in &s.subst_fn_sig_keys {
            if keys.is_empty() {
                return Err("function signature keys list empty");
            }
            for (i, &k) in keys.iter().enumerate() {
                if k.index() >= s.subst_keys.len() {
                    return Err("function signature key out of range");
                }
                if keys[..i].contains(&k) {
                    return Err("function signature keys list has duplicate key");
                }
            }
        }
        let fn_sig_keys = s.subst_fn_sig_keys.drain(..).collect();
        let attempt_keys = u32::try_from(
            s.subst_keys
                .iter()
                .filter(|k| matches!(k.outcome, SubstOutcome::Failed | SubstOutcome::Rejected))
                .count(),
        )
        .unwrap_or(u32::MAX);
        Ok(SubstTable {
            // Discarded-only marks are not carried yet (§18.14.14): a
            // carried key has no use-graph node, which reads as live.
            discard_trials: Vec::new(),
            discard_marks: Vec::new(),
            discard_more: Vec::new(),
            discard_unplaced: 0,
            discard_rollback: None,
            on: s.keys_on,
            account_epoch: 0,
            keys: std::mem::take(&mut s.subst_keys),
            rows: std::mem::take(&mut s.subst_rows),
            root_spans: std::mem::take(&mut s.subst_root_spans),
            root_slots: std::mem::take(&mut s.subst_root_slots),
            delegation_spans: std::mem::take(&mut s.subst_delegation_spans),
            delegations: std::mem::take(&mut s.subst_delegations),
            delegation_roles: std::mem::take(&mut s.subst_delegation_roles),
            regions: s.subst_regions.drain(..).collect(),
            region_spans: std::mem::take(&mut s.subst_region_spans),
            outer_bound: s.subst_outer_bound.drain(..).collect(),
            outer_bound_entries: std::mem::take(&mut s.subst_outer_bound_entries),
            key_region_decl: s.subst_key_region_decl.drain(..).collect(),
            key_spelling: s.subst_key_spelling.drain(..).collect(),
            key_foreign: s.subst_key_foreign.drain(..).collect(),
            key_misses: s.subst_key_misses.drain(..).collect(),
            key_not_reached_spans: s.subst_key_not_reached_spans.drain(..).collect(),
            key_not_reached: std::mem::take(&mut s.subst_key_not_reached),
            key_reach_short_spans: s.subst_key_reach_short_spans.drain(..).collect(),
            key_reach_short: std::mem::take(&mut s.subst_key_reach_short),
            key_failures: s.subst_key_failures.drain(..).collect(),
            key_diverged: s.subst_key_diverged.drain(..).collect(),
            deduction_passed: s.subst_deduction_passed.drain(..).collect(),
            deduction_failed_regions: s.subst_deduction_failed_regions.drain(..).collect(),
            judged_checks: s.subst_judged_checks.drain(..).zip(0..).collect(),
            attempts: super::attempts::AttemptClosures::default(),
            key_after_failure: s.subst_key_after_failure.drain(..).collect(),
            key_skips: s.subst_key_skips.drain(..).collect(),
            skipped_names: std::mem::take(&mut s.subst_skipped_names),
            skip_stops: std::mem::take(&mut s.subst_skip_stops),
            key_exempt: s.subst_key_exempt.drain(..).map(|(id, r)| (id, r.into())).collect(),
            not_completed: [0; SubstKind::ALL.len()],
            withheld_defaults: 0,
            withheld_runs: 0,
            inert_key_commits: 0,
            dependent_no_account_commits: 0,
            failed_run_no_remark: 0,
            extent_charges: [0; ExtentChargeEvent::ALL.len()],
            extent_drop_holders: [0; ExtentDropHolder::ALL.len()],
            extent_drop_decls: [0; ExtentDropDeclKind::ALL.len()],
            naming_audit_misses: 0,
            conserved_certified: FxHashSet::default(),
            late_charges: 0,
            late_work: 0,
            attempt_keys,
            attempt_limit_hits: 0,
            attempt_limit_override: None,
            index,
            unlinked_waiters: FxHashMap::default(),
            expanded_nodes: s.expanded_nodes.drain(..).collect(),
            pending: HashMap::new(),
            last: None,
            decl_type_nodes: FxHashMap::default(),
            expr_type_nodes: FxHashMap::default(),
            expr_row_nodes: FxHashMap::default(),
            attempts_by_place,
            places_by_attempt,
            produced_place_links,
            deduction_inputs: std::mem::take(&mut s.subst_deduction_inputs),
            deduction_input_params: std::mem::take(&mut s.subst_deduction_input_params),
            deduction_input_operands: std::mem::take(&mut s.subst_deduction_input_operands),
            deduction_inputs_by_place,
            deduction_inputs_by_key,
            spec_made_by: FxHashMap::default(),
            token_less_made_by: FxHashMap::default(),
            key_place_incomplete,
            fn_sig_keys,
            pattern_heads,
            inst_caller_events,
            inst_caller_seen,
            spelling_dump: false,
            entity_dump: false,
            rejected_attempt_links: Vec::new(),
            misheaded_attempt_links: Vec::new(),
            dangling_handovers: Vec::new(),
            written_rows_under_declared_performer: 0,
        })
    }

    /// What the keys skipped and left out (§18.14.15, §18.14.11): one record
    /// a key, none of them empty, the records' runs tiling the pool, a charge
    /// that the key's account and its counted places cover.
    fn check_subst_skips(s: &WrittenRefsSection) -> Result<(), &'static str> {
        let key = |id: SubstKeyId| s.subst_keys.get(id.index());
        let (mut end, mut stop_end) = (0usize, 0usize);
        if !s.subst_key_skips.windows(2).all(|w| w[0].0 < w[1].0)
            || !s.subst_key_skips.iter().all(|&(id, r)| {
                let lo = end;
                end = end.saturating_add(r.len as usize);
                let (Some(k), Some(names)) = (key(id), s.subst_skipped_names.get(lo..end)) else {
                    return false;
                };
                let stop_lo = stop_end;
                stop_end = stop_end.saturating_add(usize::from(r.stops));
                let Some(stops) = s.subst_skip_stops.get(stop_lo..stop_end) else { return false };
                r.stop_lo as usize == stop_lo
                    && stops_ok(names.iter().map(|n| n.stop), stops.len())
                    && r.lo as usize == lo
                    && (r.len != 0 || r.unrecorded != 0)
                    && k.unaccounted().is_none_or(|n| r.charged <= n)
                    && usize::from(r.charged) <= names.iter().filter(|n| n.reason.counts()).count()
                    && names.is_sorted_by_key(|n| n.reason.is_miss())
            })
            || end != s.subst_skipped_names.len()
            || stop_end != s.subst_skip_stops.len()
        {
            return Err("a substitution key's skipped places out of order or out of range");
        }
        let entries = s.entries.len();
        if !s.subst_skipped_names.iter().all(|n| n.entry.is_none_or(|e| e.index() < entries)) {
            return Err("a skipped place past the table");
        }
        if !s.subst_key_exempt.windows(2).all(|w| w[0].0 < w[1].0)
            || !s.subst_key_exempt.iter().all(|(id, r)| {
                let mut seen = FxHashSet::default();
                key(*id).is_some() && !r.is_empty() && r.iter().all(|&x| seen.insert(x))
            })
        {
            return Err("a substitution key's exempt keys out of order, empty or repeated");
        }
        Ok(())
    }

    /// The sparse evidence of failed or divergent attempts. The common
    /// key, row and delegation ranges were checked by the caller.
    fn check_subst_attempts(s: &WrittenRefsSection) -> Result<(), &'static str> {
        let key = |id: SubstKeyId| s.subst_keys.get(id.index());
        let failures = &s.subst_key_failures;
        let failed = |id| key(id).is_some_and(|k| k.outcome == SubstOutcome::Failed);
        if !failures.windows(2).all(|w| w[0].0 < w[1].0)
            || failures.len()
                != s.subst_keys.iter().filter(|k| k.outcome == SubstOutcome::Failed).count()
            || !failures.iter().all(|&(id, fail)| {
                failed(id)
                    && FailReason::from_raw(fail.reason.raw()).is_some()
                    && fail.entry.is_none_or(|e| e.index() < s.entries.len())
                    && (fail.child == SubstFail::NO_CHILD
                        || u32::from(fail.child) < s.subst_delegation_spans[id.index()].1)
            })
        {
            return Err("invalid or missing substitution failure point");
        }
        let diverged = &s.subst_key_diverged;
        if !diverged.windows(2).all(|w| w[0] < w[1])
            || !diverged.iter().all(|&id| key(id).is_some_and(|k| k.unaccounted() != Some(0)))
        {
            return Err(
                "a diverged substitution key out of range, unordered, or with zero account",
            );
        }
        let after = &s.subst_key_after_failure;
        if !after.windows(2).all(|w| w[0].0 < w[1].0)
            || !after.iter().all(|&(id, count)| {
                if !failed(id) || count == 0 {
                    return false;
                }
                let spans = &s.subst_key_not_reached_spans;
                let Ok(i) = spans.binary_search_by_key(&id, |&(k, _)| k) else { return false };
                let (_, (lo, len)) = spans[i];
                let hi = lo as usize + len as usize;
                count <= len
                    && s.subst_key_not_reached[hi - count as usize..hi]
                        .iter()
                        .all(|e| s.entries[e.index()].flags & REF_DEPENDENT != 0)
            })
        {
            return Err("invalid after-failure substitution range");
        }
        Ok(())
    }

    /// The table a section decodes to, checked against itself (every
    /// entry, row and set id in range, every qualifier before the entry
    /// it qualifies), with recording `on`.
    pub(super) fn from_section(
        mut s: WrittenRefsSection,
        on: bool,
    ) -> Result<WrittenRefs, &'static str> {
        let mut subst = Self::subst_from_section(&mut s)?;
        let raw_spec_nodes = std::mem::take(&mut s.spec_nodes);
        if !raw_spec_nodes.iter().all(|&(_, id)| id.index() < s.entries.len()) {
            return Err("a written-reference map entry out of range");
        }
        let mut spec_nodes = FxHashMap::default();
        for (node, id) in raw_spec_nodes {
            match node {
                PatternNode::DeclType(d) => {
                    subst.decl_type_nodes.insert(d, id);
                }
                PatternNode::ExprType(e) => {
                    subst.expr_type_nodes.insert(e, id);
                }
                PatternNode::ExprRow(e) => {
                    subst.expr_row_nodes.insert(e, id);
                }
                other => {
                    spec_nodes.insert(other, id);
                }
            }
        }
        let marks = (
            s.marks_on,
            std::mem::take(&mut s.marks),
            std::mem::take(&mut s.spec_marks),
            std::mem::take(&mut s.inst_decls),
        );
        let spec_made_by = std::mem::take(&mut s.subst_spec_made_by);
        let token_less_made_by = std::mem::take(&mut s.subst_token_less_made_by);
        let template_ids = Self::validate_template_ids(&mut s)?;
        let mut t = WrittenRefs { subst, template_ids, ..Self::from_section_main(s, on)? };
        if !t.resolved_rows_have_member_form() {
            return Err("a keyed row or failure point of a resolved entry of no member access");
        }
        t.restore_made_by(&spec_made_by, &token_less_made_by)?;
        t.spec_nodes = spec_nodes;
        t.relink_object_sites((0..t.entries.len()).map(WrittenRefId::from_index));
        t.restore_marks(marks.0, marks.1, marks.2, marks.3)?;
        Ok(t)
    }

    /// Validates and constructs the keys-only template-id recognition table
    /// (§18.18).
    fn validate_template_ids(s: &mut WrittenRefsSection) -> Result<TemplateIdTable, &'static str> {
        if !s.keys_on {
            if !s.template_ids.is_empty() || !s.template_id_decls.is_empty() {
                return Err("template-id recognition records carried with keys off");
            }
            return Ok(TemplateIdTable::default());
        }
        let n_entries = s.entries.len();
        let n_decls = s.template_id_decls.len();
        let mut seen_entries = FxHashSet::default();
        for rec in &s.template_ids {
            if rec.flags & !TID_FLAGS_MASK != 0 {
                return Err("template-id recognition record has unknown flags");
            }
            if let Some(e) = rec.entry
                && (e.index() >= n_entries || !seen_entries.insert(e))
            {
                return Err("template-id recognition entry out of range or duplicated");
            }
            if let Some((start, len)) = rec.found_templates_range()
                && (start as usize).saturating_add(usize::from(len)) > n_decls
            {
                return Err("template-id recognition found-template slice out of range");
            }
        }
        let mut table = TemplateIdTable {
            recs: std::mem::take(&mut s.template_ids),
            decls: std::mem::take(&mut s.template_id_decls),
            ..TemplateIdTable::default()
        };
        table.rebuild_indices();
        Ok(table)
    }

    /// The per-specialization misses' index; refuses a `(spec, at)` miss kept twice.
    fn validate_spec_misses(
        misses: &[SpecMiss],
    ) -> Result<HashMap<(DeclId, Loc), usize>, &'static str> {
        let mut seen = HashMap::with_capacity(misses.len());
        for (i, m) in misses.iter().enumerate() {
            if seen.insert((m.spec, m.at), i).is_some() {
                return Err("a per-specialization miss kept twice");
            }
        }
        Ok(seen)
    }

    /// Leads: by entry, once each, a `::` only on a global qualifier, a
    /// specifier's first token only on a specifier qualifier, a closing
    /// token only on an `operator` entry, a template argument list's `<`
    /// with its `>`.
    fn validate_leads(s: &WrittenRefsSection) -> Result<(), &'static str> {
        let leads_ok = s.leads.windows(2).all(|w| w[0].entry < w[1].entry)
            && s.leads.iter().all(|l| {
                l.entry.index() < s.entries.len() && {
                    let e = &s.entries[l.entry.index()];
                    let link = e.qualifier.link();
                    (!l.colon.is_valid() || link == QualLink::Global)
                        && (!l.spec.is_valid() || link == QualLink::Specifier)
                        && (l.spec_namespace.is_none() || l.spec.is_valid())
                        && (!l.close.is_valid() || e.role == RefRole::Operator)
                        && l.langle.is_valid() == l.rangle.is_valid()
                }
            });
        if !leads_ok {
            return Err("a written-reference lead out of order or on the wrong entry");
        }
        Ok(())
    }

    /// Entries: known extra-flag bits with their required row state,
    /// and every qualifier before its entry.
    #[allow(
        clippy::bad_bit_mask,
        reason = "all extra-flag bits are assigned; still rejects a bit freed later"
    )]
    fn validate_entries(entries: &[WrittenRef], keys_on: bool) -> Result<(), &'static str> {
        for (i, r) in entries.iter().enumerate() {
            if r.extra_flags & !REF_EXTRA_MASK != 0 {
                return Err("a written-reference entry with unknown extra flags");
            }
            if r.extra_flags & REF_FOLDED_OPERAND != 0 && r.flags & REF_DEPENDENT == 0 {
                return Err("a folded-operand written-reference entry that is not dependent");
            }
            if r.is_pack_index_qualifier() && (r.role != RefRole::Nns || r.entity.is_none()) {
                return Err("a pack-index qualifier flag without a named pack component");
            }
            if r.extra_flags & REF_WOULD_BE_DEPENDENT != 0
                && (r.flags & REF_DEPENDENT != 0 || r.entity.is_none())
            {
                return Err(
                    "a written-reference entry with would-be-dependent on a dependent or entity-less entry",
                );
            }
            if r.extra_flags & REF_DEPENDENT_TYPE_MEMBER != 0
                && (r.flags & REF_DEPENDENT == 0
                    || r.entity.is_some()
                    || !matches!(r.qualifier.link(), QualLink::Specifier | QualLink::Entry(_)))
            {
                return Err("a dependent type member lookup without a dependent qualified name");
            }
            if r.extra_flags & REF_CALL_HELD != 0 && r.extra_flags & REF_DEPENDENT_CALL == 0 {
                return Err("a held written-reference entry that is not a dependent call");
            }
            if r.extra_flags & REF_DEPENDENT_CALL != 0
                && (r.flags & REF_DEPENDENT == 0 || r.entity.is_some())
            {
                return Err("a dependent-call flag on a resolved written-reference entry");
            }
            if (!keys_on && r.adl_reach().is_some())
                || !AdlReach::valid_entry(r.role, r.flags, r.extra_flags, r.entity.is_some())
            {
                return Err("ADL reach on an entry without a dependent lookup and keys");
            }
            if let QualLink::Entry(q) = r.qualifier.link()
                && q.index() >= i
            {
                return Err("a written-reference qualifier that does not precede its entry");
            }
        }
        Ok(())
    }

    fn validate_declared(s: &WrittenRefsSection) -> Result<(), &'static str> {
        let declared_ok = s.declared.windows(2).all(|w| w[0].0 < w[1].0)
            && s.declared.iter().all(|&(id, _)| {
                s.entries.get(id.index()).is_some_and(|r| r.role.supports_declared())
            });
        if !declared_ok {
            return Err("a declared link out of order or on an invalid written reference");
        }
        Ok(())
    }

    /// Whether entry `id` is a destructor name `~T`, by the carried leads.
    fn section_has_tilde(s: &WrittenRefsSection, id: WrittenRefId) -> bool {
        s.leads
            .binary_search_by_key(&id, |l| l.entry)
            .ok()
            .is_some_and(|i| s.leads[i].tilde.is_valid())
    }

    fn validate_dtor_companions(s: &WrittenRefsSection) -> Result<(), &'static str> {
        let has_tilde = |id| Self::section_has_tilde(s, id);
        let ok = s.dtor_companions.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1)
            && s.dtor_companions.iter().all(|&(companion, primary)| {
                primary < companion
                    && s.entries.get(companion.index()).is_some_and(|r| r.role == RefRole::Type)
                    && s.entries
                        .get(primary.index())
                        .is_some_and(|r| r.role.supports_dtor_primary())
                    && has_tilde(companion)
                    && has_tilde(primary)
            });
        if !ok {
            return Err(
                "a destructor companion link out of order, out of range, or on an invalid written reference",
            );
        }
        Ok(())
    }

    fn validate_reflect_operands(s: &WrittenRefsSection) -> Result<(), &'static str> {
        let ok = s.reflect_operands.windows(2).all(|w| w[0] < w[1])
            && s.reflect_operands.iter().all(|id| {
                s.entries.get(id.index()).is_some_and(|r| r.role.names_reflect_operand())
            });
        if !ok {
            return Err(
                "a reflection-operand mark out of order, out of range, or on an invalid written reference",
            );
        }
        Ok(())
    }

    /// Whether entry `id` has a route set, by the carried side rows.
    fn section_has_routes(s: &WrittenRefsSection, id: WrittenRefId) -> bool {
        s.extra.binary_search_by_key(&id, |&(k, _)| k).is_ok_and(|i| s.extra[i].1.routes.is_some())
    }

    /// Only a `Type` row without a route set names an elaborated tag
    /// (§18.16.1, WP-5689).
    fn validate_elaborated_tags(s: &WrittenRefsSection) -> Result<(), &'static str> {
        let ok = s.elaborated_tags.is_sorted_by(|a, b| a < b)
            && s.elaborated_tags.iter().all(|&id| {
                s.entries.get(id.index()).is_some_and(|r| r.role == RefRole::Type)
                    && !Self::section_has_routes(s, id)
            });
        if ok { Ok(()) } else { Err("malformed elaborated tag names") }
    }

    /// An entry with definition-only routes has no routes of its own
    /// (§18.16.9, WP-5764).
    fn validate_def_only(s: &WrittenRefsSection) -> Result<(), &'static str> {
        let ok = s.def_only.windows(2).all(|w| w[0].0 < w[1].0)
            && s.def_only.iter().all(|(id, set)| {
                id.index() < s.entries.len()
                    && !Self::section_has_routes(s, *id)
                    && WrittenRefs::def_only_well_formed(set)
            });
        if ok { Ok(()) } else { Err("malformed definition-only routes") }
    }

    /// The sites of the object-class lookups are what the recorder makes
    /// (§18.16.10, WP-5770).
    fn validate_object_sites(s: &WrittenRefsSection) -> Result<(), &'static str> {
        let ok = s.object_sites.windows(2).all(|w| w[0].0 < w[1].0)
            && s.object_sites.iter().all(|(id, site)| {
                s.entries
                    .get(id.index())
                    .is_some_and(|e| WrittenRefs::object_site_well_formed(e, site))
            });
        if ok { Ok(()) } else { Err("malformed object-class lookups") }
    }

    /// [`from_section`](Self::from_section) but the keyed table (left
    /// empty).
    #[allow(
        clippy::too_many_lines,
        reason = "validates and constructs every main WrittenRefs field"
    )]
    fn from_section_main(mut s: WrittenRefsSection, on: bool) -> Result<WrittenRefs, &'static str> {
        let n = s.entries.len();
        let entry_ok = |id: WrittenRefId| id.index() < n;
        let set_ok =
            |a: Option<AdlSetId>| a.is_none_or(|a| (a.0.get() as usize) <= s.adl_sets.len());
        let route_ok =
            |rt: Option<RouteSetId>| rt.is_none_or(|r| (r.0.get() as usize) <= s.route_sets.len());
        Self::validate_entries(&s.entries, s.keys_on)?;
        Self::validate_leads(&s)?;
        Self::validate_declared(&s)?;
        Self::validate_dtor_companions(&s)?;
        Self::validate_elaborated_tags(&s)?;
        if !links_ok(&s.pseudo_dtors, &s.entries, |id| Self::section_has_tilde(&s, id)) {
            return Err(
                "a pseudo-destructor link out of order, out of range, or on an invalid written reference",
            );
        }
        Self::validate_reflect_operands(&s)?;
        Self::validate_def_only(&s)?;
        Self::validate_object_sites(&s)?;
        let formed = FormedTable::from_section(
            std::mem::take(&mut s.formed_rows),
            std::mem::take(&mut s.formed_classes),
            std::mem::take(&mut s.formed_reasons),
            &s.entries,
        )?;
        let candidates = CandidateTable::from_section(
            std::mem::take(&mut s.candidate_rows),
            std::mem::take(&mut s.candidate_token_less),
            (n, s.token_less.len(), s.found_sets.len()),
        )?;
        let ok = s.pending.iter().all(|&(_, id)| entry_ok(id))
            && s.extra.windows(2).all(|w| w[0].0 < w[1].0)
            && s.extra.iter().all(|&(id, x)| entry_ok(id) && set_ok(x.adl) && route_ok(x.routes))
            && s.designators.iter().all(|&(_, id)| entry_ok(id))
            && s.spec_nodes.iter().all(|&(_, id)| entry_ok(id))
            && s.spec_udirs.iter().all(|&((id, _), _)| entry_ok(id))
            && s.pattern_udir_paths.windows(2).all(|w| w[0].0 < w[1].0)
            && s.pattern_udir_paths
                .iter()
                .all(|&((id, _), p)| entry_ok(id) && p != RefUdirPath::Absent)
            && s.spec_ord_routes.iter().all(|&((id, _), r)| entry_ok(id) && route_ok(Some(r)))
            && s.udir_candidates.windows(2).all(|w| w[0].0 < w[1].0)
            && s.udir_candidates.iter().all(|&(id, r)| entry_ok(id) && route_ok(Some(r)))
            && s.token_less_udir_candidates.windows(2).all(|w| w[0].0 < w[1].0)
            && s.token_less_udir_candidates
                .iter()
                .all(|&(id, r)| id.index() < s.token_less.len() && route_ok(Some(r)))
            && s.stmt_ord_routes.iter().all(|&(_, r)| route_ok(Some(r)))
            && s.stmt_pattern_origins.iter().all(|&(a, b)| a != b)
            && s.specs.iter().all(|r| entry_ok(r.entry) && set_ok(r.adl) && route_ok(r.routes));
        if !ok {
            return Err("a written-reference id out of range");
        }
        let adl_index = Self::validate_adl_sets(&s.adl_sets, &s.found_sets)?;
        let udir_chain_index = Self::validate_udir_chains(&s)?;
        let qual_path_index = Self::validate_qual_paths(&s)?;
        let (single_route_index, empty_route_index, route_index) = Self::validate_routes(&s)?;
        let found_index = Self::validate_found(&s, entry_ok)?;
        if !groups_ok(&s) {
            return Err(
                "a declarator group out of order, of one, past its declarations, or a shared entry without its group",
            );
        }
        let spec_seen = Self::validate_specs(&s.specs)?;
        let (token_less_seen, token_less_pattern, token_less_by_cause) =
            Self::validate_token_less(&s.token_less, set_ok, route_ok)?;
        let fhr_ok = s.friend_head_refs.windows(2).all(|w| w[0].0 < w[1].0)
            && s.friend_head_refs
                .iter()
                .all(|&(_, start, len)| (start as usize).saturating_add(len as usize) <= n);
        if !fhr_ok {
            return Err("a friend head reference range out of order or out of range");
        }
        let search = Self::validate_search(&s)?;
        let spec_miss_seen = Self::validate_spec_misses(&s.spec_misses)?;
        let spec_miss_owners = s.spec_misses.iter().map(|m| m.spec).collect();
        let mut known_divergence_seen = FxHashSet::default();
        for &d in &s.known_divergences {
            if !known_divergence_seen.insert(d) {
                return Err("a known divergence kept twice");
            }
        }
        Ok(WrittenRefs {
            on,
            no_nodes: false,
            unattached_from: None,
            instantiation: super::selcov::instantiation::InstantiationRecord::carried(),
            raw_dump: false,
            entries: s.entries,
            declared_max_owner: s.declared.iter().map(|&(_, d)| d.index()).max().unwrap_or(0),
            declared: s.declared.into_iter().collect(),
            pending: s.pending.into_iter().collect(),
            extra: s.extra.into_iter().collect(),
            adl_sets: s.adl_sets,
            adl_index,
            route_sets: s.route_sets,
            route_names: s.route_names,
            route_items: s.route_items,
            single_route_index,
            empty_route_index,
            route_index,
            route_selection_keys: FxHashMap::default(),
            udir_chains: s.udir_chains,
            udir_chain_items: s.udir_chain_items,
            udir_chain_index,
            qual_paths: s.qual_paths,
            qual_path_index,
            udir_cache: s.udir_cache.into_iter().collect(),
            designators: s.designators.into_iter().collect(),
            inst_target: None,
            specs: s.specs,
            spec_nodes: s.spec_nodes.into_iter().collect(),
            spec_udirs: s.spec_udirs.into_iter().collect(),
            pattern_udir_paths: s.pattern_udir_paths.into_iter().collect(),
            spec_ord_routes: s.spec_ord_routes.into_iter().collect(),
            udir_candidates: s.udir_candidates.into_iter().collect(),
            token_less_udir_candidates: s.token_less_udir_candidates.into_iter().collect(),
            def_only: s.def_only.into_iter().collect(),
            object_lookups: ObjectLookupTable::from_sites(s.object_sites),
            found_rows: s.found_rows,
            found_sets: s.found_sets,
            found_decls: s.found_decls,
            found_index,
            spec_pending: HashMap::new(),
            spec_seen,
            spec_last: None,
            spec_key: None,
            unrecorded: s.unrecorded,
            leads: s.leads,
            dtor_companions: s.dtor_companions,
            elaborated_tags: s.elaborated_tags,
            pseudo_dtors: s.pseudo_dtors,
            reflect_operands: s.reflect_operands,
            formed,
            candidates,
            groups: s.groups,
            group_decls: s.group_decls,
            token_less: s.token_less,
            token_less_seen,
            token_less_pattern,
            token_less_by_cause,
            stmt_ord_routes: s.stmt_ord_routes.into_iter().collect(),
            stmt_udirs: s.stmt_udirs.into_iter().collect(),
            stmt_pattern_origins: s.stmt_pattern_origins.into_iter().collect(),
            known_divergences: s.known_divergences,
            known_divergence_seen,
            friend_head_refs: s.friend_head_refs,
            proto_param_owners: s.proto_param_owners,
            member_default_spec_owners: s.member_default_spec_owners,
            search,
            spec_misses: s.spec_misses,
            spec_miss_seen,
            spec_miss_owners,
            selection: SelectionCoverageState {
                suspended_instantiations: s.suspended_instantiations,
                image_entries: s.image_entries,
                arg_lists: s.arg_lists,
                ..SelectionCoverageState::default()
            },
            ..WrittenRefs::default()
        })
    }

    fn validate_adl_sets(
        adl_sets: &[AdlSet],
        found_sets: &[FoundSetRec],
    ) -> Result<HashMap<AdlSet, AdlSetId>, &'static str> {
        let mut adl_index = HashMap::with_capacity(adl_sets.len());
        for (i, set) in adl_sets.iter().enumerate() {
            let found = set.found().map(|f| found_sets.get(f.index()));
            if found == Some(None) {
                return Err("an argument-dependent set's candidates out of range");
            }
            let marked = |f: &FoundSetRec| f.flags & FOUND_INCOMPLETE_UNSEARCHED != 0;
            if !set.unsearched().is_empty() && !found.flatten().is_some_and(marked) {
                return Err("unsearched places without their mark");
            }
            if !Self::adl_set_ok(set) {
                return Err("an argument-dependent set's bringer slices are malformed");
            }
            let id = AdlSetId(std::num::NonZeroU32::new(i as u32 + 1).expect("i + 1 is never 0"));
            if adl_index.insert(set.clone(), id).is_some() {
                return Err("an argument-dependent set interned twice");
            }
        }
        Ok(adl_index)
    }

    fn adl_set_ok(set: &AdlSet) -> bool {
        let ends = set.bringer_ends_raw();
        let bringers = set.bringers_raw();
        if ends.is_empty() {
            return bringers.is_empty();
        }
        if ends.len() != set.namespaces().len() {
            return false;
        }
        let mut prev = 0u32;
        for &end in ends {
            if end <= prev {
                return false;
            }
            prev = end;
        }
        prev as usize == bringers.len()
    }

    /// The directive chains of `Ordinary` routes (§18.16.4, WP-3961): each a
    /// span of two or more items in range, interned once.
    fn validate_udir_chains(
        s: &WrittenRefsSection,
    ) -> Result<HashMap<Box<[DeclId]>, UdirChainId>, &'static str> {
        let mut index = HashMap::with_capacity(s.udir_chains.len());
        for (i, c) in s.udir_chains.iter().enumerate() {
            let lo = c.start as usize;
            let Some(dirs) = s.udir_chain_items.get(lo..lo.saturating_add(c.len as usize)) else {
                return Err("a directive chain past its items");
            };
            if dirs.len() < 2 {
                return Err("a directive chain of fewer than two directives");
            }
            if index.insert(dirs.into(), UdirChainId::from_index(i)).is_some() {
                return Err("a directive chain interned twice");
            }
        }
        Ok(index)
    }

    fn validate_qual_paths(
        s: &WrittenRefsSection,
    ) -> Result<FxHashMap<Box<[QualStep]>, QualPath>, &'static str> {
        let mut index = FxHashMap::default();
        index.reserve(s.qual_paths.len());
        for (i, steps) in s.qual_paths.iter().enumerate() {
            let mut seen = FxHashSet::default();
            if steps.is_empty() || !steps.iter().all(|&step| seen.insert(step)) {
                return Err("an empty namespace lookup path or a repeated step");
            }
            if index.insert(steps.clone(), QualPath::from_index(i)).is_some() {
                return Err("a namespace lookup path interned twice");
            }
        }
        Ok(index)
    }

    #[allow(clippy::type_complexity, reason = "returns the three route intern indices together")]
    fn validate_routes(
        s: &WrittenRefsSection,
    ) -> Result<
        (
            FxHashMap<(u8, DeclName, Route), RouteSetId>,
            FxHashMap<(u8, DeclName), RouteSetId>,
            HashMap<RouteSetKey, RouteSetId>,
        ),
        &'static str,
    > {
        let chain_ok = |r: &Route| match r.kind {
            RouteKind::Ordinary { udir: Some(UdirPath::Chain(c)), .. } => {
                c.index() < s.udir_chains.len()
            }
            _ => true,
        };
        if !s.route_items.iter().all(chain_ok) {
            return Err("a route's directive chain out of range");
        }
        let path_ok = |r: &Route| match r.kind {
            RouteKind::Ordinary { path, .. } | RouteKind::Qualified { path, .. } => {
                path.index().is_none_or(|i| i < s.qual_paths.len())
            }
            _ => true,
        };
        if !s.route_items.iter().all(path_ok) {
            return Err("a route's namespace lookup path out of range");
        }
        for &name in &s.route_names {
            let Some(n) = DeclName::from_raw(name.to_raw()) else {
                return Err("a lookup route name with a reserved tag");
            };
            if n.kind() == DeclNameKind::Operator && n.as_operator().is_none() {
                return Err("a lookup route operator name out of range");
            }
        }
        let mut single_index = FxHashMap::default();
        let mut empty_index = FxHashMap::default();
        let mut route_index = HashMap::new();
        for (i, r) in s.route_sets.iter().enumerate() {
            if r.flags & !(ROUTES_COMPLETE | ROUTES_AMBIGUOUS) != 0 {
                return Err("a route set with unknown flags");
            }
            let nlo = r.names_start as usize;
            let Some(names) = s.route_names.get(nlo..nlo.saturating_add(r.names_len as usize))
            else {
                return Err("a route set past its lookup names");
            };
            let rlo = r.routes_start as usize;
            let Some(routes) = s.route_items.get(rlo..rlo.saturating_add(r.routes_len as usize))
            else {
                return Err("a route set past its routes");
            };
            let id = RouteSetId(std::num::NonZeroU32::new(i as u32 + 1).expect("i + 1 is never 0"));
            let dup = match (names, routes) {
                ([name], [route]) => single_index.insert((r.flags, *name, *route), id).is_some(),
                ([name], []) => empty_index.insert((r.flags, *name), id).is_some(),
                _ => route_index.insert((r.flags, names.into(), routes.into()), id).is_some(),
            };
            if dup {
                return Err("a route set interned twice");
            }
        }
        Ok((single_index, empty_index, route_index))
    }

    /// The search records of a section (§18.13.10): each well formed and
    /// interned once, the rows sorted, on `operator` entries and rows of
    /// the section, naming records of the pool.
    fn validate_search(s: &WrittenRefsSection) -> Result<SearchTable, &'static str> {
        let (n, nsets, npool) = (s.entries.len(), s.found_sets.len(), s.search_pool.len());
        let mut index = HashMap::with_capacity(npool);
        for (i, r) in s.search_pool.iter().enumerate() {
            if !r.is_valid(nsets, s.adl_sets.len()) {
                return Err("an operator search record out of range");
            }
            if index.insert(*r, OperSearchId::from_index(i)).is_some() {
                return Err("an operator search record interned twice");
            }
        }
        let rows_ok = s.search_rows.windows(2).all(|w| w[0].0 < w[1].0)
            && s.search_rows.iter().all(|&(id, x)| {
                id.index() < n
                    && s.entries[id.index()].role == RefRole::Operator
                    && x.index() < npool
            })
            && s.spec_search_rows.windows(2).all(|w| w[0].0 < w[1].0)
            && s.spec_search_rows.iter().all(|&(id, x)| {
                id.index() < s.specs.len()
                    && s.entries[s.specs[id.index()].entry.index()].role == RefRole::Operator
                    && x.index() < npool
            });
        if !rows_ok {
            return Err("an operator search row out of order, out of range or off an operator");
        }
        Ok(SearchTable {
            pool: s.search_pool.clone(),
            index,
            rows: s.search_rows.clone(),
            spec_rows: s.spec_search_rows.clone(),
        })
    }

    fn validate_found(
        s: &WrittenRefsSection,
        entry_ok: impl Fn(WrittenRefId) -> bool,
    ) -> Result<HashMap<FoundKey, FoundSetId>, &'static str> {
        let rows_ok = s.found_rows.windows(2).all(|w| w[0].0 < w[1].0)
            && s.found_rows.iter().all(|&(id, f)| entry_ok(id) && f.index() < s.found_sets.len());
        if !rows_ok {
            return Err("a found-set row out of order or out of range");
        }
        let mut found_index = HashMap::with_capacity(s.found_sets.len());
        for (i, f) in s.found_sets.iter().enumerate() {
            let (lo, len) = (f.start as usize, f.len as usize);
            let Some(list) = s.found_decls.get(lo..lo.saturating_add(len)) else {
                return Err("a found set past its elements");
            };
            if found_index
                .insert((f.how, f.flags, list.into()), FoundSetId::from_index(i))
                .is_some()
            {
                return Err("a found set interned twice");
            }
        }
        Ok(found_index)
    }

    fn validate_specs(specs: &[SpecRef]) -> Result<HashMap<SpecRef, u32>, &'static str> {
        let mut seen = HashMap::new();
        for (i, r) in specs.iter().enumerate() {
            if r.unkeyed & !super::SPEC_UNKEYED_MASK != 0 {
                return Err("invalid unkeyed substitution kinds");
            }
            if r.flags & SPEC_DEAD == 0 && seen.insert(r.identity(), i as u32).is_some() {
                return Err("a per-specialization row kept twice");
            }
        }
        Ok(seen)
    }

    fn validate_token_less(
        rows: &[TokenLessSelection],
        set_ok: impl Fn(Option<AdlSetId>) -> bool,
        route_ok: impl Fn(Option<RouteSetId>) -> bool,
    ) -> Result<TokenLessIndices, &'static str> {
        if !rows.iter().all(|r| set_ok(r.adl) && route_ok(r.routes)) {
            return Err("a token-less selection's ADL or route set id out of range");
        }
        let mut seen = HashMap::with_capacity(rows.len());
        let mut pattern = FxHashMap::default();
        let mut by_cause: FxHashMap<TokenLessCause, CauseIndices> = FxHashMap::default();
        for (i, r) in rows.iter().enumerate() {
            if r.flags & TOKEN_LESS_DEAD == 0 {
                let idx = i as u32;
                if seen.insert(*r, idx).is_some() {
                    return Err("a token-less selection kept twice");
                }
                if r.flags & TOKEN_LESS_DEPENDENT == 0 {
                    *pattern.entry((r.spec, r.loc, r.role, r.index, r.entity)).or_insert(0) += 1;
                }
                if r.cause != TokenLessCause::None {
                    match by_cause.entry(r.cause) {
                        std::collections::hash_map::Entry::Vacant(e) => {
                            e.insert(CauseIndices::One(idx));
                        }
                        std::collections::hash_map::Entry::Occupied(mut e) => match e.get_mut() {
                            CauseIndices::One(prev) => {
                                let a = *prev;
                                *e.get_mut() = CauseIndices::Many(vec![a, idx]);
                            }
                            CauseIndices::Many(v) => v.push(idx),
                        },
                    }
                }
            }
        }
        Ok((seen, pattern, by_cause))
    }
}

type TokenLessIndices = (
    HashMap<TokenLessSelection, u32>,
    FxHashMap<TokenLessKey, u32>,
    FxHashMap<TokenLessCause, CauseIndices>,
);

impl Ast {
    /// Writes the written-reference section after the AST (spec/ast.md
    /// §18.10.1): the table when recording is on, else the empty section
    /// (one byte).
    pub fn put_written_refs(&self, w: &mut Writer) {
        if !self.written_refs.is_on() {
            w.length(0);
            return;
        }
        let mut body = if w.is_canonical() { Writer::canonical() } else { Writer::new() };
        body.put(&self.written_refs.section());
        let bytes = body.into_bytes();
        w.length(bytes.len());
        w.bytes(&bytes);
    }

    /// Reads the section [`Ast::put_written_refs`] wrote into this AST
    /// (restored from the same snapshot), whose table then records when
    /// `on` (the restoring compilation's option). Off, the section is
    /// skipped undecoded. On, an empty section (recording was off at the
    /// snapshot) leaves the table empty with an [`Unrecorded::Prefix`]
    /// row of `files` files.
    ///
    /// # Errors
    /// A truncated or corrupt section, or one whose ids do not fit this
    /// AST (`ErrorKind::Invalid`, never a panic).
    pub fn get_written_refs(
        &mut self,
        r: &mut Reader<'_>,
        (on, keys): (bool, bool),
        files: u32,
    ) -> Result<(), SnapError> {
        let n = r.length()?;
        self.written_refs = WrittenRefs::default();
        self.written_refs.set_on(on);
        self.written_refs.set_keys_on(keys);
        if !on {
            return if n == 0 { Ok(()) } else { r.skip(n) };
        }
        if n == 0 {
            self.written_refs.note_unrecorded(Unrecorded::Prefix { files });
            return Ok(());
        }
        let bytes = r.bytes(n)?;
        let mut sub = Reader::new(bytes);
        let s: WrittenRefsSection = sub.get()?;
        let checked = self
            .check_ids(&sub)
            .and_then(|()| self.check_ref_udir_paths(&s))
            .and_then(|()| self.check_specifier_namespaces(&s))
            .and_then(|()| self.check_qual_path_decls(&s))
            .and_then(|()| self.check_proto_param_owners(&s))
            .and_then(|()| self.check_member_default_spec_owners(&s))
            .and_then(|()| self.check_subst_extras(&s))
            .and_then(|()| WrittenRefs::from_section(s, on))
            .and_then(|t| t.check_resolved_rows(self).map(|()| t));
        let finished = sub.finish();
        match (checked, finished) {
            (Ok(mut t), Ok(())) => {
                t.restore_keys(keys, files);
                t.rebuild_unlinked_waiters(self);
                self.written_refs = t;
                Ok(())
            }
            (Err(why), _) => Err(r.invalid::<WrittenRefsSection>(why)),
            (_, Err(e)) => Err(e),
        }
    }
}

impl WrittenRefs {
    /// After a restore (§18.14.5): the consumer's sub-switch is `keys`. A
    /// table made without keys, restored by a consumer that records them,
    /// lists the prefix as [`Unrecorded::PrefixKeys`] and starts with no
    /// keys; a consumer that does not record keys keeps none (and no key
    /// gap rows).
    fn restore_keys(&mut self, keys: bool, files: u32) {
        let producer = self.subst.on;
        if !keys {
            self.subst = SubstTable::default();
            self.template_ids.clear();
            self.unrecorded.retain(|u| !u.keys_only());
            if producer {
                for entry in &mut self.entries {
                    entry.extra_flags &= !REF_ADL_REACH_MASK;
                }
            }
            return;
        }
        if !producer {
            self.subst = SubstTable { on: true, ..SubstTable::default() };
            self.template_ids.clear();
            self.unrecorded.push(Unrecorded::PrefixKeys { files });
        }
    }
}

impl Ast {
    fn check_specifier_namespaces(&self, s: &WrittenRefsSection) -> Result<(), &'static str> {
        if s.leads
            .iter()
            .filter_map(|l| l.spec_namespace)
            .any(|d| d != self.tu && self.decls.get(d).kind() != DeclKind::Namespace)
        {
            return Err("a written-reference splice specifier target that is not a namespace");
        }
        Ok(())
    }

    /// Checks prototype parameter text-owner links after their IDs are range
    /// checked: strictly sorted by parameter, every key a `ParmVar`, every
    /// owner a real non-`ParmVar`, non-scope declaration (spec/ast.md §18.3.2,
    /// WP-4702).
    fn check_proto_param_owners(&self, s: &WrittenRefsSection) -> Result<(), &'static str> {
        if !s.proto_param_owners.windows(2).all(|w| w[0].0 < w[1].0) {
            return Err("prototype parameter owners out of order or duplicate");
        }
        if !s.proto_param_owners.iter().all(|&(param, owner)| {
            self.decls.get(param).kind() == DeclKind::ParmVar
                && WrittenRefs::is_valid_prototype_param_owner_kind(self.decls.get(owner).kind())
        }) {
            return Err("prototype parameter owner link with wrong declaration kind");
        }
        Ok(())
    }

    /// Checks carried member template default specialization-owner links after
    /// their IDs are range checked: strictly sorted by parameter, every key a
    /// `NonTypeTemplateParm`, and no self-ownership (WP-5037).
    fn check_member_default_spec_owners(&self, s: &WrittenRefsSection) -> Result<(), &'static str> {
        if !s.member_default_spec_owners.windows(2).all(|w| w[0].0 < w[1].0) {
            return Err("member default spec owners out of order or duplicate");
        }
        if !s.member_default_spec_owners.iter().all(|&(param, owner)| {
            param != owner
                && owner != self.tu
                && self.decls.get(param).kind() == DeclKind::NonTypeTemplateParm
        }) {
            return Err("member default spec owner link with wrong declaration kind");
        }
        Ok(())
    }

    /// An independently recorded complete path names only directives,
    /// with no repeated declaration. Validate each shared chain once.
    /// Called after the carried declaration IDs have been range checked.
    fn check_ref_udir_paths(&self, s: &WrittenRefsSection) -> Result<(), &'static str> {
        let is_directive = |d| self.decls.get(d).kind() == DeclKind::UsingDirective;
        if s.stmt_udirs.iter().any(|&(_, u)| !is_directive(u)) {
            return Err("a statement using-directive naming a non-directive declaration");
        }
        let mut checked = FxHashSet::default();
        let paths = s
            .extra
            .iter()
            .map(|&(_, x)| x.path)
            .chain(s.pattern_udir_paths.iter().map(|&(_, path)| path));
        for path in paths {
            match path {
                RefUdirPath::Complete(UdirPath::One(d)) if !is_directive(d) => {
                    return Err("a reference path naming a non-directive declaration");
                }
                RefUdirPath::Complete(UdirPath::Chain(c)) if checked.insert(c) => {
                    let Some(row) = s.udir_chains.get(c.index()) else {
                        return Err("a reference path's directive chain out of range");
                    };
                    let start = row.start as usize;
                    let Some(dirs) =
                        s.udir_chain_items.get(start..start.saturating_add(row.len as usize))
                    else {
                        return Err("a reference path's directive chain past its items");
                    };
                    let mut seen = FxHashSet::default();
                    if dirs.len() < 2 || !dirs.iter().all(|&d| is_directive(d) && seen.insert(d)) {
                        return Err("an invalid reference directive chain");
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Checks namespace path declarations after their IDs are range checked.
    fn check_qual_path_decls(&self, s: &WrittenRefsSection) -> Result<(), &'static str> {
        for &step in s.qual_paths.iter().flat_map(|path| path.iter()) {
            let valid = match step {
                QualStep::Udir(d) => self.decls.get(d).kind() == DeclKind::UsingDirective,
                QualStep::Inline(d) => {
                    self.decls.namespace(d).is_some_and(crate::decl::NamespaceData::is_inline)
                }
                QualStep::AnonRecord(d) => self.is_anonymous_record(d),
            };
            if !valid {
                return Err("a namespace lookup path step naming the wrong declaration kind");
            }
        }
        for route in &s.route_items {
            if let RouteKind::Qualified { ns, .. } = route.kind
                && ns != self.tu
                && self.decls.get(ns).kind() != DeclKind::Namespace
            {
                return Err("a qualified lookup route that does not start at a namespace");
            }
            if let RouteKind::Member { class } = route.kind
                && (!crate::assoc::is_class_kind(self.decls.get(class).kind())
                    || self.first(class) != class)
            {
                return Err(
                    "a member lookup route that does not start at a class's first declaration",
                );
            }
        }
        Ok(())
    }

    fn check_deduction_extra(&self, template: DeclId, extra: Option<DeductionExtra>) -> bool {
        if self.decls.get(template).kind() != DeclKind::FunctionTemplate {
            return false;
        }
        let Some(head) = self.template_info(template).map(|t| self.templates.param_list(t.params))
        else {
            return false;
        };
        extra.is_some_and(|extra| {
            !extra.step.has_index() || usize::from(extra.index) < self.lists.get(head.params).len()
        })
    }

    /// The list of judged checks (§18.14.4, WP-6214): strictly sorted, each
    /// entry a declaration and an argument list of this AST, and none in a
    /// table without keys.
    fn check_judged_checks(&self, s: &WrittenRefsSection) -> Result<(), &'static str> {
        use crate::ids::{RawId as _, space};
        let checks = &s.subst_judged_checks;
        if !(s.keys_on || checks.is_empty()) || !checks.windows(2).all(|w| w[0] < w[1]) {
            return Err("a judged check out of order");
        }
        let bounds = self.id_bounds();
        let in_space = |sp: usize, i: u32| i != 0 && i as usize <= bounds[sp];
        let known = |&(d, args): &(DeclId, ArgListId)| {
            in_space(space::DECL, d.raw()) && in_space(space::ARG_LIST, args.raw())
        };
        checks.iter().all(known).then_some(()).ok_or("a judged check's handle out of range")
    }

    /// The untyped payload of each carried substitution key (§18.14.5): a
    /// `DefaultArg`'s parameter is a declaration, a `PartialMatch`'s
    /// deduced list 0 or an argument list, both in this AST's arenas; and
    /// each root slot's handle (§18.14.10): an argument list, an
    /// expression or a type in this AST's arenas, nothing for a slot not
    /// reached or failed.
    fn check_subst_extras(&self, s: &WrittenRefsSection) -> Result<(), &'static str> {
        use crate::ids::space;
        let args = self.types.max_table_ids()[2];
        let ok = s.subst_keys.iter().all(|k| match k.kind {
            SubstKind::DefaultArg | SubstKind::NttpType => {
                k.extra != 0 && k.extra as usize <= self.decls.len()
            }
            SubstKind::PartialMatch => k.extra as usize <= args,
            SubstKind::Satisfaction
            | SubstKind::Alias
            | SubstKind::BaseClause
            | SubstKind::VarInit
            | SubstKind::ConstexprBody => k.extra == 0,
            SubstKind::Deduction => self.check_deduction_extra(k.template, k.deduction()),
        });
        if !ok {
            return Err("a substitution key's payload out of range");
        }
        let bounds = self.id_bounds();
        let in_space = |sp: usize, i: u32| i != 0 && i as usize <= bounds[sp];
        let edges = s.subst_inst_caller_events.iter().flat_map(|(_, events)| {
            events.iter().filter_map(|e| match e {
                CallerEvent::Edge(d) => Some(d),
                CallerEvent::Miss | CallerEvent::Inst(_, _) => None,
            })
        });
        let exempt = s.subst_key_exempt.iter().flat_map(|(_, r)| r.iter().map(|x| &x.target));
        let deleg_ok =
            s.subst_delegations.iter().chain(edges).chain(exempt).all(|d| match d.kind {
                SubstKind::DefaultArg | SubstKind::NttpType => {
                    d.extra != 0 && d.extra as usize <= self.decls.len()
                }
                SubstKind::Satisfaction
                | SubstKind::Alias
                | SubstKind::PartialMatch
                | SubstKind::BaseClause
                | SubstKind::VarInit
                | SubstKind::ConstexprBody => d.extra == 0,
                SubstKind::Deduction => self.check_deduction_extra(d.template, d.deduction()),
            });
        if !deleg_ok {
            return Err("a substitution delegation payload out of range");
        }
        // A pass carries a region set exactly on the `Deduce` step; a
        // failed key's region is only recorded on that step.
        let tagged = |recs: &[SubstDelegation], pass: bool| {
            (s.keys_on || recs.is_empty())
                && recs.windows(2).all(|w| w[0] < w[1])
                && recs.iter().all(|d| {
                    let extra = if pass {
                        DeduceRegions::tagged_ok(d.extra)
                    } else {
                        DeduceRegion::tagged_ok(d.extra)
                    };
                    d.kind == SubstKind::Deduction && self.check_deduction_extra(d.template, extra)
                })
        };
        if !tagged(&s.subst_deduction_passed, true) {
            return Err("a passed deduction step out of order or out of range");
        }
        if !tagged(&s.subst_deduction_failed_regions, false) {
            return Err("a failed deduction region out of order or out of range");
        }
        self.check_judged_checks(s)?;
        if !s.subst_fn_sig_keys.iter().all(|(d, _)| in_space(space::DECL, d.index())) {
            return Err("a function signature key's specialization declaration out of range");
        }
        let slots_ok = s.subst_root_slots.iter().all(|x| {
            (x.reserved() == 0 || x.tag == RootTag::NotReached)
                && match x.tag {
                    RootTag::NotReached | RootTag::Failed => x.raw() == 0,
                    RootTag::Args => in_space(space::ARG_LIST, x.raw()),
                    RootTag::Expr => in_space(space::EXPR, x.raw()),
                    RootTag::Type => in_space(space::TYPE, x.raw() >> 3),
                }
        });
        if !slots_ok {
            return Err("a root slot's handle out of range");
        }
        let spelling_ok = s.subst_key_spelling.iter().all(|(_, x)| {
            in_space(space::ARG_LIST, crate::ids::RawId::raw(x.args))
                && x.root.is_none_or(|q| in_space(space::TYPE, q.to_raw() >> 3))
        });
        if !spelling_ok {
            return Err("a key spelling's handle out of range");
        }
        let ded_ok = s.subst_deduction_inputs.iter().all(|d| {
            in_space(space::DECL, crate::ids::RawId::raw(d.template))
                && d.spec.is_none_or(|sp| in_space(space::DECL, crate::ids::RawId::raw(sp)))
                && match d.place {
                    SelectionPlace::SpecEntry { spec, .. } => {
                        in_space(space::DECL, crate::ids::RawId::raw(spec))
                    }
                    _ => true,
                }
        }) && s
            .subst_deduction_input_operands
            .iter()
            .all(|&e| in_space(space::EXPR, crate::ids::RawId::raw(e)));
        if ded_ok { Ok(()) } else { Err("a deduction-input handle out of range") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::written_refs::{
        DeductionStep, DefOnlyObject, DefOnlyRoute, DefOnlySite, DependentBaseAnswer, ObjectClass,
        ObjectLookup, ObjectLookupGaps, ObjectLookupOutcome, ObjectSiteForm, RefLookup,
        RefQualifier, RefRole, RouteState,
    };
    use kiln_source::Span;

    fn entry(q: RefQualifier) -> WrittenRef {
        WrittenRef {
            range: Span::new(Loc::from_raw(5), Loc::from_raw(6)),
            entity: None,
            found: None,
            enclosing: None,
            qualifier: q,
            role: RefRole::Expr,
            flags: 0,
            extra_flags: 0,
            how: RefLookup::None,
        }
    }

    fn new_ast() -> Ast {
        Ast::new(
            std::sync::Arc::new(kiln_source::symbol::Interner::new()),
            crate::types::TypeContext::default(),
        )
    }

    /// The index of a new AST's translation unit, a declaration in range.
    fn ast_tu_index() -> u32 {
        new_ast().tu.index()
    }

    fn put(ast: &Ast) -> Vec<u8> {
        let mut w = Writer::new();
        ast.put_written_refs(&mut w);
        w.into_bytes()
    }

    #[test]
    fn off_writes_one_byte_and_reads_nothing() {
        let ast = new_ast();
        assert_eq!(put(&ast), vec![0]);
        let mut on = new_ast();
        on.written_refs.set_on(true);
        let _ = on.written_refs.push(entry(RefQualifier::NONE));
        let bytes = put(&on);
        assert!(bytes.len() > 1);
        // A consumer that does not record skips the section.
        let mut back = new_ast();
        let mut r = Reader::new(&bytes);
        back.get_written_refs(&mut r, (false, false), 3).expect("skipped");
        assert_eq!(r.remaining(), 0);
        assert!(back.written_refs.is_empty() && back.written_refs.unrecorded().is_empty());
        // One that does gets the entries back.
        let mut r = Reader::new(&bytes);
        back.get_written_refs(&mut r, (true, false), 3).expect("read");
        assert_eq!(back.written_refs.len(), 1);
        assert!(back.written_refs.is_on());
        // An empty section read with recording on is a noted gap.
        let mut r = Reader::new(&[0]);
        back.get_written_refs(&mut r, (true, false), 3).expect("read");
        assert_eq!(back.written_refs.unrecorded(), &[Unrecorded::Prefix { files: 3 }]);
    }

    #[test]
    fn declared_links_follow_rollback_and_validate() {
        let mut ast = new_ast();
        let refs = &mut ast.written_refs;
        refs.set_on(true);
        let redecl = WrittenRef { role: RefRole::Redecl, ..entry(RefQualifier::NONE) };
        let keep = refs.push(redecl).unwrap();
        let remove_decl = refs.push(redecl).unwrap();
        let mark = refs.mark(ast.decls.len());
        let remove_entry = refs.push(redecl).unwrap();
        refs.set_declared(keep, ast.tu);
        refs.set_declared(remove_decl, DeclId::new(ast.tu.index() + 1));
        refs.set_declared(remove_entry, ast.tu);
        let mut back = new_ast();
        let bad = put(&ast);
        assert!(back.get_written_refs(&mut Reader::new(&bad), (true, false), 0).is_err());

        let refs = &mut ast.written_refs;
        refs.truncate(mark);
        assert_eq!(refs.declared(keep), Some(ast.tu));
        assert_eq!(refs.declared(remove_decl), None);
        assert_eq!(refs.declared(remove_entry), None);
        // A trial can attach a link to a surviving row without adding rows.
        refs.set_declared(remove_decl, DeclId::new(ast.tu.index() + 1));
        refs.truncate(mark);
        assert_eq!(refs.declared(keep), Some(ast.tu));
        assert_eq!(refs.declared(remove_decl), None);
        let mut bad = refs.section();
        bad.declared.push((keep, ast.tu));
        assert!(WrittenRefs::from_section(bad, true).is_err());
        let mut bad = refs.section();
        bad.entries[keep.index()].role = RefRole::Type;
        assert!(WrittenRefs::from_section(bad, true).is_err());
    }

    #[test]
    fn proto_param_owners_follow_rollback_and_validate() {
        use crate::builder::AstBuilder;
        use crate::decl::LinkageLang;
        use crate::names::DeclName;
        use crate::{DeclHead, QualType};

        let make_ast = || {
            let mut ast = new_ast();
            ast.written_refs.set_on(true);
            let tu = ast.tu;
            let ns = AstBuilder::new(&mut ast).namespace(
                DeclHead::new(tu, DeclName::EMPTY, Loc::INVALID),
                false,
                None,
            );
            let linkage =
                AstBuilder::new(&mut ast).linkage_spec(tu, LinkageLang::Cxx, Loc::INVALID);
            let export = AstBuilder::new(&mut ast).export_decl(tu, Loc::INVALID);
            let owner = AstBuilder::new(&mut ast).typedef(
                DeclHead::new(ns, DeclName::EMPTY, Loc::INVALID),
                DeclKind::TypeAlias,
                QualType::ERROR,
                None,
            );
            let p1 = AstBuilder::new(&mut ast).prototype_param(
                ns,
                DeclName::EMPTY,
                Loc::INVALID,
                QualType::ERROR,
                0,
                0,
            );
            let mark = ast.written_ref_mark();
            let p2 = AstBuilder::new(&mut ast).prototype_param(
                ns,
                DeclName::EMPTY,
                Loc::INVALID,
                QualType::ERROR,
                1,
                0,
            );
            (ast, ns, linkage, export, owner, p1, p2, mark)
        };

        let (mut ast, ns, linkage, export, owner, p1, p2, mark) = make_ast();
        let tu = ast.tu;
        ast.written_refs.set_on(true);
        // Pending prototype parameter inside a scope is never published until claimed.
        ast.written_refs.note_prototype_param(p1, None);
        assert_eq!(ast.written_refs.prototype_param_owner(p1), None);
        assert_eq!(ast.written_refs.text_owner(p1), p1);
        assert!(ast.written_refs.prototype_param_owners().is_empty());

        ast.written_refs.claim_prototype_params(tu.index(), owner);
        assert_eq!(ast.written_refs.prototype_param_owner(p1), Some(owner));
        assert_eq!(ast.written_refs.text_owner(p1), owner);
        assert_eq!(ast.written_refs.text_owner(owner), owner);

        // Pending param after `mark` triggers `has_unclaimed`, stays unpublished,
        // is not serialized, and is dropped by `truncate(mark)`.
        ast.written_refs.note_prototype_param(p2, None);
        assert_eq!(ast.written_refs.prototype_param_owner(p2), None);
        assert!(ast.written_refs.has_unclaimed(mark));
        assert_eq!(ast.written_refs.section().proto_param_owners, vec![(p1, owner)]);
        ast.written_refs.truncate(mark);
        assert!(!ast.written_refs.has_unclaimed(mark));
        assert_eq!(ast.written_refs.prototype_param_owner(p1), Some(owner));
        assert_eq!(ast.written_refs.prototype_param_owner(p2), None);

        // Valid round-trip preserves prototype parameter owners.
        let bytes = put(&ast);
        let (mut back, ..) = make_ast();
        back.get_written_refs(&mut Reader::new(&bytes), (true, false), 0)
            .expect("valid proto_param_owners restore");
        assert_eq!(back.written_refs.prototype_param_owner(p1), Some(owner));
        assert_eq!(back.written_refs.prototype_param_owners(), &[(p1, owner)]);

        let assert_rejected = |label: &str, rows: Vec<(DeclId, DeclId)>| {
            let mut sec = ast.written_refs.section();
            sec.proto_param_owners = rows;
            let mut body = Writer::new();
            body.put(&sec);
            let mut out = Writer::new();
            out.length(body.as_bytes().len());
            out.bytes(body.as_bytes());
            let (mut b, ..) = make_ast();
            assert!(
                b.get_written_refs(&mut Reader::new(&out.into_bytes()), (true, false), 0).is_err(),
                "expected {label} to be rejected"
            );
        };

        assert_rejected("duplicate keys", vec![(p1, owner), (p1, owner)]);
        assert_rejected("unordered keys", vec![(p2, owner), (p1, owner)]);
        assert_rejected("non-ParmVar key", vec![(owner, owner)]);
        assert_rejected("ParmVar value", vec![(p1, p2)]);
        for (label, bad_owner) in [
            ("TranslationUnit owner", tu),
            ("Namespace owner", ns),
            ("LinkageSpec owner", linkage),
            ("Export owner", export),
        ] {
            assert_rejected(label, vec![(p1, bad_owner)]);
        }
        assert_rejected(
            "out-of-range DeclId",
            vec![(p1, DeclId::new(ast.decls.len() as u32 + 99))],
        );
    }

    /// WP-5037 (`spec/ast.md` §18.11.1, §18.16): `member_default_spec_owners`
    /// rolls back with `truncate`, round-trips through snapshots, and rejects
    /// unsorted, duplicate, self-owned, TU-owned, wrong-kind, or out-of-range
    /// rows.
    #[test]
    fn member_default_spec_owners_follow_rollback_and_validate() {
        use crate::builder::AstBuilder;
        use crate::decl::TagKind;
        use crate::names::DeclName;
        use crate::{DeclHead, QualType};

        let make_ast = || {
            let mut ast = new_ast();
            ast.written_refs.set_on(true);
            let tu = ast.tu;
            let owner = AstBuilder::new(&mut ast).record(
                DeclHead::new(tu, DeclName::EMPTY, Loc::INVALID),
                TagKind::Struct,
                None,
            );
            let p1 = AstBuilder::new(&mut ast).non_type_template_parm(
                DeclHead::new(owner, DeclName::EMPTY, Loc::INVALID),
                QualType::INT,
                0,
                0,
                false,
            );
            let p2 = AstBuilder::new(&mut ast).non_type_template_parm(
                DeclHead::new(owner, DeclName::EMPTY, Loc::INVALID),
                QualType::INT,
                0,
                1,
                false,
            );
            (ast, owner, p1, p2)
        };

        let (mut ast, owner, p1, p2) = make_ast();
        ast.written_refs.note_member_default_spec_owner(p1, owner);
        let mark = ast.written_refs.mark(p1.index() as usize);
        ast.written_refs.note_member_default_spec_owner(p2, owner);
        assert_eq!(ast.written_refs.member_default_spec_owner(p2), Some(owner));
        ast.written_refs.truncate(mark);
        assert_eq!(ast.written_refs.member_default_spec_owner(p1), Some(owner));
        assert_eq!(ast.written_refs.member_default_spec_owner(p2), None);

        let bytes = put(&ast);
        let (mut back, ..) = make_ast();
        back.get_written_refs(&mut Reader::new(&bytes), (true, false), 0)
            .expect("valid member_default_spec_owners restore");
        assert_eq!(back.written_refs.member_default_spec_owner(p1), Some(owner));
        assert_eq!(back.written_refs.member_default_spec_owners(), &[(p1, owner)]);

        let assert_rejected = |label: &str, rows: Vec<(DeclId, DeclId)>| {
            let mut sec = ast.written_refs.section();
            sec.member_default_spec_owners = rows;
            let mut body = Writer::new();
            body.put(&sec);
            let mut out = Writer::new();
            out.length(body.as_bytes().len());
            out.bytes(body.as_bytes());
            let (mut b, ..) = make_ast();
            assert!(
                b.get_written_refs(&mut Reader::new(&out.into_bytes()), (true, false), 0).is_err(),
                "expected {label} to be rejected"
            );
        };
        assert_rejected("duplicate keys", vec![(p1, owner), (p1, owner)]);
        assert_rejected("unordered keys", vec![(p2, owner), (p1, owner)]);
        assert_rejected("non-NTTP key", vec![(owner, p1)]);
        assert_rejected("self owner", vec![(p1, p1)]);
        assert_rejected("TU owner", vec![(p1, ast.tu)]);
        assert_rejected("out-of-range owner", vec![(p1, DeclId::new(ast.decls.len() as u32 + 99))]);
    }

    #[test]
    fn quiet_selection_gaps_survive_snapshot_restore() {
        use crate::written_refs::{CoverageGap, SelectionCoverage};

        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let entry = ast
            .written_refs
            .push(WrittenRef {
                range: Span::new(Loc::from_raw(5), Loc::from_raw(6)),
                entity: None,
                found: None,
                enclosing: Some(ast.tu),
                qualifier: RefQualifier::NONE,
                role: RefRole::Type,
                flags: REF_DEPENDENT,
                extra_flags: 0,
                how: RefLookup::Unqualified,
            })
            .unwrap();
        ast.written_refs.add_suspended_instantiations(3);
        let bytes = put(&ast);
        let mut restored = new_ast();
        restored.get_written_refs(&mut Reader::new(&bytes), (true, true), 0).unwrap();
        assert_eq!(restored.written_refs.suspended_instantiations(), 3);
        let sm = kiln_source::SourceManager::new();
        let ix = restored.written_refs.selection_coverage_index(&restored, &sm);
        let gap = SelectionCoverage::Incomplete(CoverageGap::SuspendedInstantiation);
        assert_eq!(restored.written_refs.selection_coverage(&restored, &ix, entry), gap);
        assert_eq!(restored.written_refs.holder_coverage(&restored, &ix, restored.tu), gap);
    }

    /// spec/ast.md §18.9.4 "Misses" (WP-3919): the misses round trip in
    /// recording order with their index rebuilt (a miss noted again after
    /// the restore is kept once); a miss carried twice, or of a
    /// declaration past the reading AST's (the id check every carried
    /// declaration gets), is rejected.
    #[test]
    fn spec_misses_round_trip_and_are_validated() {
        use super::super::SpecMissFrame;

        let tu = DeclId::new(ast_tu_index());
        let misses = [
            SpecMiss { spec: tu, at: Loc::from_raw(9), frame: SpecMissFrame::Instantiation },
            SpecMiss { spec: tu, at: Loc::from_raw(4), frame: SpecMissFrame::DiscardedNoKey },
            SpecMiss { spec: tu, at: Loc::from_raw(5), frame: SpecMissFrame::CommittedRepeat },
            SpecMiss { spec: tu, at: Loc::from_raw(6), frame: SpecMissFrame::KeylessFrame },
            SpecMiss { spec: tu, at: Loc::from_raw(7), frame: SpecMissFrame::Unknown },
        ];
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let _ = ast.written_refs.push(entry(RefQualifier::NONE));
        for &m in &misses {
            ast.written_refs.note_spec_miss(m);
        }
        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("read");
        assert_eq!(back.written_refs.spec_misses(), &misses);
        back.written_refs.note_spec_miss(misses[0]);
        assert_eq!(back.written_refs.spec_misses().len(), misses.len(), "the index is rebuilt");
        // Duplicate (spec, at) even with a different frame must be rejected.
        let mut section = ast.written_refs.section();
        section.spec_misses.push(SpecMiss {
            spec: misses[0].spec,
            at: misses[0].at,
            frame: SpecMissFrame::DiscardedNoKey,
        });
        assert!(WrittenRefs::from_section(section, true).is_err(), "a miss twice");
        let mut far = new_ast();
        far.written_refs.set_on(true);
        let _ = far.written_refs.push(entry(RefQualifier::NONE));
        far.written_refs.note_spec_miss(SpecMiss {
            spec: DeclId::new(1 << 20),
            at: misses[0].at,
            frame: SpecMissFrame::Instantiation,
        });
        let bytes = put(&far);
        let mut rd = Reader::new(&bytes);
        let e = new_ast().get_written_refs(&mut rd, (true, false), 0).unwrap_err();
        assert!(format!("{e:?}").contains("declaration id out of range"), "{e:?}");
    }

    /// spec/ast.md §18.9.1 (WP-3933): `WrittenRef::extra_flags`
    /// (`REF_WOULD_BE_DEPENDENT`) round-trips through snapshots; unknown bits
    /// and invariant violations (`REF_DEPENDENT` set or `entity.is_none()`)
    /// are rejected on restore.
    #[test]
    fn would_be_dependent_extra_flags_round_trip_and_validate() {
        let tu = DeclId::new(ast_tu_index());
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let e = WrittenRef { entity: Some(tu), ..entry(RefQualifier::NONE) };
        let id = ast.written_refs.push(e).expect("on");
        assert!(!ast.written_refs.get(id).would_be_dependent());
        ast.written_refs.set_would_be_dependent(id);
        assert!(ast.written_refs.get(id).would_be_dependent());
        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("read");
        assert!(back.written_refs.get(id).would_be_dependent());
        assert_eq!(back.written_refs.get(id).extra_flags, REF_WOULD_BE_DEPENDENT);

        let section = ast.written_refs.section();
        // Every `extra_flags` bit is assigned; the top one (`REF_FOLDED_OPERAND`)
        // on an entry that is not dependent is rejected.
        let mut unknown = section.clone();
        unknown.entries[0].extra_flags = 0x80;
        assert!(
            WrittenRefs::from_section(unknown, true).is_err(),
            "folded-operand bit on a non-dependent entry",
        );

        let mut dep_combo = section.clone();
        dep_combo.entries[0].flags |= REF_DEPENDENT;
        assert!(
            WrittenRefs::from_section(dep_combo, true).is_err(),
            "would-be-dependent combined with REF_DEPENDENT",
        );

        let mut no_entity = section;
        no_entity.entries[0].entity = None;
        assert!(
            WrittenRefs::from_section(no_entity, true).is_err(),
            "would-be-dependent without an entity",
        );
    }

    #[test]
    fn dependent_type_member_pattern_round_trips() {
        use crate::written_refs::DependentLookupKind;

        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let e = WrittenRef {
            flags: REF_DEPENDENT,
            extra_flags: REF_DEPENDENT_TYPE_MEMBER,
            ..entry(RefQualifier::SPECIFIER)
        };
        let id = ast.written_refs.push(e).unwrap();
        let bytes = put(&ast);
        let mut back = new_ast();
        back.get_written_refs(&mut Reader::new(&bytes), (true, false), 0).unwrap();
        assert_eq!(
            back.written_refs.get(id).dependent_lookup_kind(),
            Some(DependentLookupKind::TypeMember),
        );

        for bad in [
            WrittenRef { flags: 0, ..e },
            WrittenRef { entity: Some(ast.tu), ..e },
            WrittenRef { qualifier: RefQualifier::NONE, ..e },
            WrittenRef { qualifier: RefQualifier::GLOBAL, ..e },
        ] {
            let mut section = ast.written_refs.section();
            section.entries[0] = bad;
            assert!(WrittenRefs::from_section(section, true).is_err(), "{bad:?}");
        }
    }

    /// spec/ast.md §18.12.8 (WP-5114, WP-5249): the dependent-call record
    /// (`REF_DEPENDENT_CALL`, `REF_CALL_HELD`) is kept once, round-trips
    /// through snapshots, is dropped when the entry is resolved, and a held
    /// bit without the call bit or a call bit on a resolved entry is
    /// rejected on restore.
    #[test]
    fn dependent_call_record_round_trips_and_validates() {
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let dep = WrittenRef { flags: REF_DEPENDENT, ..entry(RefQualifier::NONE) };
        let held = ast.written_refs.push(dep).unwrap();
        let free = ast.written_refs.push(dep).unwrap();
        let plain = ast.written_refs.push(dep).unwrap();
        ast.written_refs.note_dependent_call(held, true, Some(AdlReach::Fixed));
        ast.written_refs.note_dependent_call(free, false, Some(AdlReach::Dependent));
        // The first record stands.
        ast.written_refs.note_dependent_call(free, true, Some(AdlReach::None));
        assert_eq!(ast.written_refs.get(held).held_by_mangled_type(), Some(true));
        assert_eq!(ast.written_refs.get(free).held_by_mangled_type(), Some(false));
        assert_eq!(ast.written_refs.get(plain).held_by_mangled_type(), None);
        let bytes = put(&ast);
        let mut back = new_ast();
        back.get_written_refs(&mut Reader::new(&bytes), (true, true), 0).unwrap();
        assert_eq!(back.written_refs.get(held).adl_reach(), Some(AdlReach::Fixed));
        assert_eq!(back.written_refs.get(free).adl_reach(), Some(AdlReach::Dependent));
        assert_eq!(back.written_refs.get(plain).adl_reach(), None);
        assert_eq!(back.written_refs.get(held).held_by_mangled_type(), Some(true));
        assert_eq!(back.written_refs.get(free).held_by_mangled_type(), Some(false));
        assert_eq!(back.written_refs.get(plain).held_by_mangled_type(), None);

        // A resolved entry is no dependent call: no record, and none is made.
        let tu = ast.tu;
        ast.written_refs.set_target(held, Some(tu), None, 0);
        assert_eq!(ast.written_refs.get(held).held_by_mangled_type(), None);
        assert_eq!(ast.written_refs.get(held).adl_reach(), None);
        ast.written_refs.note_dependent_call(held, false, Some(AdlReach::None));
        assert_eq!(ast.written_refs.get(held).adl_reach(), None);
        assert_eq!(ast.written_refs.get(held).held_by_mangled_type(), None);

        let e = WrittenRef { extra_flags: REF_DEPENDENT_CALL, ..dep };
        for bad in [
            WrittenRef { extra_flags: REF_CALL_HELD, ..dep },
            WrittenRef { flags: 0, ..e },
            WrittenRef { entity: Some(tu), ..e },
        ] {
            let mut section = ast.written_refs.section();
            section.entries[0] = bad;
            assert!(WrittenRefs::from_section(section, true).is_err(), "{bad:?}");
        }
    }

    /// spec/ast.md §18.17 (WP-3918): the stored mark word encodes the
    /// declaration count and the block-directive bit; the sentinels decode
    /// to their variants and a huge count clamps below them.
    #[test]
    fn marks_encode_and_decode() {
        use crate::written_refs::{LookupMark, MARK_IMPORTED, MARK_MAX, MARK_NO_CONTEXT};
        let at = |decls, block_directive| LookupMark::At { decls, block_directive };
        assert_eq!(LookupMark::decode(LookupMark::encode(7, false)), at(7, false));
        assert_eq!(LookupMark::decode(LookupMark::encode(7, true)), at(7, true));
        assert_eq!(LookupMark::decode(MARK_NO_CONTEXT), LookupMark::NoContext);
        assert_eq!(LookupMark::decode(MARK_IMPORTED), LookupMark::Imported);
        assert_eq!(LookupMark::encode(usize::MAX, false), MARK_MAX);
        assert_eq!(
            LookupMark::decode(LookupMark::encode(usize::MAX, true)).decls(),
            Some(MARK_MAX)
        );
        assert_eq!(LookupMark::NoContext.decls(), None);
    }

    /// spec/ast.md §18.17.5 (WP-3918): marks are kept only under the
    /// sub-switch, a row pushed before it is on reads `NoContext`, a
    /// truncation drops the marks with the rows, and both columns round
    /// trip through a snapshot; a column that does not match its rows is
    /// rejected, and a consumer without marks drops them.
    #[test]
    fn marks_round_trip_and_are_validated() {
        use crate::written_refs::{LookupMark, MARK_IMPORTED, MARK_NO_CONTEXT};
        let tu = DeclId::new(ast_tu_index());
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        // Off: a pushed mark is not kept.
        let early = ast.written_refs.push_marked(entry(RefQualifier::NONE), 3).unwrap();
        assert_eq!(ast.written_refs.mark_of(early), LookupMark::NoContext);
        assert!(ast.written_refs.marks_mem_row().is_none());
        ast.written_refs.set_marks_on(true);
        assert_eq!(ast.written_refs.mark_of(early), LookupMark::NoContext, "padded");
        let blk =
            ast.written_refs.push_marked(entry(RefQualifier::NONE), LookupMark::encode(5, true));
        let blk = blk.unwrap();
        let imp = ast.written_refs.push_marked(entry(RefQualifier::NONE), MARK_IMPORTED).unwrap();
        let unmarked =
            ast.written_refs.push_marked(entry(RefQualifier::NONE), MARK_NO_CONTEXT).unwrap();
        assert_eq!(
            ast.written_refs.mark_of(blk),
            LookupMark::At { decls: 5, block_directive: true }
        );
        assert_eq!(ast.written_refs.mark_counts(), (2, 1));
        // A truncation drops the marks of the dropped rows.
        let keep = ast.written_refs.mark(0);
        let late = ast.written_refs.push_marked(entry(RefQualifier::NONE), 9).unwrap();
        assert_eq!(ast.written_refs.mark_of(late).decls(), Some(9));
        ast.written_refs.truncate(keep);
        assert_eq!(ast.written_refs.mark_counts(), (2, 1));
        ast.written_refs.set_mark(unmarked, LookupMark::encode(4, false));
        assert_eq!(ast.written_refs.mark_counts(), (1, 1));
        // A per-specialization row starts without an ADL mark.
        let spec = SpecRef {
            entry: blk,
            spec: tu,
            entity: None,
            found: None,
            adl: None,
            udir: None,
            naming_class: None,
            flags: 0,
            how: RefLookup::None,
            unkeyed: 0,
            routes: None,
        };
        let sid = ast.written_refs.push_spec(spec);
        assert_eq!(ast.written_refs.spec_mark_of(sid), LookupMark::NoContext);
        ast.written_refs.set_spec_mark(sid, LookupMark::encode(6, true));
        let six = LookupMark::At { decls: 6, block_directive: false };
        assert_eq!(ast.written_refs.spec_mark_of(sid), six, "the bit is not kept");
        let row = ast.written_refs.marks_mem_row().expect("on");
        assert_eq!(row.count, 4);
        // The round trip.
        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("read");
        back.written_refs.set_marks_on(true);
        for id in [early, blk, imp, unmarked] {
            assert_eq!(back.written_refs.mark_of(id), ast.written_refs.mark_of(id));
        }
        assert_eq!(back.written_refs.spec_mark_of(sid), six);
        // A consumer without marks drops them.
        back.written_refs.set_marks_on(false);
        assert_eq!(back.written_refs.mark_of(blk), LookupMark::NoContext);
        assert!(back.written_refs.marks_mem_row().is_none());
        // A producer without marks: the consumer reads NoContext.
        let mut plain = new_ast();
        plain.written_refs.set_on(true);
        let prefix = plain.written_refs.push_marked(entry(RefQualifier::NONE), 3).unwrap();
        let bytes = put(&plain);
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("read");
        back.written_refs.set_marks_on(true);
        assert_eq!(back.written_refs.mark_of(prefix), LookupMark::NoContext);
        // Columns that do not match their rows are rejected.
        let section = ast.written_refs.section();
        let mut short = section.clone();
        short.marks.pop();
        assert!(WrittenRefs::from_section(short, true).is_err(), "a short column");
        let mut spec_long = section.clone();
        spec_long.spec_marks.push(MARK_NO_CONTEXT);
        assert!(WrittenRefs::from_section(spec_long, true).is_err(), "a long spec column");
        let mut off = section;
        off.marks_on = false;
        assert!(WrittenRefs::from_section(off, true).is_err(), "a column without marks");
    }

    /// spec/ast.md §18.17.3 (WP-3918): the directive index answers the
    /// prefix admitted at early mark and which directives are block-scope.
    #[test]
    fn directive_index_prefix_and_block_bits() {
        use crate::written_refs::RefDirective;
        let directive =
            |d: u32, s: u32| RefDirective { decl: DeclId::new(d), scope: DeclId::new(s) };
        let mut t = WrittenRefs::default();
        t.set_on(true);
        t.set_marks_on(true);
        let dirs: Vec<_> = (0..70).map(|i| (directive(10 + 2 * i, 1), i % 3 == 0)).collect();
        t.set_directives(dirs);
        assert_eq!(t.directives().len(), 70);
        assert_eq!(t.directives_at(9).len(), 0);
        assert_eq!(t.directives_at(10).len(), 1);
        assert_eq!(t.directives_at(13).len(), 2);
        assert_eq!(t.directives_at(u32::MAX).len(), 70);
        assert!(t.directive_is_block(0) && !t.directive_is_block(1) && t.directive_is_block(69));
        assert!(!t.directive_is_block(70));
    }

    /// spec/ast.md §18.12: the found sets round trip (the content index
    /// rebuilt); a row out of order and a set interned twice are rejected.
    #[test]
    fn found_sets_round_trip_and_are_validated() {
        use crate::written_refs::{FOUND_ADL, REF_DEPENDENT};
        let el = |d: u32| FoundDecl { decl: DeclId::new(d), found: DeclId::new(d) };
        let tu = ast_tu_index();
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let dep = WrittenRef { flags: REF_DEPENDENT, ..entry(RefQualifier::NONE) };
        let a = ast.written_refs.push(dep).unwrap();
        let b = ast.written_refs.push(dep).unwrap();
        let s = ast.written_refs.intern_found(&[el(tu)], RefLookup::Unqualified, FOUND_ADL);
        ast.written_refs.set_found(a, s);
        ast.written_refs.set_found(b, s);
        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("read");
        assert_eq!(
            back.written_refs.found_at_definition(a),
            ast.written_refs.found_at_definition(a)
        );
        let mut section = ast.written_refs.section();
        let ok = WrittenRefs::from_section(section.clone(), true).expect("valid");
        assert_eq!(ok.found_at_definition(b), ast.written_refs.found_at_definition(b));
        let mut t = ok;
        assert_eq!(
            t.intern_found(&[el(tu)], RefLookup::Unqualified, FOUND_ADL),
            s,
            "the index is rebuilt"
        );
        section.found_rows.swap(0, 1);
        assert!(WrittenRefs::from_section(section.clone(), true).is_err(), "rows out of order");
        section.found_rows.swap(0, 1);
        section.found_sets.push(section.found_sets[0]);
        assert!(WrittenRefs::from_section(section.clone(), true).is_err(), "a set twice");
        section.found_sets.pop();
        section.found_sets[0].len = 2;
        assert!(WrittenRefs::from_section(section, true).is_err(), "a set past its elements");
    }

    /// spec/ast.md §18.13.10 (WP-3849): the operator search records and
    /// rows round trip (the record index rebuilt); a record interned
    /// twice, rows out of order and a row off an operator are rejected.
    #[test]
    fn operator_searches_round_trip_and_are_validated() {
        use crate::names::OverloadedOperator as OO;
        use crate::written_refs::{
            AdlSet, OperSearch, SEARCH_ADL, SEARCH_CONVERSIONS, SEARCH_MEMBER,
            SEARCH_MEMBER_REVERSED,
        };
        let tu = DeclId::new(ast_tu_index());
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let op = WrittenRef { role: RefRole::Operator, ..entry(RefQualifier::NONE) };
        let a = ast.written_refs.push(op).unwrap();
        let b = ast.written_refs.push(op).unwrap();
        let _plain = ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();
        let el = FoundDecl { decl: tu, found: tu };
        let f = ast.written_refs.intern_found(&[el], RefLookup::Adl, 0);
        let nf = ast.written_refs.intern_found(&[el], RefLookup::Qualified, 0);
        let scopes = ast.written_refs.intern_adl(AdlSet::new(&[tu], &[], &[]));
        let ne = OperSearch {
            adl: [Some(f), Some(f)],
            ne_scopes: Some(scopes),
            ne_found: Some(nf),
            ..OperSearch::new(
                OO::ExclaimEqual,
                SEARCH_MEMBER
                    | SEARCH_ADL
                    | ((SEARCH_MEMBER | SEARCH_MEMBER_REVERSED | SEARCH_ADL) << 4),
            )
        };
        let lt = OperSearch::new(OO::Less, SEARCH_MEMBER);
        let call =
            OperSearch { flags: SEARCH_CONVERSIONS, ..OperSearch::new(OO::Call, SEARCH_MEMBER) };
        let called = ast.written_refs.push(op).unwrap();
        ast.written_refs.set_search(called, call);
        ast.written_refs.set_search(a, ne);
        ast.written_refs.set_search(b, lt);
        let spec = SpecRef {
            entry: a,
            spec: tu,
            entity: None,
            found: None,
            adl: None,
            routes: None,
            udir: None,
            naming_class: None,
            flags: 0,
            how: RefLookup::None,
            unkeyed: 0,
        };
        let sid = ast.written_refs.push_spec(spec);
        ast.written_refs.set_spec_search(sid, lt);
        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("read");
        assert_eq!(back.written_refs.search(a), Some(&ne));
        assert_eq!(back.written_refs.search(b), Some(&lt));
        assert_eq!(back.written_refs.spec_search(sid), Some(&lt));
        assert_eq!(back.written_refs.search(called), Some(&call));
        let before = back.written_refs.search_pool().len();
        back.written_refs.set_search(b, ne);
        assert_eq!(back.written_refs.search_pool().len(), before, "the index is rebuilt");
        let section = ast.written_refs.section();
        let mut twice = section.clone();
        twice.search_pool.push(twice.search_pool[0]);
        assert!(WrittenRefs::from_section(twice, true).is_err(), "a record twice");
        let mut order = section.clone();
        order.search_rows.swap(0, 1);
        assert!(WrittenRefs::from_section(order, true).is_err(), "rows out of order");
        let mut plain = section.clone();
        plain.search_rows[1].0 = WrittenRefId::from_index(2);
        assert!(WrittenRefs::from_section(plain, true).is_err(), "a row off an operator");
        let mut bad = section.clone();
        let at = |p: &[OperSearch], r: OperSearch| p.iter().position(|&x| x == r).unwrap();
        let i = at(&bad.search_pool, lt);
        bad.search_pool[i].adl[0] = Some(f);
        assert!(WrittenRefs::from_section(bad, true).is_err(), "a found set without ADL");
        let mut scope = section.clone();
        scope.adl_sets.clear();
        assert!(WrittenRefs::from_section(scope, true).is_err(), "a scope set out of range");
        let mut half = section;
        let i = at(&half.search_pool, ne);
        half.search_pool[i].ne_found = None;
        assert!(WrittenRefs::from_section(half, true).is_err(), "half an operator!= search");
    }

    /// spec/ast.md §18.3.1 (WP-3144): the declarator groups round trip;
    /// a group of one, groups out of order and a shared entry without its
    /// group are rejected.
    #[test]
    fn groups_round_trip_and_are_validated() {
        // A new AST has one declaration in range: the group repeats it.
        let tu = DeclId::new(ast_tu_index());
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let e = WrittenRef { enclosing: Some(tu), ..entry(RefQualifier::NONE) };
        let id = ast.written_refs.push(e).unwrap();
        ast.written_refs.share_group((0, 1), &[tu, tu]);
        assert_eq!(ast.written_refs.get(id).flags, REF_GROUP);
        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("read");
        assert_eq!(back.written_refs.holders(id), &[tu, tu]);
        assert_eq!(back.written_refs.group(tu), Some(&[tu, tu][..]));
        let section = ast.written_refs.section();
        let mut one = section.clone();
        one.groups[0].len = 1;
        assert!(WrittenRefs::from_section(one, true).is_err(), "a group of one");
        let mut twice = section.clone();
        twice.groups.push(twice.groups[0]);
        assert!(WrittenRefs::from_section(twice, true).is_err(), "groups out of order");
        let mut none = section;
        none.groups.clear();
        assert!(WrittenRefs::from_section(none, true).is_err(), "a shared entry alone");
    }

    #[test]
    fn a_qualifier_after_its_entry_is_rejected() {
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let first = WrittenRefId::from_index(0);
        let _ = ast.written_refs.push(entry(RefQualifier::entry(first)));
        let bytes = put(&ast);
        let mut r = Reader::new(&bytes);
        assert!(ast.get_written_refs(&mut r, (true, false), 0).is_err());
    }

    #[test]
    fn leads_round_trip_and_a_colon_off_a_global_is_rejected() {
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let link = ast.written_refs.global_link(Loc::from_raw(3));
        let ea = ast.written_refs.push(entry(link)).unwrap();
        let eb = ast.written_refs.push(entry(RefQualifier::entry(ea))).unwrap();
        ast.written_refs.set_tilde(eb, Loc::from_raw(4));
        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("read");
        assert_eq!(back.written_refs.leads(), ast.written_refs.leads());
        assert_eq!(back.written_refs.global_colon(ea), Some(Loc::from_raw(3)));
        assert_eq!(back.written_refs.tilde(eb), Some(Loc::from_raw(4)));
        // A `::` on an entry that is not globally qualified.
        let mut bad = new_ast();
        bad.written_refs.set_on(true);
        let ec = bad.written_refs.push(entry(RefQualifier::NONE)).unwrap();
        bad.written_refs.set_lead(ec, Some(Loc::from_raw(3)), None, None);
        let bytes = put(&bad);
        let mut rd = Reader::new(&bytes);
        assert!(new_ast().get_written_refs(&mut rd, (true, false), 0).is_err());
    }

    /// Stage 6 (WP-2820): an `operator` entry's closing token and its
    /// rewritten flags round trip; a closing token on an entry of another
    /// role is rejected.
    #[test]
    fn operator_closes_round_trip_and_a_close_off_an_operator_is_rejected() {
        use crate::written_refs::{REF_BUILTIN, REF_REVERSED, REF_REWRITTEN};
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let flags = REF_REWRITTEN | REF_REVERSED;
        let op = WrittenRef { role: RefRole::Operator, flags, ..entry(RefQualifier::NONE) };
        let eo = ast.written_refs.push(op).unwrap();
        ast.written_refs.set_close(eo, Loc::from_raw(7));
        let bi = WrittenRef {
            role: RefRole::Operator,
            entity: None,
            flags: REF_BUILTIN,
            how: RefLookup::Builtin,
            ..entry(RefQualifier::NONE)
        };
        let eb = ast.written_refs.push(bi).unwrap();
        let ud = WrittenRef { role: RefRole::UdSuffix, ..entry(RefQualifier::NONE) };
        let eu = ast.written_refs.push(ud).unwrap();
        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("read");
        assert_eq!(back.written_refs.close(eo), Some(Loc::from_raw(7)));
        assert_eq!(back.written_refs.get(eo).flags, flags);
        assert_eq!(back.written_refs.get(eb).flags, REF_BUILTIN);
        assert_eq!(back.written_refs.get(eb).how, RefLookup::Builtin);
        assert_eq!(back.written_refs.get(eu).role, RefRole::UdSuffix);
        let mut bad = new_ast();
        bad.written_refs.set_on(true);
        let ec = bad.written_refs.push(entry(RefQualifier::NONE)).unwrap();
        bad.written_refs.set_close(ec, Loc::from_raw(3));
        let bytes = put(&bad);
        let mut rd = Reader::new(&bytes);
        assert!(new_ast().get_written_refs(&mut rd, (true, false), 0).is_err());
    }

    /// WP-3008: a friend specialization's written `<` and `>` round trip
    /// beside the entry.
    #[test]
    fn template_args_leads_round_trip() {
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let ef = ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();
        let eg = ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();
        ast.written_refs.set_args(ef, Loc::from_raw(5), Loc::from_raw(6));
        assert_eq!(ast.written_refs.template_args(eg), None);
        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("read");
        assert_eq!(back.written_refs.leads(), ast.written_refs.leads());
        let args = Some((Loc::from_raw(5), Loc::from_raw(6)));
        assert_eq!(back.written_refs.template_args(ef), args);
        assert_eq!(back.written_refs.template_args(eg), None);
    }

    /// spec/ast.md §18.13.6: a dependent operator's pattern nodes (both
    /// slots of a binary fold, apart from the expression's own node) and a
    /// specialization's built-in row round trip.
    #[test]
    fn operator_pattern_nodes_and_builtin_rows_round_trip() {
        use crate::expr::{ExprDeps, ExprFlags, ExprKind, ExprNode, ObjectKind, ValueCategory};
        use crate::written_refs::{PatternNode, REF_DEPENDENT, SPEC_BUILTIN, SpecRef};
        // An AST with the pattern expression the nodes name (ids are
        // range-checked against the reading AST).
        let with_expr = || {
            let mut ast = new_ast();
            let x = ast.exprs.push(ExprNode::new(
                ExprKind::IntegerLiteral,
                ValueCategory::PRValue,
                ObjectKind::Ordinary,
                ExprFlags::NONE,
                ExprDeps::NONE,
                0,
                crate::ids::QualType::unqual(crate::ids::TypeId::new(1)),
                Loc::INVALID,
                0,
                0,
            ));
            (ast, x)
        };
        let (mut ast, x) = with_expr();
        ast.written_refs.set_on(true);
        let op = WrittenRef {
            role: RefRole::Operator,
            flags: REF_DEPENDENT,
            ..entry(RefQualifier::NONE)
        };
        let first = ast.written_refs.push(op).unwrap();
        let second = ast.written_refs.push(op).unwrap();
        ast.written_refs.note_pattern_node(PatternNode::Oper(x, 0), first);
        ast.written_refs.note_pattern_node(PatternNode::Oper(x, 1), second);
        let row = SpecRef {
            entry: first,
            spec: DeclId::new(ast_tu_index()),
            entity: None,
            found: None,
            adl: None,
            routes: None,
            udir: None,
            naming_class: None,
            flags: SPEC_BUILTIN,
            how: RefLookup::Builtin,
            unkeyed: 0,
        };
        ast.written_refs.push_spec(row);
        let bytes = put(&ast);
        let (mut back, _) = with_expr();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("read");
        let t = &back.written_refs;
        assert_eq!(t.pattern_entry(PatternNode::Oper(x, 0)), Some(first));
        assert_eq!(t.pattern_entry(PatternNode::Oper(x, 1)), Some(second));
        assert_eq!(t.pattern_entry(PatternNode::Expr(x)), None);
        let rows: Vec<_> = t.specs_of(first).map(|(_, r)| *r).collect();
        assert_eq!(rows, [row]);
    }

    /// WP-2828: `decltype(s)::m`, the specifier's first token round
    /// trips with its `SPECIFIER` qualifier; one on an entry with another
    /// qualifier is rejected.
    #[test]
    fn a_specifier_lead_round_trips_and_one_off_a_specifier_is_rejected() {
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let link = ast.written_refs.specifier_link(Loc::from_raw(3));
        let em = ast.written_refs.push(entry(link)).unwrap();
        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("read");
        assert_eq!(back.written_refs.leads(), ast.written_refs.leads());
        assert_eq!(back.written_refs.get(em).qualifier, RefQualifier::SPECIFIER);
        assert_eq!(back.written_refs.specifier_lo(em), Some(Loc::from_raw(3)));
        let mut bad = new_ast();
        bad.written_refs.set_on(true);
        let link = bad.written_refs.global_link(Loc::from_raw(2));
        let ec = bad.written_refs.push(entry(link)).unwrap();
        bad.written_refs.set_specifier_lo(ec, Loc::from_raw(3));
        let bytes = put(&bad);
        let mut rd = Reader::new(&bytes);
        assert!(new_ast().get_written_refs(&mut rd, (true, false), 0).is_err());
    }

    #[test]
    fn namespace_splice_specifier_leads_round_trip_and_reject_non_namespaces() {
        let (mut ast, dirs) = ast_with_reference_directives();
        ast.written_refs.set_on(true);
        let (_, ns) = ast.using_directive_scopes(dirs[0]).unwrap();
        let splice = ast.written_refs.specifier_link_in_namespace(Loc::from_raw(8), ns);
        let id = ast.written_refs.push(entry(splice)).unwrap();
        let plain = ast.written_refs.specifier_link(Loc::from_raw(9));
        let other = ast.written_refs.push(entry(plain)).unwrap();

        let (mut back, _) = ast_with_reference_directives();
        let bytes = put(&ast);
        back.get_written_refs(&mut Reader::new(&bytes), (true, false), 0).expect("read");
        assert_eq!(back.written_refs.specifier_namespace(id), Some(ns));
        assert_eq!(back.written_refs.specifier_lo(id), Some(Loc::from_raw(8)));
        assert_eq!(back.written_refs.specifier_namespace(other), None);

        ast.written_refs.set_specifier_namespace(id, dirs[0]);
        let bytes = put(&ast);
        assert!(back.get_written_refs(&mut Reader::new(&bytes), (true, false), 0).is_err());
    }

    /// An AST with one argument list (`<>`), for keys (ids are
    /// range-checked against the reading AST).
    fn with_args() -> (Ast, ArgListId) {
        let mut ast = new_ast();
        let l = ast.types.arg_list(&[]);
        (ast, l)
    }

    /// spec/ast.md §18.14.5: four keys (one unsatisfied, one without
    /// rows, one with a payload, a partial match), their rows, their roots
    /// (§18.14.10: slots of every tag, an empty root) and an expanded node
    /// round trip, the identity index rebuilt; a consumer without keys
    /// keeps none.
    #[test]
    #[allow(clippy::many_single_char_names, reason = "test locals")]
    fn subst_keys_round_trip() {
        use crate::written_refs::{REF_DEPENDENT, SubstKind as K, SubstOutcome as O};
        let tu = DeclId::new(ast_tu_index());
        let (mut ast, l) = with_args();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let dep = WrittenRef { flags: REF_DEPENDENT, ..entry(RefQualifier::NONE) };
        let a = ast.written_refs.push(dep).unwrap();
        let row = SubstRef {
            entry: a,
            entity: Some(tu),
            found: None,
            adl: None,
            routes: None,
            udir: None,
            naming_class: None,
            flags: 0,
            how: RefLookup::Unqualified,
        };
        ast.written_refs.note_pattern_node(PatternNode::Decl(tu), a);
        ast.written_refs.note_expanded_node(PatternNode::Decl(tu));
        let t = &mut ast.written_refs;
        let k1 = t.commit_subst(K::Alias, O::Substituted, tu, l, 0, &[row], &[]).unwrap();
        let k2 = t.commit_subst(K::Satisfaction, O::Unsatisfied, tu, l, 0, &[], &[]).unwrap();
        let k3 =
            t.commit_subst(K::DefaultArg, O::Substituted, tu, l, tu.index(), &[row], &[]).unwrap();
        let int = crate::types::BuiltinType::Int.qual_type();
        let r4 = [RootSlot::args(l), RootSlot::ty(int), RootSlot::NOT_REACHED];
        let k4 = t.commit_subst(K::PartialMatch, O::Substituted, tu, l, 0, &[row], &r4).unwrap();
        let bytes = put(&ast);
        let (mut back, _) = with_args();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, true), 0).expect("read");
        let b = &back.written_refs;
        assert!(b.subst_keys_on() && b.subst_keys_complete());
        let keys: Vec<SubstKey> = b.subst_keys().map(|(_, k)| *k).collect();
        let want: Vec<SubstKey> = ast.written_refs.subst_keys().map(|(_, k)| *k).collect();
        assert_eq!(keys, want);
        assert_eq!(b.subst_rows(k1), &[row]);
        assert!(b.subst_rows(k2).is_empty());
        assert_eq!(b.subst_key(k2).outcome, O::Unsatisfied);
        assert_eq!(b.subst_rows(k3), &[row]);
        assert_eq!(b.subst_key_of(K::DefaultArg, tu, l, tu.index()), Some(k3));
        assert!(b.is_expanded_node(PatternNode::Decl(tu)));
        assert!(b.subst_root(k1).is_empty() && b.subst_root(k3).is_empty());
        assert_eq!(b.subst_root(k4), &r4);
        assert_eq!(b.subst_rows(k4), &[row]);
        // A consumer that records the table but not keys: none kept.
        let (mut plain, _) = with_args();
        let mut rd = Reader::new(&bytes);
        plain.get_written_refs(&mut rd, (true, false), 0).expect("read");
        assert_eq!(plain.written_refs.subst_key_len(), 0);
        assert_eq!(plain.written_refs.subst_mem(), (0, 0));
        assert_eq!(plain.written_refs.roots_mem(), (0, 0));
        assert_eq!(plain.written_refs.len(), 1);
        // Every slot tag of a key that is not a partial match.
        let (mut ast, l) = with_args();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let e = ExprId::new(1);
        let ty = crate::ids::QualType::unqual(crate::ids::TypeId::new(12));
        let r = [RootSlot::NOT_REACHED, RootSlot::FAILED, RootSlot::args(l), RootSlot::ty(ty)];
        let k = ast.written_refs.commit_subst(K::Alias, O::Substituted, tu, l, 0, &[], &r).unwrap();
        let section = ast.written_refs.section();
        let back = WrittenRefs::from_section(section, true).expect("roots");
        assert_eq!(back.subst_root(k), &r);
        let mut t = WrittenRefs::default();
        t.set_on(true);
        t.set_keys_on(true);
        let k = t.commit_subst(K::Alias, O::Substituted, tu, l, 0, &[], &[RootSlot::expr(e)]);
        let back = WrittenRefs::from_section(t.section(), true).expect("expression slot");
        assert_eq!(back.subst_root(k.unwrap()), &[RootSlot::expr(e)]);
    }

    /// WP-5118: a key's spelling record (spec/ast.md §18.14.13) round-trips
    /// through the PCH section, is classified per item, is dropped by a
    /// keyless consumer, and a record out of order, of no key or with a
    /// handle out of range fails the restore.
    #[test]
    #[allow(clippy::many_single_char_names, reason = "test locals")]
    fn subst_spellings_round_trip_and_validation() {
        use crate::written_refs::{
            CanonicalOnly, KeySpelling, Spelling, SpellingForm, SpellingRest, SpellingSite,
            SubstKind as K, SubstOutcome as O,
        };
        type Corrupt = (&'static str, fn(&mut WrittenRefsSection));
        let tu = DeclId::new(ast_tu_index());
        let (mut ast, _) = with_args();
        let int = crate::types::TemplateArg::ty(crate::types::BuiltinType::Int.qual_type());
        let chr = crate::types::TemplateArg::ty(crate::types::BuiltinType::Long.qual_type());
        let l = ast.types.arg_list(&[int, chr]);
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let n = ast.types.args(l).len();
        let t = &mut ast.written_refs;
        let k = t.commit_subst(K::Alias, O::Substituted, tu, l, 0, &[], &[]).unwrap();
        let k2 = t.commit_subst(K::Satisfaction, O::Substituted, tu, l, 0, &[], &[]).unwrap();
        let sp = KeySpelling {
            args: l,
            written: u16::try_from(n - 1).unwrap(),
            rest: SpellingRest::Default,
            formed: false,
            root: None,
            run_start: 0,
            order_dependent: false,
        };
        t.set_subst_spelling(k, sp);
        // Another run that spells the key as the record does (however it
        // obtained the arguments) leaves it; one whose arguments or root
        // print differently marks it order-dependent.
        assert!(!ast.written_refs.subst_spelling_differs(&ast, k, &sp));
        assert!(!ast.written_refs.subst_spelling_differs(&ast, k2, &sp));
        let formed = KeySpelling { written: 0, formed: true, ..sp };
        assert!(!ast.written_refs.subst_spelling_differs(&ast, k, &formed));
        let swapped = KeySpelling { args: ast.types.arg_list(&[chr, int]), ..sp };
        assert!(ast.written_refs.subst_spelling_differs(&ast, k, &swapped));
        let rooted = KeySpelling { root: Some(crate::types::BuiltinType::Int.qual_type()), ..sp };
        assert!(ast.written_refs.subst_spelling_differs(&ast, k, &rooted));
        let t = &mut ast.written_refs;
        t.mark_subst_spelling_order_dependent(k);
        let sp = KeySpelling { order_dependent: true, ..sp };
        assert_eq!(t.subst_spelling(k), Some(&sp));
        assert!(t.subst_spelling(k2).is_none());
        let items = ast.written_refs.subst_spellings(&ast, k);
        let args: Vec<_> =
            items.iter().filter(|(s, _)| matches!(s, SpellingSite::Arg { .. })).collect();
        assert_eq!(args.len(), n);
        assert!(matches!(args[0].1, Spelling::Written(SpellingForm::Arg(_))));
        assert_eq!(args[n - 1].1, Spelling::CanonicalOnly(CanonicalOnly::Default));
        let unrecorded = ast.written_refs.subst_spellings(&ast, k2);
        assert!(
            unrecorded
                .iter()
                .all(|(_, s)| *s == Spelling::CanonicalOnly(CanonicalOnly::NotRecorded))
        );
        assert!(ast.written_refs.subst_spelling_faults(&ast.types).is_empty());
        let section = ast.written_refs.section();
        let back = WrittenRefs::from_section(section.clone(), true).expect("spelling");
        assert_eq!(back.subst_spelling(k), Some(&sp));
        let bytes = put(&ast);
        let (mut plain, _) = with_args();
        assert_eq!(plain.types.arg_list(&[int, chr]), l);
        let mut rd = Reader::new(&bytes);
        plain.get_written_refs(&mut rd, (true, false), 0).expect("read");
        assert_eq!(plain.written_refs.subst_key_len(), 0);
        assert!(plain.written_refs.subst_spelling_faults(&plain.types).is_empty());
        let corrupt: [Corrupt; 4] = [
            ("of no key", |s| s.subst_key_spelling[0].0 = SubstKeyId::from_index(7)),
            ("out of order", |s| {
                let x = s.subst_key_spelling[0];
                s.subst_key_spelling.push(x);
            }),
            ("a root type out of range", |s| {
                s.subst_key_spelling[0].1.root =
                    Some(crate::ids::QualType::unqual(crate::ids::TypeId::new(u32::MAX >> 4)));
            }),
            ("a run that starts after its key", |s| s.subst_key_spelling[0].1.run_start = 1),
        ];
        let (mut ast2, _) = with_args();
        assert_eq!(ast2.types.arg_list(&[int, chr]), l);
        for (what, f) in corrupt {
            let mut s = section.clone();
            f(&mut s);
            let bad = ast2.check_subst_extras(&s).is_err();
            assert!(bad || WrittenRefs::from_section(s, true).is_err(), "{what}");
        }
    }

    /// WP-4987 / WP-4999: the caller-event sets of instantiations round-trip
    /// in order (each event kind kept once, including `Inst` links), rebuild
    /// the hash index past the linear threshold, reject repeated events, self
    /// links, and dangling links on restore, are dropped by a keyless consumer,
    /// and are noted only while keys are recorded.
    #[test]
    fn inst_caller_events_round_trip_and_validation() {
        use crate::written_refs::{CallerEvent as E, InstReach as R, SubstDelegation, SubstKind};
        type Corrupt = (&'static str, fn(&mut WrittenRefsSection));

        let tu = DeclId::new(ast_tu_index());
        let (mut ast, args) = with_args();
        ast.written_refs.set_on(true);
        let edge =
            E::Edge(SubstDelegation { kind: SubstKind::Alias, template: tu, args, extra: 0 });
        assert!(!ast.written_refs.note_inst_caller_event(tu, R::Body, edge));
        assert!(!ast.written_refs.has_inst_caller_events(), "keys off: nothing noted");
        ast.written_refs.set_keys_on(true);
        assert!(ast.written_refs.note_inst_caller_event(tu, R::Initializer, E::Miss));
        assert!(!ast.written_refs.note_inst_caller_event(tu, R::Initializer, E::Miss));
        assert!(!ast.written_refs.note_inst_caller_event(
            tu,
            R::Definition,
            E::Inst(tu, R::Definition)
        ));
        for e in
            [edge, E::Miss, edge, E::Miss, E::Inst(tu, R::Initializer), E::Inst(tu, R::Initializer)]
        {
            let _ = ast.written_refs.note_inst_caller_event(tu, R::Definition, e);
        }
        let want = [edge, E::Miss, E::Inst(tu, R::Initializer)];
        assert_eq!(ast.written_refs.inst_caller_events(tu, R::Definition), &want);
        let bytes = put(&ast);
        let (mut back, _) = with_args();
        back.get_written_refs(&mut Reader::new(&bytes), (true, true), 0).expect("read");
        assert_eq!(back.written_refs.inst_caller_events(tu, R::Definition), &want);
        assert_eq!(back.written_refs.inst_caller_events(tu, R::Initializer), &[E::Miss]);
        assert!(back.written_refs.inst_caller_events(tu, R::Body).is_empty());
        back.get_written_refs(&mut Reader::new(&bytes), (true, false), 0).expect("read");
        assert!(!back.written_refs.has_inst_caller_events(), "a keyless consumer drops them");

        let corrupt: [Corrupt; 7] = [
            ("out of order", |s| s.subst_inst_caller_events.reverse()),
            ("empty", |s| s.subst_inst_caller_events[0].1.clear()),
            ("repeated edge", |s| {
                let e = s.subst_inst_caller_events[0].1[0];
                s.subst_inst_caller_events[0].1.push(e);
            }),
            ("repeated miss", |s| {
                s.subst_inst_caller_events[0].1.push(E::Miss);
            }),
            ("self link", |s| {
                let k = s.subst_inst_caller_events[0].0;
                s.subst_inst_caller_events[0].1.push(E::Inst(k.0, k.1));
            }),
            ("dangling link", |s| {
                let d = s.subst_inst_caller_events[0].0.0;
                s.subst_inst_caller_events[0].1.push(E::Inst(d, R::Body));
            }),
            ("keys off", |s| s.keys_on = false),
        ];
        for (why, f) in corrupt {
            let mut section = ast.written_refs.section();
            f(&mut section);
            assert!(WrittenRefs::from_section(section, true).is_err(), "{why}");
        }
    }

    type Corrupt = (&'static str, fn(&mut WrittenRefsSection));

    /// Validation failures of the table of accounts: region span out of
    /// range, bad delegation span, zero foreign, out-of-range `outer_bound`
    /// entry.
    const ACCOUNT_CORRUPTIONS: &[Corrupt] = &[
        ("region span hi > entries", |s| s.subst_region_spans[0].hi = 99),
        ("region span lo > hi", |s| s.subst_region_spans[0].lo = 3),
        ("delegation spans len mismatch", |s| s.subst_delegation_spans.clear()),
        ("delegation roles len mismatch", |s| s.subst_delegation_roles.clear()),
        ("foreign zero", |s| s.subst_key_foreign[0].1 = 0),
        ("misses zero", |s| s.subst_key_misses[0].1 = 0),
        ("outer_bound entry out of range", |s| {
            s.subst_outer_bound_entries[0].entry = WrittenRefId::from_index(99);
        }),
        ("not_reached entry out of range", |s| {
            s.subst_key_not_reached[0] = WrittenRefId::from_index(99);
        }),
        ("reach_short entry out of range", |s| {
            s.subst_key_reach_short[0] = WrittenRefId::from_index(99);
        }),
        ("skipped entry out of range", |s| {
            s.subst_skipped_names[0].entry = Some(WrittenRefId::from_index(99));
        }),
        ("a skipped place behind no stop of its key", |s| s.subst_skipped_names[0].stop = 2),
        ("a stop with no place behind it", |s| s.subst_skipped_names[0].stop = 0),
        ("a stop of no key", |s| s.subst_key_skips[0].1.stops = 0),
        ("skipped places of no key", |s| s.subst_key_skips.clear()),
        ("a skip record of no key", |s| s.subst_key_skips[0].0 = SubstKeyId::from_index(99)),
        ("a skip charge past the counted places", |s| s.subst_key_skips[0].1.charged = 2),
        ("an exempt list that is empty", |s| s.subst_key_exempt[0].1.clear()),
        ("an exempt key twice", |s| {
            let x = s.subst_key_exempt[0].1[0];
            s.subst_key_exempt[0].1.push(x);
        }),
    ];

    /// WP-4245: completeness account, regions, `outer_bound`, delegations,
    /// `not_reached`, and `reach_short` round-trip and are validated on restore.
    #[test]
    fn subst_account_round_trip_and_validation() {
        use crate::written_refs::{
            ExemptReason, OuterBoundEntry, REF_DEPENDENT, RegionPart, RegionSpan, SkipCommit,
            SkipReason, SubstAccountCommit, SubstDelegation, SubstKind as K, SubstOutcome as O,
        };

        let tu = DeclId::new(ast_tu_index());
        let (mut ast, args) = with_args();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let dep = WrittenRef { flags: REF_DEPENDENT, ..entry(RefQualifier::NONE) };
        let e0 = ast.written_refs.push(dep).unwrap();
        let e1 = ast.written_refs.push(dep).unwrap();
        let row = SubstRef {
            entry: e0,
            entity: Some(tu),
            found: None,
            adl: None,
            routes: None,
            udir: None,
            naming_class: None,
            flags: 0,
            how: RefLookup::Unqualified,
        };
        let span = RegionSpan { lo: 0, hi: 2, part: RegionPart::Args, index: 0 };
        ast.written_refs.set_subst_region(tu, &[span]);
        let ob = OuterBoundEntry { entry: e1, spec: tu };
        ast.written_refs.set_outer_bound(tu, &[ob]);
        let deleg = SubstDelegation { kind: K::Alias, template: tu, args, extra: 0 };
        let skipped = [
            SkippedName { stop: 1, ..SkippedName::entry(e1, SkipReason::Conjunct) },
            SkippedName::operand(Loc::from_raw(9), SkipReason::ParameterOnly),
        ];
        let stops = [SkipStop { at: Loc::from_raw(7), ordinal: 2 }];
        let key = ast
            .written_refs
            .commit_subst_with_account(
                K::PartialMatch,
                O::Substituted,
                tu,
                args,
                0,
                &[row],
                &[],
                SubstAccountCommit {
                    unaccounted: 3,
                    foreign: 1,
                    misses: 2,
                    region_decl: None,
                    delegations: &[deleg],
                    delegation_roles: &[DelegationRole::Produced],
                    not_reached: &[e1],
                    after_failure: &[],
                    failure: None,
                    diverged: false,
                    reach_short: &[e0],
                    skips: SkipCommit { names: &skipped, stops: &stops, unrecorded: 1, charged: 1 },
                },
            )
            .unwrap();
        let exempt = [ExemptReach { target: deleg, reason: ExemptReason::StaticAssert }];
        ast.written_refs.set_subst_exempt(key, &exempt);
        let bytes = put(&ast);
        let (mut back, _) = with_args();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, true), 0).expect("read");
        let wr = &back.written_refs;
        assert_eq!(wr.subst_key(key).unaccounted(), Some(3));
        assert_eq!(wr.subst_foreign(key), 1);
        assert_eq!(wr.subst_misses(key), 2);
        assert_eq!(wr.subst_region_spans(tu), &[span]);
        assert_eq!(wr.subst_outer_bound_of(tu), &[ob]);
        assert_eq!(wr.subst_delegations(key), &[deleg]);
        assert_eq!(wr.subst_delegation_roles(key), &[DelegationRole::Produced]);
        assert_eq!(wr.subst_not_reached(key), &[e1]);
        assert_eq!(wr.subst_reach_short(key), &[e0]);
        assert_eq!(wr.subst_skipped_names(key), &skipped);
        assert_eq!(wr.subst_skip_stops(key), &stops);
        assert_eq!((wr.subst_unrecorded(key), wr.subst_skip_charge(key)), (1, 1));
        assert_eq!(&*wr.subst.key_exempt[&key], &exempt);

        for (name, f) in ACCOUNT_CORRUPTIONS {
            let mut sec = ast.written_refs.section();
            f(&mut sec);
            assert!(
                WrittenRefs::from_section(sec, true).is_err(),
                "expected validation failure for {name}"
            );
        }
    }

    fn with_deduction_template() -> (Ast, ArgListId, DeclId) {
        let (mut ast, args) = with_args();
        let head = crate::DeclHead::new(ast.tu, DeclName::EMPTY, Loc::INVALID);
        let param = ast.builder().template_type_parm(head, 0, 0, false, false);
        let pattern = ast.builder().function(
            head,
            DeclKind::Function,
            crate::ids::QualType::ERROR,
            crate::decl::FnSpec::new(),
            None,
        );
        let params = ast.builder().template_param_list(
            Loc::INVALID,
            Loc::INVALID,
            Loc::INVALID,
            0,
            &[param],
            None,
        );
        let template =
            ast.builder().template_decl(DeclKind::FunctionTemplate, pattern, params, None);
        (ast, args, template)
    }

    #[test]
    #[allow(clippy::too_many_lines, reason = "exercise an entire attempt graph in one snapshot")]
    fn attempt_evidence_pch_round_trip() {
        use crate::written_refs::{REF_UNRESOLVED, RegionPart, SubstAccountCommit};

        let (mut ast, args, template) = with_deduction_template();
        let tu = ast.tu;
        let refs = &mut ast.written_refs;
        refs.set_on(true);
        refs.set_keys_on(true);
        let dep = WrittenRef { flags: REF_DEPENDENT, ..entry(RefQualifier::NONE) };
        let failing = refs.push(dep).unwrap();
        let skipped = refs.push(dep).unwrap();
        let ded_spans = [
            RegionSpan { lo: 0, hi: 1, part: RegionPart::ReturnType, index: 0 },
            RegionSpan { lo: 1, hi: 2, part: RegionPart::Noexcept, index: 0 },
        ];
        refs.set_subst_region(template, &ded_spans);
        let row = SubstRef {
            entry: failing,
            entity: None,
            found: None,
            adl: None,
            routes: None,
            udir: None,
            naming_class: Some(tu),
            how: RefLookup::Qualified,
            flags: REF_UNRESOLVED,
        };
        let leaf_failure = SubstFail {
            entry: Some(failing),
            child: SubstFail::NO_CHILD,
            reason: FailReason::MISMATCH,
        };
        let leaf = refs
            .commit_subst_with_account(
                SubstKind::Alias,
                SubstOutcome::Failed,
                tu,
                args,
                0,
                &[row],
                &[],
                SubstAccountCommit {
                    unaccounted: 0,
                    after_failure: &[skipped],
                    failure: Some(leaf_failure),
                    ..Default::default()
                },
            )
            .unwrap();
        let edge = SubstDelegation { kind: SubstKind::Alias, template: tu, args, extra: 0 };
        let partial_failure = SubstFail { entry: None, child: 0, reason: FailReason::CHILD };
        let root = [RootSlot::args(args), RootSlot::FAILED, RootSlot::NOT_REACHED];
        let partial = refs
            .commit_subst_with_account(
                SubstKind::PartialMatch,
                SubstOutcome::Failed,
                tu,
                args,
                0,
                &[],
                &root,
                SubstAccountCommit {
                    unaccounted: 0,
                    delegations: &[edge],
                    failure: Some(partial_failure),
                    ..Default::default()
                },
            )
            .unwrap();
        let extra = DeductionExtra::new(DeductionStep::Default, 1, 0);
        let partial_edge =
            SubstDelegation { kind: SubstKind::PartialMatch, template: tu, args, extra: 0 };
        let rejected = refs
            .commit_subst_with_account(
                SubstKind::Deduction,
                SubstOutcome::Rejected,
                template,
                args,
                extra.encode(),
                &[],
                &[],
                SubstAccountCommit {
                    unaccounted: 0,
                    delegations: &[partial_edge],
                    ..Default::default()
                },
            )
            .unwrap();
        refs.mark_subst_diverged(rejected);
        refs.mark_subst_diverged(rejected);
        let passed = DeductionExtra::new(DeductionStep::Signature, 1, 0).encode();
        refs.note_deduction_passed(template, args, passed);
        let deduce = DeductionExtra::new(DeductionStep::Deduce, 1, 0).encode();
        refs.note_deduction_passed(template, args, DeduceRegions::CALL.tag(deduce));
        let trailing = DeduceRegion::TrailingReturn;
        refs.note_deduction_failed_region(template, args, deduce, trailing);

        let bytes = put(&ast);
        let (mut back, _, _) = with_deduction_template();
        let mut read = Reader::new(&bytes);
        back.get_written_refs(&mut read, (true, true), 0).unwrap();
        assert_eq!(read.remaining(), 0);
        let restored = &back.written_refs;
        assert_eq!(restored.subst_rows(leaf), &[row]);
        assert_eq!(restored.subst_fail(leaf), Some(leaf_failure));
        assert_eq!(restored.subst_not_reached(leaf), &[skipped]);
        assert_eq!(restored.subst_after_failure(leaf), &[skipped]);
        assert_eq!(restored.subst_fail(partial), Some(partial_failure));
        assert_eq!(restored.subst_root(partial), &root);
        assert_eq!(restored.subst_delegations(partial), &[edge]);
        assert_eq!(restored.subst_delegation_key(edge), Some(leaf));
        assert_eq!(restored.subst_delegation_key(partial_edge), Some(partial));
        assert_eq!(restored.subst_key(rejected).outcome, SubstOutcome::Rejected);
        assert_eq!(restored.subst_key(rejected).deduction(), Some(extra));
        assert_eq!(restored.subst_region_spans(template), &ded_spans);
        assert_eq!(
            restored.subst_region(&back, rejected).collect::<Vec<_>>(),
            vec![(failing, RegionPart::ReturnType, 0), (skipped, RegionPart::Noexcept, 0)]
        );
        assert_eq!(restored.subst_fail(rejected), None);
        assert!(restored.subst_diverged(rejected));
        assert_eq!(restored.subst_key(rejected).unaccounted(), Some(1));
        assert!(restored.deduction_passed(template, args, passed));
        assert!(restored.deduction_passed(template, args, DeduceRegions::CALL.tag(deduce)));
        assert_eq!(restored.deduction_passed_sorted().len(), 2);
        assert_eq!(
            restored.deduction_failed_regions_sorted(),
            [SubstDelegation {
                kind: SubstKind::Deduction,
                template,
                args,
                extra: DeduceRegion::TrailingReturn.tag(deduce)
            }]
        );
        assert_eq!(put(&back), bytes);

        let section = ast.written_refs.section();
        corrupt_attempt_evidence(&ast, &section);
    }

    fn corrupt_attempt_evidence(ast: &Ast, section: &WrittenRefsSection) {
        type Corrupt = (&'static str, fn(&mut WrittenRefsSection));
        type CorruptPass = (&'static str, fn(&mut WrittenRefsSection, SubstDelegation));
        let cases: &[Corrupt] = &[
            ("missing failure point", |s| s.subst_key_failures.clear()),
            ("wrong outcome", |s| s.subst_keys[1].outcome = SubstOutcome::Rejected),
            ("failing entry past the table", |s| {
                s.subst_key_failures[0].1.entry = Some(WrittenRefId::from_index(99));
            }),
            ("failing entry not dependent", |s| s.entries[0].flags &= !REF_DEPENDENT),
            ("failed child past its delegations", |s| s.subst_key_failures[1].1.child = 1),
            ("not-reached suffix too long", |s| s.subst_key_after_failure[0].1 = 2),
            ("repeated divergence", |s| s.subst_key_diverged.push(s.subst_key_diverged[0])),
            ("diverged zero account", |s| s.subst_keys[2].unaccounted = 0),
            ("unknown failure reason", |s| s.subst_key_failures[0].1.reason = FailReason(50_000)),
            ("deduction missing its account", |s| s.subst_keys[2].unaccounted = u16::MAX),
        ];
        for (name, corrupt) in cases {
            let mut section = section.clone();
            corrupt(&mut section);
            assert!(WrittenRefs::from_section(section, true).is_err(), "{name}");
        }

        for extra in [0, section.subst_keys[2].extra | 1] {
            let mut bad = section.clone();
            bad.subst_keys[2].extra = extra;
            assert!(ast.check_subst_extras(&bad).is_err());
        }
        let mut bad = section.clone();
        bad.subst_keys[2].template = ast.tu;
        assert!(ast.check_subst_extras(&bad).is_err());
        // Passed `Deduction` steps (WP-5001).
        assert!(ast.check_subst_extras(section).is_ok());
        let pass = section.subst_deduction_passed[0];
        assert_eq!(pass.deduction().map(|d| d.step), Some(DeductionStep::Signature));
        let passes: &[CorruptPass] = &[
            ("repeated pass", |s, p| s.subst_deduction_passed.push(p)),
            ("pass of another kind", |s, p| {
                s.subst_deduction_passed[0] = SubstDelegation { kind: SubstKind::Alias, ..p };
            }),
            ("pass without a step", |s, p| {
                s.subst_deduction_passed[0] = SubstDelegation { extra: 0, ..p };
            }),
            ("pass of a non-template", |s, p| {
                s.subst_deduction_passed[0] =
                    SubstDelegation { template: DeclId::new(ast_tu_index()), ..p };
            }),
            ("pass with keys off", |s, _| s.keys_on = false),
            ("regions on a step but Deduce", |s, p| {
                s.subst_deduction_passed[0] =
                    SubstDelegation { extra: DeduceRegions::CALL.tag(p.extra), ..p };
            }),
            ("Deduce pass without regions", |s, _| {
                let d = &mut s.subst_deduction_passed[1];
                d.extra = DeduceRegions::split(d.extra).0;
            }),
            ("Deduce pass with a set no mode substitutes", |s, _| {
                let d = &mut s.subst_deduction_passed[1];
                let odd = DeduceRegions::NONE.with(DeduceRegion::TrailingReturn);
                d.extra = odd.tag(d.extra);
            }),
            ("repeated failed region", |s, _| {
                s.subst_deduction_failed_regions.push(s.subst_deduction_failed_regions[0]);
            }),
            ("failed region on a step but Deduce", |s, p| {
                s.subst_deduction_failed_regions[0] = p;
            }),
            ("unknown failed region", |s, _| {
                s.subst_deduction_failed_regions[0].extra |= 0xF << 28;
            }),
            ("failed region with keys off", |s, _| {
                s.subst_deduction_passed.clear();
                s.keys_on = false;
            }),
        ];
        for (name, corrupt) in passes {
            let mut bad = section.clone();
            corrupt(&mut bad, pass);
            assert!(ast.check_subst_extras(&bad).is_err(), "{name}");
        }
    }

    /// The judged checks round trip, sorted; ones out of order, out of range
    /// or in a table without keys are refused (§18.14.4, WP-6214).
    #[test]
    fn judged_checks_round_trip_and_are_validated() {
        type Corrupt = (&'static str, fn(&mut WrittenRefsSection));
        let tu = DeclId::new(ast_tu_index());
        let (mut ast, l) = with_args();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        ast.written_refs.note_judged_check(tu, l);
        let bytes = put(&ast);
        let (mut back, _) = with_args();
        back.get_written_refs(&mut Reader::new(&bytes), (true, true), 0).expect("read");
        assert_eq!(back.written_refs.judged_checks_sorted(), [(tu, l)]);
        assert_eq!(put(&back), bytes);
        let (mut plain, _) = with_args();
        plain.get_written_refs(&mut Reader::new(&bytes), (true, false), 0).expect("read");
        assert!(plain.written_refs.judged_checks_sorted().is_empty());
        let section = ast.written_refs.section();
        assert!(ast.check_subst_extras(&section).is_ok());
        let cases: &[Corrupt] = &[
            ("repeated", |s| s.subst_judged_checks.push(s.subst_judged_checks[0])),
            ("template out of range", |s| s.subst_judged_checks[0].0 = DeclId::new(9999)),
            ("arguments out of range", |s| s.subst_judged_checks[0].1 = ArgListId::new(9999)),
            ("keys off", |s| s.keys_on = false),
        ];
        for (name, corrupt) in cases {
            let mut bad = section.clone();
            corrupt(&mut bad);
            assert!(ast.check_subst_extras(&bad).is_err(), "{name}");
        }
    }

    /// A written name of a table made by hand: its text, its qualifier's entry,
    /// and whether it is a member's name, a destructor name after a `~`, or a
    /// dependent name.
    #[derive(Clone, Copy)]
    struct Name(&'static str, Option<usize>, NameIs);

    #[derive(Clone, Copy, PartialEq)]
    enum NameIs {
        Resolved,
        /// Resolved, to an entity of another name through a declaration of
        /// the written one.
        Through,
        Dependent,
        Member,
        Dtor,
    }

    /// What a row says it found.
    #[derive(Clone, Copy, Debug)]
    enum RowOf {
        /// Another declaration with the name of the entry.
        Other,
        /// The declaration that the definition found, by an unqualified or
        /// qualified lookup.
        Own,
        /// That declaration as a member.
        OwnMember,
        /// That declaration in a naming class.
        OwnNamed,
        /// A declaration with another name.
        OtherName,
        /// The translation unit.
        Unit,
        /// Nothing.
        Nothing,
        /// Another declaration of that name, by a lookup in the pattern of an
        /// alias (`SUBST_EXPANDED`).
        Expanded,
        /// Another declaration of that name, on a key that counts a row outside
        /// its region.
        Foreign,
        /// An entity of another name, through a declaration of the written one.
        Through,
        /// No row: the key failed at the entry.
        Failure,
        /// `Expanded`, and the key failed at the entry.
        ExpandedFailure,
    }

    /// Whether `WrittenRefs::subst_resolved_entry_ok` accepts a failed
    /// deduction's `row` on entry `at` of `names`, with region `spans`. The
    /// table read back from a snapshot must give the same answer.
    fn resolved_row_ok(
        names: &[Name],
        spans: &[(u32, u32, crate::written_refs::RegionPart)],
        at: usize,
        row: RowOf,
    ) -> bool {
        use crate::written_refs::{REF_MEMBER, REF_UNRESOLVED, SUBST_EXPANDED, SubstAccountCommit};
        let (mut ast, args, template) = with_deduction_template();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let decl = |ast: &mut Ast, text: &str| {
            let name = DeclName::ident(ast.symbols().intern(text));
            let head = crate::DeclHead::new(ast.tu, name, Loc::INVALID);
            ast.builder().template_type_parm(head, 0, 0, false, false)
        };
        for &Name(text, qualifier, is) in names {
            let written = decl(&mut ast, text);
            let entity = if is == NameIs::Through { decl(&mut ast, "Target") } else { written };
            let resolved = !matches!(is, NameIs::Dependent | NameIs::Member);
            let link = qualifier
                .map_or(RefQualifier::NONE, |q| RefQualifier::entry(WrittenRefId::from_index(q)));
            let id = ast
                .written_refs
                .push(WrittenRef {
                    entity: resolved.then_some(entity),
                    found: (is == NameIs::Through).then_some(written),
                    role: if is == NameIs::Member { RefRole::Member } else { RefRole::Type },
                    flags: match is {
                        NameIs::Resolved | NameIs::Through | NameIs::Dtor => 0,
                        NameIs::Dependent => REF_DEPENDENT,
                        NameIs::Member => REF_DEPENDENT | REF_MEMBER,
                    },
                    ..entry(link)
                })
                .unwrap();
            if is == NameIs::Dtor {
                ast.written_refs.set_tilde(id, Loc::from_raw(4));
            }
        }
        let spans: Vec<RegionSpan> =
            spans.iter().map(|&(lo, hi, part)| RegionSpan { lo, hi, part, index: 0 }).collect();
        ast.written_refs.set_subst_region(template, &spans);
        let at = WrittenRefId::from_index(at);
        let own = ast.written_refs.get(at).entity;
        let class = Some(ast.tu);
        let (entity, naming_class, how) = match row {
            RowOf::Other | RowOf::Expanded | RowOf::Foreign | RowOf::ExpandedFailure => {
                (Some(decl(&mut ast, names[at.index()].0)), None, RefLookup::Qualified)
            }
            RowOf::Own => (own, None, RefLookup::Qualified),
            RowOf::OwnMember => (own, None, RefLookup::Member),
            RowOf::OwnNamed => (own, class, RefLookup::Qualified),
            RowOf::OtherName | RowOf::Through => {
                (Some(decl(&mut ast, "Other")), None, RefLookup::Qualified)
            }
            RowOf::Unit => (Some(ast.tu), None, RefLookup::Qualified),
            RowOf::Nothing | RowOf::Failure => (None, None, RefLookup::Qualified),
        };
        let through = matches!(row, RowOf::Through);
        let found = through.then(|| decl(&mut ast, names[at.index()].0));
        let r = SubstRef {
            entry: at,
            entity,
            found,
            adl: None,
            routes: None,
            udir: None,
            naming_class,
            flags: match row {
                RowOf::Expanded | RowOf::ExpandedFailure => SUBST_EXPANDED,
                RowOf::Nothing => REF_UNRESOLVED,
                _ => 0,
            },
            how,
        };
        let no_row = matches!(row, RowOf::Failure);
        let is_failure = no_row || matches!(row, RowOf::ExpandedFailure);
        let key = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::Deduction,
                SubstOutcome::Failed,
                template,
                args,
                DeductionExtra::new(DeductionStep::Signature, 0, 0).encode(),
                if no_row { &[] } else { std::slice::from_ref(&r) },
                &[],
                SubstAccountCommit {
                    unaccounted: 0,
                    foreign: u16::from(matches!(row, RowOf::Foreign)),
                    failure: Some(SubstFail {
                        entry: is_failure.then_some(at),
                        child: SubstFail::NO_CHILD,
                        reason: FailReason::MISMATCH,
                    }),
                    ..Default::default()
                },
            )
            .unwrap();
        let asked = (!is_failure).then_some(&r);
        let ok = ast.written_refs.subst_resolved_entry_ok(&ast, key, at, asked);
        let bytes = put(&ast);
        let read = ast.get_written_refs(&mut Reader::new(&bytes), (true, true), 0);
        assert_eq!(read.is_ok(), ok, "the reader of a snapshot and the condition differ: {read:?}");
        ok
    }

    /// WP-6088: a key may have a row, or its failure point, on a name that the
    /// definition resolved only if it is written in the key's region, there
    /// belongs to the qualifier or the destructor name of a member, and the
    /// row says what a lookup in the object's class can have found.
    #[test]
    fn rows_on_resolved_names_need_a_member_access_in_the_region() {
        use crate::written_refs::RegionPart::{BaseClause, ParamType, ReturnType};
        use NameIs::{Dependent, Dtor, Member, Resolved};
        type Spans = &'static [(u32, u32, crate::written_refs::RegionPart)];
        let ret = |hi| (0, hi, ReturnType);
        // `t.A::m`.
        let am = [Name("A", None, Resolved), Name("m", Some(0), Member)];
        // `t.N::B::~B()`, and `t.N::B::~W()` with the name after the `~`
        // written after `B`.
        let dtor =
            [Name("N", None, Resolved), Name("B", Some(0), Resolved), Name("B", Some(0), Dtor)];
        let dtor_deep =
            [Name("N", None, Resolved), Name("B", Some(0), Resolved), Name("W", Some(1), Dtor)];
        for row in [RowOf::Other, RowOf::OwnMember, RowOf::OwnNamed, RowOf::Nothing, RowOf::Failure]
        {
            assert!(resolved_row_ok(&am, &[ret(2)], 0, row), "`A`: {row:?}");
            // The name after the `~` too.
            for at in 0..3 {
                assert!(resolved_row_ok(&dtor, &[ret(3)], at, row), "`~B`, {at}: {row:?}");
                assert!(resolved_row_ok(&dtor_deep, &[ret(3)], at, row), "`~W`, {at}: {row:?}");
            }
        }
        // What the row found.
        for row in [RowOf::Own, RowOf::OtherName, RowOf::Unit] {
            assert!(!resolved_row_ok(&am, &[ret(2)], 0, row), "`A`: {row:?}");
            assert!(!resolved_row_ok(&dtor, &[ret(3)], 2, row), "`~B`: {row:?}");
        }
        // Where the entry and the member are written; `Q` is a name after them.
        let am_q = [am[0], am[1], Name("Q", None, Dependent)];
        let places: [(&str, Spans); 6] = [
            ("both outside", &[(2, 3, ReturnType)]),
            (
                "the qualifier in a part that is not the key's",
                &[(0, 1, BaseClause), (1, 2, ReturnType)],
            ),
            ("both in a part that is not the key's", &[(0, 2, BaseClause), (2, 3, ReturnType)]),
            ("the member after the region", &[(0, 1, ReturnType)]),
            ("the qualifier before the region", &[(1, 2, ReturnType)]),
            ("the two in different parts", &[(0, 1, ParamType), (1, 2, ReturnType)]),
        ];
        for (what, spans) in places {
            for row in [RowOf::Other, RowOf::Failure] {
                assert!(!resolved_row_ok(&am_q, spans, 0, row), "{what}: {row:?}");
            }
            // The place says nothing about a row that can stand elsewhere.
            for row in [RowOf::Expanded, RowOf::Foreign] {
                assert!(resolved_row_ok(&am_q, spans, 0, row), "{what}: {row:?}");
            }
        }
        // What the entry is: `N` of the type `N::T`, `N` of the dependent
        // `N::x`, and `B`, a parameter's type, beside `p->~B()`.
        let of_type = [Name("N", None, Resolved), Name("T", Some(0), Resolved)];
        let of_name = [Name("N", None, Resolved), Name("x", Some(0), Dependent)];
        let beside = [Name("B", None, Resolved), Name("B", None, Dtor)];
        for row in [RowOf::Other, RowOf::Expanded, RowOf::Foreign, RowOf::Failure] {
            assert!(!resolved_row_ok(&of_type, &[ret(2)], 0, row), "`N::T`: {row:?}");
            assert!(!resolved_row_ok(&of_name, &[ret(2)], 0, row), "`N::x`: {row:?}");
            assert!(!resolved_row_ok(&beside, &[ret(2)], 0, row), "`B`: {row:?}");
        }
        // That destructor name itself has no qualifier.
        assert!(resolved_row_ok(&beside, &[ret(2)], 1, RowOf::Other));
        assert!(resolved_row_ok(&beside, &[ret(2)], 1, RowOf::Failure));
    }

    /// WP-6088: the clauses of the same condition that accept more than a row
    /// in the region on the name in front of a member.
    #[test]
    fn rows_on_resolved_names_without_a_place_or_through_another_declaration() {
        use crate::written_refs::RegionPart::ReturnType;
        use NameIs::{Dependent, Dtor, Member, Resolved, Through};
        let am = [Name("A", None, Resolved), Name("m", Some(0), Member)];
        // A key without a recorded region has no place to compare with.
        for row in [RowOf::Other, RowOf::Failure] {
            assert!(resolved_row_ok(&am, &[], 0, row), "no region: {row:?}");
        }
        assert!(!resolved_row_ok(&am, &[], 0, RowOf::Own));
        // A failure point that an alias's pattern has: the key has a row there.
        let am_q = [am[0], am[1], Name("Q", None, Dependent)];
        let after = [(2, 3, ReturnType)];
        assert!(resolved_row_ok(&am_q, &after, 0, RowOf::ExpandedFailure));
        assert!(!resolved_row_ok(&am_q, &after, 0, RowOf::Failure));
        // `B` of `t.N::B::~B()` recorded after the destructor name.
        let dtor =
            [Name("N", None, Resolved), Name("B", Some(0), Dtor), Name("B", Some(0), Resolved)];
        assert!(resolved_row_ok(&dtor, &[(0, 3, ReturnType)], 2, RowOf::Other));
        // The name of the declaration that a lookup went through counts, on
        // the side of the row and on the side of the entry.
        let whole = [(0, 2, ReturnType)];
        assert!(resolved_row_ok(&am, &whole, 0, RowOf::Through));
        let through = [Name("A", None, Through), am[1]];
        assert!(resolved_row_ok(&through, &whole, 0, RowOf::Other));
        assert!(!resolved_row_ok(&through, &whole, 0, RowOf::Unit));
    }

    /// §18.14.5: every check of a carried keyed table.
    #[test]
    fn subst_keys_are_validated() {
        use crate::written_refs::{REF_DEPENDENT, SubstKind as K, SubstOutcome as O};
        type Corrupt = (&'static str, fn(&mut WrittenRefsSection));
        let tu = DeclId::new(ast_tu_index());
        let (mut ast, l) = with_args();
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let dep = WrittenRef { flags: REF_DEPENDENT, ..entry(RefQualifier::NONE) };
        let a = ast.written_refs.push(dep).unwrap();
        let _ = ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();
        let row = SubstRef {
            entry: a,
            entity: Some(tu),
            found: None,
            adl: None,
            routes: None,
            udir: None,
            naming_class: None,
            flags: 0,
            how: RefLookup::Unqualified,
        };
        ast.written_refs.note_pattern_node(PatternNode::Decl(tu), a);
        let t = &mut ast.written_refs;
        let _ = t.commit_subst(K::Alias, O::Substituted, tu, l, 0, &[row, row], &[]);
        let _ = t.commit_subst(K::Satisfaction, O::Unsatisfied, tu, l, 0, &[], &[]);
        let _ = t.commit_subst(K::DefaultArg, O::Substituted, tu, l, tu.index(), &[row], &[]);
        let int = crate::types::BuiltinType::Int.qual_type();
        let root = [RootSlot::args(l), RootSlot::ty(int), RootSlot::NOT_REACHED];
        let _ = t.commit_subst(K::PartialMatch, O::Substituted, tu, l, 0, &[], &root);
        let section = ast.written_refs.section();
        assert!(WrittenRefs::from_section(section.clone(), true).is_ok());
        let corrupt: [Corrupt; 15] = [
            ("a run that starts past the previous one's end", |s| s.subst_keys[1].rows.0 = 3),
            ("overlapping runs", |s| s.subst_keys[2].rows.0 = 1),
            ("a run past the rows", |s| s.subst_keys[2].rows.1 = 2),
            ("a row of no key", |s| s.subst_rows.push(s.subst_rows[0])),
            ("an identity twice", |s| {
                let mut k = s.subst_keys[1];
                k.rows = (3, 0);
                s.subst_keys.push(k);
            }),
            ("unsatisfied on an alias key", |s| {
                s.subst_keys[0].outcome = SubstOutcome::Unsatisfied;
            }),
            ("a row of an entry that is not dependent", |s| {
                s.subst_rows[0].entry = WrittenRefId::from_index(1);
            }),
            ("a row of an entry out of range", |s| {
                s.subst_rows[1].entry = WrittenRefId::from_index(9);
            }),
            ("an expanded node that is no pattern node", |s| {
                s.expanded_nodes.push(PatternNode::Expr(ExprId::new(1)));
            }),
            // Roots (§18.14.10, WP-3541).
            ("a key without its root", |s| _ = s.subst_root_spans.pop()),
            ("a root that starts past the previous one's end", |s| s.subst_root_spans[3].0 = 1),
            ("a root past the slots", |s| s.subst_root_spans[3].1 = 4),
            ("a root slot of no key", |s| s.subst_root_slots.push(RootSlot::FAILED)),
            ("a failed slot on a partial-match root", |s| {
                s.subst_root_slots[1] = RootSlot::FAILED;
            }),
            ("a partial-match argument slot after a parameter type slot", |s| {
                s.subst_root_slots.swap(0, 1);
            }),
        ];
        for (what, f) in corrupt {
            let mut bad = section.clone();
            f(&mut bad);
            assert!(WrittenRefs::from_section(bad, true).is_err(), "{what}");
        }
        // The untyped payloads, checked against the reading AST.
        for (k, extra) in [(2, 0), (2, u32::MAX >> 1), (0, 1)] {
            let keep = ast.written_refs.subst.keys[k].extra;
            ast.written_refs.subst.keys[k].extra = extra;
            let bytes = put(&ast);
            ast.written_refs.subst.keys[k].extra = keep;
            let (mut back, _) = with_args();
            let mut rd = Reader::new(&bytes);
            assert!(
                back.get_written_refs(&mut rd, (true, true), 0).is_err(),
                "payload {k} {extra}"
            );
        }
        // A root slot's handle, checked against the reading AST: past the
        // argument lists, expressions or types; payload bits a tag does
        // not use.
        let bad_slots = [
            RootSlot::args(ArgListId::new(999)),
            RootSlot { tag: RootTag::Args, a: l.index(), b: 1 },
            RootSlot { tag: RootTag::NotReached, a: 1, b: 0 },
        ];
        for slot in bad_slots {
            let keep = ast.written_refs.subst.root_slots[0];
            ast.written_refs.subst.root_slots[0] = slot;
            let bytes = put(&ast);
            ast.written_refs.subst.root_slots[0] = keep;
            let (mut back, _) = with_args();
            let mut rd = Reader::new(&bytes);
            assert!(back.get_written_refs(&mut rd, (true, true), 0).is_err(), "{slot:?}");
        }
    }

    /// §18.14.10: the slots after one that trapped an error but returned a
    /// result are substituted, so on a failed match a
    /// `Failed` slot can stand before, between and after the argument
    /// slots and its parameter type slots (WP-5603); an argument slot
    /// after a parameter type slot is still an error, and so is a
    /// `Failed` slot of a match that succeeded.
    #[test]
    fn a_failed_slot_can_stand_before_an_argument_slot() {
        use crate::written_refs::{SubstAccountCommit, SubstKind as K, SubstOutcome as O};
        let tu = DeclId::new(ast_tu_index());
        let int = RootSlot::ty(crate::types::BuiltinType::Int.qual_type());
        let read = |outcome, slots: &dyn Fn(RootSlot) -> Vec<RootSlot>| {
            let (mut ast, l) = with_args();
            ast.written_refs.set_on(true);
            ast.written_refs.set_keys_on(true);
            let failure = (outcome == O::Failed).then_some(SubstFail {
                entry: None,
                child: SubstFail::NO_CHILD,
                reason: FailReason::MISMATCH,
            });
            let account = SubstAccountCommit { unaccounted: 0, failure, ..Default::default() };
            let root = slots(RootSlot::args(l));
            let t = &mut ast.written_refs;
            t.commit_subst_with_account(K::PartialMatch, outcome, tu, l, 0, &[], &root, account)
                .unwrap();
            WrittenRefs::from_section(t.section(), true).map(|_| ())
        };
        let failed = RootSlot::FAILED;
        let invalid =
            Err("a partial specialization match's argument or parameter type slots are invalid");
        let mixed = |a| vec![failed, a, failed, a, int, failed, int];
        assert_eq!(read(O::Failed, &mixed), Ok(()));
        assert_eq!(read(O::Substituted, &mixed), invalid);
        assert_eq!(read(O::Substituted, &|a| vec![a, a, int]), Ok(()));
        assert_eq!(read(O::Failed, &|a| vec![failed, int, a]), invalid);
    }

    /// §18.14.10: an unknown root slot tag (the one byte a not-reached
    /// and a failed slot differ in, set to a tag no slot has) is an
    /// error.
    #[test]
    fn an_unknown_root_slot_tag_is_an_error() {
        let slot_bytes = |slot: RootSlot| {
            let mut w = Writer::new();
            kiln_snap::Snap::put(&slot, &mut w);
            w.into_bytes()
        };
        let (mut nr, fl) = (slot_bytes(RootSlot::NOT_REACHED), slot_bytes(RootSlot::FAILED));
        let at: Vec<usize> = (0..nr.len()).filter(|&i| nr[i] != fl[i]).collect();
        assert_eq!(at.len(), 1);
        nr[at[0]] = 9;
        let mut rd = Reader::new(&nr);
        assert!(<RootSlot as kiln_snap::Snap>::get(&mut rd).is_err());
    }

    /// §18.14.5: a table made without keys, restored by a consumer that
    /// records them, is a key gap of the prefix's files; a table made
    /// without recording is only the whole-table gap.
    #[test]
    fn a_prefix_without_keys_is_a_key_gap() {
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let _ = ast.written_refs.push(entry(RefQualifier::NONE));
        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, true), 3).expect("read");
        assert_eq!(back.written_refs.unrecorded(), &[Unrecorded::PrefixKeys { files: 3 }]);
        assert!(back.written_refs.subst_keys_on());
        assert!(!back.written_refs.subst_keys_complete());
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 3).expect("read");
        assert!(back.written_refs.unrecorded().is_empty());
        let mut rd = Reader::new(&[0]);
        back.get_written_refs(&mut rd, (true, true), 3).expect("read");
        assert_eq!(back.written_refs.unrecorded(), &[Unrecorded::Prefix { files: 3 }]);
    }

    #[test]
    fn token_less_round_trip_and_validation() {
        use crate::ids::StmtId;
        use crate::written_refs::{TokenLessCause, TokenLessRole, TokenLessSelection};
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let d1 = ast.tu;
        let set = ast.written_refs.intern_adl(AdlSet::new(&[d1], &[], &[]));
        let row = TokenLessSelection {
            cause: TokenLessCause::Decl(d1),
            loc: Loc::from_raw(5),
            holder: None,
            spec: None,
            entity: Some(d1),
            found: None,
            udir: None,
            adl: Some(set),
            routes: None,
            index: 2,
            role: TokenLessRole::Get,
            how: RefLookup::Adl,
            flags: 0,
        };
        assert!(ast.written_refs.push_token_less(row).is_some());
        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("round trip");
        let rows: Vec<_> = back.token_less_selections().copied().collect();
        assert_eq!(rows, vec![row]);
        assert!(back.written_refs.has_token_less_key(
            None,
            Loc::from_raw(5),
            TokenLessRole::Get,
            2,
            Some(d1),
        ));
        // Invalid ADL set id rejected.
        let mut bad = ast.written_refs.section();
        bad.token_less[0].adl = Some(AdlSetId(std::num::NonZeroU32::new(99).unwrap()));
        assert!(WrittenRefs::from_section(bad, true).is_err());
        // Duplicate live row rejected.
        let mut dup = ast.written_refs.section();
        dup.token_less.push(row);
        assert!(WrittenRefs::from_section(dup, true).is_err());
        // Out-of-range StmtId rejected by check_ids.
        let mut oob = new_ast();
        oob.written_refs.set_on(true);
        oob.written_refs.push_token_less(TokenLessSelection {
            cause: TokenLessCause::Stmt(StmtId::new(999)),
            ..row
        });
        let bytes = put(&oob);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        assert!(back.get_written_refs(&mut rd, (true, false), 0).is_err());
    }

    #[test]
    fn friend_head_refs_round_trip_and_validate() {
        let mut ast = new_ast();
        let h1 = ast.builder().template_param_list(
            Loc::from_raw(1),
            Loc::from_raw(2),
            Loc::from_raw(3),
            0,
            &[],
            None,
        );
        let h2 = ast.builder().template_param_list(
            Loc::from_raw(4),
            Loc::from_raw(5),
            Loc::from_raw(6),
            0,
            &[],
            None,
        );
        ast.written_refs.set_on(true);
        let _ = ast.written_refs.push(entry(RefQualifier::NONE));
        let _ = ast.written_refs.push(entry(RefQualifier::NONE));
        ast.written_refs.record_friend_head_refs(h1, 0, 1);
        ast.written_refs.record_friend_head_refs(h2, 1, 2);
        let bytes = put(&ast);

        let mut back = new_ast();
        let _ = back.builder().template_param_list(
            Loc::from_raw(1),
            Loc::from_raw(2),
            Loc::from_raw(3),
            0,
            &[],
            None,
        );
        let _ = back.builder().template_param_list(
            Loc::from_raw(4),
            Loc::from_raw(5),
            Loc::from_raw(6),
            0,
            &[],
            None,
        );
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("round trip");
        assert_eq!(back.written_refs.friend_head_range(h1), Some((0, 1)));
        assert_eq!(back.written_refs.friend_head_range(h2), Some((1, 1)));

        // Out-of-order friend_head_refs rejected.
        let mut bad = ast.written_refs.section();
        bad.friend_head_refs.swap(0, 1);
        assert!(WrittenRefs::from_section(bad, true).is_err());

        // Out-of-range slice rejected.
        let mut oob = ast.written_refs.section();
        oob.friend_head_refs[1] = (h2, 1, 5);
        assert!(WrittenRefs::from_section(oob, true).is_err());
    }

    /// WP-3885: `AdlSet` bringer slices, interned `RouteSet`s (lookup names,
    /// routes, `ROUTES_COMPLETE`), and `spec_ord_routes` round trip and reject
    /// malformed sections (empty bringer span violating A1, unknown flags,
    /// duplicate route sets, out-of-range ids).
    #[test]
    fn adl_bringers_and_routes_round_trip_and_validate() {
        use crate::names::{DeclName, OverloadedOperator as OO};
        use crate::written_refs::{ROUTES_COMPLETE, Route, RouteKind};

        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let tu = ast.tu;
        let id = ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();

        let adl = AdlSet::with_bringers(&[tu], &[], &[], &[&[tu]]);
        ast.written_refs.set_adl(id, adl.clone());

        let names = [DeclName::operator(OO::ExclaimEqual), DeclName::operator(OO::EqualEqual)];
        let routes = [
            Route {
                found: tu,
                kind: RouteKind::Ordinary { scope: tu, udir: None, path: QualPath::EMPTY },
            },
            Route { found: tu, kind: RouteKind::AdlNamespace { ns: tu } },
        ];
        let rs = ast.written_refs.intern_routes(&names, &routes, ROUTES_COMPLETE);
        ast.written_refs.set_routes(id, rs);
        ast.written_refs.note_pattern_ord_routes(id, tu, rs);

        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("round trip");
        let b = &back.written_refs;
        assert_eq!(b.adl_set(id), Some(&adl));
        assert_eq!(b.adl_set(id).unwrap().namespace_bringers(0), &[tu]);
        assert_eq!(b.lookup_names(id), &names);
        assert_eq!(b.routes(id), &routes);
        assert!(b.routes_complete(id));
        assert_eq!(b.pattern_ord_routes(id, tu), Some(&routes[..]));
        // Re-interning hits the rebuilt index.
        let mut rebuilt = WrittenRefs::from_section(ast.written_refs.section(), true).unwrap();
        assert_eq!(rebuilt.intern_routes(&names, &routes, ROUTES_COMPLETE), rs);

        // Corrupt bringer ends (violates A1: empty bringer slice for a namespace).
        let mut bad_a1 = ast.written_refs.section();
        bad_a1.adl_sets[0] = AdlSet::from_raw_parts(&[tu], &[], &[], vec![0], vec![]);
        assert!(WrittenRefs::from_section(bad_a1, true).is_err());

        // Corrupt route set flag.
        let mut bad_flag = ast.written_refs.section();
        bad_flag.route_sets[0].flags = 0x80;
        assert!(WrittenRefs::from_section(bad_flag, true).is_err());

        // Duplicate interned route set.
        let mut dup_rs = ast.written_refs.section();
        dup_rs.route_sets.push(dup_rs.route_sets[0]);
        assert!(WrittenRefs::from_section(dup_rs, true).is_err());

        // Out-of-range RouteSetId on RefExtra.
        let mut oob_rs = ast.written_refs.section();
        oob_rs.extra[0].1.routes = Some(RouteSetId(std::num::NonZeroU32::new(9).unwrap()));
        assert!(WrittenRefs::from_section(oob_rs, true).is_err());

        // Out-of-range RouteSetId on spec_ord_routes.
        let mut oob_ord = ast.written_refs.section();
        oob_ord.spec_ord_routes[0].1 = RouteSetId(std::num::NonZeroU32::new(9).unwrap());
        assert!(WrittenRefs::from_section(oob_ord, true).is_err());
    }

    /// WP-3961: `Ordinary` routes with one directive and with a directive
    /// chain round trip (the chain interned once, rebuilt index hit) and
    /// malformed chains are rejected (short, past the items, duplicated, a
    /// route naming no chain).
    #[test]
    fn udir_chains_round_trip_and_validate() {
        use crate::names::DeclName;
        use crate::written_refs::{ROUTES_COMPLETE, Route, RouteKind, UdirPath};

        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let tu = ast.tu;
        let id = ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();
        let (d1, d2, d3) = (tu, tu, tu);
        let t = &mut ast.written_refs;
        assert_eq!(t.intern_udir_path(&[]), None);
        assert_eq!(t.intern_udir_path(&[d1]), Some(UdirPath::One(d1)));
        let chain = t.intern_udir_path(&[d1, d2, d3]).unwrap();
        assert_eq!(t.intern_udir_path(&[d1, d2, d3]), Some(chain));
        assert_eq!(t.udir_chain_count(), 1);
        let routes = [
            Route {
                found: tu,
                kind: RouteKind::Ordinary {
                    scope: tu,
                    udir: Some(UdirPath::One(d1)),
                    path: QualPath::EMPTY,
                },
            },
            Route {
                found: tu,
                kind: RouteKind::Ordinary { scope: tu, udir: Some(chain), path: QualPath::EMPTY },
            },
        ];
        assert_eq!(t.route_udirs(&routes[0]), &[d1]);
        assert_eq!(t.route_udirs(&routes[1]), &[d1, d2, d3]);
        let rs = t.intern_routes(&[DeclName::EMPTY], &routes, ROUTES_COMPLETE);
        t.set_routes(id, rs);

        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("round trip");
        let b = &back.written_refs;
        assert_eq!(b.routes(id), &routes);
        assert_eq!(b.route_udirs(&b.routes(id)[1]), &[d1, d2, d3]);
        let mut rebuilt = WrittenRefs::from_section(ast.written_refs.section(), true).unwrap();
        assert_eq!(rebuilt.intern_udir_path(&[d1, d2, d3]), Some(chain));

        let mut short = ast.written_refs.section();
        short.udir_chains[0].len = 1;
        assert!(WrittenRefs::from_section(short, true).is_err());
        let mut past = ast.written_refs.section();
        past.udir_chains[0].len = 9;
        assert!(WrittenRefs::from_section(past, true).is_err());
        let mut dup = ast.written_refs.section();
        dup.udir_chains.push(dup.udir_chains[0]);
        assert!(WrittenRefs::from_section(dup, true).is_err());
        let mut oob = ast.written_refs.section();
        oob.udir_chains.clear();
        oob.udir_chain_items.clear();
        assert!(WrittenRefs::from_section(oob, true).is_err());
    }

    fn ast_with_reference_directives() -> (Ast, [DeclId; 2]) {
        use crate::decl::{DeclFlags, DeclMisc, NewDecl, Payload};

        let mut ast = new_ast();
        let mut ctx = ast.tu;
        let dirs = ["A", "B"].map(|name| {
            let name = DeclName::ident(ast.symbols().intern(name));
            let loc = Loc::from_raw(5);
            let ns = ast.builder().namespace(crate::DeclHead::new(ctx, name, loc), false, None);
            let d = ast.decls.push(
                NewDecl {
                    kind: DeclKind::UsingDirective,
                    flags: DeclFlags::empty(),
                    misc: DeclMisc::default(),
                    name: DeclName::EMPTY,
                    ctx: Some(ctx),
                    loc,
                    ty: None,
                },
                Payload::None(ns.index()),
            );
            ctx = ns;
            d
        });
        (ast, dirs)
    }

    #[test]
    fn namespace_lookup_paths_round_trip_and_validate() {
        let (mut ast, dirs) = ast_with_reference_directives();
        let tu = ast.tu;
        let target = ast.using_target(dirs[1]).unwrap();
        let name = DeclName::ident(ast.symbols().intern("v1"));
        let inline = ast.builder().namespace(
            crate::DeclHead::new(target, name, Loc::from_raw(6)),
            true,
            None,
        );
        let anon = ast.builder().record(
            crate::DeclHead::new(inline, DeclName::EMPTY, Loc::from_raw(7)),
            crate::decl::TagKind::Union,
            None,
        );
        let _ = ast.builder().begin_record_definition(anon);
        ast.builder().complete_record_definition(anon, crate::decl::DefinitionBits::ANONYMOUS);
        let steps = [
            QualStep::Udir(dirs[0]),
            QualStep::Udir(dirs[1]),
            QualStep::Inline(inline),
            QualStep::AnonRecord(anon),
        ];
        let t = &mut ast.written_refs;
        t.set_on(true);
        let id = t.push(entry(RefQualifier::NONE)).unwrap();
        let path = t.intern_qual_steps(&steps);
        let udir = t.intern_udir_path(&dirs);
        let routes = [
            Route { found: inline, kind: RouteKind::Qualified { ns: tu, path } },
            Route { found: inline, kind: RouteKind::Ordinary { scope: tu, udir, path } },
        ];
        let set = t.intern_routes(&[name], &routes, ROUTES_COMPLETE);
        t.set_routes(id, set);
        let section = t.section();
        let bytes = put(&ast);
        ast.get_written_refs(&mut Reader::new(&bytes), (true, false), 0).unwrap();
        let t = &mut ast.written_refs;
        assert_eq!(t.routes(id), routes);
        assert_eq!(t.qual_steps(&routes[0]), steps);
        assert_eq!(t.qual_steps(&routes[1]), steps);
        assert_eq!(t.route_udirs(&routes[1]), dirs);
        assert_eq!(t.intern_qual_steps(&steps), path);

        let mut empty = section.clone();
        empty.qual_paths[0] = Box::new([]);
        assert!(WrittenRefs::from_section(empty, true).is_err());
        let mut repeated = section.clone();
        repeated.qual_paths[0][1] = steps[0];
        assert!(WrittenRefs::from_section(repeated, true).is_err());
        let mut duplicate = section.clone();
        duplicate.qual_paths.push(steps.into());
        assert!(WrittenRefs::from_section(duplicate, true).is_err());
        let mut oob = section.clone();
        oob.qual_paths.clear();
        assert!(WrittenRefs::from_section(oob, true).is_err());
        for bad in [QualStep::Udir(tu), QualStep::Inline(target), QualStep::AnonRecord(target)] {
            let mut wrong_kind = section.clone();
            wrong_kind.qual_paths[0][0] = bad;
            assert!(ast.check_qual_path_decls(&wrong_kind).is_err());
        }
        let mut wrong_start = section;
        wrong_start.route_items[0].kind = RouteKind::Qualified { ns: dirs[0], path };
        assert!(ast.check_qual_path_decls(&wrong_start).is_err());
    }

    #[test]
    fn independent_directive_paths_round_trip() {
        let (mut ast, dirs) = ast_with_reference_directives();
        let target = ast.using_target(dirs[1]).unwrap();
        let t = &mut ast.written_refs;
        t.set_on(true);
        let complete = t.push(entry(RefQualifier::NONE)).unwrap();
        let incomplete = t.push(entry(RefQualifier::NONE)).unwrap();
        let absent = t.push(entry(RefQualifier::NONE)).unwrap();
        let path = t.intern_udir_path(&dirs).unwrap();
        t.set_ref_udir_path(complete, RefUdirPath::Complete(path));
        t.set_ref_udir_path(incomplete, RefUdirPath::FailClosed);
        t.note_pattern_udir_path(absent, target, RefUdirPath::Complete(path));
        let other = ast.tu;
        t.note_pattern_udir_path(absent, other, RefUdirPath::FailClosed);

        let bytes = put(&ast);
        let (mut back, _) = ast_with_reference_directives();
        back.get_written_refs(&mut Reader::new(&bytes), (true, false), 0).unwrap();
        let t = &back.written_refs;
        assert_eq!(t.ref_udir_path_status(complete), RefUdirPath::Complete(path));
        assert_eq!(t.udir_path(&path), dirs);
        assert_eq!(t.ref_udir_path_status(incomplete), RefUdirPath::FailClosed);
        assert_eq!(t.ref_udir_path_status(absent), RefUdirPath::Absent);
        let candidates: HashMap<_, _> = t.pattern_udir_paths().collect();
        assert_eq!(candidates[&(absent, target)], RefUdirPath::Complete(path));
        assert_eq!(candidates[&(absent, other)], RefUdirPath::FailClosed);
    }

    #[test]
    fn independent_directive_paths_reject_invalid_complete_paths() {
        let (mut ast, dirs) = ast_with_reference_directives();
        let tu = ast.tu;
        let t = &mut ast.written_refs;
        t.set_on(true);
        let id = t.push(entry(RefQualifier::NONE)).unwrap();
        let valid = RefUdirPath::Complete(t.intern_udir_path(&dirs).unwrap());
        t.set_ref_udir_path(id, valid);
        for bad in [
            RefUdirPath::Complete(UdirPath::One(tu)),
            RefUdirPath::Complete(UdirPath::Chain(UdirChainId::from_index(1))),
        ] {
            ast.written_refs.extra.get_mut(&id).unwrap().path = bad;
            let bytes = put(&ast);
            let (mut back, _) = ast_with_reference_directives();
            assert!(back.get_written_refs(&mut Reader::new(&bytes), (true, false), 0).is_err());
        }
        ast.written_refs.extra.get_mut(&id).unwrap().path = valid;
        for bad in [dirs[0], tu] {
            ast.written_refs.udir_chain_items[1] = bad;
            let bytes = put(&ast);
            let (mut back, _) = ast_with_reference_directives();
            assert!(back.get_written_refs(&mut Reader::new(&bytes), (true, false), 0).is_err());
        }
    }

    /// spec/ast.md §18.12.10 (b) (WP-5450): the formed-type record is
    /// written only for rows of a role that carries a template-id, a second
    /// write replaces the first, an in-place write to the row answers
    /// `Dependent` (never a key, never "no template-id"), a rollback drops
    /// the rows after the mark and the classes declared after it, and a
    /// snapshot round trips and is validated.
    #[test]
    fn formed_records_follow_rollback_drop_and_validate() {
        use crate::written_refs::FormedType as F;
        let mut ast = new_ast();
        let tu = ast.tu;
        let later = DeclId::new(tu.index() + 1);
        let decls = ast.decls.len();
        let refs = &mut ast.written_refs;
        let tmpl = WrittenRef { role: RefRole::Template, ..entry(RefQualifier::NONE) };
        refs.note_formed(WrittenRefId::from_index(0), F::Class(tu));
        assert!(refs.formed_mem_row().is_none());
        refs.set_on(true);
        let expr = refs.push(entry(RefQualifier::NONE)).unwrap();
        let [a, b, c, d] = [(); 4].map(|()| refs.push(tmpl).unwrap());
        refs.note_formed(expr, F::Class(tu));
        assert_eq!(refs.formed(expr), None, "an expression row carries no template-id");
        refs.note_formed(a, F::Class(tu));
        refs.note_formed(b, F::Dependent);
        refs.note_formed(c, F::Failed);
        refs.note_formed(d, F::Failed);
        refs.note_formed(d, F::NoClass);
        let all = |r: &WrittenRefs| r.formed_rows().collect::<Vec<_>>();
        let want = [(a, F::Class(tu)), (b, F::Dependent), (c, F::Failed), (d, F::NoClass)];
        assert_eq!(all(refs), want);
        assert_eq!(refs.formed_mem_row().unwrap().count, 4);

        let section = refs.section();
        let restored = WrittenRefs::from_section(section.clone(), true).unwrap();
        assert_eq!(all(&restored), want);
        let check_bad = |why: &str, corrupt: &dyn Fn(&mut WrittenRefsSection)| {
            let mut bad = section.clone();
            corrupt(&mut bad);
            assert!(WrittenRefs::from_section(bad, true).is_err(), "accepted: {why}");
        };
        check_bad("a bit past the rows", &|s| s.formed_rows[0] |= 1 << 40);
        check_bad("a trailing zero word", &|s| s.formed_rows.push(0));
        check_bad("a bit on a row of another role", &|s| s.formed_rows[0] |= 1);
        check_bad("a class on an unmarked row", &|s| s.formed_classes.insert(0, (expr, tu)));
        check_bad("a reason on a class row", &|s| s.formed_reasons.insert(0, (a, 0)));
        check_bad("an unknown reason", &|s| s.formed_reasons[0].1 = 7);
        check_bad("reasons out of order", &|s| s.formed_reasons.swap(0, 1));

        // The drop path: an in-place write to the row.
        refs.set_target(a, Some(tu), None, 0);
        assert_eq!(refs.formed(a), Some(F::Dependent));
        refs.note_formed(a, F::Class(tu));
        refs.set_role(a, RefRole::Base);
        assert_eq!(refs.formed(a), Some(F::Class(tu)), "a base keeps the record");

        // Rollback: rows after the mark, and classes declared after it.
        let mark = refs.mark(decls);
        let late = refs.push(tmpl).unwrap();
        refs.note_formed(late, F::Class(tu));
        refs.note_formed(a, F::Class(later));
        refs.truncate(mark);
        assert_eq!(refs.formed(a), Some(F::Dependent), "a class declared after the mark");
        assert_eq!(refs.formed(d), Some(F::NoClass));
        let reused = refs.push(entry(RefQualifier::NONE)).unwrap();
        assert_eq!(reused, late);
        assert_eq!(refs.formed(reused), None, "a stale record after rollback");
        assert!(WrittenRefs::from_section(refs.section(), true).is_ok());
    }

    /// WP-5689: a note on anything but a `Type` row without a route set would
    /// excuse that row from invariant P.
    #[test]
    fn elaborated_tags_round_trip_and_validate() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let mk = |role: RefRole| WrittenRef { role, ..entry(RefQualifier::NONE) };
        let first = t.push(mk(RefRole::Type)).unwrap();
        let plain = t.push(mk(RefRole::Type)).unwrap();
        let nns = t.push(mk(RefRole::Nns)).unwrap();
        let last = t.push(mk(RefRole::Type)).unwrap();
        t.note_elaborated_tag(first);
        t.note_elaborated_tag(last);
        let routes = t.intern_routes(&[], &[], ROUTES_COMPLETE);
        t.set_routes(plain, routes);

        let section = t.section();
        let mut restored = WrittenRefs::from_section(section.clone(), true).unwrap();
        assert_eq!(restored.elaborated_tags(), [first, last]);
        let own = restored.push(mk(RefRole::Type)).unwrap();
        assert!(!restored.is_elaborated_tag(own));
        restored.note_elaborated_tag(own);
        assert_eq!(restored.elaborated_tags(), [first, last, own]);

        let past = WrittenRefId::from_index(4);
        for (why, tags) in [
            ("out of order", vec![last, first]),
            ("noted twice", vec![first, first]),
            ("out of range", vec![first, past]),
            ("another role", vec![first, nns]),
            ("a route set", vec![first, plain]),
        ] {
            let mut bad = section.clone();
            bad.elaborated_tags = tags;
            assert_eq!(
                WrittenRefs::from_section(bad, true).err(),
                Some("malformed elaborated tag names"),
                "{why}"
            );
        }
    }

    #[test]
    fn reflect_operands_round_trip_and_validate() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let mk = |role: RefRole| WrittenRef { role, ..entry(RefQualifier::NONE) };
        let member = t.push(mk(RefRole::Member)).unwrap();
        let nns = t.push(mk(RefRole::Nns)).unwrap();
        let expr = t.push(mk(RefRole::Expr)).unwrap();
        t.set_reflect_operand(nns);
        t.set_reflect_operand(expr);
        let section = t.section();
        let restored = WrittenRefs::from_section(section.clone(), true).unwrap();
        assert_eq!(restored.reflect_operands(), &[nns, expr]);
        let oob = WrittenRefId::from_index(99);
        for (why, marks) in [
            ("out of order", vec![expr, nns]),
            ("twice", vec![nns, nns]),
            ("out of range", vec![nns, oob]),
            ("role", vec![member]),
        ] {
            let mut bad = section.clone();
            bad.reflect_operands = marks;
            assert!(WrittenRefs::from_section(bad, true).is_err(), "accepted: {why}");
        }
    }

    #[test]
    fn dtor_companions_round_trip_and_validate() {
        let mut t = WrittenRefs::default();
        t.set_on(true);
        let mk = |role: RefRole| WrittenRef { role, ..entry(RefQualifier::NONE) };
        let nns = t.push(mk(RefRole::Nns)).unwrap();
        let mem = t.push(mk(RefRole::Member)).unwrap();
        let comp = t.push(mk(RefRole::Type)).unwrap();
        let expr_dtor = t.push(mk(RefRole::Expr)).unwrap();
        let expr_comp = t.push(mk(RefRole::Type)).unwrap();
        let pseudo = t.push(mk(RefRole::Type)).unwrap();
        for id in [mem, comp, expr_dtor, expr_comp, pseudo] {
            t.set_tilde(id, Loc::from_raw(10));
        }
        t.set_dtor_companion(comp, mem);
        t.set_dtor_companion(expr_comp, expr_dtor);

        let section = t.section();
        let restored = WrittenRefs::from_section(section.clone(), true).unwrap();
        assert_eq!(restored.dtor_primary(comp), Some(mem));
        assert_eq!(restored.dtor_companion(mem), Some(comp));
        assert_eq!(restored.dtor_primary(expr_comp), Some(expr_dtor));
        assert_eq!(restored.dtor_companion(expr_dtor), Some(expr_comp));
        assert_eq!(restored.dtor_primary(pseudo), None);

        let oob = WrittenRefId::from_index(99);
        let check_bad = |why: &str, corrupt: &dyn Fn(&mut WrittenRefsSection)| {
            let mut bad = section.clone();
            corrupt(&mut bad);
            assert!(
                WrittenRefs::from_section(bad, true).is_err(),
                "expected corruption rejection for: {why}"
            );
        };
        check_bad("out of order companions", &|s| s.dtor_companions.swap(0, 1));
        check_bad("duplicate companion", &|s| {
            s.dtor_companions = vec![(comp, mem), (comp, expr_dtor)];
        });
        check_bad("duplicate primary", &|s| {
            s.dtor_companions = vec![(comp, mem), (pseudo, mem)];
        });
        check_bad("primary >= companion", &|s| s.dtor_companions = vec![(mem, comp)]);
        check_bad("companion out of range", &|s| s.dtor_companions = vec![(oob, mem)]);
        check_bad("wrong primary role", &|s| {
            s.leads.insert(
                0,
                RefLead {
                    entry: nns,
                    colon: Loc::INVALID,
                    tilde: Loc::from_raw(10),
                    spec: Loc::INVALID,
                    close: Loc::INVALID,
                    langle: Loc::INVALID,
                    rangle: Loc::INVALID,
                    expr: Loc::INVALID,
                    spec_namespace: None,
                },
            );
            s.dtor_companions = vec![(comp, nns)];
        });
        check_bad("wrong companion role", &|s| s.dtor_companions = vec![(expr_dtor, mem)]);
        check_bad("missing tilde on companion", &|s| s.leads.retain(|l| l.entry != comp));
        check_bad("missing tilde on primary", &|s| s.leads.retain(|l| l.entry != mem));
    }

    #[test]
    fn spec_unkeyed_mask_round_trip_and_validation() {
        use crate::written_refs::{SPEC_UNKEYED_MASK, SpecUnkeyedKind};

        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let tu = ast.tu;
        let base_entry = ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();

        let mk_row = |entry, unkeyed| SpecRef {
            entry,
            spec: tu,
            entity: Some(tu),
            found: None,
            adl: None,
            udir: None,
            naming_class: None,
            routes: None,
            flags: 0,
            how: RefLookup::Unqualified,
            unkeyed,
        };

        // Record rows with 0, each individual SpecUnkeyedKind bit, and the
        // full SPEC_UNKEYED_MASK, each on a distinct entry so rows stay separate.
        let mut expected = Vec::new();
        expected.push((ast.written_refs.push_spec(mk_row(base_entry, 0)), 0u8));
        for kind in SpecUnkeyedKind::ALL {
            let e = ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();
            expected.push((ast.written_refs.push_spec(mk_row(e, kind.bit())), kind.bit()));
        }
        let all_entry = ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();
        expected.push((
            ast.written_refs.push_spec(mk_row(all_entry, SPEC_UNKEYED_MASK)),
            SPEC_UNKEYED_MASK,
        ));

        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("round trip");
        for &(sid, bits) in &expected {
            let restored = back.written_refs.spec(sid);
            assert_eq!(restored.unkeyed, bits);
            for kind in SpecUnkeyedKind::ALL {
                assert_eq!(restored.was_unkeyed(kind), bits & kind.bit() != 0);
            }
        }

        // Exact bitset check: PCH carry accepts and preserves a single bit
        // if and only if it belongs to SPEC_UNKEYED_MASK.
        let section = ast.written_refs.section();
        let mut accepted_mask = 0u8;
        for shift in 0..8u8 {
            let bit = 1u8 << shift;
            let mut probe = section.clone();
            probe.specs[0].unkeyed = bit;
            if let Ok(restored) = WrittenRefs::from_section(probe, true) {
                assert_eq!(restored.spec(expected[0].0).unkeyed, bit);
                accepted_mask |= bit;
            } else {
                assert_eq!(bit & SPEC_UNKEYED_MASK, 0, "valid bit {bit:#x} rejected");
            }
            if bit & SPEC_UNKEYED_MASK == 0 {
                let mut combined = section.clone();
                combined.specs[0].unkeyed = SPEC_UNKEYED_MASK | bit;
                assert!(
                    WrittenRefs::from_section(combined, true).is_err(),
                    "out-of-mask bit {bit:#x} combined with SPEC_UNKEYED_MASK must fail"
                );
            }
        }
        assert_eq!(accepted_mask, SPEC_UNKEYED_MASK);
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "covers all four SelectionPlace variants, compaction remapping, and corruption checks"
    )]
    fn selection_place_attempts_round_trip_and_validation() {
        use crate::written_refs::{
            DeductionExtra, DeductionStep, SelectionPlace, SubstAccountCommit, SubstKind,
            SubstOutcome, TokenLessCause, TokenLessId, TokenLessRole, TokenLessSelection,
        };

        let (mut ast, args, template) = with_deduction_template();
        let tu = ast.tu;
        let refs = &mut ast.written_refs;
        refs.set_on(true);
        refs.set_keys_on(true);

        let w0 = refs.push(entry(RefQualifier::NONE)).unwrap();
        let w1 = refs.push(entry(RefQualifier::NONE)).unwrap();
        let s0 = refs.push_spec(SpecRef {
            entry: w0,
            spec: tu,
            entity: Some(tu),
            found: None,
            adl: None,
            udir: None,
            naming_class: None,
            routes: None,
            flags: 0,
            how: RefLookup::Unqualified,
            unkeyed: 0,
        });
        let tl_dead = refs
            .push_token_less(TokenLessSelection {
                cause: TokenLessCause::Decl(tu),
                loc: Loc::from_raw(1),
                holder: Some(tu),
                spec: Some(tu),
                entity: Some(tu),
                found: None,
                udir: None,
                adl: None,
                routes: None,
                index: 0,
                role: TokenLessRole::ConvertingCtor,
                how: RefLookup::Member,
                flags: 0,
            })
            .unwrap();
        let tl_live = refs
            .push_token_less(TokenLessSelection {
                cause: TokenLessCause::Decl(tu),
                loc: Loc::from_raw(2),
                holder: Some(tu),
                spec: None,
                entity: Some(tu),
                found: None,
                udir: None,
                adl: None,
                routes: None,
                index: 1,
                role: TokenLessRole::ConvertingCtor,
                how: RefLookup::Member,
                flags: 0,
            })
            .unwrap();

        let alias_key = refs
            .commit_subst(SubstKind::Alias, SubstOutcome::Substituted, tu, args, 0, &[], &[])
            .unwrap();
        let partial_key = refs
            .commit_subst(SubstKind::PartialMatch, SubstOutcome::Substituted, tu, args, 0, &[], &[])
            .unwrap();
        let ded_extra = DeductionExtra::new(DeductionStep::Post, 0, 0).encode();
        let ded_key = refs
            .commit_subst_with_account(
                SubstKind::Deduction,
                SubstOutcome::Rejected,
                template,
                args,
                ded_extra,
                &[],
                &[],
                SubstAccountCommit { unaccounted: 0, ..Default::default() },
            )
            .unwrap();

        // Repeated committed keys linked to multiple places, plus a link on a
        // token_less row that will be dropped before section compaction.
        let spec_decl = refs.spec(s0).spec;
        let se0 = SelectionPlace::SpecEntry { spec: spec_decl, entry: w0 };
        let link = |r: &mut WrittenRefs, place, key, owner| {
            assert!(r.link_attempt(place, key, owner, |d| d, |_| None));
        };
        link(refs, SelectionPlace::Written(w0), ded_key, crate::written_refs::AttemptOwner::Unit);
        link(refs, SelectionPlace::Written(w1), ded_key, crate::written_refs::AttemptOwner::Unit);
        link(
            refs,
            SelectionPlace::Written(w0),
            partial_key,
            crate::written_refs::AttemptOwner::Unit,
        );
        link(
            refs,
            SelectionPlace::Spec(s0),
            ded_key,
            crate::written_refs::AttemptOwner::Entity { entity: spec_decl, synth_class: None },
        );
        link(
            refs,
            se0,
            ded_key,
            crate::written_refs::AttemptOwner::Entity { entity: spec_decl, synth_class: None },
        );
        let tl_dead_spec = refs.token_less(tl_dead).spec.unwrap();
        link(
            refs,
            SelectionPlace::TokenLess(tl_dead),
            ded_key,
            crate::written_refs::AttemptOwner::Entity { entity: tl_dead_spec, synth_class: None },
        );
        link(
            refs,
            SelectionPlace::TokenLess(tl_live),
            ded_key,
            crate::written_refs::AttemptOwner::Unit,
        );
        link(
            refs,
            SelectionPlace::Subst(alias_key),
            partial_key,
            crate::written_refs::AttemptOwner::Key {
                key: Some(alias_key),
                spec_mark: 0,
                tl_mark: 0,
            },
        );
        refs.note_place_incomplete(ded_key, PlaceIncomplete::ConstEval);
        refs.note_place_incomplete(partial_key, PlaceIncomplete::DeductionGuide);
        refs.drop_token_less_matching(0, |s| s.is_some());

        let bytes = put(&ast);
        let (mut back, _, _) = with_deduction_template();
        let mut read = Reader::new(&bytes);
        back.get_written_refs(&mut read, (true, true), 0).unwrap();
        assert_eq!(read.remaining(), 0);

        // Live token_less compacted from index 1 -> 0 (`TokenLessId::from_index(0)`).
        let tl_compacted = TokenLessId::from_index(0);
        assert_eq!(back.subst_attempts_at(SelectionPlace::Written(w0)), &[partial_key, ded_key]);
        assert_eq!(back.subst_attempts_at(SelectionPlace::Written(w1)), &[ded_key]);
        assert_eq!(back.subst_attempts_at(SelectionPlace::Spec(s0)), &[ded_key]);
        assert_eq!(back.subst_attempts_at(se0), &[ded_key]);
        assert_eq!(back.subst_attempts_at(SelectionPlace::TokenLess(tl_compacted)), &[ded_key]);
        assert_eq!(back.subst_attempts_at(SelectionPlace::Subst(alias_key)), &[partial_key]);
        assert_eq!(back.subst_place_incomplete(ded_key), Some(PlaceIncomplete::ConstEval));
        assert_eq!(back.subst_place_incomplete(partial_key), Some(PlaceIncomplete::DeductionGuide));
        assert_eq!(
            back.subst_attempt_places(ded_key),
            &[
                SelectionPlace::Written(w0),
                SelectionPlace::Written(w1),
                SelectionPlace::Spec(s0),
                SelectionPlace::TokenLess(tl_compacted),
                se0,
            ]
        );
        assert_eq!(
            back.subst_attempt_places(partial_key),
            &[SelectionPlace::Written(w0), SelectionPlace::Subst(alias_key)]
        );

        let section = ast.written_refs.section();
        let check_bad = |why: &str, corrupt: &dyn Fn(&mut WrittenRefsSection)| {
            let mut bad = section.clone();
            corrupt(&mut bad);
            assert!(
                WrittenRefs::from_section(bad, true).is_err(),
                "expected corruption rejection for: {why}"
            );
        };
        check_bad("non-empty when keys off", &|s| s.keys_on = false);
        check_bad("out of order", &|s| s.subst_place_attempts.swap(0, 1));
        check_bad("duplicate", &|s| {
            let dup = s.subst_place_attempts[0];
            s.subst_place_attempts.insert(0, dup);
        });
        check_bad("role count mismatch", &|s| {
            let _ = s.subst_place_attempt_roles.pop();
        });
        check_bad("self-link", &|s| {
            s.subst_place_attempts = vec![(SelectionPlace::Subst(ded_key), ded_key)];
            s.subst_place_attempt_roles = vec![DelegationRole::Attempt];
        });
        check_bad("out-of-range written place", &|s| {
            s.subst_place_attempts =
                vec![(SelectionPlace::Written(WrittenRefId::from_index(99)), ded_key)];
            s.subst_place_attempt_roles = vec![DelegationRole::Attempt];
        });
        check_bad("out-of-range spec-entry place", &|s| {
            s.subst_place_attempts = vec![(
                SelectionPlace::SpecEntry { spec: spec_decl, entry: WrittenRefId::from_index(99) },
                ded_key,
            )];
            s.subst_place_attempt_roles = vec![DelegationRole::Attempt];
        });
        check_bad("out-of-range token_less place", &|s| {
            s.subst_place_attempts =
                vec![(SelectionPlace::TokenLess(TokenLessId::from_index(99)), ded_key)];
            s.subst_place_attempt_roles = vec![DelegationRole::Attempt];
        });
        check_bad("out-of-range key", &|s| {
            s.subst_place_attempts =
                vec![(SelectionPlace::Written(w0), SubstKeyId::from_index(99))];
            s.subst_place_attempt_roles = vec![DelegationRole::Attempt];
        });
        check_bad("place-incomplete out of order", &|s| s.subst_place_incomplete.swap(0, 1));
        check_bad("place-incomplete out-of-range key", &|s| {
            s.subst_place_incomplete =
                vec![(SubstKeyId::from_index(99), PlaceIncomplete::Unplaced as u8)];
        });
        // A key of another kind than an attempt carries its places and
        // reason too (WP-4981), including `ClassDefinition` (tag 8).
        let mut other_kind = section.clone();
        let insert_at = other_kind
            .subst_place_attempts
            .binary_search(&(SelectionPlace::Written(w1), alias_key))
            .unwrap_or_else(|i| i);
        other_kind.subst_place_attempts.insert(insert_at, (SelectionPlace::Written(w1), alias_key));
        other_kind.subst_place_attempt_roles.insert(insert_at, DelegationRole::Produced);
        other_kind.subst_place_incomplete.push((alias_key, PlaceIncomplete::ClassDefinition as u8));
        other_kind.subst_place_incomplete.sort_unstable();
        let decoded = WrittenRefs::from_section(other_kind, true).unwrap();
        assert_eq!(decoded.subst_attempt_places(alias_key), &[SelectionPlace::Written(w1)]);
        assert_eq!(
            decoded.subst_place_attempt_role(SelectionPlace::Written(w1), alias_key),
            Some(DelegationRole::Produced)
        );
        assert_eq!(
            decoded.subst_place_incomplete(alias_key),
            Some(PlaceIncomplete::ClassDefinition)
        );
        // Unknown reason byte in a PCH snapshot fails closed to `Unplaced`.
        let mut unknown_reason = section.clone();
        unknown_reason.subst_place_incomplete = vec![(ded_key, 250)];
        let decoded = WrittenRefs::from_section(unknown_reason, true).unwrap();
        assert_eq!(decoded.subst_place_incomplete(ded_key), Some(PlaceIncomplete::Unplaced));
        // WP-5838: the stored account holds the charge of a bare missing
        // place. An unknown reason charges an account of zero; a known one on
        // such an account is malformed.
        for (stored, byte, want) in [
            (0, 250, Ok(Some(1))),
            (2, 250, Ok(Some(2))),
            (2, PlaceIncomplete::Unplaced as u8, Ok(Some(2))),
            (0, PlaceIncomplete::ConstEval as u8, Ok(Some(0))),
            (0, PlaceIncomplete::Unplaced as u8, Err("a key without a place has a zero account")),
        ] {
            let mut s = section.clone();
            s.subst_keys[ded_key.index()].unaccounted = stored;
            s.subst_place_incomplete = vec![(ded_key, byte)];
            let got = WrittenRefs::from_section(s, true)
                .map(|refs| refs.subst_key(ded_key).unaccounted());
            assert_eq!(got, want, "{stored} {byte}");
        }
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "tests round-trip, 5-role completeness, and validation cases"
    )]
    fn dependent_range_for_and_divergences_round_trip_and_validate() {
        use crate::ids::StmtId;
        use crate::written_refs::{
            KnownDivergence, KnownDivergenceKind, ROUTES_COMPLETE, TOKEN_LESS_DEPENDENT,
            TokenLessCause, TokenLessRole, TokenLessSelection,
        };
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        let s1 = crate::AstBuilder::new(&mut ast).null_stmt(Loc::from_raw(1));
        let s2 = crate::AstBuilder::new(&mut ast).null_stmt(Loc::from_raw(2));
        let d1 = ast.tu;
        let rs = ast.written_refs.intern_routes(&[], &[], ROUTES_COMPLETE);
        ast.written_refs.note_stmt_ord_routes(s1, d1, rs);
        ast.written_refs.note_stmt_pattern_origin(s2, s1);
        for role in [
            TokenLessRole::RangeBegin,
            TokenLessRole::RangeEnd,
            TokenLessRole::RangeNe,
            TokenLessRole::RangeInc,
            TokenLessRole::RangeDeref,
        ] {
            let dep_row = TokenLessSelection {
                cause: TokenLessCause::Stmt(s1),
                loc: Loc::from_raw(5),
                holder: Some(d1),
                spec: None,
                entity: None,
                found: None,
                udir: None,
                adl: None,
                routes: Some(rs),
                index: 0,
                role,
                how: RefLookup::None,
                flags: TOKEN_LESS_DEPENDENT,
            };
            assert!(ast.written_refs.push_token_less(dep_row).is_some());
        }
        // Dependent pattern rows must not populate `token_less_pattern` (so
        // instantiated built-in rows are never suppressed as duplicates).
        assert!(!ast.written_refs.has_token_less_key(
            None,
            Loc::from_raw(5),
            TokenLessRole::RangeNe,
            0,
            None,
        ));
        let div = KnownDivergence {
            kind: KnownDivergenceKind::RangeForDefinitionLookup,
            loc: Loc::from_raw(5),
            entity: Some(d1),
        };
        assert!(ast.written_refs.push_known_divergence(div));
        assert!(!ast.written_refs.push_known_divergence(div));

        let make_check_ast = || {
            let mut a = new_ast();
            let _ = crate::AstBuilder::new(&mut a).null_stmt(Loc::from_raw(1));
            let _ = crate::AstBuilder::new(&mut a).null_stmt(Loc::from_raw(2));
            a
        };

        let bytes = put(&ast);
        let mut back = make_check_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("round trip");
        assert_eq!(back.written_refs.stmt_ord_routes(s1, d1), Some(rs));
        assert_eq!(back.written_refs.stmt_pattern_origin(s2), Some(s1));
        assert!(back.stmt_oper_routes_complete(s1));
        assert!(back.stmt_oper_routes_complete(s2));
        // A specialization that lacks any of the five roles must fail completeness.
        let mut partial = make_check_ast();
        let mut rd2 = Reader::new(&bytes);
        partial.get_written_refs(&mut rd2, (true, false), 0).expect("round trip");
        assert!(
            partial
                .written_refs
                .push_token_less(TokenLessSelection {
                    cause: TokenLessCause::Stmt(s1),
                    loc: Loc::from_raw(5),
                    holder: Some(d1),
                    spec: Some(d1),
                    entity: None,
                    found: None,
                    udir: None,
                    adl: None,
                    routes: Some(rs),
                    index: 0,
                    role: TokenLessRole::RangeNe,
                    how: RefLookup::Builtin,
                    flags: 0,
                })
                .is_some()
        );
        assert!(!partial.stmt_oper_routes_complete(s1));
        assert!(!partial.stmt_oper_routes_complete(s2));
        assert_eq!(back.known_divergences(), &[div]);
        assert!(!back.written_refs.has_token_less_key(
            None,
            Loc::from_raw(5),
            TokenLessRole::RangeNe,
            0,
            None,
        ));

        // Corrupt route id rejected.
        let mut bad_rs = ast.written_refs.section();
        bad_rs.stmt_ord_routes[0].1 = RouteSetId(std::num::NonZeroU32::new(99).unwrap());
        assert!(WrittenRefs::from_section(bad_rs, true).is_err());

        // Self-cycle in stmt_pattern_origins rejected.
        let mut bad_cycle = ast.written_refs.section();
        bad_cycle.stmt_pattern_origins[0] = (s1, s1);
        assert!(WrittenRefs::from_section(bad_cycle, true).is_err());

        // Duplicate known divergence rejected.
        let mut bad_dup = ast.written_refs.section();
        bad_dup.known_divergences.push(div);
        assert!(WrittenRefs::from_section(bad_dup, true).is_err());

        // Non-UsingDirective in stmt_udirs rejected by AST check.
        let mut bad_udir_ast = make_check_ast();
        bad_udir_ast.written_refs = ast.written_refs.clone();
        bad_udir_ast.written_refs.note_stmt_udir(s1, d1, d1);
        let bad_bytes = put(&bad_udir_ast);
        let mut check_ast = make_check_ast();
        let mut rd = Reader::new(&bad_bytes);
        assert!(check_ast.get_written_refs(&mut rd, (true, false), 0).is_err());

        // Out-of-bounds StmtId rejected by AST check.
        let mut oob_ast = make_check_ast();
        oob_ast.written_refs = ast.written_refs.clone();
        oob_ast.written_refs.note_stmt_ord_routes(StmtId::new(999), d1, rs);
        let oob_bytes = put(&oob_ast);
        let mut check_ast = make_check_ast();
        let mut rd = Reader::new(&oob_bytes);
        assert!(check_ast.get_written_refs(&mut rd, (true, false), 0).is_err());
    }

    #[test]
    fn pch_restore_rebuilds_unlinked_delegation_waiters() {
        use crate::ids::RawId as _;
        use crate::written_refs::SubstAccountCommit;

        let mut ast = new_ast();
        let tu = ast.tu;
        let args = ast.types.arg_list(&[crate::types::TemplateArg::ty(crate::QualType::INT)]);
        let deleg = SubstDelegation { kind: SubstKind::Alias, template: tu, args, extra: 0 };
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let caller = ast
            .written_refs
            .commit_subst_with_account(
                SubstKind::DefaultArg,
                SubstOutcome::Substituted,
                tu,
                args,
                tu.raw(),
                &[],
                &[],
                SubstAccountCommit { unaccounted: 1, delegations: &[deleg], ..Default::default() },
            )
            .unwrap();
        assert_eq!(ast.written_refs.subst_key(caller).unaccounted(), Some(1));

        let bytes = put(&ast);
        let mut restored = new_ast();
        let restored_args =
            restored.types.arg_list(&[crate::types::TemplateArg::ty(crate::QualType::INT)]);
        assert_eq!(restored_args, args);
        let mut rd = Reader::new(&bytes);
        restored.get_written_refs(&mut rd, (true, true), 0).expect("restore");
        let restored_caller =
            restored.written_refs.subst_key_of(SubstKind::DefaultArg, tu, args, tu.raw()).unwrap();
        assert_eq!(restored.written_refs.subst_key(restored_caller).unaccounted(), Some(1));

        // Committing the delegated target after PCH restore reverses the charge.
        restored
            .written_refs
            .commit_subst_with_account(
                deleg.kind,
                SubstOutcome::Substituted,
                deleg.template,
                deleg.args,
                deleg.extra,
                &[],
                &[],
                SubstAccountCommit { unaccounted: 0, ..Default::default() },
            )
            .unwrap();
        assert_eq!(restored.written_refs.subst_key(restored_caller).unaccounted(), Some(0));
    }

    #[test]
    fn image_entries_round_trip_and_reject_out_of_bounds() {
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();
        ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();
        ast.written_refs.note_image_entries(0, 2);

        let bytes = put(&ast);
        let mut restored = new_ast();
        let mut rd = Reader::new(&bytes);
        restored.get_written_refs(&mut rd, (true, false), 0).expect("restore");
        assert_eq!(restored.written_refs.image_entry_ranges(), &[(0, 2)]);

        let mut bad_empty = ast.written_refs.section();
        bad_empty.image_entries = vec![(1, 1)];
        assert!(WrittenRefs::from_section(bad_empty, true).is_err());

        let mut bad_oob = ast.written_refs.section();
        bad_oob.image_entries = vec![(0, 3)];
        assert!(WrittenRefs::from_section(bad_oob, true).is_err());
    }

    #[test]
    fn arg_lists_round_trip_and_reject_out_of_bounds() {
        let mut ast = new_ast();
        ast.written_refs.set_on(true);
        ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();
        ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();
        let head = Loc::INVALID;
        ast.written_refs.note_arg_list(head, 0, 2, Loc::INVALID, Loc::INVALID);

        let bytes = put(&ast);
        let mut restored = new_ast();
        let mut rd = Reader::new(&bytes);
        restored.get_written_refs(&mut rd, (true, false), 0).expect("restore");
        assert_eq!(restored.written_refs.arg_lists(), &[(head, 0, 2)]);

        let mut bad_empty = ast.written_refs.section();
        bad_empty.arg_lists = vec![(head, 1, 1)];
        assert!(WrittenRefs::from_section(bad_empty, true).is_err());

        let mut bad_oob = ast.written_refs.section();
        bad_oob.arg_lists = vec![(head, 0, 3)];
        assert!(WrittenRefs::from_section(bad_oob, true).is_err());
    }

    #[test]
    fn template_ids_round_trip_and_are_validated() {
        use crate::written_refs::{
            TID_FOLLOWED_BY_LPAREN, TemplateDeclKind, TemplateIdContext, TemplateIdRecognition,
            TemplateIdRecognitionBasis,
        };
        type Mutate = fn(&mut WrittenRefsSection);

        let mut ast = new_ast();
        let tu = ast.tu;
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let eid = ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();
        let rec = TemplateIdRecognition {
            entry: Some(eid),
            name: Some(DeclName::EMPTY),
            name_span: Span::new(Loc::from_raw(5), Loc::from_raw(6)),
            langle: Loc::from_raw(6),
            rangle: Loc::from_raw(10),
            context: TemplateIdContext::Expr,
            flags: TID_FOLLOWED_BY_LPAREN,
            enclosing: Some(tu),
            basis: TemplateIdRecognitionBasis::LookupFoundTemplate {
                kind: TemplateDeclKind::Function,
                templates_start: 0,
                templates_len: 0,
            },
        };
        let tid = ast.written_refs.record_template_id(rec, &[tu]).unwrap();
        assert_eq!(
            ast.written_refs.template_id_found_templates(
                ast.written_refs.template_id_recognition_by_id(tid).unwrap()
            ),
            &[tu]
        );

        let bytes = put(&ast);
        let mut restored = new_ast();
        let mut rd = Reader::new(&bytes);
        restored.get_written_refs(&mut rd, (true, true), 0).expect("restore");
        let got = restored.written_refs.template_id_recognition(eid).unwrap();
        assert_eq!(got.langle, Loc::from_raw(6));
        assert_eq!(got.rangle, Loc::from_raw(10));
        assert_eq!(restored.written_refs.template_id_found_templates(got), &[tu]);

        // Restoring with keys off drops template-id records cleanly.
        let mut restored_off = new_ast();
        let mut rd_off = Reader::new(&bytes);
        restored_off.get_written_refs(&mut rd_off, (true, false), 0).expect("restore off");
        assert!(restored_off.written_refs.template_id_recognitions().is_empty());

        // Validation catches corrupt sections.
        let base = ast.written_refs.section();
        let bad_cases: [(&str, Mutate); 4] = [
            ("keys off with template_ids", |s| s.keys_on = false),
            ("unknown flags", |s| s.template_ids[0].flags = 0x80),
            ("entry out of range", |s| {
                s.template_ids[0].entry = Some(WrittenRefId::from_index(99));
            }),
            ("found_templates slice out of range", |s| {
                if let TemplateIdRecognitionBasis::LookupFoundTemplate { templates_len, .. } =
                    &mut s.template_ids[0].basis
                {
                    *templates_len = 5;
                }
            }),
        ];
        for (why, mutate) in bad_cases {
            let mut s = base.clone();
            mutate(&mut s);
            assert!(
                WrittenRefs::from_section(s, true).is_err(),
                "must reject corrupt template-id section: {why}"
            );
        }
    }

    #[test]
    fn deduction_inputs_round_trip_and_validation() {
        use crate::expr::Radix;

        let mut ast = new_ast();
        let tu = ast.tu;
        let e1 =
            ast.builder().int_literal(crate::QualType::INT, 1, Radix::Decimal, Loc::from_raw(5));
        let e2 =
            ast.builder().int_literal(crate::QualType::INT, 2, Radix::Decimal, Loc::from_raw(7));
        ast.written_refs.set_on(true);
        ast.written_refs.set_keys_on(true);
        let w = ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();
        let place = SelectionPlace::Written(w);
        let did = ast
            .written_refs
            .record_deduction_input(
                place,
                tu,
                None,
                Some(tu),
                true,
                &[(DeductionParamKind::Explicit, &[]), (DeductionParamKind::Deduced, &[e1, e2])],
            )
            .expect("record");
        assert_eq!(ast.subst_deduction_inputs_at(place), &[did]);

        // Round-trip through Ast::put_written_refs / get_written_refs.
        let bytes = put(&ast);
        let mut restored = new_ast();
        let _ = restored.builder().int_literal(
            crate::QualType::INT,
            1,
            Radix::Decimal,
            Loc::from_raw(5),
        );
        let _ = restored.builder().int_literal(
            crate::QualType::INT,
            2,
            Radix::Decimal,
            Loc::from_raw(7),
        );
        let mut rd = Reader::new(&bytes);
        restored.get_written_refs(&mut rd, (true, true), 0).expect("restore");
        let rids = restored.subst_deduction_inputs_at(place);
        assert_eq!(rids.len(), 1);
        let r = restored.subst_deduction_input(rids[0]);
        assert_eq!(r.place, place);
        assert_eq!(r.template, tu);
        assert_eq!(r.key, None);
        assert_eq!(r.spec, Some(tu));
        assert!(r.complete);
        let rparams = restored.subst_deduction_input_params(r);
        assert_eq!(rparams.len(), 2);
        assert_eq!(rparams[0].kind, DeductionParamKind::Explicit);
        assert!(restored.subst_deduction_param_operands(&rparams[0]).is_empty());
        assert_eq!(rparams[1].kind, DeductionParamKind::Deduced);
        assert_eq!(restored.subst_deduction_param_operands(&rparams[1]), &[e1, e2]);

        // Keys-off consumer drops deduction-input records cleanly.
        let mut plain = new_ast();
        let _ =
            plain.builder().int_literal(crate::QualType::INT, 1, Radix::Decimal, Loc::from_raw(5));
        let _ =
            plain.builder().int_literal(crate::QualType::INT, 2, Radix::Decimal, Loc::from_raw(7));
        let mut rd = Reader::new(&bytes);
        plain.get_written_refs(&mut rd, (true, false), 0).expect("restore keys off");
        assert!(plain.subst_deduction_inputs().next().is_none());
        assert_eq!(plain.written_refs.subst_mem(), (0, 0));

        assert_deduction_inputs_validation(&ast.written_refs.section());
    }

    fn assert_deduction_inputs_validation(base: &WrittenRefsSection) {
        type CorruptSection = fn(&mut WrittenRefsSection);
        let bad_cases: [(&str, CorruptSection); 7] = [
            ("present with keys off", |s| s.keys_on = false),
            ("not live", |s| s.subst_deduction_inputs[0].live = false),
            ("dead place", |s| {
                s.subst_deduction_inputs[0].place =
                    SelectionPlace::Written(WrittenRefId::from_index(99));
            }),
            ("out-of-range key", |s| {
                s.subst_deduction_inputs[0].key = Some(SubstKeyId::from_index(99));
            }),
            ("bad param span", |s| s.subst_deduction_inputs[0].params = (0, 99)),
            ("deduced with zero operands", |s| {
                s.subst_deduction_input_params[1].operands = (0, 0);
            }),
            ("complete with default param", |s| {
                s.subst_deduction_input_params[0].kind = DeductionParamKind::Default;
            }),
        ];
        for (label, corrupt) in bad_cases {
            let mut s = base.clone();
            corrupt(&mut s);
            assert!(
                WrittenRefs::from_section(s, true).is_err(),
                "expected corruption `{label}` to fail restore"
            );
        }

        // Out-of-range operand ExprId rejected by Ast handle validation.
        let mut oob_ast = new_ast();
        oob_ast.written_refs.set_on(true);
        oob_ast.written_refs.set_keys_on(true);
        let ow = oob_ast.written_refs.push(entry(RefQualifier::NONE)).unwrap();
        oob_ast.written_refs.record_deduction_input(
            SelectionPlace::Written(ow),
            oob_ast.tu,
            None,
            None,
            true,
            &[(DeductionParamKind::Deduced, &[ExprId::new(999)])],
        );
        let oob_bytes = put(&oob_ast);
        let mut check_ast = new_ast();
        let mut rd = Reader::new(&oob_bytes);
        assert!(check_ast.get_written_refs(&mut rd, (true, true), 0).is_err());
    }

    /// No entry, recorded or read from a file, holds proven and
    /// definition-only routes together (§18.16.9, WP-5764).
    #[test]
    fn def_only_routes_stay_apart_and_validate() {
        let mut ast = new_ast();
        let tu = ast.tu;
        let refs = &mut ast.written_refs;
        let nns = WrittenRef { role: RefRole::Nns, ..entry(RefQualifier::NONE) };
        let route = DefOnlyRoute { found: tu, scope: tu, steps: [QualStep::Udir(tu)].into() };
        let set = DefOnlyRoutes {
            site: DefOnlySite::DependentBase,
            object_dependent_base: DependentBaseAnswer::Yes,
            complete: true,
            ambiguous: false,
            routes: [route].into(),
        };
        refs.set_on(true);
        let w = refs.push(nns).unwrap();
        refs.set_on(false);
        refs.set_def_only_routes(w, set.clone());
        assert_eq!(refs.def_only_routes(w), None, "nothing is recorded when off");
        refs.set_on(true);
        refs.set_def_only_routes(w, set.clone());
        // Definition-only routes never replace proven ones.
        let proven = refs.push(nns).unwrap();
        let rs = refs.intern_routes(&[], &[], ROUTES_COMPLETE);
        refs.set_routes(proven, rs);
        refs.set_def_only_routes(proven, set.clone());
        assert_eq!(refs.def_only_routes(proven), None);
        assert_eq!(refs.route_state(proven), RouteState::Complete);
        let mark = refs.mark(ast.decls.len());
        let refs = &mut ast.written_refs;
        let gone = refs.push(nns).unwrap();
        refs.set_def_only_routes(gone, set.clone());
        refs.truncate(mark);
        assert_eq!(refs.def_only_routes(gone), None);

        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("round trip");
        assert_eq!(rd.remaining(), 0);
        for refs in [&ast.written_refs, &back.written_refs] {
            assert_eq!(refs.def_only_entries().collect::<Vec<_>>(), [(w, &set)]);
            assert_eq!(refs.route_state(w), RouteState::NotInScope);
            assert!(refs.routes(w).is_empty());
        }

        let refs = &ast.written_refs;
        let refused = |f: &dyn Fn(&mut WrittenRefsSection)| {
            let mut bad = refs.section();
            f(&mut bad);
            assert!(WrittenRefs::from_section(bad, true).is_err());
        };
        refused(&|s| s.def_only.push((WrittenRefId::from_index(9), set.clone())));
        refused(&|s| s.def_only.push((w, set.clone())));
        refused(&|s| s.def_only.push((proven, set.clone())));
        refused(&|s| s.def_only[0].1.complete = false);
    }

    /// A stored site form or dependent-base answer that is none of the
    /// known ones is refused, and the answer of a record without one is
    /// `Unknown` (§18.16.9, WP-5764).
    #[test]
    fn def_only_enums_refuse_unknown_values() {
        fn read<T: kiln_snap::Snap>(tag: u8) -> bool {
            let mut bytes = vec![0; 8];
            bytes[0] = tag;
            T::get(&mut Reader::new(&bytes)).is_ok()
        }
        for tag in 0..=4 {
            assert_eq!(read::<DefOnlySite>(tag), tag < 3, "{tag}");
            assert_eq!(read::<DependentBaseAnswer>(tag), tag < 3, "{tag}");
        }
        assert_eq!(DependentBaseAnswer::default(), DependentBaseAnswer::Unknown);
        assert!(DependentBaseAnswer::ALL.is_sorted());
    }

    /// Object-class lookup sites round-trip with their rows, are found
    /// again through the member name, and one that no recorder makes is
    /// refused (§18.16.10, WP-5770).
    #[test]
    fn object_sites_round_trip_and_validate() {
        let mut ast = new_ast();
        let tu = ast.tu;
        let refs = &mut ast.written_refs;
        let at = |n: u32| Span::new(Loc::from_raw(n), Loc::from_raw(n + 1));
        let nns = WrittenRef { role: RefRole::Nns, range: at(10), ..entry(RefQualifier::NONE) };
        let object = DefOnlyObject {
            site: DefOnlySite::TemplatedClass,
            dependent_base: DependentBaseAnswer::No,
        };
        let site = || ObjectSite::new(object, true, ObjectSiteForm::Name);
        refs.set_on(true);
        let w = refs.push(nns).unwrap();
        refs.note_object_site(w, site());
        assert_eq!(refs.object_site(w).unwrap().gaps(), ObjectLookupGaps::NO_ACCESS);
        let member = WrittenRef { range: at(20), ..entry(RefQualifier::entry(w)) };
        let m = refs.push(member).unwrap();
        refs.link_object_site(m);
        assert_eq!(refs.object_site_at(Loc::from_raw(20)), Some(w));
        assert_eq!(refs.object_site_root(m), Some(w));
        assert!(!refs.object_site(w).unwrap().contradicts_definition());
        let class = ObjectClass::Known(tu);
        let row = |outcome, entity| ObjectLookup { spec: tu, class, outcome, entity };
        let not_found = row(ObjectLookupOutcome::NotFound, None);
        let other = row(ObjectLookupOutcome::Different, Some(tu));
        refs.note_object_lookup(w, not_found);
        refs.note_object_lookup(w, not_found);
        assert!(!refs.object_site(w).unwrap().contradicts_definition());
        refs.note_object_lookup(w, other);
        assert_eq!(refs.object_site(w).unwrap().rows(), [not_found, other]);
        assert!(refs.object_site(w).unwrap().contradicts_definition());

        // A tentative parse that is given up leaves nothing.
        let mark = refs.mark(ast.decls.len());
        let refs = &mut ast.written_refs;
        let gone = refs.push(nns).unwrap();
        refs.note_object_site(gone, site());
        refs.truncate(mark);
        assert!(refs.object_site(gone).is_none());

        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("round trip");
        assert_eq!(rd.remaining(), 0);
        assert_eq!(back.written_refs.object_site(w), ast.written_refs.object_site(w));
        assert_eq!(back.written_refs.object_site_at(Loc::from_raw(20)), Some(w));
        back.written_refs.note_object_lookup(w, not_found);
        assert_eq!(back.written_refs.object_site(w).unwrap().rows().len(), 2);

        // A class that was not carried: the row that knows it takes over.
        let lost = ObjectLookup { class: ObjectClass::NotCarried, ..not_found };
        let refs = &mut back.written_refs;
        refs.object_lookups.sites.insert(w, site());
        refs.object_lookups.seen.clear();
        for r in [lost, not_found, not_found] {
            refs.note_object_lookup(w, r);
        }
        assert_eq!(refs.object_site(w).unwrap().rows(), [not_found]);

        // Two sites whose accesses have one location: neither is known.
        let refs = &mut ast.written_refs;
        let twin = refs.push(nns).unwrap();
        refs.note_object_site(twin, site());
        let member = WrittenRef { range: at(20), ..entry(RefQualifier::entry(twin)) };
        let m = refs.push(member).unwrap();
        refs.link_object_site(m);
        assert_eq!(refs.object_site_at(Loc::from_raw(20)), None);
        for id in [w, twin] {
            assert!(refs.object_site(id).unwrap().gaps().contains(ObjectLookupGaps::NO_ACCESS));
        }

        let refs = &ast.written_refs;
        let refused = |f: &dyn Fn(&mut WrittenRefsSection)| {
            let mut bad = refs.section();
            f(&mut bad);
            assert!(WrittenRefs::from_section(bad, true).is_err());
        };
        refused(&|s| s.object_sites.push((WrittenRefId::from_index(99), site())));
        refused(&|s| s.object_sites.push((twin, site())));
        refused(&|s| s.object_sites.push((m, site())));
        refused(&|s| {
            let twice = s.object_sites[0].1.clone();
            s.object_sites[0].1 = twice.with_rows(vec![other, other]);
        });
        refused(&|s| {
            let nothing = row(ObjectLookupOutcome::Different, None);
            s.object_sites[0].1 = site().with_rows(vec![nothing]);
        });
    }

    /// Recording definition-only routes leaves the ids of the proven
    /// routes' interned paths alone (§18.16.9, WP-5764).
    #[test]
    fn def_only_routes_intern_nothing() {
        let mut ast = new_ast();
        let tu = ast.tu;
        let refs = &mut ast.written_refs;
        refs.set_on(true);
        let nns = WrittenRef { role: RefRole::Nns, ..entry(RefQualifier::NONE) };
        let w = refs.push(nns).unwrap();
        let old = refs.intern_qual_steps(&[QualStep::Udir(tu)]);
        let mark = refs.route_path_mark();
        let d = DeclId::new(7);
        let udir = refs.intern_udir_path(&[tu, d]);
        let steps = [QualStep::Udir(tu), QualStep::Udir(d)];
        let path = refs.intern_qual_steps(&steps);
        let routes = [
            Route { found: tu, kind: RouteKind::Ordinary { scope: tu, udir, path } },
            Route { found: tu, kind: RouteKind::Qualified { ns: tu, path: old } },
        ];
        let object = DefOnlyObject {
            site: DefOnlySite::TemplatedClass,
            dependent_base: DependentBaseAnswer::No,
        };
        refs.record_def_only_routes(w, object, mark, &routes, ROUTES_COMPLETE);
        let set = refs.def_only_routes(w).unwrap();
        assert_eq!((set.site, set.object_dependent_base), (object.site, object.dependent_base));
        assert_eq!(*set.routes[0].steps, steps);
        assert_eq!(*set.routes[1].steps, [QualStep::Udir(tu)]);
        assert_eq!((refs.udir_chain_count(), refs.route_set_count()), (0, 0));
        // The next proven route gets the ids it had without the entry.
        assert_eq!(refs.intern_qual_steps(&[QualStep::Udir(tu)]), old);
        assert_eq!(refs.intern_qual_steps(&[QualStep::Udir(d)]), path);
        assert_eq!(refs.intern_udir_path(&[tu, d]), udir);
        assert_eq!(refs.udir_path(&udir.unwrap()), [tu, d]);
    }

    #[test]
    fn udir_candidates_follow_rollback_compaction_and_validate() {
        use crate::written_refs::{TokenLessCause, TokenLessRole, TokenLessSelection};
        let mut ast = new_ast();
        let tu = ast.tu;
        let refs = &mut ast.written_refs;
        let oper = WrittenRef { role: RefRole::Operator, ..entry(RefQualifier::NONE) };
        // Nothing is recorded while the table is off.
        let rs = refs.intern_routes(&[], &[], ROUTES_COMPLETE);
        refs.set_on(true);
        let w = refs.push(oper).unwrap();
        refs.set_on(false);
        refs.set_udir_candidates(w, rs);
        assert_eq!(refs.udir_candidates(w), None);
        refs.set_on(true);
        let rs = refs.intern_routes(&[], &[], ROUTES_COMPLETE);
        refs.set_udir_candidates(w, rs);
        let row = |loc, spec| TokenLessSelection {
            cause: TokenLessCause::Decl(tu),
            loc: Loc::from_raw(loc),
            holder: Some(tu),
            spec,
            entity: None,
            found: None,
            udir: None,
            adl: None,
            routes: None,
            index: 0,
            role: TokenLessRole::RangeNe,
            how: RefLookup::Builtin,
            flags: 0,
        };
        let tl_dead = refs.push_token_less(row(1, Some(tu))).unwrap();
        let tl_live = refs.push_token_less(row(2, None)).unwrap();
        refs.set_token_less_udir_candidates(tl_dead, rs);
        refs.set_token_less_udir_candidates(tl_live, rs);
        // A rollback drops the sets of the rows it truncates.
        let mark = refs.mark(ast.decls.len());
        let refs = &mut ast.written_refs;
        let gone = refs.push(oper).unwrap();
        let tl_gone = refs.push_token_less(row(3, None)).unwrap();
        refs.set_udir_candidates(gone, rs);
        refs.set_token_less_udir_candidates(tl_gone, rs);
        refs.truncate(mark);
        assert_eq!(refs.udir_candidates(w), Some(rs));
        assert_eq!(refs.udir_candidates(gone), None);
        assert_eq!(refs.token_less_udir_candidates(tl_gone), None);
        refs.drop_token_less_matching(0, |s| s.is_some());

        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("round trip");
        assert_eq!(rd.remaining(), 0);
        // The live token-less row is compacted from index 1 to 0.
        let back = &back.written_refs;
        assert_eq!(back.udir_candidates(w), Some(rs));
        assert_eq!(back.token_less_udir_candidates(TokenLessId::from_index(0)), Some(rs));
        assert_eq!(back.token_less_udir_candidates(TokenLessId::from_index(1)), None);

        let refs = &ast.written_refs;
        let mut bad = refs.section();
        bad.udir_candidates.push((WrittenRefId::from_index(9), rs));
        assert!(WrittenRefs::from_section(bad, true).is_err());
        let mut bad = refs.section();
        bad.udir_candidates.push((w, rs));
        assert!(WrittenRefs::from_section(bad, true).is_err());
        let mut bad = refs.section();
        bad.token_less_udir_candidates.push((TokenLessId::from_index(5), rs));
        assert!(WrittenRefs::from_section(bad, true).is_err());
        let mut bad = refs.section();
        let wild = RouteSetId::from_index(999);
        bad.udir_candidates[0].1 = wild;
        assert!(WrittenRefs::from_section(bad, true).is_err());
        let _ = tl_live;
    }

    /// The places left unsearched are part of the interned set and go with
    /// the candidates; a union has those of both, and none when either's are
    /// not known (spec/ast.md §18.13.11, WP-6865).
    #[test]
    fn unsearched_places_are_interned_and_united() {
        let mut refs = WrittenRefs::default();
        let [tu, d1, d2] = [1, 2, 3].map(DeclId::new);
        let base = AdlSet::new(&[tu], &[], &[]);
        let unfound = refs.intern_adl(base.clone());
        let gap = refs.intern_found(&[], RefLookup::Adl, FOUND_INCOMPLETE_UNSEARCHED);
        let none = refs.intern_found(&[], RefLookup::Adl, 0);
        let whole = refs.intern_adl(base.clone().with_found(Some(none)));
        let mut place =
            |v: Vec<DeclId>| refs.intern_adl(base.clone().with_found(Some(gap)).with_unsearched(v));
        let (one, two, open) = (place(vec![d1]), place(vec![d2, d1]), place(Vec::new()));
        assert!(one != two && one != open && two != open);
        assert!(refs.adl_equal_but_candidates(Some(one), Some(two)));
        assert_eq!(refs.adl_without_candidates(one), unfound);
        for (a, b, want) in [
            (one, two, &[d1, d2][..]),
            (two, whole, &[d2, d1]),
            (whole, one, &[d1]),
            (one, open, &[]),
            (open, one, &[]),
        ] {
            let u = refs.union_adl_candidates(a, b);
            let set = refs.adl_set_of(u);
            assert_eq!(set.unsearched(), want);
            assert_eq!(refs.found_set(set.found().unwrap()).flags, FOUND_INCOMPLETE_UNSEARCHED);
        }
    }

    /// spec/ast.md §18.13.11, WP-5763: the ordinary candidates of rows and
    /// token-less selections follow rollback and compaction, the
    /// argument-dependent ones are part of the interned associated set, and
    /// a section that names what it does not hold is refused.
    #[test]
    fn candidates_follow_rollback_compaction_and_validate() {
        use crate::written_refs::{
            FOUND_INCOMPLETE_UNMAPPED, TokenLessCause, TokenLessRole, TokenLessSelection,
        };
        let mut ast = new_ast();
        let tu = ast.tu;
        let refs = &mut ast.written_refs;
        let oper = WrittenRef { role: RefRole::Operator, ..entry(RefQualifier::NONE) };
        let cand = [FoundDecl { decl: tu, found: tu }];
        refs.set_on(true);
        let w = refs.push(oper).unwrap();
        let plain = refs.push(oper).unwrap();
        let ord = refs.intern_found(&cand, RefLookup::Unqualified, 0);
        refs.set_on(false);
        refs.set_ordinary_candidates(w, ord);
        assert_eq!(refs.call_candidates(w), None, "nothing is recorded while off");
        refs.set_on(true);
        refs.set_ordinary_candidates(w, ord);

        // One associated set, three found sets: three ids, which agree but
        // for the candidates.
        let base = AdlSet::new(&[tu], &[], &[]);
        let some = refs.intern_found(&cand, RefLookup::Adl, 0);
        let none = refs.intern_found(&[], RefLookup::Adl, 0);
        let lost = refs.intern_found(&[], RefLookup::Adl, FOUND_INCOMPLETE_UNMAPPED);
        let ids = [Some(some), Some(none), Some(lost), None]
            .map(|f| refs.intern_adl(base.clone().with_found(f)));
        for (i, a) in ids.iter().enumerate() {
            for b in &ids[i + 1..] {
                assert_ne!(a, b);
                assert!(refs.adl_equal_but_candidates(Some(*a), Some(*b)));
            }
        }
        let other = refs.intern_adl(AdlSet::new(&[], &[], &[]).with_found(Some(some)));
        assert!(!refs.adl_equal_but_candidates(Some(ids[0]), Some(other)));
        assert_eq!(refs.adl_without_candidates(ids[0]), ids[3]);
        // The union keeps every candidate and every cause.
        assert_eq!(refs.union_adl_candidates(ids[1], ids[0]), ids[0]);
        let both = refs.union_adl_candidates(ids[0], ids[2]);
        let both = refs.found_set(refs.adl_set_of(both).found().unwrap());
        assert_eq!((both.decls, both.flags), (&cand[..], FOUND_INCOMPLETE_UNMAPPED));

        // An associated set without a found set answers nothing, and
        // neither does a row without any record.
        refs.set_adl(w, base.clone());
        assert_eq!(refs.call_candidates(w), None);
        assert_eq!(refs.call_candidates(plain), None);
        refs.set_adl(w, base.with_found(Some(lost)));
        let c = refs.call_candidates(w).unwrap();
        assert_eq!(c.iter().collect::<Vec<_>>(), cand);
        assert_eq!(c.incomplete(), FOUND_INCOMPLETE_UNMAPPED);
        assert_eq!(refs.incomplete_candidate_rows(), [1, 0, 0, 0, 0]);

        let row = |loc, spec| TokenLessSelection {
            cause: TokenLessCause::Decl(tu),
            loc: Loc::from_raw(loc),
            holder: Some(tu),
            spec,
            entity: None,
            found: None,
            udir: None,
            adl: None,
            routes: None,
            index: 0,
            role: TokenLessRole::RangeNe,
            how: RefLookup::Builtin,
            flags: 0,
        };
        let tl_dead = refs.push_token_less(row(1, Some(tu))).unwrap();
        let tl_live = refs.push_token_less(row(2, None)).unwrap();
        refs.set_token_less_ordinary_candidates(tl_dead, ord);
        refs.set_token_less_ordinary_candidates(tl_live, ord);
        // A rollback drops the sets of the rows it truncates.
        let mark = refs.mark(ast.decls.len());
        let refs = &mut ast.written_refs;
        let gone = refs.push(oper).unwrap();
        let tl_gone = refs.push_token_less(row(3, None)).unwrap();
        refs.set_ordinary_candidates(gone, ord);
        refs.set_token_less_ordinary_candidates(tl_gone, ord);
        refs.truncate(mark);
        assert_eq!(refs.ordinary_candidates(w), Some(ord));
        assert_eq!(refs.ordinary_candidates(gone), None);
        assert_eq!(refs.token_less_ordinary_candidates(tl_gone), None);
        refs.drop_token_less_matching(0, |s| s.is_some());

        let bytes = put(&ast);
        let mut back = new_ast();
        let mut rd = Reader::new(&bytes);
        back.get_written_refs(&mut rd, (true, false), 0).expect("round trip");
        assert_eq!(rd.remaining(), 0);
        let (refs, back) = (&ast.written_refs, &back.written_refs);
        assert_eq!(back.call_candidates(w), refs.call_candidates(w));
        // The live token-less row is compacted from index 1 to 0.
        assert_eq!(back.token_less_ordinary_candidates(TokenLessId::from_index(0)), Some(ord));
        assert_eq!(back.token_less_ordinary_candidates(TokenLessId::from_index(1)), None);

        let refused = |edit: &dyn Fn(&mut WrittenRefsSection)| {
            let mut bad = refs.section();
            edit(&mut bad);
            WrittenRefs::from_section(bad, true).is_err()
        };
        assert!(!refused(&|_| {}));
        let wild = FoundSetId::from_index(999);
        assert!(refused(&|s| s.candidate_rows.push((WrittenRefId::from_index(9), ord))));
        assert!(refused(&|s| s.candidate_rows.push((w, ord))));
        assert!(refused(&|s| s.candidate_rows[0].1 = wild));
        assert!(refused(&|s| s.candidate_token_less.push((TokenLessId::from_index(5), ord))));
        assert!(refused(&|s| s.candidate_token_less[0].1 = wild));
        assert!(refused(&|s| s.adl_sets.push(AdlSet::new(&[], &[], &[]).with_found(Some(wild)))));
        assert!(refused(&|s| {
            let set = AdlSet::new(&[], &[], &[]).with_found(Some(some));
            s.adl_sets.push(set.with_unsearched(vec![tu]));
        }));
    }
}
