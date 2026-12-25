//! As-written certification for dependent unqualified calls and dependent
//! operator expressions (`spec/ast.md` §4.3.1, WP-5250).
//!
//! For a dependent unqualified call `f(t)`, dependent template-id call
//! `f<T>(t)`, or dependent operator expression `a + b`, overload resolution is
//! fixed by:
//! - unqualified lookup in the template definition context
//!   (`[temp.res.general]/1`, `[temp.dep.candidate]/1`),
//! - argument-dependent lookup per instantiation from the associated entities
//!   of the argument types (`[temp.dep.candidate]/1`, `[basic.lookup.argdep]`),
//! - and for C++20 rewritten comparisons, the `[over.match.oper]/4` search for
//!   a corresponding `operator!=`.
//!
//! [`dependent_site_admissible`] certifies whether a pattern site and its
//! selection group (WP-5165) can stay as written under a [`RequalSession`].

use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::expr::ExprKind;
use kiln_ast::lookup::{LookupKind, NsLookupEntry, NsLookupResult};
use kiln_ast::names::{DeclName, OverloadedOperator as OO};
use kiln_ast::ns_lookup::{NamespaceLookupAt, NsRef, PositionedLookup};
use kiln_ast::templates::SpecKind;
use kiln_ast::written_refs::{
    AdlSet, AdlSetId, CoverageGap, FOUND_DEPENDENT_BASE, FOUND_UNRESOLVED_USING, FoundSet,
    OperSearch, PatternNode, QualLink, REF_DEPENDENT, REF_DEPENDENT_CALL, REF_INEXACT, REF_MEMBER,
    REF_WOULD_BE_DEPENDENT, RefLookup, RefRole, RegionPart, Route, RouteKind, RouteState,
    SEARCH_ADL, SEARCH_UNQUALIFIED, SPEC_BUILTIN, SUBST_DEPENDENT, SelectionCoverage,
    SelectionCoverageIndex, SpecRefId, SubstKeyId, SubstRef, WrittenRefId, WrittenRefs,
};
use kiln_ast::{Ast, DeclId, ExprId};
use kiln_lex::TokKind;
use kiln_source::{Loc, Span};

use super::operator::{
    canonical_fn_key, entries_fn_keys, outermost_record_decl, projected_namespace_of_fn,
    top_namespace_member,
};
use super::scopes::scope_set;
use super::template_id::{
    TemplateIdObserver, TemplateIdParseRefusal, template_id_parse_admissible,
};
use super::{
    FoundKey, RequalReason, RequalSession, check_source_site, found_key,
    has_redirected_namespace_opening, lex_written_name, lookup_refusal,
};

const CHAIN_BOUND: usize = 256;

/// Identifies a recorded resolution row of a dependent pattern site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DependentRow {
    /// A per-specialization resolution row (`SpecRef`).
    Spec(SpecRefId),
    /// A substitution-keyed resolution row (`SubstRef`) at `index` in `key`.
    Subst {
        /// The substitution key holding the row.
        key: SubstKeyId,
        /// Zero-based index of the row inside `key`.
        index: u32,
    },
}

/// Scope of the argument-dependent guarantee certified by an `Ok` answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AdlScope {
    /// Argument-dependent lookup either does not run (`None` reach) or uses a
    /// fixed associated set (`Fixed` reach), so the guarantee covers all
    /// instantiations.
    AllInstantiations,
    /// Argument-dependent lookup depends on template arguments, so the
    /// argument-dependent guarantee covers the recorded rows of this unit.
    RecordedRows,
}

/// A definition-set candidate lost at one selection-group member after the edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LostDefinition {
    /// The group member whose definition lookup lost the candidate.
    pub member: WrittenRefId,
    /// The searched declaration name.
    pub name: DeclName,
    /// First declaration of the lost function or function template.
    pub decl: DeclId,
    /// The declaration lookup originally found (preserving `UsingShadow`).
    pub found: DeclId,
}

/// An argument-dependent candidate no longer found after the edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LostAdl {
    /// The recorded row that lost the candidate, or `None` for fixed-reach
    /// checks without a row.
    pub row: Option<DependentRow>,
    /// The searched declaration name.
    pub name: DeclName,
    /// First declaration of the lost function or function template.
    pub decl: DeclId,
}

/// Candidates lost while the dependent site remains admissible as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependentLost {
    /// Definition-set candidates lost by a group member, sorted and
    /// deduplicated.
    pub definition: Vec<LostDefinition>,
    /// Argument-dependent candidates lost, sorted and deduplicated.
    pub adl: Vec<LostAdl>,
    /// Whether the argument-dependent guarantee holds for all instantiations
    /// or only for the recorded rows.
    pub adl_scope: AdlScope,
}

impl DependentLost {
    /// True when neither definition lookup nor argument-dependent lookup lost
    /// any candidate.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.definition.is_empty() && self.adl.is_empty()
    }
}

/// Why [`dependent_site_admissible`] lacks complete evidence to certify or
/// return a typed semantic refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoEvidenceReason {
    /// The entry is not a dependent unqualified call or per-instantiation
    /// dependent operator site.
    NotASite,
    /// C++20 modules are active in this translation unit.
    ModulesActive,
    /// A member lies in a macro expansion the source-site check cannot answer.
    MacroSite,
    /// Selection group or selection coverage is incomplete (including keys off,
    /// unit errors, uncovered forms, and open groups).
    Coverage(CoverageGap),
    /// A recorded non-built-in row does not have complete lookup routes.
    RoutesIncomplete,
    /// A member lies inside a `requires`-expression outside a `Constraint` part
    /// and outside a concept definition.
    UnrecordedRequirement,
    /// Projected lookup could not answer at a member or session validation
    /// failed.
    Lookup(RequalReason),
    /// Replaying original-view lookup or argument-dependent lookup disagreed
    /// with the recorded table.
    RecordMismatch,
    /// An associated namespace or class could not be projected cleanly.
    AssociatedSet,
    /// The session reorders declarations and an argument-dependent candidate is
    /// moved or does not end before the edit front.
    SourceOrder,
    /// A recorded failed resolution lost a candidate, which could turn the
    /// failure into a success.
    FailedResolutionNarrowed,
}

/// Closed refusal for [`dependent_site_admissible`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DependentSiteRefusal {
    /// Definition lookup gained a candidate outside the original definition set
    /// (not an unmoved member of an existing destination namespace).
    Gained {
        /// The group member where the gain occurs.
        member: WrittenRefId,
        /// The searched name.
        name: DeclName,
        /// First declaration of the gained function or function template.
        decl: DeclId,
        /// The declaration lookup found (preserving `UsingShadow`).
        found: DeclId,
    },
    /// Definition lookup gained an unmoved candidate from a destination
    /// namespace of the session that already exists in the original unit.
    GainedExisting {
        /// The group member where the gain occurs.
        member: WrittenRefId,
        /// The searched name.
        name: DeclName,
        /// First declaration of the gained function or function template.
        decl: DeclId,
        /// The declaration lookup found (preserving `UsingShadow`).
        found: DeclId,
    },
    /// Definition lookup found a non-function, block-scope or class-scope
    /// declaration, ambiguity, or new namespace (`decl` is `None` for
    /// ambiguity or a new namespace).
    ShapeChanged {
        /// The group member where the shape changed.
        member: WrittenRefId,
        /// The searched name.
        name: DeclName,
        /// First declaration of the offending declaration, when one exists.
        decl: Option<DeclId>,
    },
    /// A recorded row's selected non-member function is no longer found by an
    /// admissible route.
    SelectedLost {
        /// The row whose selection was lost.
        row: DependentRow,
        /// Canonical key of the lost selected function or function template.
        selected: DeclId,
    },
    /// Argument-dependent lookup gained a function not present in the original
    /// view.
    AdlGained {
        /// The recorded row, or `None` for a fixed-reach check without a row.
        row: Option<DependentRow>,
        /// The searched name.
        name: DeclName,
        /// Canonical key of the gained function or function template.
        decl: DeclId,
    },
    /// A C++20 rewritten comparison `operator==` candidate changed its
    /// `[over.match.oper]/4` corresponding `operator!=` suppression status.
    RewriteTargetChanged {
        /// The row containing the `operator==` candidate.
        row: DependentRow,
        /// Canonical key of the `operator==` candidate.
        eq: DeclId,
    },
    /// Template-id parse recognition failed under `observer`.
    TemplateIdBasis(TemplateIdParseRefusal),
    /// Complete evidence is unavailable.
    NoEvidence(NoEvidenceReason),
    /// The unit was parsed with its namespace layout declined
    /// (`FrontEndOptions::ns_layout` off, WP-5457;
    /// `ast.written_refs.ns_layout_declined()`): nothing is certified or
    /// refused on its evidence. Says nothing about the source.
    LayoutNotRecorded,
}

