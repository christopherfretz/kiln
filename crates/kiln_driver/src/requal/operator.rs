//! Ordinary definition-time lookup of dependent operator expressions.

use kiln_ast::names::OverloadedOperator;
use kiln_ast::ns_lookup::{OperatorLookupRoute, SplitDirectiveStep};
use kiln_ast::written_refs::{FOUND_ADL, SEARCH_UNQUALIFIED};

use super::{
    DeclId, LookupKind, NamespaceLookupAt, NsLookupResult, NsRef, REF_DEPENDENT, REF_INEXACT,
    REF_UNRESOLVED, RefLookup, RefRole, RequalReason, RequalSession, RouteKind, WrittenRefId,
    found_key, lookup_refusal,
};

/// One ordinary definition-time candidate with a certified path in the split.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependentOperatorCandidate {
    /// The first declaration of the candidate entity.
    pub decl: DeclId,
    /// The first declaration, or the using-shadow that lookup actually found.
    pub found: DeclId,
    /// The directives along the certified projected path.
    pub path: Vec<SplitDirectiveStep>,
}

/// Evidence that a dependent operator expression keeps its ordinary lookup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependentOperatorCertificate {
    /// The names searched at the definition, including a rewritten name and
    /// names whose lookup was empty.
    pub names: Vec<OverloadedOperator>,
    /// The ordinary candidates, ordered by canonical declaration and lookup identity.
    pub candidates: Vec<DependentOperatorCandidate>,
}

/// Checks that the ordinary definition-time lookup of a dependent operator
/// expression is preserved by this split. An added directive may replace one
/// on the original path to a moved candidate if it is visible at the lookup
/// point and nominates the moved part of the same namespace from the same scope.
/// The operator's tokens stay as written. Member lookup, ADL and overload
/// resolution at instantiation still require their own evidence.
///
/// # Errors
/// Refuses an unsupported row, an incomplete original or projected lookup,
/// a changed candidate set, or a candidate with no matching projected path.
pub fn certify_dependent_operator(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
) -> Result<DependentOperatorCertificate, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let refs = &ast.written_refs;
    if !session.opening_split || id.index() >= refs.len() {
        return Err(R::UnsupportedForm);
    }
    let row = refs.get(id);
    if row.role != RefRole::Operator
        || row.flags & REF_DEPENDENT == 0
        || row.flags & (REF_INEXACT | REF_UNRESOLVED) != 0
        || row.entity.is_some()
    {
        return Err(R::DependentName);
    }
    if !row.range.lo.is_file() || !row.range.hi.is_file() {
        return Err(R::InsideMacroInvocation);
    }
    let enclosing = row.enclosing.ok_or(R::NoEvidence)?;
    let search = refs.search(id).filter(|s| s.per_instantiation()).ok_or(R::NoEvidence)?;
    let names: Vec<_> = search
        .names()
        .filter_map(|(name, bits, _)| (bits & SEARCH_UNQUALIFIED != 0).then_some(name))
        .collect();
    let set = refs.found_at_definition(id).ok_or(R::NoEvidence)?;
    if names.is_empty() || set.how != RefLookup::Unqualified || set.flags != FOUND_ADL {
        return Err(R::NoEvidence);
    }

    let original = session.original_lookup()?;
    let edited = session.edited_lookup()?;
    let canonical = |decl, found| found_key(ast, original, LookupKind::Ordinary, decl, found);
    let mut recorded: Vec<_> = set
        .decls
        .iter()
        .map(|entry| canonical(entry.decl, entry.found))
        .collect::<Option<_>>()
        .ok_or(R::NoEvidence)?;
    recorded.sort_unstable();
    recorded.dedup();

    let at = row.range.lo;
    let mut before_all = Vec::new();
    let mut after_routes = Vec::new();
    for &name in &names {
        let pre =
            original.lookup_nonmember_operator_at(at, enclosing, name).map_err(lookup_refusal)?;
        let post =
            edited.lookup_nonmember_operator_at(at, enclosing, name).map_err(lookup_refusal)?;
        let before = candidate_set(&pre.found, canonical).ok_or(R::NoEvidence)?;
        let after = candidate_set(&post.found, canonical).ok_or(R::OperatorCandidateSetChanged)?;
        if before != after {
            return Err(R::OperatorCandidateSetChanged);
        }
        before_all.extend(before);
        after_routes.extend(post.routes);
    }
    before_all.sort_unstable();
    before_all.dedup();
    if before_all != recorded {
        return Err(R::NoEvidence);
    }

    let mut candidates = Vec::with_capacity(recorded.len());
    for (decl, found) in recorded {
        let pre_owner = original.projected_owner(found).map_err(lookup_refusal)?;
        let post_owner = edited.projected_owner(found).map_err(lookup_refusal)?;
        let moved = pre_owner != post_owner;
        let Some(routes) = refs.pattern_ord_routes(id, decl) else {
            return Err(R::NoEvidence);
        };
        let path = after_routes
            .iter()
            .filter(|route| canonical(ast.strip_shadow(route.found), route.found) == Some((decl, found)))
            .find(|projected| {
                routes.iter().any(|route| {
                    matches!(route.kind, RouteKind::Ordinary { .. })
                        && canonical(ast.strip_shadow(route.found), route.found) == Some((decl, found))
                        && matches_path(session, original, edited, refs.route_udirs(route), projected, moved)
                })
            })
            .ok_or(R::OperatorDirectivePath)?;
        candidates.push(DependentOperatorCandidate { decl, found, path: path.directives.clone() });
    }
    Ok(DependentOperatorCertificate { names, candidates })
}

fn candidate_set(
    result: &NsLookupResult,
    canonical: impl Fn(DeclId, DeclId) -> Option<(DeclId, DeclId)>,
) -> Option<Vec<(DeclId, DeclId)>> {
    if result.is_ambiguous() {
        return None;
    }
    let mut keys: Vec<_> = result
        .entries()
        .iter()
        .map(|entry| canonical(entry.decl, entry.found))
        .collect::<Option<_>>()?;
    keys.sort_unstable();
    keys.dedup();
    Some(keys)
}

fn matches_path(
    session: &RequalSession<'_, '_>,
    original: &NamespaceLookupAt<'_, '_>,
    edited: &NamespaceLookupAt<'_, '_>,
    written: &[DeclId],
    projected: &OperatorLookupRoute,
    moved: bool,
) -> bool {
    if written.len() != projected.directives.len() {
        return false;
    }
    let mut paired = false;
    for (&before, &after) in written.iter().zip(&projected.directives) {
        match after {
            SplitDirectiveStep::Written(directive) if directive == before => {}
            SplitDirectiveStep::Added { scope, nominee: NsRef::New(_), original_nominee, .. } => {
                let Some(target) = session.ast.using_target(before) else { return false };
                if edited.split_directive_scope(before).ok() != Some(scope)
                    || original.namespace(NsRef::Real(target)).ok() != Some(NsRef::Real(original_nominee))
                {
                    return false;
                }
                paired = true;
            }
            _ => return false,
        }
    }
    !moved || paired
}
