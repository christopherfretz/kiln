//! Qualifying an unqualified call whose overload resolution ran
//! argument-dependent lookup (WP-5135; spec/ast.md "Namespace qualifier
//! edits at a written site", [basic.lookup.argdep], [over.match],
//! [namespace.memdef]/3).
//!
//! The written call `f(args)` selected `F` from a candidate set `C`: what
//! ordinary lookup found plus what argument-dependent lookup found in the
//! associated namespaces and classes. The qualified spelling `N::f(args)`
//! suppresses argument-dependent lookup ([basic.lookup.argdep]/1), so its
//! candidates are exactly the qualified lookup set `Q`, with the same
//! arguments. `F` is the best viable function of `C`: better than every
//! other viable candidate ([over.match.best]/2), a relation between two
//! candidates and the arguments that no third candidate enters. So when
//! `Q` contains `F` and nothing outside `C`, `F` is still better than
//! every other viable candidate of `Q`, and overload resolution over `Q`
//! selects `F` again, with the same conversions and the same deduction
//! for every template candidate.
//!
//! `Q ⊆ C` is proved per entry of `Q`, from what the unit recorded and
//! from replaying ordinary unqualified lookup at the call site under the
//! unedited view (`[basic.lookup.unqual]`): the entry is `F` (the selected
//! function's recorded routes), or it is a function or function template
//! that either:
//! - appears with the same canonical found key `(first declaration,
//!   using-shadow or first declaration)` in the pre-edit ordinary
//!   unqualified lookup set `U` (so ordinary lookup already put it in `C`,
//!   even when its namespace is not in the arguments' associated set, as
//!   in `read<T>(p, e)` where `read` is overloaded in a non-associated
//!   namespace; preserving `UsingShadow` identity also guards against
//!   default arguments added after a using-declaration,
//!   `[dcl.fct.default]/9`), or
//! - a namespace in the call's associated set declares (or names in a
//!   using-declaration) before the call: argument-dependent lookup in an
//!   associated namespace is the qualified lookup in it without its
//!   using-directives (`[basic.lookup.argdep]/4`), so it found that entry.
//!
//! Anything else in `Q` (a candidate reached through a using-directive of
//! the qualifying namespace that was not in `U` or the associated set, a
//! function of a non-associated namespace outside `U`, a sibling inline
//! namespace not reached by `U`, a non-function) cannot be proved to be in
//! `C` and refuses: it could be better than `F`. When pre-edit ordinary
//! unqualified lookup is unanswerable (for example, due to a block-scope
//! `using`-directive, `[namespace.udir]`), `U` is treated as empty so any
//! non-ADL extra candidate fails closed with `QualifierUnstable`. A hidden
//! friend `F` (`[namespace.memdef]/3`) is invisible to qualified lookup
//! and refuses with `HiddenEntity`.

use std::collections::HashSet;

use kiln_ast::decl::DeclKind;
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::lookup::{LookupKind, NsLookupResult};
use kiln_ast::names::{DeclName, DeclNameKind};
use kiln_ast::ns_lookup::{NamespaceLookupAt, NsRef, PositionedLookup};
use kiln_ast::written_refs::{
    ROUTES_AMBIGUOUS, RefRole, RouteKind, RouteState, WrittenRef, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_source::Loc;

use super::{
    FoundKey, RequalReason, RequalSession, WrittenName, default_args, found_key, is_function_name,
    lookup_refusal, positioned_found_set,
};

/// A non-dependent unqualified call, written outside a macro, whose
/// lookup refused with `HiddenEntity` because argument-dependent lookup
/// took part in it: the form this module can certify once a qualifier is
/// added. Operator expressions and operator-function-ids keep the refusal.
pub(super) fn is_adl_call(
    session: &RequalSession<'_, '_>,
    row: &WrittenRef,
    original: &WrittenName,
) -> bool {
    let ast = session.ast;
    row.role == RefRole::Expr
        && original.name.kind() == DeclNameKind::Identifier
        && !original.rooted
        && original.qualifier.is_empty()
        && !original.in_macro
        && !ast.modules.active
        && row.entity.is_some_and(|d| is_function_name(ast.decls.get(d).kind()))
}

/// The selected function's recorded routes, as found-set keys: every
/// ordinary and argument-dependent route to the winner (spec/ast.md
/// §18.16.4, C2). A winner reached as a hidden friend refuses.
pub(super) fn selection_keys(
    session: &RequalSession<'_, '_>,
    lookup: &NamespaceLookupAt<'_, '_>,
    id: WrittenRefId,
) -> Result<Vec<FoundKey>, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let refs = &ast.written_refs;
    if refs.route_state(id) != RouteState::Complete
        || refs.route_flags(id) & ROUTES_AMBIGUOUS != 0
        || refs.adl_set(id).is_none()
    {
        return Err(R::NoEvidence);
    }
    let mut keys = Vec::new();
    for route in refs.routes(id) {
        match route.kind {
            RouteKind::AdlFriend { .. } => return Err(R::HiddenEntity),
            RouteKind::Ordinary { .. } | RouteKind::AdlNamespace { .. } => {}
            _ => return Err(R::NoEvidence),
        }
        let decl = ast.strip_shadow(route.found);
        keys.push(
            found_key(ast, lookup, LookupKind::Ordinary, decl, route.found).ok_or(R::NoEvidence)?,
        );
    }
    if keys.is_empty() {
        return Err(R::NoEvidence);
    }
    keys.sort_unstable();
    keys.dedup();
    Ok(keys)
}