type ProjectedAdlCache = HashMap<AdlSetId, Result<Vec<NsRef>, NoEvidenceReason>>;
type AdlPairCache = HashMap<(AdlSetId, DeclName), Result<AdlPair, NoEvidenceReason>>;
type NeStabilityCache = HashMap<(DeclId, DeclId, NsRef), Result<bool, NoEvidenceReason>>;

/// Per-session memoized state for [`dependent_site_admissible`] and
/// [`super::dependent_site_respell_admissible`], built lazily on first use to
/// avoid per-site scans of the translation unit.
#[derive(Default)]
pub(super) struct DependentSiteState {
    selcov: OnceCell<SelectionCoverageIndex>,
    rows_by_entry: OnceCell<RowsByEntry>,
    requires_expr_spans: OnceCell<Vec<Span>>,
    call_by_entry: OnceCell<HashMap<WrittenRefId, Option<ExprId>>>,
    projected_adl: RefCell<ProjectedAdlCache>,
    adl_pair: RefCell<AdlPairCache>,
    ne_stability: RefCell<NeStabilityCache>,
    existing_destinations: OnceCell<Result<HashSet<DeclId>, RequalReason>>,
    keeps_source_order: OnceCell<bool>,
}

#[derive(Default)]
struct RowsByEntry {
    specs: HashMap<WrittenRefId, Vec<SpecRefId>>,
    substs: HashMap<WrittenRefId, Vec<(SubstKeyId, u32)>>,
}

impl RowsByEntry {
    fn build(refs: &WrittenRefs) -> Self {
        let mut specs: HashMap<WrittenRefId, Vec<SpecRefId>> = HashMap::new();
        for (id, row) in refs.specs() {
            specs.entry(row.entry).or_default().push(id);
        }
        let mut substs: HashMap<WrittenRefId, Vec<(SubstKeyId, u32)>> = HashMap::new();
        for (key_id, _) in refs.subst_keys() {
            for (idx, row) in refs.subst_rows(key_id).iter().enumerate() {
                if let Ok(index) = u32::try_from(idx) {
                    substs.entry(row.entry).or_default().push((key_id, index));
                }
            }
        }
        Self { specs, substs }
    }
}

#[derive(Clone)]
pub(super) struct AdlPair {
    pub(super) before_entries: Vec<NsLookupEntry>,
    pub(super) before_fns: Vec<DeclId>,
    pub(super) after_fns: Vec<DeclId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SiteKind {
    NamedCall,
    Operator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SearchedName {
    pub(super) name: DeclName,
    pub(super) search_unqual: bool,
    pub(super) search_adl: bool,
    pub(super) is_eq_rewrite_target: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SiteAdlReach {
    None,
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "constructed once WP-5249 ADL reach records are wired")
    )]
    Fixed(AdlSetId),
    Dependent,
}

pub(super) struct RowData<'a> {
    pub(super) id: DependentRow,
    pub(super) entry: WrittenRefId,
    pub(super) entity: Option<DeclId>,
    pub(super) adl: Option<AdlSetId>,
    pub(super) routes: &'a [Route],
    pub(super) route_state: RouteState,
    pub(super) flags: u8,
    pub(super) how: RefLookup,
    pub(super) spec_search: Option<&'a OperSearch>,
}

pub(super) fn dep_state<'a>(session: &'a RequalSession<'_, '_>) -> &'a DependentSiteState {
    session.dependent_site.get_or_init(Box::default)
}

impl DependentSiteState {
    pub(super) fn selcov_index(
        &self,
        ast: &Ast,
        sm: &kiln_source::SourceManager,
    ) -> &SelectionCoverageIndex {
        self.selcov.get_or_init(|| ast.written_refs.selection_coverage_index(ast, sm))
    }

    fn rows_index(&self, refs: &WrittenRefs) -> &RowsByEntry {
        self.rows_by_entry.get_or_init(|| RowsByEntry::build(refs))
    }

    pub(super) fn call_by_entry(&self, ast: &Ast) -> &HashMap<WrittenRefId, Option<ExprId>> {
        self.call_by_entry.get_or_init(|| {
            let mut map: HashMap<WrittenRefId, Option<ExprId>> = HashMap::new();
            for i in 1..=ast.exprs.len() {
                let call = ExprId::new(u32::try_from(i).unwrap_or(u32::MAX));
                if ast.exprs.get(call).kind() != ExprKind::CallExpr {
                    continue;
                }
                let mut callee = ast.exprs.callee(call);
                for _ in 0..16 {
                    match ast.exprs.get(callee).kind() {
                        ExprKind::ImplicitCastExpr
                        | ExprKind::ConstantExpr
                        | ExprKind::ParenExpr => {
                            callee = ast.exprs.operand(callee);
                        }
                        _ => break,
                    }
                }
                if let Some(entry) = ast.written_refs.pattern_entry(PatternNode::Expr(callee)) {
                    map.entry(entry)
                        .and_modify(|slot| {
                            if *slot != Some(call) {
                                *slot = None;
                            }
                        })
                        .or_insert(Some(call));
                }
            }
            map
        })
    }

    fn requires_expr_spans(&self, ast: &Ast) -> &[Span] {
        self.requires_expr_spans.get_or_init(|| {
            let mut spans = Vec::new();
            for i in 1..=ast.exprs.len() {
                let x = ExprId::new(u32::try_from(i).unwrap_or(u32::MAX));
                if ast.exprs.get(x).kind() == ExprKind::RequiresExpr {
                    let lo = ast.exprs.get(x).loc();
                    let hi = ast.end_loc(x);
                    if lo.is_valid() && hi.is_valid() {
                        spans.push(Span::new(lo, hi));
                    }
                }
            }
            spans
        })
    }

    fn keeps_source_order(&self, session: &RequalSession<'_, '_>) -> bool {
        *self.keeps_source_order.get_or_init(|| {
            session.opening_split
                || (session.cf.add.is_empty()
                    && session.cf.remove.is_empty()
                    && session.cf.rehome_ns.is_empty())
        })
    }

    pub(super) fn existing_destinations(
        &self,
        session: &RequalSession<'_, '_>,
        edited_lookup: &NamespaceLookupAt<'_, '_>,
    ) -> Result<&HashSet<DeclId>, RequalReason> {
        let res = self.existing_destinations.get_or_init(|| {
            let ast = session.ast;
            let mut dests = HashSet::new();
            if session.opening_split {
                dests.extend(edited_lookup.split_reopened_namespaces().map(|ns| ast.first(ns)));
                return Ok(dests);
            }
            for merge in edited_lookup.rename_merges() {
                if let NsRef::Real(ns) = merge.namespace
                    && ns != ast.tu
                    && merge.openings.contains(&NsRef::Real(ns))
                {
                    dests.insert(ast.first(ns));
                }
            }
            for &(target, _) in session.cf.add {
                if let NsRef::Real(ns) = edited_lookup.namespace(target).map_err(lookup_refusal)?
                    && ns != ast.tu
                {
                    dests.insert(ast.first(ns));
                }
            }
            for &(_, target) in session.cf.rehome_ns {
                if let NsRef::Real(ns) = edited_lookup.namespace(target).map_err(lookup_refusal)?
                    && ns != ast.tu
                {
                    dests.insert(ast.first(ns));
                }
            }
            Ok(dests)
        });
        res.as_ref().map_err(|&e| e)
    }
}

/// Checks whether dependent unqualified call or dependent operator pattern site
/// `site` (and its selection group, WP-5165) can stay as written under
/// `session` in `observer`'s language mode (`spec/ast.md` §4.3.1, WP-5250).
///
/// # Errors
/// Returns a closed [`DependentSiteRefusal`] in deterministic precedence order
/// whenever evidence is incomplete or post-edit lookup changes definition
/// shape, gains candidates, loses a recorded selection, alters C++20 rewritten
/// comparison suppression, or fails template-id parse recognition.
pub fn dependent_site_admissible(
    session: &RequalSession<'_, '_>,
    site: WrittenRefId,
    observer: TemplateIdObserver,
) -> Result<DependentLost, DependentSiteRefusal> {
    if session.ast.written_refs.ns_layout_declined() {
        return Err(DependentSiteRefusal::LayoutNotRecorded);
    }
    dependent_site_admissible_with_reach_override(session, site, observer, None)
}

