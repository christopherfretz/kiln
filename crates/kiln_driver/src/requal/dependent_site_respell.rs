//! Qualified respelling certification for dependent named call sites
//! (`spec/ast.md` §4.3.1, WP-5396).
//!
//! For an unqualified dependent named call `f(args)` or `f<...>(args)` (or a
//! non-call dependent function reference with no ADL reach such as `&f<T>`),
//! [`dependent_site_respell_admissible`] certifies whether a planned qualified
//! spelling (`::ns::f`, `ns::f`, `::f`, ...) preserves semantics under a
//! [`RequalSession`] in `observer`'s C++ standard.
//!
//! Qualifying a callee suppresses argument-dependent lookup
//! (`[basic.lookup.argdep]/1`) and disables `[temp.names]/3` (P0846)
//! assumed-template-name parsing:
//! - When ADL has no reach (`AdlReach::None`), or has a fixed associated set
//!   (`AdlReach::Fixed`) proved to contribute no candidate in the original
//!   translation unit, and qualified lookup finds the exact original definition
//!   set, the rewrite is certified for [`AdlScope::AllInstantiations`].
//! - Otherwise (`AdlReach::Dependent`, `AdlReach::Fixed` whose fixed associated
//!   set contributes a candidate or cannot be proved empty, or when a
//!   definition candidate is dropped), the rewrite can only be certified for
//!   [`AdlScope::RecordedRows`], requiring at least one recorded instantiation
//!   row, every recorded row's exact selected declaration (`DeclId`) in the
//!   qualified lookup set, and no candidate gained outside each row's original
//!   candidate set.
//! - Operators are never rewritten and refuse cleanly with
//!   `NoEvidence(NotASite)`.

use std::collections::{HashMap, HashSet};

use kiln_ast::assoc::{AssocSet, add_type_associated_concrete, std_meta};
use kiln_ast::decl::{DeclFlags, DeclKind, ParamData};
use kiln_ast::expr::{ExprKind, UnaryOp};
use kiln_ast::lookup::{LookupKind, NsLookupEntry, NsLookupResult};
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{NamespaceLookupAt, NsRef, PositionedLookup};
use kiln_ast::written_refs::{
    AdlReach, CoverageGap, QualLink, REF_DEPENDENT, REF_DEPENDENT_CALL, REF_INEXACT, REF_MEMBER,
    REF_UNRESOLVED, REF_WOULD_BE_DEPENDENT, RefLookup, RefRole, RouteKind, RouteState,
    SPEC_BUILTIN, SelectionCoverage, TemplateDeclKind, TemplateIdRecognition,
    TemplateIdRecognitionBasis, WrittenRefId,
};
use kiln_ast::{Ast, DeclId, ExprId};
use kiln_lex::TokKind;
use kiln_source::Loc;
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::Symbol;

use super::default_args;
use super::dependent_site::{
    AdlPair, AdlScope, DependentRow, DependentSiteRefusal, LostDefinition, NoEvidenceReason,
    RowData, SearchedName, SiteKind, check_member_macro_site, check_requirement_position,
    collect_group_rows, dep_state, found_set_is_valid_def, is_existing_destination_gain,
    is_ns_scope_function, recorded_def_keys, replay_def_keys, verify_row_adl_replay,
    verify_row_ordinary_replay,
};
use super::operator::{canonical_fn_key, entries_fn_keys};
use super::scopes::scope_set;
use super::signature::SignaturePositions;
use super::template_id::{self, TemplateIdObserver, TemplateIdParseRefusal};
use super::{
    FoundKey, RequalReason, RequalSession, check_root_boundary, check_written_components,
    found_key, has_redirected_namespace_opening, lex_written_name, lookup_refusal,
};

/// A planned qualified spelling for a dependent named call site
/// (`spec/ast.md` §4.3.1, WP-5396).
///
/// The qualifier is inserted before the site's terminal name: a leading `::`
/// when `rooted` is true, followed by each component in `qualifier` and `::`.
/// To be qualified, either `rooted` is true (`::f` or `::ns::f`) or `qualifier`
/// is non-empty (`ns::f`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DependentRespellSpelling<'a> {
    /// Namespace qualifier components in source order (may be empty only when
    /// `rooted` is true).
    pub qualifier: &'a [Symbol],
    /// Whether the planned qualifier begins with a leading `::`.
    pub rooted: bool,
}

impl<'a> DependentRespellSpelling<'a> {
    /// Constructs a planned qualified spelling with `qualifier` components and
    /// optional leading `::`.
    #[must_use]
    pub const fn new(qualifier: &'a [Symbol], rooted: bool) -> Self {
        Self { qualifier, rooted }
    }

    /// Constructs a root-qualified planned spelling (`::a::b::name`, or
    /// `::name` when `qualifier` is empty).
    #[must_use]
    pub const fn rooted(qualifier: &'a [Symbol]) -> Self {
        Self { qualifier, rooted: true }
    }

    /// Constructs an unrooted qualified planned spelling (`a::b::name`).
    #[must_use]
    pub const fn unrooted(qualifier: &'a [Symbol]) -> Self {
        Self { qualifier, rooted: false }
    }

    /// True when the spelling is qualified (either `rooted` or non-empty
    /// `qualifier`).
    #[must_use]
    pub const fn is_qualified(self) -> bool {
        self.rooted || !self.qualifier.is_empty()
    }
}

/// One candidate found by qualified lookup of a planned dependent respelling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QualifiedCandidate {
    /// Canonical first declaration of the function or function template.
    pub decl: DeclId,
    /// Declaration found by qualified lookup (preserving `UsingShadow`).
    pub found: DeclId,
}

