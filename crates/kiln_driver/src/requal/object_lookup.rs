//! Refuses an answer that the definition context alone gave for a
//! member-access qualifier whose first name a specialization looks up in
//! the object's class (spec/ast.md §18.16.10, WP-5770).

use kiln_ast::written_refs::{DefOnlySite, DependentBaseAnswer, WrittenRefId};

use super::{RequalReason, RequalSession};

/// Whether an `Ok` for `row` stands. Called on answers that every other
/// check accepts, so no refusal changes its reason.
///
/// # Errors
/// [`RequalReason::DependentMemberQualifier`] for a type-dependent object,
/// [`RequalReason::ObjectClassLookup`] for a templated class of which
/// nothing proves that the definition context's answer holds.
pub(super) fn check(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    if session.is_dependent_member_qualifier(row) {
        return Err(R::DependentMemberQualifier);
    }
    let refs = &session.ast.written_refs;
    let Some(site) = refs.object_site_root(row).and_then(|root| refs.object_site(root)) else {
        return Ok(());
    };
    match (site.site, site.object_dependent_base) {
        // The current instantiation: its lookup at the definition stands.
        (DefOnlySite::DependentBase, _) => Ok(()),
        (DefOnlySite::DependentObject, _) => Err(R::DependentMemberQualifier),
        (DefOnlySite::TemplatedClass, DependentBaseAnswer::No)
            if !site.contradicts_definition() =>
        {
            Ok(())
        }
        (DefOnlySite::TemplatedClass, _) => Err(R::ObjectClassLookup),
    }
}