#[allow(
    clippy::too_many_lines,
    reason = "single deterministic certification pipeline preserving refusal precedence"
)]
fn dependent_site_admissible_with_reach_override(
    session: &RequalSession<'_, '_>,
    site: WrittenRefId,
    observer: TemplateIdObserver,
    reach_override: Option<SiteAdlReach>,
) -> Result<DependentLost, DependentSiteRefusal> {
    use DependentSiteRefusal as R;
    use NoEvidenceReason as N;

    let ast = session.ast;
    let refs = &ast.written_refs;

    // Step 1: Classify site.
    let kind = classify_site(ast, site).ok_or(R::NoEvidence(N::NotASite))?;

    // Step 2: Evidence gates (before any lookup).
    if ast.modules.active {
        return Err(R::NoEvidence(N::ModulesActive));
    }
    if !refs.subst_keys_on() {
        return Err(R::NoEvidence(N::Coverage(CoverageGap::KeysOff)));
    }
    let ix = dep_state(session).selcov_index(ast, session.sm);
    let group =
        refs.selection_group(ast, ix, site).map_err(|gap| R::NoEvidence(N::Coverage(gap)))?;

    let mut members: Vec<WrittenRefId> =
        std::iter::once(site).chain(group.twins.iter().copied()).collect();
    members.sort_unstable_by_key(|&m| (refs.get(m).range.lo, m));
    members.dedup();

    for &m in &members {
        if classify_site(ast, m) != Some(kind) {
            return Err(R::NoEvidence(N::NotASite));
        }
        check_member_macro_site(session, m)?;
        check_requirement_position(session, ix, m)?;
        match refs.selection_coverage(ast, ix, m) {
            SelectionCoverage::Complete => {}
            SelectionCoverage::Incomplete(gap) => return Err(R::NoEvidence(N::Coverage(gap))),
        }
    }

    let rows = collect_group_rows(session, &members);
    for row in &rows {
        if row.flags & SPEC_BUILTIN == 0 && row.route_state != RouteState::Complete {
            return Err(R::NoEvidence(N::RoutesIncomplete));
        }
    }

    // Step 3: Searched names (in search order).
    let searched = collect_searched_names(session, kind, &members)?;

    let original_lookup = session.original_lookup().map_err(|r| R::NoEvidence(N::Lookup(r)))?;
    let edited_lookup = session.edited_lookup().map_err(|r| R::NoEvidence(N::Lookup(r)))?;
    edited_lookup
        .check_added_conflicts()
        .map_err(|e| R::NoEvidence(N::Lookup(lookup_refusal(e))))?;
    let existing_dests = dep_state(session)
        .existing_destinations(session, edited_lookup)
        .map_err(|r| R::NoEvidence(N::Lookup(r)))?;

    // Step 4: Definition-set clauses per member in source order, per name in
    // search order.
    let mut def_before_map: HashMap<(WrittenRefId, DeclName), Vec<(DeclId, DeclId)>> =
        HashMap::new();
    let mut def_after_map: HashMap<(WrittenRefId, DeclName), Vec<(DeclId, DeclId)>> =
        HashMap::new();
    let mut def_after_all_scopes: HashMap<(WrittenRefId, DeclName), Vec<DeclId>> = HashMap::new();
    let mut lost_definition: Vec<LostDefinition> = Vec::new();

    for &m in &members {
        let row = refs.get(m);
        let start = row.range.lo;
        let leader = match kind {
            SiteKind::NamedCall => searched.first().and_then(|s| s.name.as_ident()),
            SiteKind::Operator => None,
        };
        let leaders = [leader];
        let scopes = scope_set(session, row, None, start, false, &leaders)
            .map_err(|r| R::NoEvidence(N::Lookup(r)))?;
        let edit_at = edited_lookup
            .edit_site(start, scopes.first)
            .map_err(|e| R::NoEvidence(N::Lookup(lookup_refusal(e))))?;
        if has_redirected_namespace_opening(session, edit_at)
            .map_err(|r| R::NoEvidence(N::Lookup(r)))?
            || (edit_at != start
                && has_redirected_namespace_opening(session, start)
                    .map_err(|r| R::NoEvidence(N::Lookup(r)))?)
        {
            return Err(R::NoEvidence(N::Lookup(RequalReason::NoEvidence)));
        }

        for &sn in &searched {
            if !sn.search_unqual {
                continue;
            }
            let recorded_def = recorded_def_keys(ast, original_lookup, kind, m, sn.name)
                .ok_or(R::NoEvidence(N::RecordMismatch))?;

            let mut after_union: Vec<(DeclId, DeclId)> = Vec::new();
            let mut after_common_fns: Option<Vec<DeclId>> = None;

            for enclosing in scopes.iter() {
                let before_pos = run_def_lookup(original_lookup, kind, start, enclosing, sn.name)
                    .map_err(|e| R::NoEvidence(N::Lookup(lookup_refusal(e))))?
                    .ok_or(R::NoEvidence(N::RecordMismatch))?;
                let replayed_def = replay_def_keys(ast, original_lookup, &before_pos)
                    .ok_or(R::NoEvidence(N::RecordMismatch))?;
                if replayed_def != recorded_def {
                    return Err(R::NoEvidence(N::RecordMismatch));
                }

                let after_pos = run_def_lookup(edited_lookup, kind, start, enclosing, sn.name)
                    .map_err(|e| R::NoEvidence(N::Lookup(lookup_refusal(e))))?
                    .ok_or(R::NoEvidence(N::Lookup(RequalReason::NoEvidence)))?;
                let after_def = check_edited_def_shape(ast, edited_lookup, m, sn.name, &after_pos)?;

                // Check gains: GainedExisting before Gained, deterministic key order.
                let gained: Vec<(DeclId, DeclId)> =
                    after_def.iter().copied().filter(|k| !recorded_def.contains(k)).collect();
                if !gained.is_empty() {
                    if let Some(&(decl, found)) = gained.iter().find(|&&(_, found)| {
                        is_existing_destination_gain(session, edited_lookup, existing_dests, found)
                    }) {
                        return Err(R::GainedExisting { member: m, name: sn.name, decl, found });
                    }
                    let (decl, found) = gained[0];
                    return Err(R::Gained { member: m, name: sn.name, decl, found });
                }

                for &(decl, found) in &recorded_def {
                    if !after_def.contains(&(decl, found)) {
                        lost_definition.push(LostDefinition {
                            member: m,
                            name: sn.name,
                            decl,
                            found,
                        });
                    }
                }

                let mut scope_fns: Vec<DeclId> = after_def.iter().map(|&(d, _)| d).collect();
                scope_fns.sort_unstable();
                scope_fns.dedup();
                after_common_fns = Some(match after_common_fns {
                    None => scope_fns,
                    Some(prev) => prev.into_iter().filter(|d| scope_fns.contains(d)).collect(),
                });
                after_union.extend(after_def);
            }

            after_union.sort_unstable();
            after_union.dedup();
            def_before_map.insert((m, sn.name), recorded_def);
            def_after_map.insert((m, sn.name), after_union);
            def_after_all_scopes.insert((m, sn.name), after_common_fns.unwrap_or_default());
        }
    }

    // Step 5: Template-id parse basis (WP-5243).
    for &m in &members {
        if refs.template_id_recognition(m).is_some() {
            template_id_parse_admissible(session, m, observer).map_err(R::TemplateIdBasis)?;
        }
    }

    // Step 6: ADL reach (`None` | `Fixed(set)` | `Dependent`).
    let reach = reach_override.unwrap_or_else(|| site_adl_reach(refs, kind, &searched, members[0]));
    let adl_scope = match reach {
        SiteAdlReach::None | SiteAdlReach::Fixed(_) => AdlScope::AllInstantiations,
        SiteAdlReach::Dependent => AdlScope::RecordedRows,
    };

    let mut lost_adl: Vec<LostAdl> = Vec::new();
    let any_enclosing = refs.get(members[0]).enclosing.unwrap_or(ast.tu);

    if let SiteAdlReach::Fixed(fixed_set) = reach {
        for &sn in &searched {
            if !sn.search_adl {
                continue;
            }
            let pair = get_or_compute_adl_pair(
                session,
                original_lookup,
                edited_lookup,
                any_enclosing,
                fixed_set,
                sn.name,
            )?;
            if let Some(&decl) = pair.after_fns.iter().find(|d| !pair.before_fns.contains(d)) {
                return Err(R::AdlGained { row: None, name: sn.name, decl });
            }
            for &decl in &pair.before_fns {
                if !pair.after_fns.contains(&decl) {
                    lost_adl.push(LostAdl { row: None, name: sn.name, decl });
                }
            }
        }
    }

    // Step 7: Row clauses in table order (SpecRef rows before SubstRef rows).
    for row in &rows {
        let is_builtin = row.flags & SPEC_BUILTIN != 0;
        let is_failure = !is_builtin && row.entity.is_none();

        let mut row_adl: HashMap<DeclName, AdlPair> = HashMap::new();
        if reach != SiteAdlReach::None {
            for &sn in &searched {
                if !sn.search_adl {
                    continue;
                }
                let pair = match row.adl {
                    Some(adl_id) => get_or_compute_adl_pair(
                        session,
                        original_lookup,
                        edited_lookup,
                        any_enclosing,
                        adl_id,
                        sn.name,
                    )?,
                    None => AdlPair {
                        before_entries: Vec::new(),
                        before_fns: Vec::new(),
                        after_fns: Vec::new(),
                    },
                };
                row_adl.insert(sn.name, pair);
            }

            verify_row_adl_replay(ast, refs, row, kind, &searched, &def_before_map, &row_adl)?;
        } else if !is_builtin {
            verify_row_ordinary_replay(ast, row, kind, &searched, &def_before_map)?;
        }

        // Selection kept (for non-failure, non-builtin rows).
        if !is_failure && !is_builtin {
            let entity = row.entity.ok_or(R::NoEvidence(N::RecordMismatch))?;
            check_selection_kept(
                ast,
                row,
                entity,
                kind,
                &searched,
                &members,
                reach,
                &def_after_all_scopes,
                &row_adl,
            )?;
        }

        // ADL gain check (for every row, including failure and built-in rows).
        if reach != SiteAdlReach::None {
            for &sn in &searched {
                if !sn.search_adl {
                    continue;
                }
                let pair = &row_adl[&sn.name];
                if let Some(&decl) = pair.after_fns.iter().find(|d| !pair.before_fns.contains(d)) {
                    return Err(R::AdlGained { row: Some(row.id), name: sn.name, decl });
                }
            }
        }

        // C++20 rewritten comparison suppression stability ([over.match.oper]/4).
        for &sn in &searched {
            if !sn.is_eq_rewrite_target {
                continue;
            }
            let eq_cands = collect_eq_candidates(
                &members,
                sn.name,
                &def_before_map,
                &def_after_map,
                row_adl.get(&sn.name),
            );
            for eq_decl in eq_cands {
                let stable = check_eq_rewrite_stability(
                    session,
                    original_lookup,
                    edited_lookup,
                    any_enclosing,
                    eq_decl,
                )?;
                if !stable {
                    return Err(R::RewriteTargetChanged { row: row.id, eq: eq_decl });
                }
            }
        }

        // Failure row equality: any loss on a failed resolution refuses.
        if is_failure {
            for &m in &members {
                for &sn in &searched {
                    if sn.search_unqual
                        && def_after_map.get(&(m, sn.name)) != def_before_map.get(&(m, sn.name))
                    {
                        return Err(R::NoEvidence(N::FailedResolutionNarrowed));
                    }
                }
            }
            if reach != SiteAdlReach::None {
                for &sn in &searched {
                    if !sn.search_adl {
                        continue;
                    }
                    let pair = &row_adl[&sn.name];
                    if pair.after_fns != pair.before_fns {
                        return Err(R::NoEvidence(N::FailedResolutionNarrowed));
                    }
                }
            }
            continue;
        }

        if reach != SiteAdlReach::None {
            for &sn in &searched {
                if !sn.search_adl {
                    continue;
                }
                let pair = &row_adl[&sn.name];
                for &decl in &pair.before_fns {
                    if !pair.after_fns.contains(&decl) {
                        lost_adl.push(LostAdl { row: Some(row.id), name: sn.name, decl });
                    }
                }
            }
        }
    }

    lost_definition.sort_unstable();
    lost_definition.dedup();
    lost_adl.sort_unstable();
    lost_adl.dedup();

    Ok(DependentLost { definition: lost_definition, adl: lost_adl, adl_scope })
}

