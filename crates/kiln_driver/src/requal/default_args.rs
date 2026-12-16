//! Default arguments seen through the declaration a respelling reaches
//! (WP-5135 round 2; spec/ast.md "Namespace qualifier edits at a written
//! site", [dcl.fct.default]/4 and /9, [over.match.best]/4).
//!
//! Declarations of one function in different scopes have distinct default
//! arguments ([dcl.fct.default]/4): a function with C language linkage
//! redeclared in another namespace, or a block-scope redeclaration. A
//! using-declaration carries the default arguments of the declarations of
//! its target's scope ([dcl.fct.default]/9). So two spellings that find the
//! same function can still call it with different arguments: `kf(x)` in
//! `a` uses `a`'s default, `::b::kf(x)` uses `b`'s. A found set compared by
//! entity cannot see that.
//!
//! The rule: when a function in the edited found set has declarations in
//! more than one scope, the call must have reached it through declarations
//! of one scope `S` (its recorded routes), and every declaration of it
//! that the edited qualified lookup reaches must be a declaration of `S`
//! or a using-declaration whose target is one. Otherwise the edit refuses
//! with `QualifierUnstable`, also when no default argument was used: the
//! rule does not depend on the argument count. A function whose
//! declarations all inhabit one scope is unaffected: every spelling sees
//! the same default arguments at the same point.
//!
//! The found set keeps one declaration per entity, so it cannot show that
//! a qualified lookup reaches declarations of the function in two scopes:
//! through a namespace and its inline namespace set
//! ([namespace.def.general]/7), or through two namespaces nominated by
//! using-directives ([namespace.qual]/2). A call that then uses a default
//! argument is ill-formed ([over.match.best]/4). So the declarations the
//! edited lookup reaches are enumerated from the unit's tables: the target
//! with its inline set, then, while no namespace of that walk declares the
//! function, the namespaces its using-directives nominate, transitively
//! (the walk of [`walk_closure`], which `Ast::walk_ns_qualified` shares).
//! A namespace that declares only other declarations of the name does not
//! stop this walk, so it may reach more than the lookup does: only a
//! refusal can come of that. The walk is needed only when the function has
//! namespace-scope declarations in more than one namespace: qualified
//! lookup never reaches a block-scope declaration, and a using-declaration
//! names namespace-scope ones, so when those all inhabit `S` every
//! declaration reached is of `S` (under a counterfactual view, the session
//! must also project them all to one namespace). Otherwise a spelling with
//! no qualifier namespace, a namespace the view creates, or any non-empty
//! view leaves the reached declarations unknown and refuses; a spelling
//! with no qualifier namespace always refuses, since unqualified lookup can
//! reach a block-scope declaration.

use kiln_ast::decl::DeclKind;
use kiln_ast::lookup::NsLookupResult;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{ClosureOrder, NsRef, PositionedLookup, walk_closure};
use kiln_ast::written_refs::{RefRole, RouteState, WrittenRef, WrittenRefId};
use kiln_ast::{Ast, DeclId};

use super::{RequalReason, RequalSession, is_function_name};

/// How many namespaces of an inline namespace set, and how many nested
/// transparent contexts, are walked before the query refuses.
const WALK_BOUND: usize = 4096;

/// Checks the rule above for a use (`Expr`) or using-declarator row.
pub(super) fn check_default_argument_scope(
    session: &RequalSession<'_, '_>,
    (id, row): (WrittenRefId, &WrittenRef),
    name: DeclName,
    after: &PositionedLookup,
) -> Result<(), RequalReason> {
    let ast = session.ast;
    if !matches!(row.role, RefRole::Expr | RefRole::UsingDecl) {
        return Ok(());
    }
    let NsLookupResult::Found(entries) = &after.found else { return Ok(()) };
    let refs = &ast.written_refs;
    for entry in entries {
        let entity = ast.first(entry.decl);
        if !is_function_name(ast.decls.get(entity).kind())
            || !has_scattered_declarations(ast, entity)
        {
            continue;
        }
        let mut used = refs
            .routes(id)
            .iter()
            .filter(|route| ast.first(ast.strip_shadow(route.found)) == entity)
            .map(|route| default_argument_scope(ast, route.found));
        let Some(scope) = used.next() else { return Err(RequalReason::QualifierUnstable) };
        if refs.route_state(id) != RouteState::Complete
            || used.any(|other| other != scope)
            || default_argument_scope(ast, entry.found) != scope
        {
            return Err(RequalReason::QualifierUnstable);
        }
        if after.namespace.is_none() {
            // An unqualified spelling can reach a block-scope declaration.
            return Err(RequalReason::QualifierUnstable);
        }
        let plain = session.cf.is_empty() && !session.opening_split;
        if namespace_scopes(ast, entity) == [scope] {
            // Qualified lookup reaches only namespace-scope declarations
            // and using-declarations naming them, all of `S` here; under a
            // view they must also stay in one namespace.
            if !plain {
                session.projected_owner(entity)?;
            }
            continue;
        }
        let target = after.namespace.filter(|_| plain);
        let Some(NsRef::Real(target)) = target else {
            return Err(RequalReason::QualifierUnstable);
        };
        let reached = reached_scopes(ast, target, name, entity)?;
        if reached.iter().any(|&other| other != scope) {
            return Err(RequalReason::QualifierUnstable);
        }
    }
    Ok(())
}

