//! Refuses an answer that the definition context alone gave for a
//! member-access qualifier whose first name a specialization looks up in
//! the object's class (spec/ast.md §18.16.10, WP-5770).

use kiln_ast::expr::{CastKind, ExprFlags, ExprKind};
use kiln_ast::lookup::{ClassLookupOptions, LookupKind};
use kiln_ast::names::DeclName;
use kiln_ast::written_refs::{
    DefOnlySite, DependentBaseAnswer, ObjectClass, ObjectSite, ObjectSiteForm, QualLink, RefRole,
    WrittenRefId,
};
use kiln_ast::{DeclId, ExprId};
use kiln_lex::{Punct, TokKind};
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, Span};

use super::{RequalReason, RequalSession, written_name, written_token_neighbors};

/// Whether an `Ok` for `row` as it is written stands. Called on answers
/// that every other check accepts, so no refusal changes its reason.
///
/// # Errors
/// [`RequalReason::DependentMemberQualifier`] for an object whose class
/// another specialization can replace or give another base ([`is_open`]),
/// [`RequalReason::ObjectClassLookup`] for another templated class of which
/// the record contradicts the definition context's answer.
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
    if is_open(site) {
        return Err(R::DependentMemberQualifier);
    }
    if site.site == DefOnlySite::TemplatedClass && site.contradicts_definition() {
        return Err(R::ObjectClassLookup);
    }
    Ok(())
}

/// Whether a specialization that this unit does not have can give the
/// object's class any member: the object's type is dependent, or its class
/// has a dependent base or can be explicitly specialized. The rows of such a
/// site are never all of them, whatever they say. The current instantiation
/// (`this->`) is not open: its lookup at the definition stands.
fn is_open(site: &ObjectSite) -> bool {
    match site.site {
        DefOnlySite::DependentObject => true,
        DefOnlySite::TemplatedClass => {
            site.replaceable || site.object_dependent_base != DependentBaseAnswer::No
        }
        DefOnlySite::DependentBase => false,
    }
}

/// [`check`], and whether the spelling with the first `replaced` components
/// of `row` replaced by `path`, behind `::` when `rooted`, makes the object's
/// class be asked for a name that nothing was recorded about.
///
/// # Errors
/// As [`check`], also for a written `::` that the spelling drops.
/// [`RequalReason::ObjectClassLookup`] if a specialization's
/// class, or the class of an object that is no site, has the new first name,
/// [`RequalReason::NoEvidence`] if that is not known for every specialization
/// of this unit, or there is none.
pub(super) fn check_spelling(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    path: &[Symbol],
    rooted: bool,
) -> Result<(), RequalReason> {
    check(session, row)?;
    if rooted {
        return Ok(());
    }
    let site = site(session, row);
    if site.is_some_and(|site| site.site == DefOnlySite::DependentBase) {
        return Ok(());
    }
    let access = if site.is_none() { member_access(session, row) } else { None };
    if site.is_none() && access.is_none() {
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
    let first = *first.ok_or(RequalReason::NoEvidence)?;
    if before == Some(&first) {
        return Ok(());
    }
    match site {
        Some(site) if is_open(site) => Err(RequalReason::DependentMemberQualifier),
        Some(site) => check_new_name(session, site, first),
        None => check_plain_objects(session, access.unwrap_or_default(), first),
    }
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
        known &= lacks_name(session, class, name)?;
    }
    if known { Ok(()) } else { Err(RequalReason::NoEvidence) }
}