fn classify_site(ast: &Ast, site: WrittenRefId) -> Option<SiteKind> {
    let refs = &ast.written_refs;
    if site.index() >= refs.len() {
        return None;
    }
    let row = refs.get(site);
    if row.flags & REF_DEPENDENT == 0
        || row.flags & (REF_MEMBER | REF_INEXACT) != 0
        || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0
    {
        return None;
    }
    match row.role {
        RefRole::Expr => {
            if row.extra_flags & REF_DEPENDENT_CALL == 0 || row.qualifier.link() != QualLink::None {
                return None;
            }
            let def = refs.found_at_definition(site)?;
            if !found_set_is_valid_def(ast, def) {
                return None;
            }
            Some(SiteKind::NamedCall)
        }
        RefRole::Operator => {
            if row.qualifier.link() != QualLink::None {
                return None;
            }
            let search = refs.search(site)?;
            if !search.per_instantiation() {
                return None;
            }
            if let Some(def) = refs.found_at_definition(site)
                && !found_set_is_valid_def(ast, def)
            {
                return None;
            }
            Some(SiteKind::Operator)
        }
        _ => None,
    }
}

pub(super) fn found_set_is_valid_def(ast: &Ast, set: FoundSet<'_>) -> bool {
    if set.flags & (FOUND_DEPENDENT_BASE | FOUND_UNRESOLVED_USING) != 0 {
        return false;
    }
    set.decls.iter().all(|e| is_ns_scope_function(ast, e.decl, e.found))
}

pub(super) fn is_ns_scope_function(ast: &Ast, decl: DeclId, found: DeclId) -> bool {
    let raw_target = ast.strip_shadow(found);
    let target = ast.strip_shadow(decl);
    let first = ast.first(target);
    if first != ast.first(raw_target) {
        return false;
    }
    let kind = ast.decls.get(first).kind();
    if !matches!(kind, DeclKind::Function | DeclKind::FunctionTemplate) {
        return false;
    }
    if ast.is_block_scope_extern(found) || ast.is_block_scope_extern(raw_target) {
        return false;
    }
    if declaring_namespace(ast, found).is_none() || declaring_namespace(ast, first).is_none() {
        return false;
    }
    // Reject block-scope or class-scope lexical declarations (except a
    // `UsingShadow` at namespace scope, whose lexical context is its
    // namespace).
    if ast.decls.get(found).kind() != DeclKind::UsingShadow
        && let Some(lex) = ast.decls.lexical_ctx(found)
        && !is_namespace_or_transparent(ast, lex)
    {
        return false;
    }
    true
}

fn is_namespace_or_transparent(ast: &Ast, mut ctx: DeclId) -> bool {
    for _ in 0..CHAIN_BOUND {
        match ast.decls.get(ctx).kind() {
            DeclKind::Namespace | DeclKind::TranslationUnit => return true,
            _ if ast.is_transparent(ctx) => {
                let Some(next) = ast.decls.get(ctx).ctx() else { return false };
                ctx = next;
            }
            _ => return false,
        }
    }
    false
}

fn declaring_namespace(ast: &Ast, raw: DeclId) -> Option<DeclId> {
    let mut ctx = ast.decls.get(raw).ctx();
    for _ in 0..CHAIN_BOUND {
        let c = ctx?;
        match ast.decls.get(c).kind() {
            DeclKind::Namespace | DeclKind::TranslationUnit => return Some(ast.first(c)),
            _ if ast.is_transparent(c) => ctx = ast.decls.get(c).ctx(),
            _ => return None,
        }
    }
    None
}

pub(super) fn check_member_macro_site(
    session: &RequalSession<'_, '_>,
    member: WrittenRefId,
) -> Result<(), DependentSiteRefusal> {
    use DependentSiteRefusal as R;
    use NoEvidenceReason as N;

    let row = session.ast.written_refs.get(member);
    if !row.range.lo.is_file() || !row.range.hi.is_file() {
        return Err(R::NoEvidence(N::MacroSite));
    }
    let Some((_, lo, _)) = session.sm.editable_file_range(row.range) else {
        return Err(R::NoEvidence(N::MacroSite));
    };
    let base = Loc::from_raw(row.range.lo.to_raw() - lo);
    check_source_site(session, row.range, base).map_err(|_| R::NoEvidence(N::MacroSite))
}