/// The default-argument scopes of the declarations of function `entity`
/// that qualified lookup of `name` in namespace `target` reaches, on the
/// unit's own tables (the module doc's walk).
pub(super) fn reached_scopes(
    ast: &Ast,
    target: DeclId,
    name: DeclName,
    entity: DeclId,
) -> Result<Vec<DeclId>, RequalReason> {
    let mut scopes = Vec::new();
    let start = ast.primary_context(ast.redecl_context(target));
    if declarations_in(ast, start, name, entity, &mut scopes)? {
        return Ok(scopes);
    }
    let mut failed = false;
    walk_closure(
        start,
        ClosureOrder::DepthFirst,
        |n, out| {
            out.extend(
                ast.lookup
                    .using_directives(n)
                    .iter()
                    .map(|&m| ast.primary_context(ast.redecl_context(m))),
            );
        },
        |n, _| {
            let found = declarations_in(ast, n, name, entity, &mut scopes);
            failed |= found.is_err();
            found.unwrap_or(true)
        },
    );
    if failed {
        return Err(RequalReason::QualifierUnstable);
    }
    Ok(scopes)
}

/// Adds to `scopes` the default-argument scopes of the declarations of
/// `entity` that namespace `ns` (primary) and its inline namespace set
/// hold: its redeclarations there and the using-shadows of it there.
/// True when there is one.
fn declarations_in(
    ast: &Ast,
    ns: DeclId,
    name: DeclName,
    entity: DeclId,
    scopes: &mut Vec<DeclId>,
) -> Result<bool, RequalReason> {
    let mut set = vec![ns];
    let mut i = 0;
    while let Some(&n) = set.get(i) {
        for &child in ast.lookup.inline_children(n) {
            if !set.contains(&child) {
                set.push(child);
            }
        }
        i += 1;
        if set.len() > WALK_BOUND {
            return Err(RequalReason::QualifierUnstable);
        }
    }
    let mut found = false;
    let mut add = |scope: DeclId, scopes: &mut Vec<DeclId>| {
        found = true;
        if !scopes.contains(&scope) {
            scopes.push(scope);
        }
    };
    for decl in ast.redecls_of(entity) {
        let scope = default_argument_scope(ast, decl);
        if set.contains(&scope) {
            add(scope, scopes);
        }
    }
    // Shadows are not redeclarable: a repeated using-declaration's shadow
    // replaces the earlier one in the table, so the members are scanned.
    let mut contexts: Vec<DeclId> = set.iter().flat_map(|&n| ast.redecls_of(n)).collect();
    while let Some(context) = contexts.pop() {
        for member in ast.members(context) {
            let kind = ast.decls.get(member).kind();
            if ast.is_transparent(member) && kind != DeclKind::Enum {
                contexts.push(member);
                if contexts.len() > WALK_BOUND {
                    return Err(RequalReason::QualifierUnstable);
                }
            } else if kind == DeclKind::UsingShadow
                && ast.decls.get(member).name() == name
                && ast.first(ast.strip_shadow(member)) == entity
            {
                add(default_argument_scope(ast, member), scopes);
            }
        }
    }
    Ok(found)
}

/// The distinct default-argument scopes of the namespace-scope
/// declarations of function `entity` (block-scope ones left out: qualified
/// lookup never reaches them).
pub(super) fn namespace_scopes(ast: &Ast, entity: DeclId) -> Vec<DeclId> {
    let mut scopes = Vec::new();
    for decl in ast.redecls_of(entity) {
        let scope = default_argument_scope(ast, decl);
        if !is_function_name(ast.decls.get(scope).kind()) && !scopes.contains(&scope) {
            scopes.push(scope);
        }
    }
    scopes
}

/// The function `entity` (a first declaration) has declarations in more
/// than one scope.
pub(super) fn has_scattered_declarations(ast: &Ast, entity: DeclId) -> bool {
    let mut scopes = ast.redecls_of(entity).map(|d| default_argument_scope(ast, d));
    let Some(first) = scopes.next() else { return false };
    scopes.any(|scope| scope != first)
}

/// The scope whose declarations of the function give `raw` its default
/// arguments: for a using-shadow, its target's ([dcl.fct.default]/9); for
/// a block-scope declaration, the function whose body holds it; else the
/// namespace the declaration targets (also for an out-of-line definition
/// or a friend declaration), as a primary context.
pub(super) fn default_argument_scope(ast: &Ast, mut raw: DeclId) -> DeclId {
    for _ in 0..64 {
        if ast.decls.get(raw).kind() != DeclKind::UsingShadow {
            break;
        }
        let Some(target) = ast.using_target(raw) else { break };
        raw = target;
    }
    let mut lexical = ast.decls.lexical_ctx(raw);
    while let Some(c) = lexical.filter(|&c| ast.is_transparent(c)) {
        lexical = ast.decls.get(c).ctx();
    }
    match lexical {
        Some(block) if is_function_name(ast.decls.get(block).kind()) => block,
        _ => ast.enclosing_namespace_by_ctx(raw),
    }
}
