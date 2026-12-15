//! As-written lookup verification for operator expressions (`RefRole::Operator`,
//! `[over.match.oper]/3-4`, `[basic.lookup.argdep]`) and user-defined literal
//! suffixes (`RefRole::UdSuffix`, `[lex.ext]`, `[over.literal]`) (WP-5174).
//!
//! Neither an operator token (`a + b`, `a != b`, `co_await x`) nor a ud-suffix
//! (`42_km`, `"hi"_s`) can accept an in-place namespace qualifier, so any
//! request that adds or replaces a qualifier refuses with
//! [`RequalReason::NoNameToken`]. An as-written query (`replaced == 0`,
//! `rooted == false`, `target == NsRef::Real(ast.tu)`, or
//! `respell_admissible_projected(..., 0, false)`) certifies `Ok(vec![])` when
//! post-edit lookup preserves the selected non-member function without gaining
//! any candidate outside the pre-edit candidate set (and, for C++20 rewritten
//! equality comparisons, preserves `[over.match.oper]/4` `operator!=`
//! suppression), and otherwise returns a closed [`RequalReason`].

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::lookup::{LookupKind, NsLookupEntry, NsLookupResult};
use kiln_ast::names::{DeclName, DeclNameView, OverloadedOperator as OO};
use kiln_ast::ns_lookup::{
    NamespaceLookupAt, NsRef, SplitDirectiveId, SplitOperatorCandidate, SplitOperatorLookup,
};
use kiln_ast::written_refs::{
    AdlSet, FOUND_DEPENDENT_BASE, FOUND_UNRESOLVED_USING, QualLink, REF_BUILTIN, REF_DEPENDENT,
    REF_INEXACT, REF_MEMBER, REF_UNRESOLVED, REF_WOULD_BE_DEPENDENT, ROUTES_AMBIGUOUS, RefLookup,
    RefRole, RouteKind, RouteState, SEARCH_ADL, SEARCH_MEMBER_REVERSED, SEARCH_UNQUALIFIED,
    WrittenRef, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::dependent_site::{is_ns_scope_function, non_member_functions_correspond};
use super::scopes::{ScopeSet, scope_set};
use super::{
    FoundKey, RequalReason, RequalSession, check_source_site, found_key,
    has_redirected_namespace_opening, is_function_name, lookup_refusal,
};

const CHAIN_BOUND: usize = 256;

/// Checks an as-written `RefRole::Operator` or `RefRole::UdSuffix` row.
///
/// Any request that would insert or replace a qualifier (`replaced != 0`,
/// `rooted`, or `target != NsRef::Real(ast.tu)`) refuses with
/// [`RequalReason::NoNameToken`].
pub(super) fn check_operator_or_ud_suffix(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    target: NsRef,
    rooted: bool,
    proposed: Option<&[Symbol]>,
) -> Result<Vec<Symbol>, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    if replaced != 0 || rooted || target != NsRef::Real(ast.tu) || proposed.is_some() {
        return Err(R::NoNameToken);
    }
    let refs = &ast.written_refs;
    let row = refs.get(id);
    if row.flags & REF_DEPENDENT != 0 || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0 {
        return Err(R::DependentName);
    }
    if row.flags & (REF_UNRESOLVED | REF_INEXACT) != 0 {
        return Err(R::NoEvidence);
    }
    if row.flags & (REF_BUILTIN | REF_MEMBER) != 0 {
        return Err(R::NotNamespaceMember);
    }
    match row.how {
        RefLookup::Injected => return Err(R::InjectedClassName),
        RefLookup::Member | RefLookup::Builtin => return Err(R::NotNamespaceMember),
        RefLookup::Qualified => return Err(R::UnsupportedForm),
        RefLookup::None => return Err(R::NoEvidence),
        RefLookup::Unqualified | RefLookup::Adl | RefLookup::Both => {}
    }
    if row.qualifier.link() != QualLink::None {
        return Err(R::UnsupportedForm);
    }
    if !row.range.lo.is_file() || !row.range.hi.is_file() {
        return Err(R::InsideMacroInvocation);
    }
    let (_, lo, _) = session.sm.editable_file_range(row.range).ok_or(R::NoNameToken)?;
    let base = Loc::from_raw(row.range.lo.to_raw() - lo);
    check_source_site(session, row.range, base)?;
    let start = row.range.lo;

    let scopes = scope_set(session, row, None, start, false, &[])?;
    let edited_lookup = session.edited_lookup()?;
    let original_lookup = session.original_lookup()?;
    let edit_at = edited_lookup.edit_site(start, scopes.first).map_err(|_| R::NoEvidence)?;
    if has_redirected_namespace_opening(session, edit_at)?
        || (edit_at != start && has_redirected_namespace_opening(session, start)?)
    {
        return Err(R::NoEvidence);
    }

    match row.role {
        RefRole::UdSuffix => {
            check_ud_suffix(session, id, row, start, &scopes, original_lookup, edited_lookup)?;
        }
        RefRole::Operator => {
            check_operator(session, id, row, start, &scopes, original_lookup, edited_lookup)?;
        }
        _ => return Err(R::UnsupportedForm),
    }
    edited_lookup.check_added_conflicts().map_err(lookup_refusal)?;
    Ok(Vec::new())
}