pub(super) fn check_requirement_position(
    session: &RequalSession<'_, '_>,
    ix: &SelectionCoverageIndex,
    member: WrittenRefId,
) -> Result<(), DependentSiteRefusal> {
    let ast = session.ast;
    let refs = &ast.written_refs;
    let row = refs.get(member);
    let mut in_requires_expr = false;
    let mut concept_holder = false;
    let mut saw_non_concept_scope = false;
    let mut cur = row.enclosing;
    for _ in 0..CHAIN_BOUND {
        let Some(c) = cur else { break };
        let k = ast.decls.get(c).kind();
        if k == DeclKind::RequiresExprBody {
            in_requires_expr = true;
        } else if k == DeclKind::Concept && !saw_non_concept_scope {
            concept_holder = true;
        } else if !matches!(
            k,
            DeclKind::Namespace
                | DeclKind::TranslationUnit
                | DeclKind::LinkageSpec
                | DeclKind::Export
        ) {
            saw_non_concept_scope = true;
        }
        cur = ast.decls.get(c).ctx();
    }
    if !in_requires_expr {
        let at = row.range.lo;
        in_requires_expr = dep_state(session).requires_expr_spans(ast).iter().any(|span| {
            (span.lo == at || is_before_in_tu(session.sm, span.lo, at))
                && (at == span.hi || is_before_in_tu(session.sm, at, span.hi))
        });
    }
    if !in_requires_expr {
        return Ok(());
    }
    let part = refs.pattern_part_of(ix, member);
    let allowed = concept_holder
        || part.is_some_and(|p| {
            p.span.part == RegionPart::Constraint
                || ast.decls.get(p.decl).kind() == DeclKind::Concept
        });
    if allowed {
        Ok(())
    } else {
        Err(DependentSiteRefusal::NoEvidence(NoEvidenceReason::UnrecordedRequirement))
    }
}

pub(super) fn collect_group_rows<'a>(
    session: &RequalSession<'a, '_>,
    members: &[WrittenRefId],
) -> Vec<RowData<'a>> {
    let refs = &session.ast.written_refs;
    let index = dep_state(session).rows_index(refs);

    let mut spec_ids: Vec<SpecRefId> = Vec::new();
    let mut subst_ids: Vec<(SubstKeyId, u32)> = Vec::new();
    for &m in members {
        if let Some(list) = index.specs.get(&m) {
            spec_ids.extend_from_slice(list);
        }
        if let Some(list) = index.substs.get(&m) {
            subst_ids.extend_from_slice(list);
        }
    }
    spec_ids.sort_unstable();
    spec_ids.dedup();
    subst_ids.sort_unstable();
    subst_ids.dedup();

    let mut rows = Vec::with_capacity(spec_ids.len() + subst_ids.len());
    for id in spec_ids {
        let r = refs.spec(id);
        rows.push(RowData {
            id: DependentRow::Spec(id),
            entry: r.entry,
            entity: r.entity,
            adl: r.adl,
            routes: refs.spec_routes(r),
            route_state: refs.spec_route_state(r),
            flags: r.flags,
            how: r.how,
            spec_search: refs.spec_search(id),
        });
    }
    for (key, idx) in subst_ids {
        let r: &SubstRef = &refs.subst_rows(key)[idx as usize];
        if r.flags & SUBST_DEPENDENT != 0 {
            continue;
        }
        rows.push(RowData {
            id: DependentRow::Subst { key, index: idx },
            entry: r.entry,
            entity: r.entity,
            adl: r.adl,
            routes: refs.subst_routes(r),
            route_state: refs.subst_route_state(r),
            flags: r.flags,
            how: r.how,
            spec_search: None,
        });
    }
    rows
}

fn collect_searched_names(
    session: &RequalSession<'_, '_>,
    kind: SiteKind,
    members: &[WrittenRefId],
) -> Result<Vec<SearchedName>, DependentSiteRefusal> {
    use DependentSiteRefusal as R;
    use NoEvidenceReason as N;

    let ast = session.ast;
    let refs = &ast.written_refs;
    match kind {
        SiteKind::NamedCall => {
            let mut common_name: Option<DeclName> = None;
            let mut common_adl: Option<bool> = None;
            for &m in members {
                let row = refs.get(m);
                let tokens = lex_written_name(session, row.range, row.range.hi)
                    .map_err(|_| R::NoEvidence(N::NotASite))?;
                let name = match tokens.as_slice() {
                    [tok] => match tok.kind {
                        TokKind::Identifier(sym) => DeclName::ident(sym),
                        _ => return Err(R::NoEvidence(N::NotASite)),
                    },
                    _ => return Err(R::NoEvidence(N::NotASite)),
                };
                let adl = refs.found_at_definition(m).is_some_and(|s| s.adl());
                if let Some(prev) = common_name
                    && prev != name
                {
                    return Err(R::NoEvidence(N::RecordMismatch));
                }
                if let Some(prev) = common_adl
                    && prev != adl
                {
                    return Err(R::NoEvidence(N::RecordMismatch));
                }
                common_name = Some(name);
                common_adl = Some(adl);
            }
            let name = common_name.ok_or(R::NoEvidence(N::NotASite))?;
            Ok(vec![SearchedName {
                name,
                search_unqual: true,
                search_adl: common_adl.unwrap_or(false),
                is_eq_rewrite_target: false,
            }])
        }
        SiteKind::Operator => {
            let first_search = refs.search(members[0]).ok_or(R::NoEvidence(N::NotASite))?;
            for &m in &members[1..] {
                let s = refs.search(m).ok_or(R::NoEvidence(N::NotASite))?;
                if s.op != first_search.op || s.mask != first_search.mask {
                    return Err(R::NoEvidence(N::RecordMismatch));
                }
            }
            let out: Vec<SearchedName> = first_search
                .names()
                .filter_map(|(oo, bits, _)| {
                    if bits & (SEARCH_UNQUALIFIED | SEARCH_ADL) == 0 {
                        return None;
                    }
                    Some(SearchedName {
                        name: DeclName::operator(oo),
                        search_unqual: bits & SEARCH_UNQUALIFIED != 0,
                        search_adl: bits & SEARCH_ADL != 0,
                        is_eq_rewrite_target: oo == OO::EqualEqual,
                    })
                })
                .collect();
            Ok(out)
        }
    }
}

pub(super) fn recorded_def_keys(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    kind: SiteKind,
    member: WrittenRefId,
    name: DeclName,
) -> Option<Vec<(DeclId, DeclId)>> {
    let set = ast.written_refs.found_at_definition(member)?;
    let mut keys = Vec::new();
    for elem in set.decls {
        if kind == SiteKind::Operator && ast.decls.get(elem.decl).name() != name {
            continue;
        }
        let FoundKey::Decl(decl, found) =
            found_key(ast, lookup, LookupKind::Ordinary, elem.decl, elem.found)?
        else {
            return None;
        };
        keys.push((decl, found));
    }
    keys.sort_unstable();
    keys.dedup();
    Some(keys)
}

fn run_def_lookup(
    lookup: &NamespaceLookupAt<'_, '_>,
    kind: SiteKind,
    start: Loc,
    enclosing: DeclId,
    name: DeclName,
) -> Result<Option<PositionedLookup>, kiln_ast::ns_lookup::NsViewError> {
    match kind {
        SiteKind::NamedCall => lookup.lookup_with_block_directives(
            start,
            enclosing,
            &[],
            false,
            name,
            LookupKind::Ordinary,
        ),
        SiteKind::Operator => lookup
            .lookup_operator_unqualified_with_block_directives(start, enclosing, name)
            .map(Some),
    }
}

pub(super) fn replay_def_keys(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    pos: &PositionedLookup,
) -> Option<Vec<(DeclId, DeclId)>> {
    if !pos.new_namespaces.is_empty() {
        return None;
    }
    match &pos.found {
        NsLookupResult::Ambiguous(_) => None,
        NsLookupResult::NotFound => Some(Vec::new()),
        NsLookupResult::Found(entries) => {
            let mut keys = Vec::with_capacity(entries.len());
            for entry in entries {
                if !is_ns_scope_function(ast, entry.decl, entry.found) {
                    return None;
                }
                let FoundKey::Decl(decl, found) =
                    found_key(ast, lookup, LookupKind::Ordinary, entry.decl, entry.found)?
                else {
                    return None;
                };
                keys.push((decl, found));
            }
            keys.sort_unstable();
            keys.dedup();
            Some(keys)
        }
    }
}