/// How a dependent named site parses as a template-id under the planned
/// qualified spelling (`spec/ast.md` §4.3.1, §18.18).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DependentTemplateIdBasis {
    /// The site is not a template-id.
    NotTemplateId,
    /// Qualified lookup of the planned spelling finds at least one function
    /// template (and no incompatible template or non-function), satisfying
    /// `[temp.names]/3` without P0846 assumed-template parsing.
    QualifiedLookupFoundTemplate,
}

/// Certificate returned by [`dependent_site_respell_admissible`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependentRespellCert {
    /// Qualified lookup set under the session for the planned spelling, sorted
    /// and deduplicated by `(decl, found)`.
    pub qualified: Vec<QualifiedCandidate>,
    /// Original definition-set candidates no longer present in `qualified`,
    /// sorted and deduplicated.
    pub lost_definition: Vec<LostDefinition>,
    /// Scope of the equivalence guarantee (`AllInstantiations` vs
    /// `RecordedRows`).
    pub adl_scope: AdlScope,
    /// Recorded instantiation rows verified by this certificate, in table order
    /// (`SpecRef` rows before `SubstRef` rows).
    pub verified_rows: Vec<DependentRow>,
    /// Template-id parse basis certified under `observer` for the planned
    /// qualified spelling.
    pub template_id_basis: DependentTemplateIdBasis,
}

/// Closed refusal for [`dependent_site_respell_admissible`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DependentRespellRefusal {
    /// Planned spelling is not qualified, contains an invalid identifier /
    /// keyword / alternative token, hits an active macro, glues a leading `::`
    /// to the preceding token, has inconsistent or shadowed qualifier lookup,
    /// triggers a default-argument scope hazard, or changes a spelling held by
    /// a mangled type or signature.
    InvalidSpelling(RequalReason),
    /// Qualified lookup found a non-function, block-scope or class-scope
    /// declaration, ambiguity, unresolvable qualifier, or new namespace
    /// (`decl` is `None` for ambiguity, unresolvable qualifier, or new
    /// namespace).
    ShapeChanged {
        /// The group member where the shape changed.
        member: WrittenRefId,
        /// The searched name.
        name: DeclName,
        /// First declaration of the offending declaration, when one exists.
        decl: Option<DeclId>,
    },
    /// Qualified lookup gained a candidate outside the original admissible
    /// candidate set (not an unmoved member of an existing destination
    /// namespace).
    Gained {
        /// The group member where the gain occurs.
        member: WrittenRefId,
        /// The searched name.
        name: DeclName,
        /// First declaration of the gained function or function template.
        decl: DeclId,
        /// The declaration qualified lookup found (preserving `UsingShadow`).
        found: DeclId,
    },
    /// Qualified lookup gained an unmoved candidate from a destination
    /// namespace of the session that already exists in the original unit.
    GainedExisting {
        /// The group member where the gain occurs.
        member: WrittenRefId,
        /// The searched name.
        name: DeclName,
        /// First declaration of the gained function or function template.
        decl: DeclId,
        /// The declaration qualified lookup found (preserving `UsingShadow`).
        found: DeclId,
    },
    /// Template-id parse recognition for the planned qualified spelling failed
    /// under `observer`.
    TemplateIdBasis(TemplateIdParseRefusal),
    /// A recorded row's selected function is not found by the planned
    /// qualified spelling (including split selections across sides of a move,
    /// class members, or hidden friends).
    SelectedLost {
        /// The row whose selection is not found by qualified lookup.
        row: DependentRow,
        /// Canonical key of the lost selected function or function template.
        selected: DeclId,
    },
    /// The site cannot be certified for [`AdlScope::AllInstantiations`] and
    /// has no recorded instantiation rows to certify under
    /// [`AdlScope::RecordedRows`].
    NoRecordedRows,
    /// Complete evidence is unavailable (including operator sites, modules
    /// active, coverage gaps, macro sites, incomplete routes, unanswerable
    /// lookup, replay mismatch, or narrowed failed resolutions).
    NoEvidence(NoEvidenceReason),
    /// The unit was parsed with its namespace layout declined
    /// (`FrontEndOptions::ns_layout` off, WP-5457;
    /// `ast.written_refs.ns_layout_declined()`): nothing is certified or
    /// refused on its evidence. Says nothing about the source.
    LayoutNotRecorded,
}

struct MemberQualResult {
    keys: Vec<(DeclId, DeclId)>,
    fns: Vec<DeclId>,
    after_pos: PositionedLookup,
    start: Loc,
    enclosing: DeclId,
}