/// Checks a user-defined literal suffix (`[lex.ext]`, `[over.literal]`):
/// unqualified lookup only (never ADL), requiring `selected ⊆ after ⊆ before`
/// in every applicable scope.
fn check_ud_suffix(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    row: &WrittenRef,
    start: Loc,
    scopes: &ScopeSet,
    original_lookup: &NamespaceLookupAt<'_, '_>,
    edited_lookup: &NamespaceLookupAt<'_, '_>,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let refs = &ast.written_refs;
    if row.how != RefLookup::Unqualified {
        return Err(R::NoEvidence);
    }
    let entity = row.entity.ok_or(R::NotNamespaceMember)?;
    let selected = canonical_fn_key(ast, entity);
    let selected_decl = ast.decls.get(selected);
    if !is_function_name(selected_decl.kind())
        || matches!(selected_decl.kind(), DeclKind::CXXMethod | DeclKind::CXXConversion)
    {
        return Err(R::NotNamespaceMember);
    }
    let name = selected_decl.name();
    if !matches!(ast.names.view(name), DeclNameView::LiteralOperator(_)) {
        return Err(R::NoEvidence);
    }
    if refs.route_state(id) != RouteState::Complete || refs.route_flags(id) & ROUTES_AMBIGUOUS != 0
    {
        return Err(R::NoEvidence);
    }
    let routes = refs.routes(id);
    if routes.is_empty() {
        return Err(R::NoEvidence);
    }
    for route in routes {
        match route.kind {
            RouteKind::Ordinary { scope, .. }
                if matches!(
                    ast.decls.get(scope).kind(),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                ) => {}
            _ => return Err(R::NoEvidence),
        }
        if canonical_fn_key(ast, route.found) != selected {
            return Err(R::NoEvidence);
        }
    }
    // Fail closed if the literal operator itself is split across namespaces or
    // removed without re-addition.
    edited_lookup.projected_owner(selected).map_err(lookup_refusal)?.ok_or(R::QualifierUnstable)?;

    for enclosing in scopes.iter() {
        let before_res = original_lookup
            .lookup_operator_unqualified(start, enclosing, name)
            .map_err(|_| R::NoEvidence)?;
        let before = lookup_fn_keys(ast, &before_res.found, R::NoEvidence)?;
        if !before.contains(&selected) {
            return Err(R::NoEvidence);
        }
        let after_res = edited_lookup
            .lookup_operator_unqualified(start, enclosing, name)
            .map_err(lookup_refusal)?;
        let after = lookup_fn_keys(ast, &after_res.found, R::QualifierUnstable)?;
        if !after.contains(&selected) || after.iter().any(|k| !before.contains(k)) {
            return Err(R::QualifierUnstable);
        }
    }
    Ok(())
}