fn check_edited_def_shape(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    member: WrittenRefId,
    name: DeclName,
    pos: &PositionedLookup,
) -> Result<Vec<(DeclId, DeclId)>, DependentSiteRefusal> {
    use DependentSiteRefusal as R;
    use NoEvidenceReason as N;

    if !pos.new_namespaces.is_empty() {
        return Err(R::ShapeChanged { member, name, decl: None });
    }
    match &pos.found {
        NsLookupResult::Ambiguous(_) => Err(R::ShapeChanged { member, name, decl: None }),
        NsLookupResult::NotFound => Ok(Vec::new()),
        NsLookupResult::Found(entries) => {
            let mut sorted: Vec<NsLookupEntry> = entries.clone();
            sorted.sort_unstable_by_key(|e| (ast.first(ast.strip_shadow(e.decl)), e.found));
            for entry in &sorted {
                if !is_ns_scope_function(ast, entry.decl, entry.found) {
                    return Err(R::ShapeChanged {
                        member,
                        name,
                        decl: Some(ast.first(ast.strip_shadow(entry.decl))),
                    });
                }
            }
            let mut keys = Vec::with_capacity(sorted.len());
            for entry in &sorted {
                let Some(FoundKey::Decl(decl, found)) =
                    found_key(ast, lookup, LookupKind::Ordinary, entry.decl, entry.found)
                else {
                    return Err(R::NoEvidence(N::Lookup(RequalReason::NoEvidence)));
                };
                keys.push((decl, found));
            }
            keys.sort_unstable();
            keys.dedup();
            Ok(keys)
        }
    }
}

fn is_decl_moved_in_session(
    session: &RequalSession<'_, '_>,
    edited_lookup: &NamespaceLookupAt<'_, '_>,
    decl: DeclId,
) -> bool {
    if session.opening_split {
        return edited_lookup.in_renamed_opening(decl).unwrap_or(true);
    }
    if edited_lookup.is_decl_moved(decl) {
        return true;
    }
    let ast = session.ast;
    if session.cf.rename_ns.is_empty() && session.cf.rehome_ns.is_empty() {
        return false;
    }
    let mut cur = ast.enclosing_namespace_by_ctx(decl);
    for _ in 0..CHAIN_BOUND {
        let first = ast.first(cur);
        if session.cf.rename_ns.iter().any(|&(root, _)| ast.first(root) == first)
            || session.cf.rehome_ns.iter().any(|&(ns, _)| ast.first(ns) == first)
        {
            return true;
        }
        if first == ast.tu {
            break;
        }
        let Some(parent) = ast.decls.get(first).ctx() else { break };
        cur = ast.enclosing_namespace_by_ctx(parent);
    }
    false
}

pub(super) fn is_existing_destination_gain(
    session: &RequalSession<'_, '_>,
    edited_lookup: &NamespaceLookupAt<'_, '_>,
    existing_dests: &HashSet<DeclId>,
    found: DeclId,
) -> bool {
    if existing_dests.is_empty() || is_decl_moved_in_session(session, edited_lookup, found) {
        return false;
    }
    let ast = session.ast;
    let Some(mut ns) = declaring_namespace(ast, found) else {
        return false;
    };
    for _ in 0..CHAIN_BOUND {
        let first = ast.first(ns);
        if existing_dests.contains(&first) {
            return true;
        }
        if ast.decls.get(first).kind() != DeclKind::Namespace || !ast.is_inline_namespace(first) {
            break;
        }
        let Some(parent) = ast.decls.get(first).ctx() else { break };
        ns = ast.enclosing_namespace_by_ctx(parent);
    }
    false
}

fn site_adl_reach(
    refs: &WrittenRefs,
    kind: SiteKind,
    searched: &[SearchedName],
    member: WrittenRefId,
) -> SiteAdlReach {
    match kind {
        SiteKind::Operator => {
            if searched.iter().any(|sn| sn.search_adl) {
                SiteAdlReach::Dependent
            } else {
                SiteAdlReach::None
            }
        }
        SiteKind::NamedCall => {
            if !refs.found_at_definition(member).is_some_and(|s| s.adl()) {
                return SiteAdlReach::None;
            }
            // Absent an explicit per-entry ADL reach record (WP-5249), treat an
            // ADL-capable call as `Dependent` (the weakest claim).
            SiteAdlReach::Dependent
        }
    }
}

fn project_adl_namespaces_cached(
    session: &RequalSession<'_, '_>,
    edited_lookup: &NamespaceLookupAt<'_, '_>,
    adl_id: AdlSetId,
) -> Result<Vec<NsRef>, NoEvidenceReason> {
    if let Some(cached) = dep_state(session).projected_adl.borrow().get(&adl_id) {
        return cached.clone();
    }
    let computed = compute_projected_adl_namespaces(session, edited_lookup, adl_id);
    dep_state(session).projected_adl.borrow_mut().insert(adl_id, computed.clone());
    computed
}

fn compute_projected_adl_namespaces(
    session: &RequalSession<'_, '_>,
    edited_lookup: &NamespaceLookupAt<'_, '_>,
    adl_id: AdlSetId,
) -> Result<Vec<NsRef>, NoEvidenceReason> {
    let ast = session.ast;
    let adl_set: &AdlSet = ast.written_refs.adl_set_of(adl_id);
    let plain = session.cf.is_empty() && !session.opening_split;
    let mut out = Vec::with_capacity(adl_set.namespaces().len());
    for (orig_ns, bringers) in adl_set.namespaces_with_bringers() {
        if bringers.is_empty() {
            return Err(NoEvidenceReason::AssociatedSet);
        }
        for &bringer in bringers {
            let kind = ast.decls.get(bringer).kind();
            let proj = if matches!(kind, DeclKind::Namespace | DeclKind::TranslationUnit) {
                if !plain {
                    return Err(NoEvidenceReason::AssociatedSet);
                }
                NsRef::Real(orig_ns)
            } else {
                let outer = top_namespace_member(ast, bringer);
                edited_lookup
                    .projected_owner(outer)
                    .map_err(|_| NoEvidenceReason::AssociatedSet)?
                    .ok_or(NoEvidenceReason::AssociatedSet)?
            };
            if !out.contains(&proj) {
                out.push(proj);
            }
        }
    }
    Ok(out)
}

fn get_or_compute_adl_pair(
    session: &RequalSession<'_, '_>,
    original_lookup: &NamespaceLookupAt<'_, '_>,
    edited_lookup: &NamespaceLookupAt<'_, '_>,
    enclosing: DeclId,
    adl_id: AdlSetId,
    name: DeclName,
) -> Result<AdlPair, DependentSiteRefusal> {
    if let Some(cached) = dep_state(session).adl_pair.borrow().get(&(adl_id, name)) {
        return cached.clone().map_err(DependentSiteRefusal::NoEvidence);
    }
    let computed =
        compute_adl_pair(session, original_lookup, edited_lookup, enclosing, adl_id, name);
    dep_state(session).adl_pair.borrow_mut().insert((adl_id, name), computed.clone());
    computed.map_err(DependentSiteRefusal::NoEvidence)
}

fn compute_adl_pair(
    session: &RequalSession<'_, '_>,
    original_lookup: &NamespaceLookupAt<'_, '_>,
    edited_lookup: &NamespaceLookupAt<'_, '_>,
    enclosing: DeclId,
    adl_id: AdlSetId,
    name: DeclName,
) -> Result<AdlPair, NoEvidenceReason> {
    let ast = session.ast;
    let adl_set = ast.written_refs.adl_set_of(adl_id);
    let orig_ns: Vec<NsRef> = adl_set.namespaces().iter().map(|&n| NsRef::Real(n)).collect();
    let proj_ns = project_adl_namespaces_cached(session, edited_lookup, adl_id)?;
    let assoc_classes = adl_set.classes();

    let before_entries = original_lookup
        .adl_lookup_at_end(enclosing, &orig_ns, assoc_classes, name)
        .map_err(|_| NoEvidenceReason::AssociatedSet)?;
    let after_entries = edited_lookup
        .adl_lookup_at_end(enclosing, &proj_ns, assoc_classes, name)
        .map_err(|_| NoEvidenceReason::AssociatedSet)?;

    let before_fns = entries_fn_keys(ast, &before_entries);
    let after_fns = entries_fn_keys(ast, &after_entries);

    if !dep_state(session).keeps_source_order(session) {
        for &fn_decl in before_fns.iter().chain(&after_fns) {
            if !decl_ends_before_edit_front(session, edited_lookup, fn_decl) {
                return Err(NoEvidenceReason::SourceOrder);
            }
        }
    }

    Ok(AdlPair { before_entries, before_fns, after_fns })
}

