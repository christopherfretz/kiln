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
use kiln_ast::lookup::{NsLookupEntry, NsLookupResult};
use kiln_ast::names::{DeclName, DeclNameView, OverloadedOperator as OO};
use kiln_ast::ns_lookup::{NamespaceLookupAt, NsRef};
use kiln_ast::written_refs::{
    AdlSet, QualLink, REF_BUILTIN, REF_DEPENDENT, REF_INEXACT, REF_MEMBER, REF_UNRESOLVED,
    REF_WOULD_BE_DEPENDENT, ROUTES_AMBIGUOUS, RefLookup, RefRole, RouteKind, RouteState,
    SEARCH_ADL, SEARCH_UNQUALIFIED, WrittenRef, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::scopes::{ScopeSet, scope_set};
use super::{
    RequalReason, RequalSession, check_source_site, has_redirected_namespace_opening,
    is_function_name, lookup_refusal,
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