/// Checks a non-member overloaded operator expression (`[over.match.oper]/3-4`,
/// `[basic.lookup.argdep]`): verifies every searched operator name (including
/// C++20 rewrite targets) across both unqualified lookup (ignoring class
/// members) and projected ADL, plus `[over.match.oper]/4` `operator!=`
/// rewrite-target suppression stability.
#[allow(
    clippy::too_many_lines,
    reason = "single operator verification covering unqualified lookup, ADL, and C++20 rewrites"
)]
fn check_operator(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    row: &WrittenRef,
    start: Loc,
    scopes: &ScopeSet,
    original_lookup: &NamespaceLookupAt<'_, '_>,
    edited_lookup: &NamespaceLookupAt<'_, '_>,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let refs = &ast.written_refs;
    let entity = row.entity.ok_or(R::NotNamespaceMember)?;
    let selected = canonical_fn_key(ast, entity);
    let selected_decl = ast.decls.get(selected);
    if !is_function_name(selected_decl.kind())
        || matches!(selected_decl.kind(), DeclKind::CXXMethod | DeclKind::CXXConversion)
    {
        return Err(R::NotNamespaceMember);
    }
    let selected_name = selected_decl.name();
    if !matches!(ast.names.view(selected_name), DeclNameView::Operator(_)) {
        return Err(R::NoEvidence);
    }
    if refs.route_state(id) != RouteState::Complete || refs.route_flags(id) & ROUTES_AMBIGUOUS != 0
    {
        return Err(R::NoEvidence);
    }
    let routes = refs.routes(id);
    if routes.is_empty() {
        return Err(R::NoEvidence);
    }
    for route in routes {
        match route.kind {
            RouteKind::Ordinary { scope, .. }
                if matches!(
                    ast.decls.get(scope).kind(),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                ) => {}
            RouteKind::AdlNamespace { .. } | RouteKind::AdlFriend { .. } => {}
            _ => return Err(R::NoEvidence),
        }
        if canonical_fn_key(ast, route.found) != selected {
            return Err(R::NoEvidence);
        }
    }

    let search = refs.search(id).ok_or(R::NoEvidence)?;
    if search.per_instantiation() {
        return Err(R::DependentName);
    }
    let searched: Vec<_> = search.names().collect();
    if !searched.iter().any(|&(oo, bits, _)| {
        DeclName::operator(oo) == selected_name && bits & (SEARCH_UNQUALIFIED | SEARCH_ADL) != 0
    }) {
        return Err(R::NotNamespaceMember);
    }

    // Verify the selected operator function itself has one projected namespace
    // (catching split redeclarations of both ordinary operators and hidden friends).
    let _ = projected_namespace_of_fn(ast, edited_lookup, selected)?;

    let needs_adl = searched.iter().any(|&(_, bits, _)| bits & SEARCH_ADL != 0);
    let adl_set = if needs_adl { Some(refs.adl_set(id).ok_or(R::NoEvidence)?) } else { None };
    let assoc_after = match adl_set {
        Some(set) => project_adl_namespaces(session, edited_lookup, set)?,
        None => Vec::new(),
    };
    let assoc_classes: &[DeclId] = adl_set.map_or(&[], AdlSet::classes);

    for enclosing in scopes.iter() {
        let mut selected_found_after = false;
        for &(op_oo, bits, adl_before_id) in &searched {
            if bits & (SEARCH_UNQUALIFIED | SEARCH_ADL) == 0 {
                continue;
            }
            let op_name = DeclName::operator(op_oo);

            // 1. Pre-edit non-member candidate set: U_before ∪ A_before.
            let mut before_union = Vec::new();
            if bits & SEARCH_UNQUALIFIED != 0 {
                let before_res = original_lookup
                    .lookup_operator_unqualified(start, enclosing, op_name)
                    .map_err(|_| R::NoEvidence)?;
                before_union.extend(lookup_fn_keys(ast, &before_res.found, R::NoEvidence)?);
            }
            if bits & SEARCH_ADL != 0 {
                let adl_id = adl_before_id.ok_or(R::NoEvidence)?;
                for elem in refs.found_set(adl_id).decls {
                    before_union.push(canonical_fn_key(ast, elem.decl));
                }
            }
            before_union.sort_unstable();
            before_union.dedup();
            if op_name == selected_name && !before_union.contains(&selected) {
                return Err(R::NoEvidence);
            }

            // 2. Post-edit non-member candidate set: U_after ∪ A_after.
            let mut after_union = Vec::new();
            if bits & SEARCH_UNQUALIFIED != 0 {
                let after_res = edited_lookup
                    .lookup_operator_unqualified(start, enclosing, op_name)
                    .map_err(lookup_refusal)?;
                after_union.extend(lookup_fn_keys(ast, &after_res.found, R::QualifierUnstable)?);
            }
            if bits & SEARCH_ADL != 0 {
                let entries = edited_lookup
                    .adl_lookup(start, enclosing, &assoc_after, assoc_classes, op_name)
                    .map_err(lookup_refusal)?;
                after_union.extend(entries_fn_keys(ast, &entries));
            }
            after_union.sort_unstable();
            after_union.dedup();

            if after_union.iter().any(|k| !before_union.contains(k)) {
                return Err(R::QualifierUnstable);
            }
            if op_name == selected_name && after_union.contains(&selected) {
                selected_found_after = true;
            }

            // 3. C++20 [over.match.oper]/4 (P2468): verify that no surviving
            // non-member `operator==` candidate gained or lost a direct
            // `operator!=` sibling in its innermost namespace.
            if op_oo == OO::EqualEqual && search.ne_scopes.is_some() {
                check_p2468_ne_stability(
                    ast,
                    original_lookup,
                    edited_lookup,
                    (start, enclosing),
                    &after_union,
                )?;
            }
        }
        if !selected_found_after {
            return Err(R::QualifierUnstable);
        }
    }
    Ok(())
}