/// Checks that the qualified lookup set `after` contains the selected
/// function and only candidates the unqualified call also had — from
/// pre-edit ordinary unqualified lookup (`[basic.lookup.unqual]`) or from
/// argument-dependent lookup in the recorded associated namespaces
/// (`[basic.lookup.argdep]/4`, module comment).
pub(super) fn check_qualified_candidates(
    session: &RequalSession<'_, '_>,
    lookup: &NamespaceLookupAt<'_, '_>,
    (id, call, enclosing, name): (WrittenRefId, Loc, DeclId, DeclName),
    after: &PositionedLookup,
    selected: &[FoundKey],
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let associated = ast.written_refs.adl_set(id).ok_or(R::NoEvidence)?.namespaces();
    if !after.new_namespaces.is_empty() {
        return Err(R::QualifierUnstable);
    }
    let original_lookup = session.original_lookup()?;
    let ordinary_before = original_lookup
        .lookup(call, enclosing, &[], false, name, LookupKind::Ordinary)
        .ok()
        .flatten()
        .and_then(|before| {
            positioned_found_set(ast, original_lookup, LookupKind::Ordinary, &before)
        });
    let NsLookupResult::Found(entries) = &after.found else {
        return Err(R::QualifierUnstable);
    };
    let mut keeps_selection = false;
    for entry in entries {
        let key = found_key(ast, lookup, LookupKind::Ordinary, entry.decl, entry.found)
            .ok_or(R::NoEvidence)?;
        let FoundKey::Decl(decl, _) = key else {
            return Err(R::QualifierUnstable);
        };
        if selected.iter().any(|winner| winner.entity_decl() == Some(decl)) {
            keeps_selection = true;
            continue;
        }
        let is_function =
            matches!(ast.decls.get(decl).kind(), DeclKind::Function | DeclKind::FunctionTemplate);
        let in_ordinary = ordinary_before.as_deref().is_some_and(|before| before.contains(&key));
        let in_adl = declaring_namespace(ast, entry.found)
            .is_some_and(|ns| associated.contains(&ns))
            && is_before_in_tu(session.sm, ast.decls.get(entry.found).loc(), call);
        if !(is_function && (in_ordinary || in_adl)) {
            return Err(R::QualifierUnstable);
        }
    }
    if keeps_selection { Ok(()) } else { Err(R::QualifierUnstable) }
}

/// The namespace (primary context) whose lookup table holds `raw`, through
/// transparent contexts: what argument-dependent lookup searched to find
/// it. `None` for a declaration in a class or a function.
fn declaring_namespace(ast: &Ast, raw: DeclId) -> Option<DeclId> {
    let mut ctx = ast.decls.get(raw).ctx();
    while let Some(c) = ctx {
        match ast.decls.get(c).kind() {
            DeclKind::Namespace | DeclKind::TranslationUnit => return Some(ast.first(c)),
            _ if ast.is_transparent(c) => ctx = ast.decls.get(c).ctx(),
            _ => return None,
        }
    }
    None
}