/// Whether the finished `class` and its bases are known not to have a `name`
/// that is found before `::`.
///
/// # Errors
/// [`RequalReason::ObjectClassLookup`] if they have one.
fn lacks_name(
    session: &RequalSession<'_, '_>,
    class: DeclId,
    name: Symbol,
) -> Result<bool, RequalReason> {
    let options = ClassLookupOptions { require_complete_bases: true, ..Default::default() };
    let found = session.ast.lookup_in_class_core(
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
    Ok(!found.unknown_base && !found.cut)
}

/// The member accesses whose qualified name `row` is part of, `None` if it is
/// no part of one. Empty if it is and the access has no expression, so that
/// nothing is known of its class.
fn member_access(session: &RequalSession<'_, '_>, row: WrittenRefId) -> Option<Vec<ExprId>> {
    let refs = &session.ast.written_refs;
    let mut root = row;
    let start = loop {
        match refs.get(root).qualifier.link() {
            QualLink::None => break refs.get(root).range.lo,
            QualLink::Global => break refs.global_colon(root)?,
            QualLink::Entry(q) if q.index() < root.index() => root = q,
            QualLink::Specifier | QualLink::Entry(_) => return None,
        }
    };
    let names = access_names(session, row);
    let accesses: Vec<_> = names.iter().flat_map(|&name| accesses_at(session, name)).collect();
    if !accesses.is_empty() || refs.get(session.written_terminal(row)).role == RefRole::Member {
        return Some(accesses);
    }
    // The access has no expression and no member row: a destructor in a program
    // with errors. The tokens say so only where they are in the file.
    let before = |loc| written_token_neighbors(session, loc).ok().and_then(|(_, prev)| prev);
    let mut prev = before(start)?;
    if matches!(prev.kind, TokKind::Identifier(w) if w.as_str(session.ast.symbols()) == "template")
    {
        // `x.template C<int>::m()`, or the start of an explicit instantiation.
        prev = before(prev.span.lo)?;
    }
    let after_access = match prev.kind {
        TokKind::Punct(Punct::Period) => true,
        // Also before a trailing return type, which names no destructor.
        TokKind::Punct(Punct::Arrow) => before(refs.get(session.written_terminal(row)).range.lo)
            .is_some_and(|t| t.kind == TokKind::Punct(Punct::Tilde)),
        _ => false,
    };
    after_access.then_some(accesses)
}

/// Where the member access that `row` qualifies can have its location: at the
/// member's name, or at the `~` or the name behind it of a destructor.
fn access_names(session: &RequalSession<'_, '_>, row: WrittenRefId) -> Vec<Loc> {
    let refs = &session.ast.written_refs;
    let terminal = session.written_terminal(row);
    let range = refs.get(terminal).range;
    let mut names = vec![range.lo];
    if let Some(tilde) = refs.tilde(terminal) {
        names.push(tilde);
        return names;
    }
    // The name behind `~` is no part of the chain.
    let dtor = refs
        .iter()
        .skip(terminal.index() + 1)
        .take(4)
        .take_while(|(_, next)| next.enclosing == refs.get(terminal).enclosing)
        .find_map(|(id, next)| Some((refs.tilde(id)?, next.range.lo)));
    if let Some((tilde, name)) = dtor
        && session.sm.span_text(Span::new(range.hi, tilde)).is_some_and(|t| t.trim() == "::")
    {
        names.extend([tilde, name]);
    }
    names
}

/// The member accesses at `name` whose object is written.
fn accesses_at(session: &RequalSession<'_, '_>, name: Loc) -> Vec<ExprId> {
    let all = session.member_accesses.get_or_init(|| {
        let exprs = &session.ast.exprs;
        let mut all = Vec::new();
        for i in 1..=u32::try_from(exprs.len()).unwrap_or(0) {
            let e = ExprId::new(i);
            let n = exprs.get(e);
            let object = match n.kind() {
                ExprKind::MemberExpr | ExprKind::CXXDependentScopeMemberExpr => {
                    ExprId::try_new(n.a())
                }
                ExprKind::CXXPseudoDestructorExpr => Some(exprs.pseudo_destructor(e).0),
                _ => None,
            };
            if let Some(object) = object
                && !(exprs.get(object).kind() == ExprKind::CXXThisExpr
                    && exprs.this_is_implicit(object))
            {
                all.push((n.loc(), e));
            }
        }
        all.sort_by_key(|&(loc, _)| loc);
        all.into_boxed_slice()
    });
    let first = all.partition_point(|&(loc, _)| loc < name);
    all[first..].iter().take_while(|&&(loc, _)| loc == name).map(|&(_, e)| e).collect()
}

/// Whether the class of no object in `accesses` has a `name` that is found
/// before `::`. An object without a class ([expr.prim.id.dtor]) has no
/// members to find.
///
/// # Errors
/// [`RequalReason::ObjectClassLookup`] if one has the name,
/// [`RequalReason::NoEvidence`] if there is no access or a class is not known.
fn check_plain_objects(
    session: &RequalSession<'_, '_>,
    accesses: Vec<ExprId>,
    name: Symbol,
) -> Result<(), RequalReason> {
    let ast = session.ast;
    let mut known = !accesses.is_empty();
    for e in accesses {
        let node = ast.exprs.get(e);
        let mut object = if node.kind() == ExprKind::CXXPseudoDestructorExpr {
            ast.exprs.pseudo_destructor(e).0
        } else {
            ExprId::new(node.a())
        };
        // The conversion to the member's class is no part of the object.
        while ast.exprs.get(object).kind() == ExprKind::ImplicitCastExpr
            && matches!(
                ast.exprs.cast_kind(object),
                CastKind::DerivedToBase | CastKind::UncheckedDerivedToBase
            )
        {
            object = ExprId::new(ast.exprs.get(object).a());
        }
        let ty = ast.exprs.get(object).ty();
        let ty = if node.has(ExprFlags::ARROW) { ast.types.pointee(ty) } else { Some(ty) };
        let Some(ty) = ty.filter(|&ty| !ast.types.is_dependent(ty)) else {
            known = false;
            continue;
        };
        let Some(class) = ast.types.as_record(ty) else { continue };
        known &= match ast.definition(class) {
            Some(class) => lacks_name(session, class, name)?,
            None => false,
        };
    }
    if known { Ok(()) } else { Err(RequalReason::NoEvidence) }
}