fn decl_ends_before_edit_front(
    session: &RequalSession<'_, '_>,
    edited_lookup: &NamespaceLookupAt<'_, '_>,
    fn_decl: DeclId,
) -> bool {
    let ast = session.ast;
    let first = ast.first(ast.strip_shadow(fn_decl));
    for r in ast.redecls_of(first) {
        if ast.decls.get(r).has(DeclFlags::INVALID) {
            continue;
        }
        if is_decl_moved_in_session(session, edited_lookup, r) {
            return false;
        }
        let lex = ast.decls.lexical_ctx(r).or_else(|| {
            ast.template_info(r).and_then(|t| t.pattern).and_then(|p| ast.decls.lexical_ctx(p))
        });
        let extent_target = if let Some(cls) = lex.filter(|&c| ast.decls.record(c).is_some()) {
            let outer = outermost_record_decl(ast, cls);
            if let Some((_, spec)) = ast.spec_info(outer)
                && matches!(spec.kind, SpecKind::ImplicitInstantiation | SpecKind::Undeclared)
            {
                ast.first(spec.template)
            } else {
                ast.described_template(outer).map_or(outer, |t| ast.first(t))
            }
        } else {
            r
        };
        let extent = ast.decl_extent(extent_target).or_else(|| {
            ast.template_info(extent_target)
                .and_then(|t| t.pattern)
                .and_then(|p| ast.decl_extent(p))
        });
        let Some(ext) = extent else {
            return false;
        };
        if !edited_lookup.ends_before_edit_front(ext.full.hi) {
            return false;
        }
    }
    true
}

fn route_decl_name(
    ast: &Ast,
    kind: SiteKind,
    searched: &[SearchedName],
    route_found: DeclId,
) -> Option<DeclName> {
    match kind {
        SiteKind::NamedCall => searched.first().map(|s| s.name),
        SiteKind::Operator => {
            let name = ast.decls.get(ast.strip_shadow(route_found)).name();
            searched.iter().any(|s| s.name == name).then_some(name)
        }
    }
}

pub(super) fn verify_row_ordinary_replay(
    ast: &Ast,
    row: &RowData<'_>,
    kind: SiteKind,
    searched: &[SearchedName],
    def_before_map: &HashMap<(WrittenRefId, DeclName), Vec<(DeclId, DeclId)>>,
) -> Result<(), DependentSiteRefusal> {
    use DependentSiteRefusal as R;
    use NoEvidenceReason as N;

    for rt in row.routes {
        match rt.kind {
            RouteKind::Ordinary { .. } => {
                let Some(name) = route_decl_name(ast, kind, searched, rt.found) else {
                    return Err(R::NoEvidence(N::RecordMismatch));
                };
                let Some(def) = def_before_map.get(&(row.entry, name)) else {
                    return Err(R::NoEvidence(N::RecordMismatch));
                };
                let target_fn = canonical_fn_key(ast, rt.found);
                let found_key_decl = if ast.decls.get(rt.found).kind() == DeclKind::UsingShadow {
                    rt.found
                } else {
                    ast.first(rt.found)
                };
                if !def.contains(&(target_fn, found_key_decl)) {
                    return Err(R::NoEvidence(N::RecordMismatch));
                }
            }
            RouteKind::Member { .. } if kind == SiteKind::Operator => {}
            _ => return Err(R::NoEvidence(N::RecordMismatch)),
        }
    }
    Ok(())
}

pub(super) fn verify_row_adl_replay(
    ast: &Ast,
    refs: &WrittenRefs,
    row: &RowData<'_>,
    kind: SiteKind,
    searched: &[SearchedName],
    def_before_map: &HashMap<(WrittenRefId, DeclName), Vec<(DeclId, DeclId)>>,
    row_adl: &HashMap<DeclName, AdlPair>,
) -> Result<(), DependentSiteRefusal> {
    use DependentSiteRefusal as R;
    use NoEvidenceReason as N;

    if row.flags & SPEC_BUILTIN == 0 {
        for rt in row.routes {
            match rt.kind {
                RouteKind::Ordinary { .. } => {
                    let Some(name) = route_decl_name(ast, kind, searched, rt.found) else {
                        return Err(R::NoEvidence(N::RecordMismatch));
                    };
                    let Some(def) = def_before_map.get(&(row.entry, name)) else {
                        return Err(R::NoEvidence(N::RecordMismatch));
                    };
                    let target_fn = canonical_fn_key(ast, rt.found);
                    let found_key_decl = if ast.decls.get(rt.found).kind() == DeclKind::UsingShadow
                    {
                        rt.found
                    } else {
                        ast.first(rt.found)
                    };
                    if !def.contains(&(target_fn, found_key_decl)) {
                        return Err(R::NoEvidence(N::RecordMismatch));
                    }
                }
                RouteKind::AdlNamespace { .. } | RouteKind::AdlFriend { .. } => {
                    let Some(name) = route_decl_name(ast, kind, searched, rt.found) else {
                        return Err(R::NoEvidence(N::RecordMismatch));
                    };
                    let Some(pair) = row_adl.get(&name) else {
                        return Err(R::NoEvidence(N::RecordMismatch));
                    };
                    let target_fn = canonical_fn_key(ast, rt.found);
                    if !pair.before_fns.contains(&target_fn) {
                        return Err(R::NoEvidence(N::RecordMismatch));
                    }
                    let found_matches = pair.before_entries.iter().any(|e| {
                        canonical_fn_key(ast, e.decl) == target_fn
                            && if ast.decls.get(rt.found).kind() == DeclKind::UsingShadow {
                                e.found == rt.found
                            } else {
                                ast.first(ast.strip_shadow(e.found))
                                    == ast.first(ast.strip_shadow(rt.found))
                            }
                    });
                    if !found_matches {
                        return Err(R::NoEvidence(N::RecordMismatch));
                    }
                }
                RouteKind::Member { .. } if kind == SiteKind::Operator => {}
                _ => return Err(R::NoEvidence(N::RecordMismatch)),
            }
        }
    }

    if let Some(op_search) = row.spec_search {
        for (oo, bits, adl_found_id) in op_search.names() {
            if bits & SEARCH_ADL == 0 {
                continue;
            }
            let Some(adl_found_id) = adl_found_id else { continue };
            let op_name = DeclName::operator(oo);
            let Some(pair) = row_adl.get(&op_name) else {
                return Err(R::NoEvidence(N::RecordMismatch));
            };
            for elem in refs.found_set(adl_found_id).decls {
                let fn_key = canonical_fn_key(ast, elem.decl);
                if !pair.before_fns.contains(&fn_key) {
                    return Err(R::NoEvidence(N::RecordMismatch));
                }
            }
        }
    }
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "selection retention check across group members and ADL"
)]
fn check_selection_kept(
    ast: &Ast,
    row: &RowData<'_>,
    entity: DeclId,
    kind: SiteKind,
    searched: &[SearchedName],
    members: &[WrittenRefId],
    reach: SiteAdlReach,
    def_after_all_scopes: &HashMap<(WrittenRefId, DeclName), Vec<DeclId>>,
    row_adl: &HashMap<DeclName, AdlPair>,
) -> Result<(), DependentSiteRefusal> {
    use DependentSiteRefusal as R;
    use NoEvidenceReason as N;

    let entity_first = ast.first(ast.strip_shadow(entity));
    if matches!(
        ast.decls.get(entity_first).kind(),
        DeclKind::CXXMethod
            | DeclKind::CXXConversion
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
    ) || row.flags & REF_MEMBER != 0
        || row.how == RefLookup::Member
    {
        return Ok(());
    }

    let selected = canonical_fn_key(ast, entity);
    let sel_name = match kind {
        SiteKind::NamedCall => searched[0].name,
        SiteKind::Operator => ast.decls.get(selected).name(),
    };

    let mut has_ordinary = false;
    let mut has_adl = false;
    for rt in row.routes {
        if canonical_fn_key(ast, rt.found) != selected {
            return Err(R::NoEvidence(N::RecordMismatch));
        }
        match rt.kind {
            RouteKind::Ordinary { .. } => has_ordinary = true,
            RouteKind::AdlNamespace { .. } | RouteKind::AdlFriend { .. } => has_adl = true,
            _ => return Err(R::NoEvidence(N::RecordMismatch)),
        }
    }
    if !has_ordinary && !has_adl {
        return Err(R::NoEvidence(N::RecordMismatch));
    }

    let in_all_def_after = members.iter().all(|&m| {
        def_after_all_scopes.get(&(m, sel_name)).is_some_and(|fns| fns.contains(&selected))
    });
    let in_adl_after = reach != SiteAdlReach::None
        && row_adl.get(&sel_name).is_some_and(|pair| pair.after_fns.contains(&selected));

    let kept = match (has_ordinary, has_adl) {
        (true, false) => in_all_def_after,
        (false, true) => in_adl_after,
        (true, true) => in_all_def_after || in_adl_after,
        (false, false) => false,
    };
    if kept { Ok(()) } else { Err(R::SelectedLost { row: row.id, selected }) }
}