/// Projects every associated namespace of `adl_set` to its post-edit namespace
/// using the recorded bringer entities (`[basic.lookup.argdep]/3`).
fn project_adl_namespaces(
    session: &RequalSession<'_, '_>,
    edited_lookup: &NamespaceLookupAt<'_, '_>,
    adl_set: &AdlSet,
) -> Result<Vec<NsRef>, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let plain = session.cf.is_empty() && !session.opening_split;
    let mut out = Vec::with_capacity(adl_set.namespaces().len());
    for (orig_ns, bringers) in adl_set.namespaces_with_bringers() {
        if bringers.is_empty() {
            return Err(R::NoEvidence);
        }
        for &bringer in bringers {
            let kind = ast.decls.get(bringer).kind();
            let proj = if matches!(kind, DeclKind::Namespace | DeclKind::TranslationUnit) {
                if !plain {
                    return Err(R::NoEvidence);
                }
                NsRef::Real(orig_ns)
            } else {
                let outer = top_namespace_member(ast, bringer);
                edited_lookup
                    .projected_owner(outer)
                    .map_err(lookup_refusal)?
                    .ok_or(R::QualifierUnstable)?
            };
            if !out.contains(&proj) {
                out.push(proj);
            }
        }
    }
    Ok(out)
}

/// Checks `[over.match.oper]/4`: for every surviving non-member `operator==`
/// candidate, the direct `operator!=` declarations in its projected namespace
/// must match those in its original innermost namespace.
fn check_p2468_ne_stability(
    ast: &Ast,
    original_lookup: &NamespaceLookupAt<'_, '_>,
    edited_lookup: &NamespaceLookupAt<'_, '_>,
    (start, enclosing): (Loc, DeclId),
    surviving_eq: &[DeclId],
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ne = DeclName::operator(OO::ExclaimEqual);
    let mut checked = Vec::new();
    for &eq_decl in surviving_eq {
        let orig_ns = ast.enclosing_namespace_by_ctx(eq_decl);
        let proj_ns = projected_namespace_of_fn(ast, edited_lookup, eq_decl)?;
        if checked.contains(&(orig_ns, proj_ns)) {
            continue;
        }
        checked.push((orig_ns, proj_ns));
        let before_entries = original_lookup
            .direct_namespace_lookup(start, enclosing, NsRef::Real(orig_ns), ne)
            .map_err(|_| R::NoEvidence)?;
        let after_entries = edited_lookup
            .direct_namespace_lookup(start, enclosing, proj_ns, ne)
            .map_err(lookup_refusal)?;
        let mut before_ne = entries_fn_keys(ast, &before_entries);
        let mut after_ne = entries_fn_keys(ast, &after_entries);
        before_ne.sort_unstable();
        before_ne.dedup();
        after_ne.sort_unstable();
        after_ne.dedup();
        if before_ne != after_ne {
            return Err(R::QualifierUnstable);
        }
    }
    Ok(())
}

/// Canonical lookup key for a function or function template (normalizing
/// through `UsingShadow` and template specializations to the primary template).
pub(super) fn canonical_fn_key(ast: &Ast, raw: DeclId) -> DeclId {
    let d = ast.first(ast.strip_shadow(raw));
    if let Some((_, spec)) = ast.spec_info(d) {
        return ast.first(spec.template);
    }
    ast.described_template(d).map_or(d, |t| ast.first(t))
}

fn lookup_fn_keys(
    ast: &Ast,
    found: &NsLookupResult,
    on_ambiguous: RequalReason,
) -> Result<Vec<DeclId>, RequalReason> {
    match found {
        NsLookupResult::NotFound => Ok(Vec::new()),
        NsLookupResult::Found(entries) => Ok(entries_fn_keys(ast, entries)),
        NsLookupResult::Ambiguous(_) => Err(on_ambiguous),
    }
}

