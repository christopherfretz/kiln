//! Refuses an answer that the definition context alone gave for a
//! member-access qualifier whose first name a specialization looks up in
//! the object's class (spec/ast.md §18.16.10, WP-5770).

use kiln_ast::lookup::{ClassLookupOptions, LookupKind};
use kiln_ast::names::DeclName;
use kiln_ast::written_refs::{
    DefOnlySite, DependentBaseAnswer, ObjectClass, ObjectSite, ObjectSiteForm, WrittenRefId,
};
use kiln_source::symbol::Symbol;

use super::{RequalReason, RequalSession, written_name};

/// Whether an `Ok` for `row` as it is written stands. Called on answers
/// that every other check accepts, so no refusal changes its reason.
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
    let Some(site) = site(session, row) else { return Ok(()) };
    if site.form == ObjectSiteForm::Rooted {
        // Nothing is looked up in the object's class.
        return Ok(());
    }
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

/// [`check`], and whether the spelling with the first `replaced` components
/// of `row` replaced by `path`, behind `::` when `rooted`, makes the object's
/// class be asked for a name that nothing was recorded about.
///
/// # Errors
/// As [`check`]. [`RequalReason::ObjectClassLookup`] if a specialization's
/// class has the new first name, [`RequalReason::NoEvidence`] if that is not
/// known for every specialization of this unit, or there is none.
pub(super) fn check_spelling(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    path: &[Symbol],
    rooted: bool,
) -> Result<(), RequalReason> {
    check(session, row)?;
    let Some(site) = site(session, row) else { return Ok(()) };
    if rooted || site.site == DefOnlySite::DependentBase {
        return Ok(());
    }
    let written = written_name(session, row, session.ast.written_refs.get(row))?;
    if written.rooted && replaced == 0 && path.is_empty() {
        // As written: the `::` stays.
        return Ok(());
    }
    let mut names = written.qualifier.iter().chain(std::iter::once(&written.terminal));
    let before = (!written.rooted).then(|| written.qualifier.first().unwrap_or(&written.terminal));
    let first = path.first().or_else(|| names.nth(usize::from(replaced)));
    let first = first.ok_or(RequalReason::NoEvidence)?;
    if before == Some(first) { Ok(()) } else { check_new_name(session, site, *first) }
}

fn site<'a>(session: &RequalSession<'a, '_>, row: WrittenRefId) -> Option<&'a ObjectSite> {
    let refs = &session.ast.written_refs;
    refs.object_site_root(row).and_then(|root| refs.object_site(root))
}

/// Whether no class of `site`'s rows has a `name` that is found before `::`.
/// A pure lookup in finished classes: it completes nothing, so an incomplete
/// class or base is no evidence.
fn check_new_name(
    session: &RequalSession<'_, '_>,
    site: &ObjectSite,
    name: Symbol,
) -> Result<(), RequalReason> {
    let ast = session.ast;
    let options = ClassLookupOptions { require_complete_bases: true, ..Default::default() };
    let mut known = site.gaps().is_empty() && !site.rows().is_empty();
    for row in site.rows() {
        let class = match row.class {
            ObjectClass::Known(class) => ast.definition(class),
            ObjectClass::NoClass => continue,
            ObjectClass::NotCarried => None,
        };
        let Some(class) = class else {
            known = false;
            continue;
        };
        let found = ast.lookup_in_class_core(
            class,
            DeclName::ident(name),
            LookupKind::Nested,
            options,
            &mut Some,
            &mut |_| false,
        );
        if !found.decls.is_empty() || found.ambiguity.is_some() {
            return Err(RequalReason::ObjectClassLookup);
        }
        known &= !found.unknown_base && !found.cut;
    }
    if known { Ok(()) } else { Err(RequalReason::NoEvidence) }
}