/// Checks whether an unqualified dependent named call (or non-call dependent
/// function reference with no ADL reach) `site` and its selection group can be
/// rewritten to the planned qualified spelling `spelling` under `session` in
/// `observer`'s C++ standard (`spec/ast.md` §4.3.1, WP-5396).
///
/// Operators (`RefRole::Operator`) are never rewritten and refuse with
/// `Err(DependentRespellRefusal::NoEvidence(NoEvidenceReason::NotASite))`.
///
/// # Errors
/// Returns a closed [`DependentRespellRefusal`] in deterministic precedence
/// order whenever `spelling` is invalid or unqualified, evidence is
/// incomplete, qualified lookup changes shape or gains candidates, template-id
/// parsing fails, a recorded selection is not in the qualified set, or a
/// `RecordedRows`-only site has no recorded rows.
#[allow(
    clippy::too_many_lines,
    reason = "single deterministic certification pipeline preserving refusal precedence"
)]
pub fn dependent_site_respell_admissible(
    session: &RequalSession<'_, '_>,
    site: WrittenRefId,
    spelling: DependentRespellSpelling<'_>,
    observer: TemplateIdObserver,
) -> Result<DependentRespellCert, DependentRespellRefusal> {
    use DependentRespellRefusal as R;
    use NoEvidenceReason as N;
    if session.ast.written_refs.ns_layout_declined() {
        return Err(DependentRespellRefusal::LayoutNotRecorded);
    }

    // Step 0: Forwarder admission and planned spelling syntax validation.
    session.require_forwarder_admission().map_err(|r| R::NoEvidence(N::Lookup(r)))?;
    if !spelling.is_qualified() {
        return Err(R::InvalidSpelling(RequalReason::UnsupportedForm));
    }
    if !spelling.qualifier.is_empty() {
        check_written_components(session, spelling.qualifier).map_err(|r| match r {
            RequalReason::NoEvidence => R::NoEvidence(N::Lookup(r)),
            other => R::InvalidSpelling(other),
        })?;
    }

    let ast = session.ast;
    let refs = &ast.written_refs;

    // Step 1: Classify site (named dependent calls and no-ADL dependent
    // function references only; operators are never rewritten).
    if !classify_respell_site(ast, site) {
        return Err(R::NoEvidence(N::NotASite));
    }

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
        if !classify_respell_site(ast, m) {
            return Err(R::NoEvidence(N::NotASite));
        }
        check_member_macro_site(session, m).map_err(map_dep_refusal)?;
        check_requirement_position(session, ix, m).map_err(map_dep_refusal)?;
        match refs.selection_coverage(ast, ix, m) {
            SelectionCoverage::Complete => {}
            SelectionCoverage::Incomplete(gap) => return Err(R::NoEvidence(N::Coverage(gap))),
        }
        let row = refs.get(m);
        // Changing the spelling of an unresolved name held by a mangled type
        // or signature expression alters the Itanium ABI mangling / template
        // identity (spec/ast.md §18.12.8).
        if row.held_by_mangled_type() == Some(true)
            || session
                .mangled_signature_positions
                .get_or_init(|| SignaturePositions::new(ast, session.sm))
                .contains(session.sm, session.sm.expansion_loc(row.range.lo))
        {
            return Err(R::InvalidSpelling(RequalReason::DependentName));
        }
    }

    let rows = collect_group_rows(session, &members);
    for row in &rows {
        if row.flags & SPEC_BUILTIN != 0 {
            return Err(R::NoEvidence(N::RecordMismatch));
        }
        if row.route_state != RouteState::Complete {
            return Err(R::NoEvidence(N::RoutesIncomplete));
        }
    }

    // Step 3: Lex the single identifier name shared across all group members.
    let (name, sym, search_adl) = collect_named_identifier(session, &members)?;
    let searched =
        [SearchedName { name, search_unqual: true, search_adl, is_eq_rewrite_target: false }];

    let original_lookup = session.original_lookup().map_err(|r| R::NoEvidence(N::Lookup(r)))?;
    let edited_lookup = session.edited_lookup().map_err(|r| R::NoEvidence(N::Lookup(r)))?;
    edited_lookup
        .check_added_conflicts()
        .map_err(|e| R::NoEvidence(N::Lookup(lookup_refusal(e))))?;
    let existing_dests = dep_state(session)
        .existing_destinations(session, edited_lookup)
        .map_err(|r| R::NoEvidence(N::Lookup(r)))?;

    // Step 4: Per-member edit-site checks, original definition replay, and
    // planned qualified lookup under `edited_lookup`.
    let mut def_before_map: HashMap<(WrittenRefId, DeclName), Vec<(DeclId, DeclId)>> =
        HashMap::new();
    let mut qual_by_member: HashMap<WrittenRefId, MemberQualResult> = HashMap::new();
    let mut template_id_basis = DependentTemplateIdBasis::NotTemplateId;

    for &m in &members {
        let row = refs.get(m);
        let start = row.range.lo;
        let orig_leader = Some(sym);
        let new_leader = (!spelling.rooted).then(|| spelling.qualifier.first().copied()).flatten();
        let leaders = [orig_leader, new_leader];
        let scopes =
            scope_set(session, row, None, start, false, &leaders).map_err(|r| match r {
                RequalReason::QualifierUnstable => R::InvalidSpelling(r),
                other => R::NoEvidence(N::Lookup(other)),
            })?;
        let edit_at = edited_lookup
            .edit_site(start, scopes.first)
            .map_err(|e| R::NoEvidence(N::Lookup(lookup_refusal(e))))?;
        if has_redirected_namespace_opening(session, start)
            .map_err(|r| R::NoEvidence(N::Lookup(r)))?
            || (!spelling.rooted
                && edit_at != start
                && has_redirected_namespace_opening(session, edit_at)
                    .map_err(|r| R::NoEvidence(N::Lookup(r)))?)
        {
            return Err(R::NoEvidence(N::Lookup(RequalReason::NoEvidence)));
        }
        if spelling.rooted {
            check_root_boundary(session, start, edit_at, true).map_err(|r| match r {
                RequalReason::NoEvidence => R::NoEvidence(N::Lookup(r)),
                other => R::InvalidSpelling(other),
            })?;
        }
        for &component in spelling.qualifier {
            match ast
                .macro_state_at_checked(component, edit_at)
                .map_err(|_| R::LayoutNotRecorded)?
            {
                Some(MacroState::Defined(_)) => {
                    return Err(R::InvalidSpelling(RequalReason::QualifierIsMacro(component)));
                }
                Some(MacroState::Undefined) => {}
                None => return Err(R::NoEvidence(N::Lookup(RequalReason::NoEvidence))),
            }
        }

        let recorded_def = recorded_def_keys(ast, original_lookup, SiteKind::NamedCall, m, name)
            .ok_or(R::NoEvidence(N::RecordMismatch))?;

        let tid_rec = refs.template_id_recognition(m);
        if tid_rec.is_none()
            && row.extra_flags & REF_DEPENDENT_CALL != 0
            && template_id::source_immediately_followed_by_langle(session, row.range)
        {
            return Err(R::TemplateIdBasis(TemplateIdParseRefusal::NoEvidence));
        }

        let mut scope_qual: Option<(Vec<(DeclId, DeclId)>, PositionedLookup)> = None;
        for enclosing in scopes.iter() {
            let before_pos = original_lookup
                .lookup_with_block_directives(
                    start,
                    enclosing,
                    &[],
                    false,
                    name,
                    LookupKind::Ordinary,
                )
                .map_err(|e| R::NoEvidence(N::Lookup(lookup_refusal(e))))?
                .ok_or(R::NoEvidence(N::RecordMismatch))?;
            let replayed_def = replay_def_keys(ast, original_lookup, &before_pos)
                .ok_or(R::NoEvidence(N::RecordMismatch))?;
            if replayed_def != recorded_def {
                return Err(R::NoEvidence(N::RecordMismatch));
            }

            let after_pos_opt = edited_lookup
                .lookup_with_block_directives(
                    start,
                    enclosing,
                    spelling.qualifier,
                    spelling.rooted,
                    name,
                    LookupKind::Ordinary,
                )
                .map_err(|e| R::NoEvidence(N::Lookup(lookup_refusal(e))))?;

            let Some(after_pos) = after_pos_opt else {
                if let Some(rec) = tid_rec {
                    check_qualified_template_id(session, rec, observer, None)?;
                    return Err(R::TemplateIdBasis(TemplateIdParseRefusal::NoTemplateFound));
                }
                return Err(R::ShapeChanged { member: m, name, decl: None });
            };

            let after_keys = check_respell_shape(ast, edited_lookup, m, name, &after_pos)?;
            if let Some(rec) = tid_rec {
                check_qualified_template_id(session, rec, observer, Some(&after_pos))?;
                template_id_basis = DependentTemplateIdBasis::QualifiedLookupFoundTemplate;
            }

            if let Some((prev_keys, _)) = &scope_qual {
                if *prev_keys != after_keys {
                    return Err(R::InvalidSpelling(RequalReason::QualifierUnstable));
                }
            } else {
                scope_qual = Some((after_keys, after_pos));
            }
        }

        let (keys, after_pos) =
            scope_qual.ok_or(R::NoEvidence(N::Lookup(RequalReason::NoEvidence)))?;
        let mut fns: Vec<DeclId> = keys.iter().map(|&(d, _)| d).collect();
        fns.sort_unstable();
        fns.dedup();

        def_before_map.insert((m, name), recorded_def);
        qual_by_member
            .insert(m, MemberQualResult { keys, fns, after_pos, start, enclosing: scopes.first });
    }

    // All members of a selection group must resolve the planned qualified
    // spelling to the same canonical candidate set.
    let first_qual_keys = &qual_by_member[&members[0]].keys;
    for &m in &members[1..] {
        if &qual_by_member[&m].keys != first_qual_keys {
            return Err(R::InvalidSpelling(RequalReason::QualifierUnstable));
        }
    }

    // Step 5: Row clauses (in table order: SpecRef before SubstRef) and gain /
    // default-argument checks.
    let mut verified_rows = Vec::with_capacity(rows.len());
    let mut any_row_had_adl = false;

    if rows.is_empty() {
        for &m in &members {
            let def_before = &def_before_map[&(m, name)];
            let q = &qual_by_member[&m];
            check_gains_against_allowed(
                session,
                edited_lookup,
                existing_dests,
                m,
                name,
                &q.keys,
                &def_before.iter().map(|&(d, _)| d).collect::<HashSet<_>>(),
            )?;
            check_default_args_for_member(
                session,
                m,
                name,
                def_before,
                None,
                &q.keys,
                &q.after_pos,
            )?;
        }
    } else {
        let any_enclosing = refs.get(members[0]).enclosing.unwrap_or(ast.tu);
        for row in &rows {
            let is_failure = row.entity.is_none();

            // Replay original row ADL (at end of TU for route verification, and
            // at the definition site `start` to conservatively bound candidates
            // guaranteed to be in `ADL_r` at every point of instantiation).
            let mut row_adl_end: HashMap<DeclName, AdlPair> = HashMap::new();
            let mut row_adl_at_start_fns: Vec<DeclId> = Vec::new();
            if searched[0].search_adl {
                let (before_entries, before_fns) = match row.adl {
                    Some(adl_id) => {
                        let adl_set = refs.adl_set_of(adl_id);
                        let orig_ns: Vec<NsRef> =
                            adl_set.namespaces().iter().map(|&n| NsRef::Real(n)).collect();
                        let entries = original_lookup
                            .adl_lookup_at_end(any_enclosing, &orig_ns, adl_set.classes(), name)
                            .map_err(|_| R::NoEvidence(N::AssociatedSet))?;
                        let fns = entries_fn_keys(ast, &entries);
                        if !fns.is_empty() {
                            any_row_had_adl = true;
                        }
                        let q_entry = &qual_by_member[&row.entry];
                        let at_start_lookups = original_lookup
                            .adl_candidates_at(q_entry.start, q_entry.enclosing, &orig_ns, name)
                            .map_err(|_| R::NoEvidence(N::AssociatedSet))?;
                        for pos in &at_start_lookups {
                            if let NsLookupResult::Found(es) = &pos.found {
                                row_adl_at_start_fns.extend(entries_fn_keys(ast, es));
                            }
                        }
                        row_adl_at_start_fns.sort_unstable();
                        row_adl_at_start_fns.dedup();
                        (entries, fns)
                    }
                    None => (Vec::new(), Vec::new()),
                };
                row_adl_end.insert(
                    name,
                    AdlPair {
                        before_entries,
                        before_fns: before_fns.clone(),
                        after_fns: Vec::new(),
                    },
                );
                verify_row_adl_replay(
                    ast,
                    refs,
                    row,
                    SiteKind::NamedCall,
                    &searched,
                    &def_before_map,
                    &row_adl_end,
                )
                .map_err(map_dep_refusal)?;
            } else {
                verify_row_ordinary_replay(
                    ast,
                    row,
                    SiteKind::NamedCall,
                    &searched,
                    &def_before_map,
                )
                .map_err(map_dep_refusal)?;
            }

            // Selection kept: compare exact canonical declaration (`DeclId`).
            if !is_failure {
                let entity = row.entity.ok_or(R::NoEvidence(N::RecordMismatch))?;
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
                    return Err(R::SelectedLost {
                        row: row.id,
                        selected: canonical_fn_key(ast, entity),
                    });
                }

                let selected = canonical_fn_key(ast, entity);
                let mut has_route = false;
                for rt in row.routes {
                    if canonical_fn_key(ast, rt.found) != selected {
                        return Err(R::NoEvidence(N::RecordMismatch));
                    }
                    match rt.kind {
                        RouteKind::Ordinary { .. }
                        | RouteKind::AdlNamespace { .. }
                        | RouteKind::AdlFriend { .. } => has_route = true,
                        _ => return Err(R::NoEvidence(N::RecordMismatch)),
                    }
                }
                if !has_route {
                    return Err(R::NoEvidence(N::RecordMismatch));
                }
                let kept_all_members =
                    members.iter().all(|&m| qual_by_member[&m].fns.contains(&selected));
                if !kept_all_members {
                    return Err(R::SelectedLost { row: row.id, selected });
                }
            }

            // No candidate gained outside `C_r = Def ∪ ADL_at_start(r)` (plus
            // `selected` itself if found via a recorded non-hidden-friend route
            // that is already in `Q`, which is guaranteed to have been in `C_r`
            // because `r` selected it!).
            let mut admissible: HashSet<DeclId> =
                def_before_map[&(row.entry, name)].iter().map(|&(d, _)| d).collect();
            admissible.extend(row_adl_at_start_fns.iter().copied());
            if let Some(entity) = row.entity {
                admissible.insert(canonical_fn_key(ast, entity));
            }
            for &m in &members {
                let q = &qual_by_member[&m];
                check_gains_against_allowed(
                    session,
                    edited_lookup,
                    existing_dests,
                    m,
                    name,
                    &q.keys,
                    &admissible,
                )?;
                check_default_args_for_member(
                    session,
                    m,
                    name,
                    &def_before_map[&(m, name)],
                    Some(row),
                    &q.keys,
                    &q.after_pos,
                )?;
            }

            // Failed resolution row: no narrowing permitted (`Q` must preserve
            // the full original candidate set `Def ∪ ADL_end(r)`).
            if is_failure {
                let mut orig_all: Vec<DeclId> =
                    def_before_map[&(row.entry, name)].iter().map(|&(d, _)| d).collect();
                if let Some(pair) = row_adl_end.get(&name) {
                    orig_all.extend_from_slice(&pair.before_fns);
                }
                orig_all.sort_unstable();
                orig_all.dedup();
                for &m in &members {
                    if qual_by_member[&m].fns != orig_all {
                        return Err(R::NoEvidence(N::FailedResolutionNarrowed));
                    }
                }
            }

            verified_rows.push(row.id);
        }
    }

    // Step 6: Compute lost definition candidates and certify scope
    // (`AllInstantiations` vs `RecordedRows`).
    let mut lost_definition = Vec::new();
    let mut all_members_match_def = true;
    for &m in &members {
        let def_before = &def_before_map[&(m, name)];
        let q = &qual_by_member[&m];
        let mut def_fns: Vec<DeclId> = def_before.iter().map(|&(d, _)| d).collect();
        def_fns.sort_unstable();
        def_fns.dedup();
        if def_fns.is_empty() || q.fns != def_fns {
            all_members_match_def = false;
        }
        for &(decl, found) in def_before {
            if !q.fns.contains(&decl) {
                lost_definition.push(LostDefinition { member: m, name, decl, found });
            }
        }
    }
    lost_definition.sort_unstable();
    lost_definition.dedup();

    let all_members_no_adl = !any_row_had_adl
        && members.iter().all(|&m| {
            member_adl_proved_empty(session, original_lookup, m, name, qual_by_member[&m].enclosing)
        });

    let adl_scope = if all_members_match_def && all_members_no_adl {
        AdlScope::AllInstantiations
    } else if rows.is_empty() {
        return Err(R::NoRecordedRows);
    } else {
        AdlScope::RecordedRows
    };

    let qualified: Vec<QualifiedCandidate> =
        first_qual_keys.iter().map(|&(decl, found)| QualifiedCandidate { decl, found }).collect();

    Ok(DependentRespellCert {
        qualified,
        lost_definition,
        adl_scope,
        verified_rows,
        template_id_basis,
    })
}