pub(super) fn entries_fn_keys(ast: &Ast, entries: &[NsLookupEntry]) -> Vec<DeclId> {
    let mut keys: Vec<_> = entries
        .iter()
        .filter_map(|e| {
            let d = canonical_fn_key(ast, e.decl);
            is_function_name(ast.decls.get(d).kind()).then_some(d)
        })
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

pub(super) fn top_namespace_member(ast: &Ast, mut d: DeclId) -> DeclId {
    for _ in 0..CHAIN_BOUND {
        let Some(parent) = ast.decls.get(d).ctx() else { break };
        if matches!(ast.decls.get(parent).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
            break;
        }
        if ast.is_transparent(parent) {
            let mut next = ast.decls.get(parent).ctx();
            while let Some(c) = next.filter(|&c| ast.is_transparent(c)) {
                next = ast.decls.get(c).ctx();
            }
            if next.is_some_and(|c| {
                matches!(ast.decls.get(c).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
            }) {
                break;
            }
        }
        d = parent;
    }
    ast.first(d)
}

pub(super) fn outermost_record_decl(ast: &Ast, mut d: DeclId) -> DeclId {
    for _ in 0..CHAIN_BOUND {
        let Some(parent) = ast.decls.get(d).ctx().filter(|&c| ast.decls.record(c).is_some()) else {
            break;
        };
        d = parent;
    }
    ast.first(d)
}

/// Returns the unique projected namespace of non-member function `fn_decl`,
/// handling both ordinary namespace-scope functions and pure hidden friends.
pub(super) fn projected_namespace_of_fn(
    ast: &Ast,
    lookup: &NamespaceLookupAt<'_, '_>,
    fn_decl: DeclId,
) -> Result<NsRef, RequalReason> {
    use RequalReason as R;
    let first = ast.first(ast.strip_shadow(fn_decl));
    match lookup.projected_owner(first) {
        Ok(Some(ns)) => Ok(ns),
        Err(err) => Err(lookup_refusal(err)),
        Ok(None) => {
            let mut owner: Option<NsRef> = None;
            for r in ast.redecls_of(first) {
                if ast.decls.get(r).has(DeclFlags::INVALID) {
                    continue;
                }
                let lex = ast.decls.lexical_ctx(r).or_else(|| {
                    ast.template_info(r)
                        .and_then(|t| t.pattern)
                        .and_then(|p| ast.decls.lexical_ctx(p))
                });
                let Some(lex_cls) = lex.filter(|&c| ast.decls.record(c).is_some()) else {
                    return Err(R::QualifierUnstable);
                };
                let outer = outermost_record_decl(ast, lex_cls);
                let ns = lookup
                    .projected_owner(outer)
                    .map_err(lookup_refusal)?
                    .ok_or(R::QualifierUnstable)?;
                if owner.is_some_and(|prev| prev != ns) {
                    return Err(R::QualifierUnstable);
                }
                owner = Some(ns);
            }
            owner.ok_or(R::NotNamespaceMember)
        }
    }
}

/// Certified definition-time unqualified candidate set for one searched
/// operator name (`[temp.dep.candidate]/1`, `[over.match.oper]/3.2`,
/// `[over.match.oper]/3.4`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependentOperatorNameLookup {
    /// The searched operator name, in search order.
    pub op: OO,
    /// Whether this name is a C++20+ rewrite target (`operator==` for `!=`,
    /// `operator<=>` for `<`, `<=`, `>`, `>=`) rather than the written operator.
    pub rewritten: bool,
    /// Whether C++20+ reversed candidates apply to this name (`operator==` and
    /// `operator<=>` in C++20 and later, `[over.match.oper]/3.4.2, /3.4.4`).
    pub reversible: bool,
    /// Projected namespace in which unqualified lookup stopped, or `None` when
    /// the definition-time candidate set for this operator name is empty both
    /// before and after the projection.
    pub scope: Option<NsRef>,
    /// Certified non-member candidates in deterministic `(decl, found)` order,
    /// each carrying its concrete projected path (direct and/or `using`-directive
    /// nomination edges in effect at the lookup site).
    pub candidates: Vec<SplitOperatorCandidate>,
}

/// Certified definition-time unqualified operator lookup (`[temp.dep.candidate]/1`,
/// `[over.match.oper]/3.2`, ignoring member functions) at a dependent operator
/// `WrittenRefId` in an in-place opening-split session (WP-5209).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependentOperatorDefinitionLookup {
    /// The written operator of the dependent expression.
    pub written_op: OO,
    /// Certified definition-time lookup for each unqualified searched operator
    /// name in search order: the written operator first, followed in C++20+ by
    /// its rewrite target (`operator==` for `!=`, `operator<=>` for `<`, `<=`,
    /// `>`, `>=`).
    pub searches: Vec<DependentOperatorNameLookup>,
}