/// WP-5162: certifies an argument-dependent call as written in the edited
/// program. With `X`/`X'` the ordinary unqualified lookup sets at the call
/// before and after the edit, `A'` the search of each namespace associated
/// after the edit, and the friends of the associated classes unchanged
/// (the argument types are the same entities, [basic.lookup.argdep]/3, 4),
/// the edited call's candidates are `C' = X' + A' + friends`. Every entry
/// of `X'` and `A'` is proved to be in the written call's candidates `C`,
/// and the selected function is proved to be in `C'`; the selected function
/// is better than every other viable candidate of `C`, so it is of `C'`
/// ([over.match.best]/2).
///
/// The namespaces associated after the edit are the projected owners of
/// the recorded bringers (the associated classes, enumerations and
/// templates that brought each namespace, at their outermost class).
/// These searches include inline namespaces and skip using-directives.
pub(super) fn check_unqualified_call(
    session: &RequalSession<'_, '_>,
    (id, row): (WrittenRefId, &WrittenRef),
    original: &WrittenName,
    enclosing: DeclId,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let refs = &ast.written_refs;
    if refs.route_state(id) != RouteState::Complete
        || refs.route_flags(id) & ROUTES_AMBIGUOUS != 0
        || row.enclosing.is_none()
    {
        return Err(R::HiddenEntity);
    }
    let adl = refs.adl_set(id).ok_or(R::HiddenEntity)?;
    let before = session.original_lookup()?;
    let after = session.edited_lookup()?;
    let (at, name) = (original.start, original.name);
    let ordinary = |lookup: &NamespaceLookupAt<'_, '_>| {
        lookup
            .lookup(at, enclosing, &[], false, name, LookupKind::Ordinary)
            .map_err(lookup_refusal)?
            .ok_or(R::QualifierUnstable)
    };
    let entries = |found: PositionedLookup| {
        if !found.new_namespaces.is_empty() {
            return Err(R::QualifierUnstable);
        }
        match found.found {
            NsLookupResult::NotFound => Ok(Vec::new()),
            NsLookupResult::Found(entries) => Ok(entries),
            NsLookupResult::Ambiguous(_) => Err(R::QualifierUnstable),
        }
    };
    let key = |lookup, decl, found| {
        found_key(ast, lookup, LookupKind::Ordinary, decl, found)
            .and_then(FoundKey::entity_decl)
            .ok_or(R::NoEvidence)
    };

    // C, as far as it can be named: X and the declarations of the
    // associated namespaces before the call.
    let written_scopes: Vec<_> = adl.namespaces().iter().copied().map(NsRef::Real).collect();
    let written_adl =
        before.adl_candidates_at(at, enclosing, &written_scopes, name).map_err(lookup_refusal)?;
    let mut written = HashSet::new();
    for found in written_adl.into_iter().chain([ordinary(before)?]) {
        for entry in entries(found)? {
            written.insert(key(before, entry.decl, entry.found)?);
        }
    }

    // The namespaces associated after the edit.
    let mut associated: Vec<NsRef> = Vec::new();
    for (_, bringers) in adl.namespaces_with_bringers() {
        if bringers.is_empty() {
            return Err(R::HiddenEntity);
        }
        for &bringer in bringers {
            let owner = session.projected_owner(outermost_class(ast, bringer))?;
            if !associated.contains(&owner) {
                associated.push(owner);
            }
        }
    }

    // C' = X' + A' (+ the same friends): every entry is a function of C.
    let mut edited = HashSet::new();
    let edited_adl =
        after.adl_candidates_at(at, enclosing, &associated, name).map_err(lookup_refusal)?;
    let edited_ordinary = ordinary(after)?;
    if let NsLookupResult::Found(entries) = &edited_ordinary.found {
        for entry in entries {
            let decl = ast.strip_shadow(entry.found);
            let lexical = ast.decls.lexical_ctx(decl);
            if declaring_namespace(ast, decl).is_none()
                || lexical.is_some_and(|ctx| is_function_name(ast.decls.get(ctx).kind()))
            {
                return Err(R::QualifierUnstable);
            }
        }
    }
    for found in edited_adl.into_iter().chain([edited_ordinary]) {
        default_args::check_default_argument_scope(session, (id, row), name, &found)?;
        for entry in entries(found)? {
            let decl = key(after, entry.decl, entry.found)?;
            if !is_function_name(ast.decls.get(decl).kind()) || !written.contains(&decl) {
                return Err(R::QualifierUnstable);
            }
            edited.insert(decl);
        }
    }

    // The selected function is in C': a friend of an associated class, or
    // found again by X' or A'.
    let mut keeps_selection = false;
    for route in refs.routes(id) {
        match route.kind {
            RouteKind::AdlFriend { .. } => keeps_selection = true,
            RouteKind::Ordinary { .. } | RouteKind::AdlNamespace { .. } => {
                let selected = key(before, ast.strip_shadow(route.found), route.found)?;
                keeps_selection |= edited.contains(&selected);
            }
            _ => return Err(R::HiddenEntity),
        }
    }
    if refs.routes(id).is_empty() {
        Err(R::HiddenEntity)
    } else if keeps_selection {
        Ok(())
    } else {
        Err(R::QualifierUnstable)
    }
}

/// The outermost class enclosing `d` (or `d`): the declaration whose
/// innermost enclosing namespace is associated ([basic.lookup.argdep]/3).
fn outermost_class(ast: &Ast, d: DeclId) -> DeclId {
    let mut d = d;
    while let Some(ctx) = ast.decls.get(d).ctx() {
        if matches!(ast.decls.get(ctx).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
            || ast.is_transparent(ctx)
        {
            break;
        }
        d = ctx;
    }
    d
}