fn classify_respell_site(ast: &Ast, site: WrittenRefId) -> bool {
    let refs = &ast.written_refs;
    if site.index() >= refs.len() {
        return false;
    }
    let row = refs.get(site);
    if row.role != RefRole::Expr
        || row.flags & REF_DEPENDENT == 0
        || row.flags & (REF_MEMBER | REF_INEXACT | REF_UNRESOLVED) != 0
        || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0
        || row.entity.is_some()
        || row.qualifier.link() != QualLink::None
    {
        return false;
    }
    let Some(def) = refs.found_at_definition(site) else {
        return false;
    };
    if !found_set_is_valid_def(ast, def) {
        return false;
    }
    row.extra_flags & REF_DEPENDENT_CALL != 0
        || (row.adl_reach() == Some(AdlReach::None) && !def.is_empty())
}

fn collect_named_identifier(
    session: &RequalSession<'_, '_>,
    members: &[WrittenRefId],
) -> Result<(DeclName, Symbol, bool), DependentRespellRefusal> {
    use DependentRespellRefusal as R;
    use NoEvidenceReason as N;

    let refs = &session.ast.written_refs;
    let mut common: Option<(DeclName, Symbol, bool)> = None;
    for &m in members {
        let row = refs.get(m);
        let tokens = lex_written_name(session, row.range, row.range.hi)
            .map_err(|_| R::NoEvidence(N::NotASite))?;
        let sym = match tokens.as_slice() {
            [tok] => match tok.kind {
                TokKind::Identifier(sym) => sym,
                _ => return Err(R::NoEvidence(N::NotASite)),
            },
            _ => return Err(R::NoEvidence(N::NotASite)),
        };
        let adl = refs.found_at_definition(m).is_some_and(|s| s.adl());
        let triple = (DeclName::ident(sym), sym, adl);
        if let Some(prev) = common
            && prev != triple
        {
            return Err(R::NoEvidence(N::RecordMismatch));
        }
        common = Some(triple);
    }
    common.ok_or(R::NoEvidence(N::NotASite))
}