impl DependentOperatorDefinitionLookup {
    /// Iterates every certified `(searched_op, candidate)` across all searched
    /// operator names in deterministic search and candidate order.
    pub fn all_candidates(&self) -> impl Iterator<Item = (OO, &SplitOperatorCandidate)> {
        self.searches.iter().flat_map(|s| s.candidates.iter().map(move |c| (s.op, c)))
    }

    /// True when at least one certified candidate's projected path uses
    /// `directive`.
    #[must_use]
    pub fn uses_directive(&self, directive: SplitDirectiveId) -> bool {
        self.all_candidates()
            .any(|(_, cand)| cand.nominations.iter().any(|n| n.directive == directive))
    }
}

/// Typed refusal returned by
/// [`RequalSession::dependent_operator_definition_lookup`] (WP-5209).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DependentOperatorLookupRefusal {
    /// The session is not a complete in-place opening-split session.
    NotSplitSession,
    /// The row is out of range or not an eligible dependent non-member
    /// operator lookup (`RefRole::Operator`, `REF_DEPENDENT`, unqualified,
    /// with `SEARCH_PER_INSTANTIATION` and `SEARCH_UNQUALIFIED`).
    NotDependentOperator,
    /// Required definition-time or projected lookup evidence is missing,
    /// inconsistent with the recorded definition set, or failed a session /
    /// source-site / split-redeclaration guard.
    NoEvidence(RequalReason),
    /// A definition-time candidate visible before the split is no longer found
    /// after the split (for example, a paired added `using`-directive is absent
    /// or appears after the lookup site in this observer translation unit).
    CandidateLost {
        /// The searched operator name.
        op: OO,
        /// First declaration of the lost candidate.
        decl: DeclId,
        /// Original found declaration (preserving `UsingShadow` identity).
        found: DeclId,
    },
    /// Post-edit unqualified lookup gained a candidate not present in the
    /// original definition-time set.
    CandidateGained {
        /// The searched operator name.
        op: OO,
        /// First declaration of the gained candidate.
        decl: DeclId,
        /// Post-edit found declaration (preserving `UsingShadow` identity).
        found: DeclId,
    },
    /// Post-edit unqualified lookup became ambiguous or matched a non-function,
    /// non-namespace-scope declaration, or new namespace.
    LookupShapeChanged {
        /// The searched operator name.
        op: OO,
        /// First declaration of the offending declaration, when one exists.
        decl: Option<DeclId>,
    },
    /// In C++20 and later, a surviving `operator==` candidate changed its
    /// `[over.match.oper]/4` rewrite-target suppression status because its
    /// innermost namespace gained or lost a corresponding `operator!=`.
    RewriteTargetChanged {
        /// Canonical key of the affected `operator==` candidate.
        eq: DeclId,
    },
}