fn collect_eq_candidates(
    members: &[WrittenRefId],
    eq_name: DeclName,
    def_before_map: &HashMap<(WrittenRefId, DeclName), Vec<(DeclId, DeclId)>>,
    def_after_map: &HashMap<(WrittenRefId, DeclName), Vec<(DeclId, DeclId)>>,
    adl_pair: Option<&AdlPair>,
) -> Vec<DeclId> {
    let mut out = Vec::new();
    for &m in members {
        if let Some(keys) = def_before_map.get(&(m, eq_name)) {
            out.extend(keys.iter().map(|&(d, _)| d));
        }
        if let Some(keys) = def_after_map.get(&(m, eq_name)) {
            out.extend(keys.iter().map(|&(d, _)| d));
        }
    }
    if let Some(pair) = adl_pair {
        out.extend_from_slice(&pair.before_fns);
        out.extend_from_slice(&pair.after_fns);
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn check_eq_rewrite_stability(
    session: &RequalSession<'_, '_>,
    original_lookup: &NamespaceLookupAt<'_, '_>,
    edited_lookup: &NamespaceLookupAt<'_, '_>,
    enclosing: DeclId,
    eq_decl: DeclId,
) -> Result<bool, DependentSiteRefusal> {
    let ast = session.ast;
    let orig_ns = ast.enclosing_namespace_by_ctx(eq_decl);
    let proj_ns = projected_namespace_of_fn(ast, edited_lookup, eq_decl)
        .map_err(|r| DependentSiteRefusal::NoEvidence(NoEvidenceReason::Lookup(r)))?;
    let key = (eq_decl, orig_ns, proj_ns);
    if let Some(&cached) = dep_state(session).ne_stability.borrow().get(&key) {
        return cached.map_err(DependentSiteRefusal::NoEvidence);
    }
    let computed = compute_eq_rewrite_stability(
        ast,
        original_lookup,
        edited_lookup,
        enclosing,
        eq_decl,
        orig_ns,
        proj_ns,
    );
    dep_state(session).ne_stability.borrow_mut().insert(key, computed);
    computed.map_err(DependentSiteRefusal::NoEvidence)
}

fn compute_eq_rewrite_stability(
    ast: &Ast,
    original_lookup: &NamespaceLookupAt<'_, '_>,
    edited_lookup: &NamespaceLookupAt<'_, '_>,
    enclosing: DeclId,
    eq_decl: DeclId,
    orig_ns: DeclId,
    proj_ns: NsRef,
) -> Result<bool, NoEvidenceReason> {
    let ne = DeclName::operator(OO::ExclaimEqual);
    let before_entries = original_lookup
        .direct_namespace_lookup_at_end(enclosing, NsRef::Real(orig_ns), ne)
        .map_err(|e| NoEvidenceReason::Lookup(lookup_refusal(e)))?;
    let after_entries = edited_lookup
        .direct_namespace_lookup_at_end(enclosing, proj_ns, ne)
        .map_err(|e| NoEvidenceReason::Lookup(lookup_refusal(e)))?;
    let before_ne = entries_fn_keys(ast, &before_entries);
    let after_ne = entries_fn_keys(ast, &after_entries);

    let eq_is_tmpl = ast.decls.get(eq_decl).kind() == DeclKind::FunctionTemplate;
    let any_ne_tmpl = before_ne
        .iter()
        .chain(&after_ne)
        .any(|&d| ast.decls.get(d).kind() == DeclKind::FunctionTemplate);
    if eq_is_tmpl || any_ne_tmpl {
        return Ok(before_ne == after_ne);
    }

    let before_has_corr =
        before_ne.iter().any(|&ne_fn| non_member_functions_correspond(ast, eq_decl, ne_fn));
    let after_has_corr =
        after_ne.iter().any(|&ne_fn| non_member_functions_correspond(ast, eq_decl, ne_fn));
    Ok(before_has_corr == after_has_corr)
}

/// `[basic.scope.scope]/4` correspondence for non-member `operator==` and
/// `operator!=` declarations: equal parameter-type-lists.
fn non_member_functions_correspond(ast: &Ast, a: DeclId, b: DeclId) -> bool {
    if ast.decls.function(a).is_none() || ast.decls.function(b).is_none() {
        return false;
    }
    let (Some(ta), Some(tb)) = (ast.decls.get(a).ty(), ast.decls.get(b).ty()) else {
        return false;
    };
    let (Some(pa), Some(pb)) = (ast.types.proto(ta), ast.types.proto(tb)) else {
        return false;
    };
    let (xa, xb) = (ast.types.params(pa), ast.types.params(pb));
    xa.len() == xb.len() && xa.iter().zip(xb).all(|(&p, &q)| ast.types.same_type(p, q))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::front_end::{FrontEndOptions, run_front_end};
    use kiln_ast::ns_lookup::NsCounterfactual;

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "end-to-end fixed-reach refusing and admissible check"
    )]
    fn fixed_reach_checks_uninstantiated_site_without_rows() {
        let src = "\
namespace modern {
template <class U>
int f(U) { return 2; }
}
namespace legacy {
struct Tag {};
template <class U>
int f(Tag) { return 1; }
int seed(Tag t) { return f<int>(t); }
}
namespace caller {
template <class T>
int holder() { return f<T>(legacy::Tag{}); }
}
";
        let dir = std::env::temp_dir().join(format!("kiln-dep-fixed-reach-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("fixed.cpp");
        std::fs::write(&path, src).unwrap();
        let args = vec![
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            path.to_string_lossy().into_owned(),
        ];
        let opts = FrontEndOptions {
            written_refs: true,
            written_ref_keys: true,
            decl_extents: true,
            pp_record: true,
            record_lookups: true,
            ..FrontEndOptions::default()
        };
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let ast = fe.ast;
            let refs = &ast.written_refs;
            let seed_off = src.find("f<int>(t)").unwrap();
            let seed_id = refs
                .iter()
                .find_map(|(id, r)| {
                    (fe.sm.offset_of(r.range.lo).map(|(_, o)| o as usize) == Some(seed_off))
                        .then_some(id)
                })
                .unwrap();
            let fixed_adl = refs.adl_set_id(seed_id).unwrap();

            let site_off = src.find("f<T>(legacy::Tag{})").unwrap();
            let site_id = refs
                .iter()
                .find_map(|(id, r)| {
                    (fe.sm.offset_of(r.range.lo).map(|(_, o)| o as usize) == Some(site_off))
                        .then_some(id)
                })
                .unwrap();

            let legacy_ns = ast
                .namespace_defs()
                .find(|n| {
                    ast.decls
                        .get(n.decl)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == "legacy")
                })
                .unwrap()
                .decl;
            let modern_sym = ast.symbols().intern("modern");
            let fresh_sym = ast.symbols().intern("fresh_dest");
            let pp = fe.pp.record().unwrap();

            // `caller::holder` stays in `caller` (empty `Def` and `Def'`).
            // Moving `legacy` (holding `Tag`) into existing `modern` (which
            // declares `modern::f`) causes `Fixed(fixed_adl)` to refuse with
            // `AdlGained { row: None, .. }` even though `holder` is uninstantiated.
            let target_modern = [modern_sym];
            let cf_modern = NsCounterfactual {
                rename_ns: &[(legacy_ns, &target_modern)],
                ..NsCounterfactual::NONE
            };
            let s_modern = RequalSession::new(ast, fe.sm, pp, &cf_modern);
            let res_modern = dependent_site_admissible_with_reach_override(
                &s_modern,
                site_id,
                TemplateIdObserver::CXX20,
                Some(SiteAdlReach::Fixed(fixed_adl)),
            );
            assert!(
                matches!(res_modern, Err(DependentSiteRefusal::AdlGained { row: None, .. })),
                "expected AdlGained(row: None), got {res_modern:?}"
            );

            // Moving `legacy` into a fresh namespace with no extra `f`:
            // certifies with `AdlScope::AllInstantiations` and empty lost sets.
            let target_fresh = [fresh_sym];
            let cf_fresh = NsCounterfactual {
                rename_ns: &[(legacy_ns, &target_fresh)],
                ..NsCounterfactual::NONE
            };
            let s_fresh = RequalSession::new(ast, fe.sm, pp, &cf_fresh);
            let res_fresh = dependent_site_admissible_with_reach_override(
                &s_fresh,
                site_id,
                TemplateIdObserver::CXX20,
                Some(SiteAdlReach::Fixed(fixed_adl)),
            )
            .unwrap();
            assert_eq!(res_fresh.adl_scope, AdlScope::AllInstantiations);
            assert!(res_fresh.is_empty());
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
    }
}