fn check_respell_shape(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    member: WrittenRefId,
    name: DeclName,
    pos: &PositionedLookup,
) -> Result<Vec<(DeclId, DeclId)>, DependentRespellRefusal> {
    use DependentRespellRefusal as R;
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

fn check_qualified_template_id(
    session: &RequalSession<'_, '_>,
    rec: &TemplateIdRecognition,
    observer: TemplateIdObserver,
    after_pos: Option<&PositionedLookup>,
) -> Result<(), DependentRespellRefusal> {
    use DependentRespellRefusal as R;
    use TemplateIdParseRefusal as T;

    if !rec.langle.is_valid() || !rec.rangle.is_valid() || !rec.name_span.lo.is_valid() {
        return Err(R::TemplateIdBasis(T::NoEvidence));
    }
    if !rec.name_span.lo.is_file() || !rec.langle.is_file() || !rec.rangle.is_file() {
        return Err(R::TemplateIdBasis(T::MacroSite));
    }
    template_id::check_observer_language_mode(session, rec, observer)
        .map_err(R::TemplateIdBasis)?;

    match rec.basis {
        TemplateIdRecognitionBasis::ErrorRecovery => {
            return Err(R::TemplateIdBasis(T::ErrorRecovery));
        }
        TemplateIdRecognitionBasis::LookupFoundTemplate { kind, .. } => {
            if kind != TemplateDeclKind::Function {
                return Err(R::TemplateIdBasis(T::IncompatibleTemplateKind));
            }
        }
        TemplateIdRecognitionBasis::AssumedTemplate { .. } => {}
        TemplateIdRecognitionBasis::SpliceTemplate
        | TemplateIdRecognitionBasis::DependentMember
        | TemplateIdRecognitionBasis::QualifiedMemberOfKnownTemplate { .. }
        | TemplateIdRecognitionBasis::ExplicitTemplateKeyword { .. }
        | TemplateIdRecognitionBasis::InjectedClassName { .. }
        | TemplateIdRecognitionBasis::ClassMemberTemplate { .. } => {
            return Err(R::TemplateIdBasis(T::DependentRecognition));
        }
    }

    let Some(after) = after_pos else {
        return Err(R::TemplateIdBasis(T::NoTemplateFound));
    };
    // Qualified template-ids NEVER use `[temp.names]/3` (P0846) assumed
    // template parsing (neither in C++17 nor in C++20+).
    template_id::check_non_assumed_found_after(session.ast, TemplateDeclKind::Function, after)
        .map_err(R::TemplateIdBasis)?;

    if let NsLookupResult::Found(entries) = &after.found {
        for e in entries {
            if let Some(req) = template_id::required_std_for_decl(session.ast, e.decl)
                && observer.std < req
            {
                return Err(R::TemplateIdBasis(T::UnsupportedLanguageMode));
            }
        }
    }
    Ok(())
}

fn check_gains_against_allowed(
    session: &RequalSession<'_, '_>,
    edited_lookup: &NamespaceLookupAt<'_, '_>,
    existing_dests: &HashSet<DeclId>,
    member: WrittenRefId,
    name: DeclName,
    qual_keys: &[(DeclId, DeclId)],
    allowed_fns: &HashSet<DeclId>,
) -> Result<(), DependentRespellRefusal> {
    use DependentRespellRefusal as R;

    let gained: Vec<(DeclId, DeclId)> =
        qual_keys.iter().copied().filter(|&(decl, _)| !allowed_fns.contains(&decl)).collect();
    if gained.is_empty() {
        return Ok(());
    }
    if let Some(&(decl, found)) = gained.iter().find(|&&(_, found)| {
        is_existing_destination_gain(session, edited_lookup, existing_dests, found)
    }) {
        return Err(R::GainedExisting { member, name, decl, found });
    }
    let (decl, found) = gained[0];
    Err(R::Gained { member, name, decl, found })
}

/// Checks default-argument scope consistency (`[dcl.fct.default]/4, /9`,
/// `[over.match.best]/4`) and default-argument / default-template-argument
/// safety when switching between `UsingShadow` and direct declarations.
fn check_default_args_for_member(
    session: &RequalSession<'_, '_>,
    _member: WrittenRefId,
    name: DeclName,
    def_before: &[(DeclId, DeclId)],
    row: Option<&RowData<'_>>,
    qual_keys: &[(DeclId, DeclId)],
    after_pos: &PositionedLookup,
) -> Result<(), DependentRespellRefusal> {
    use DependentRespellRefusal as R;

    let ast = session.ast;
    let plain = session.cf.is_empty() && !session.opening_split;

    for &(decl, after_found) in qual_keys {
        // Collect all original `found` declarations through which `decl` was
        // reached (from `def_before` and, if present, from `row.routes`).
        let mut orig_founds: Vec<DeclId> =
            def_before.iter().filter_map(|&(d, f)| (d == decl).then_some(f)).collect();
        if let Some(r) = row {
            for rt in r.routes {
                if canonical_fn_key(ast, rt.found) == decl {
                    let f = if ast.decls.get(rt.found).kind() == DeclKind::UsingShadow {
                        rt.found
                    } else {
                        ast.first(rt.found)
                    };
                    if !orig_founds.contains(&f) {
                        orig_founds.push(f);
                    }
                }
            }
        }

        // 1. Scattered declarations across >1 scope (`extern "C"` in two
        //    namespaces, or block-scope `extern`).
        if default_args::has_scattered_declarations(ast, decl) {
            if orig_founds.is_empty() {
                return Err(R::InvalidSpelling(RequalReason::QualifierUnstable));
            }
            let scope = default_args::default_argument_scope(ast, orig_founds[0]);
            if orig_founds.iter().any(|&f| default_args::default_argument_scope(ast, f) != scope)
                || default_args::default_argument_scope(ast, after_found) != scope
            {
                return Err(R::InvalidSpelling(RequalReason::QualifierUnstable));
            }
            if after_pos.namespace.is_none() {
                return Err(R::InvalidSpelling(RequalReason::QualifierUnstable));
            }
            if default_args::namespace_scopes(ast, decl) == [scope] {
                if !plain {
                    session.projected_owner(decl).map_err(R::InvalidSpelling)?;
                }
            } else {
                let Some(NsRef::Real(target)) = after_pos.namespace.filter(|_| plain) else {
                    return Err(R::InvalidSpelling(RequalReason::QualifierUnstable));
                };
                let reached = default_args::reached_scopes(ast, target, name, decl)
                    .map_err(R::InvalidSpelling)?;
                if reached.iter().any(|&other| other != scope) {
                    return Err(R::InvalidSpelling(RequalReason::QualifierUnstable));
                }
            }
        }

        // 2. Switching between a `UsingShadow` and direct lookup (or a
        //    different `UsingShadow`) can change visible default function
        //    arguments or default template arguments added by a later
        //    redeclaration (`[dcl.fct.default]/9`).
        let found_changed =
            orig_founds.is_empty() || orig_founds.iter().any(|&orig_f| orig_f != after_found);
        if found_changed && has_any_default_arg_or_template_default(ast, decl) {
            return Err(R::InvalidSpelling(RequalReason::QualifierUnstable));
        }
    }
    Ok(())
}

fn has_any_default_arg_or_template_default(ast: &Ast, first: DeclId) -> bool {
    for r in ast.redecls_of(first) {
        if ast.decls.get(r).has(DeclFlags::INVALID) {
            continue;
        }
        if let Some(f) = ast.decls.function(r)
            && ast.lists.iter::<DeclId>(f.params).any(|p| {
                ast.decls.param(p).is_some_and(|pd| {
                    pd.default_arg.is_some() || pd.flags & ParamData::DEFAULT_ARG_PENDING != 0
                })
            })
        {
            return true;
        }
        if let Some(ti) = ast.template_info(r) {
            let tpl = ast.templates.param_list(ti.params);
            if ast.lists.iter::<DeclId>(tpl.params).any(|tp| {
                ast.templates.defaults.get(tp).is_some()
                    || ast.templates.inherited_defaults.get(tp).is_some()
            }) {
                return true;
            }
            if let Some(pat) = ti.pattern
                && let Some(f) = ast.decls.function(pat)
                && ast.lists.iter::<DeclId>(f.params).any(|p| {
                    ast.decls.param(p).is_some_and(|pd| {
                        pd.default_arg.is_some() || pd.flags & ParamData::DEFAULT_ARG_PENDING != 0
                    })
                })
            {
                return true;
            }
        }
    }
    false
}

/// Proves whether ADL for `member` contributes no candidate across all
/// instantiations:
/// - `AdlReach::None` (no written argument, parenthesized callee, or non-call
///   dependent function reference such as `&f<T>`): always `true`.
/// - `AdlReach::Fixed`: `true` ONLY when the pattern `CallExpr` is recovered
///   uniquely, its written arguments yield a complete associated set with no
///   incomplete classes, and original end-of-TU ADL lookup over those
///   associated namespaces (including inline closure) and associated classes
///   (including hidden friends) returns zero function candidates.
/// - `AdlReach::Dependent` or `None` (no reach record): always `false`.
fn member_adl_proved_empty(
    session: &RequalSession<'_, '_>,
    original_lookup: &NamespaceLookupAt<'_, '_>,
    member: WrittenRefId,
    name: DeclName,
    enclosing: DeclId,
) -> bool {
    let ast = session.ast;
    let row = ast.written_refs.get(member);
    match row.adl_reach() {
        Some(AdlReach::None) => true,
        Some(AdlReach::Fixed) => {
            let Some(Some(call_expr)) = dep_state(session).call_by_entry(ast).get(&member).copied()
            else {
                return false;
            };
            let Some(assoc) = collect_fixed_call_assoc(ast, call_expr) else {
                return false;
            };
            if assoc.namespaces.is_empty() && assoc.classes.is_empty() {
                return true;
            }
            let orig_ns: Vec<NsRef> = assoc.namespaces.iter().map(|&n| NsRef::Real(n)).collect();
            let Ok(entries) =
                original_lookup.adl_lookup_at_end(enclosing, &orig_ns, &assoc.classes, name)
            else {
                return false;
            };
            entries_fn_keys(ast, &entries).is_empty()
        }
        Some(AdlReach::Dependent) | None => false,
    }
}

/// Computes the complete associated set for the written arguments of a
/// `Fixed`-reach dependent `CallExpr`, returning `None` (fail closed) whenever
/// any argument is dependent, incomplete, uninstantiated, or has a
/// forward-declared class without a definition in this unit.
fn collect_fixed_call_assoc(ast: &Ast, call: ExprId) -> Option<AssocSet> {
    let exprs = &ast.exprs;
    if exprs.get(call).kind() != ExprKind::CallExpr {
        return None;
    }
    let mut assoc = AssocSet::default();
    let meta = || std_meta(ast);
    for arg in ast.lists.iter::<ExprId>(exprs.call_args(call)) {
        let mut x = ignore_parens(ast, arg);
        let kind = exprs.get(x).kind();
        if kind == ExprKind::PackExpansionExpr {
            return None;
        }
        // `[basic.lookup.argdep]/2`: a braced-init-list argument has no
        // associated namespaces or entities. Still verify no nested element is
        // type-dependent or a pack expansion.
        if kind == ExprKind::InitListExpr {
            if init_list_has_dependent_item(ast, x, 0) {
                return None;
            }
            continue;
        }
        // Overload-set argument (`&g` or `g`, `[basic.lookup.argdep]/3.8`).
        if kind == ExprKind::UnaryOperator && exprs.unary_op(x) == UnaryOp::AddrOf {
            let sub = ignore_parens(ast, exprs.operand(x));
            if exprs.get(sub).kind() == ExprKind::UnresolvedLookupExpr {
                x = sub;
            }
        }
        let n = exprs.get(x);
        if n.kind() == ExprKind::UnresolvedLookupExpr {
            let decls = ast.unresolved_decls(x);
            if decls.is_empty() {
                return None;
            }
            for d in decls {
                let raw = ast.strip_shadow(d);
                let pat = ast.template_info(raw).and_then(|t| t.pattern).unwrap_or(raw);
                let ty = ast.decls.get(pat).ty()?;
                if ast.types.is_dependent(ty) {
                    return None;
                }
                add_type_associated_concrete(ast, ty, &mut assoc, 0, &meta);
            }
            continue;
        }
        let ty = n.ty();
        if ast.types.is_dependent(ty) {
            return None;
        }
        add_type_associated_concrete(ast, ty, &mut assoc, 0, &meta);
    }

    if !assoc.is_complete() {
        return None;
    }
    // Plain forward-declared classes without a definition in this unit could
    // be completed elsewhere with base classes (adding associated namespaces)
    // or hidden friends; fail closed so `AllInstantiations` is never claimed.
    for &c in &assoc.classes {
        ast.definition(c)?;
    }
    Some(assoc)
}

fn ignore_parens(ast: &Ast, mut e: ExprId) -> ExprId {
    for _ in 0..32 {
        if ast.exprs.get(e).kind() == ExprKind::ParenExpr {
            e = ast.exprs.operand(e);
        } else {
            break;
        }
    }
    e
}

fn init_list_has_dependent_item(ast: &Ast, e: ExprId, depth: u32) -> bool {
    if depth > 32 {
        return true;
    }
    let exprs = &ast.exprs;
    for item in ast.lists.iter::<ExprId>(exprs.init_list_inits(e)) {
        let n = exprs.get(item);
        if n.kind() == ExprKind::PackExpansionExpr {
            return true;
        }
        if n.kind() == ExprKind::InitListExpr {
            if init_list_has_dependent_item(ast, item, depth + 1) {
                return true;
            }
        } else if ast.types.is_dependent(n.ty()) {
            return true;
        }
    }
    false
}

fn map_dep_refusal(r: DependentSiteRefusal) -> DependentRespellRefusal {
    use DependentRespellRefusal as R;
    match r {
        DependentSiteRefusal::NoEvidence(n) => R::NoEvidence(n),
        DependentSiteRefusal::TemplateIdBasis(t) => R::TemplateIdBasis(t),
        DependentSiteRefusal::SelectedLost { row, selected } => R::SelectedLost { row, selected },
        DependentSiteRefusal::ShapeChanged { member, name, decl } => {
            R::ShapeChanged { member, name, decl }
        }
        DependentSiteRefusal::Gained { member, name, decl, found } => {
            R::Gained { member, name, decl, found }
        }
        DependentSiteRefusal::GainedExisting { member, name, decl, found } => {
            R::GainedExisting { member, name, decl, found }
        }
        DependentSiteRefusal::LayoutNotRecorded => R::LayoutNotRecorded,
        DependentSiteRefusal::AdlGained { .. }
        | DependentSiteRefusal::RewriteTargetChanged { .. } => {
            R::NoEvidence(NoEvidenceReason::RecordMismatch)
        }
    }
}