/// Certifies the complete ordinary definition-time unqualified candidate set
/// and concrete projected lookup path for dependent operator `id` in an
/// opening-split session (WP-5209).
#[allow(
    clippy::too_many_lines,
    reason = "single deterministic certification pipeline with strict refusal precedence"
)]
pub(super) fn dependent_operator_definition_lookup(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
) -> Result<DependentOperatorDefinitionLookup, DependentOperatorLookupRefusal> {
    use DependentOperatorLookupRefusal as R;

    session.require_forwarder_admission().map_err(R::NoEvidence)?;
    if !session.opening_split {
        return Err(R::NotSplitSession);
    }

    let ast = session.ast;
    let refs = &ast.written_refs;
    if id.index() >= refs.len() {
        return Err(R::NotDependentOperator);
    }
    let row = refs.get(id);
    if row.role != RefRole::Operator
        || row.flags & REF_DEPENDENT == 0
        || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0
        || row.qualifier.link() != QualLink::None
        || row.flags & (REF_MEMBER | REF_BUILTIN) != 0
    {
        return Err(R::NotDependentOperator);
    }
    if row.flags & (REF_INEXACT | REF_UNRESOLVED) != 0 {
        return Err(R::NoEvidence(RequalReason::NoEvidence));
    }
    let Some(search) = refs.search(id) else {
        return Err(R::NotDependentOperator);
    };
    if !search.per_instantiation() {
        return Err(R::NotDependentOperator);
    }
    let searched: Vec<(OO, bool, bool)> = search
        .names()
        .filter_map(|(oo, bits, _)| {
            (bits & SEARCH_UNQUALIFIED != 0).then_some((
                oo,
                oo != search.op,
                bits & SEARCH_MEMBER_REVERSED != 0,
            ))
        })
        .collect();
    if searched.is_empty() {
        return Err(R::NotDependentOperator);
    }

    if ast.modules.active {
        return Err(R::NoEvidence(RequalReason::NoEvidence));
    }
    let Some(found_set) = refs.found_at_definition(id) else {
        return Err(R::NoEvidence(RequalReason::NoEvidence));
    };
    if found_set.how != RefLookup::Unqualified
        || found_set.flags & (FOUND_DEPENDENT_BASE | FOUND_UNRESOLVED_USING) != 0
    {
        return Err(R::NoEvidence(RequalReason::NoEvidence));
    }
    for elem in found_set.decls {
        if !is_ns_scope_function(ast, elem.decl, elem.found) {
            return Err(R::NoEvidence(RequalReason::NoEvidence));
        }
        let elem_name = ast.decls.get(elem.decl).name();
        if !searched.iter().any(|&(oo, _, _)| DeclName::operator(oo) == elem_name) {
            return Err(R::NoEvidence(RequalReason::NoEvidence));
        }
        if let Some(routes) = refs.pattern_ord_routes(id, elem.decl) {
            for route in routes {
                match route.kind {
                    RouteKind::Ordinary { scope, .. }
                        if matches!(
                            ast.decls.get(scope).kind(),
                            DeclKind::Namespace | DeclKind::TranslationUnit
                        ) => {}
                    _ => return Err(R::NoEvidence(RequalReason::NoEvidence)),
                }
            }
        }
    }

    if !row.range.lo.is_file() || !row.range.hi.is_file() {
        return Err(R::NoEvidence(RequalReason::InsideMacroInvocation));
    }
    let (_, lo, _) =
        session.sm.editable_file_range(row.range).ok_or(R::NoEvidence(RequalReason::NoNameToken))?;
    let base = Loc::from_raw(row.range.lo.to_raw() - lo);
    check_source_site(session, row.range, base).map_err(R::NoEvidence)?;
    let start = row.range.lo;

    let scopes = scope_set(session, row, None, start, false, &[]).map_err(R::NoEvidence)?;
    let original_lookup = session.original_lookup().map_err(R::NoEvidence)?;
    let edited_lookup = session.edited_lookup().map_err(R::NoEvidence)?;
    edited_lookup.check_added_conflicts().map_err(|e| R::NoEvidence(lookup_refusal(e)))?;
    let edit_at = edited_lookup
        .edit_site(start, scopes.first)
        .map_err(|e| R::NoEvidence(lookup_refusal(e)))?;
    if has_redirected_namespace_opening(session, edit_at).map_err(R::NoEvidence)?
        || (edit_at != start
            && has_redirected_namespace_opening(session, start).map_err(R::NoEvidence)?)
    {
        return Err(R::NoEvidence(RequalReason::NoEvidence));
    }

    let mut results = Vec::with_capacity(searched.len());
    for (op_oo, rewritten, reversible) in searched {
        let op_name = DeclName::operator(op_oo);
        let mut recorded_keys = Vec::new();
        for elem in found_set.decls {
            if ast.decls.get(elem.decl).name() != op_name {
                continue;
            }
            let Some(FoundKey::Decl(decl, found)) =
                found_key(ast, original_lookup, LookupKind::Ordinary, elem.decl, elem.found)
            else {
                return Err(R::NoEvidence(RequalReason::NoEvidence));
            };
            recorded_keys.push((decl, found));
        }
        recorded_keys.sort_unstable();
        recorded_keys.dedup();

        let mut certified_lookup: Option<SplitOperatorLookup> = None;
        for enclosing in scopes.iter() {
            let before_pos = original_lookup
                .lookup_operator_unqualified(start, enclosing, op_name)
                .map_err(|e| R::NoEvidence(lookup_refusal(e)))?;
            if !before_pos.new_namespaces.is_empty() {
                return Err(R::NoEvidence(RequalReason::NoEvidence));
            }
            let mut replayed_keys = Vec::new();
            match &before_pos.found {
                NsLookupResult::NotFound => {}
                NsLookupResult::Ambiguous(_) => {
                    return Err(R::NoEvidence(RequalReason::NoEvidence));
                }
                NsLookupResult::Found(entries) => {
                    for entry in entries {
                        if !is_ns_scope_function(ast, entry.decl, entry.found) {
                            return Err(R::NoEvidence(RequalReason::NoEvidence));
                        }
                        let Some(FoundKey::Decl(decl, found)) = found_key(
                            ast,
                            original_lookup,
                            LookupKind::Ordinary,
                            entry.decl,
                            entry.found,
                        ) else {
                            return Err(R::NoEvidence(RequalReason::NoEvidence));
                        };
                        replayed_keys.push((decl, found));
                    }
                }
            }
            replayed_keys.sort_unstable();
            replayed_keys.dedup();
            if replayed_keys != recorded_keys {
                return Err(R::NoEvidence(RequalReason::NoEvidence));
            }

            let after = edited_lookup
                .split_operator_unqualified_at((start, enclosing), op_name)
                .map_err(|e| R::NoEvidence(lookup_refusal(e)))?;
            if after.ambiguous || !after.new_namespaces.is_empty() {
                return Err(R::LookupShapeChanged { op: op_oo, decl: None });
            }
            let mut after_keys = Vec::with_capacity(after.candidates.len());
            for cand in &after.candidates {
                if !is_ns_scope_function(ast, cand.decl, cand.found) {
                    return Err(R::LookupShapeChanged {
                        op: op_oo,
                        decl: Some(ast.first(ast.strip_shadow(cand.decl))),
                    });
                }
                if !cand.direct && cand.nominations.is_empty() {
                    return Err(R::NoEvidence(RequalReason::NoEvidence));
                }
                let Some(FoundKey::Decl(decl, found)) =
                    found_key(ast, edited_lookup, LookupKind::Ordinary, cand.decl, cand.found)
                else {
                    return Err(R::NoEvidence(RequalReason::NoEvidence));
                };
                after_keys.push((decl, found));
            }
            after_keys.sort_unstable();
            after_keys.dedup();

            for &(decl, found) in &recorded_keys {
                if !after_keys.contains(&(decl, found)) {
                    return Err(R::CandidateLost { op: op_oo, decl, found });
                }
            }
            for &(decl, found) in &after_keys {
                if !recorded_keys.contains(&(decl, found)) {
                    return Err(R::CandidateGained { op: op_oo, decl, found });
                }
            }

            match &certified_lookup {
                None => certified_lookup = Some(after),
                Some(prev) if prev == &after => {}
                Some(_) => return Err(R::NoEvidence(RequalReason::NoEvidence)),
            }
        }

        let certified = certified_lookup.ok_or(R::NoEvidence(RequalReason::NoEvidence))?;
        if op_oo == OO::EqualEqual && reversible {
            let mut checked = Vec::new();
            for cand in &certified.candidates {
                let eq_decl = canonical_fn_key(ast, cand.decl);
                let orig_ns = ast.enclosing_namespace_by_ctx(eq_decl);
                let proj_ns =
                    projected_namespace_of_fn(ast, edited_lookup, eq_decl).map_err(R::NoEvidence)?;
                if checked.contains(&(eq_decl, orig_ns, proj_ns)) {
                    continue;
                }
                checked.push((eq_decl, orig_ns, proj_ns));
                if !dependent_eq_rewrite_stable(
                    ast,
                    original_lookup,
                    edited_lookup,
                    scopes.first,
                    eq_decl,
                    orig_ns,
                    proj_ns,
                )
                .map_err(R::NoEvidence)?
                {
                    return Err(R::RewriteTargetChanged { eq: eq_decl });
                }
            }
        }

        results.push(DependentOperatorNameLookup {
            op: op_oo,
            rewritten,
            reversible,
            scope: certified.scope,
            candidates: certified.candidates,
        });
    }

    Ok(DependentOperatorDefinitionLookup { written_op: search.op, searches: results })
}

/// Checks `[over.match.oper]/4` rewrite-target stability at end-of-unit for one
/// non-member `operator==` candidate in a C++20+ dependent comparison.
fn dependent_eq_rewrite_stable(
    ast: &Ast,
    original_lookup: &NamespaceLookupAt<'_, '_>,
    edited_lookup: &NamespaceLookupAt<'_, '_>,
    enclosing: DeclId,
    eq_decl: DeclId,
    orig_ns: DeclId,
    proj_ns: NsRef,
) -> Result<bool, RequalReason> {
    let ne = DeclName::operator(OO::ExclaimEqual);
    let before_entries = original_lookup
        .direct_namespace_lookup_at_end(enclosing, NsRef::Real(orig_ns), ne)
        .map_err(lookup_refusal)?;
    let after_entries = edited_lookup
        .direct_namespace_lookup_at_end(enclosing, proj_ns, ne)
        .map_err(lookup_refusal)?;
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
