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
//! of one scope `S` (its recorded routes), and the edited lookup must reach
//! it through a declaration of `S`, or through a using-declaration whose
//! target is one. Otherwise the edit refuses with `QualifierUnstable`, also
//! when no default argument was used: the rule does not depend on the
//! argument count. A function whose declarations all inhabit one scope is
//! unaffected: every spelling sees the same default arguments at the same
//! point.

use kiln_ast::decl::DeclKind;
use kiln_ast::lookup::NsLookupResult;
use kiln_ast::ns_lookup::PositionedLookup;
use kiln_ast::written_refs::{RefRole, RouteState, WrittenRef, WrittenRefId};
use kiln_ast::{Ast, DeclId};

use super::{RequalReason, is_function_name};

/// Checks the rule above for a use (`Expr`) or using-declarator row.
pub(super) fn check_default_argument_scope(
    ast: &Ast,
    (id, row): (WrittenRefId, &WrittenRef),
    after: &PositionedLookup,
) -> Result<(), RequalReason> {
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
    }
    Ok(())
}

/// The function `entity` (a first declaration) has declarations in more
/// than one scope.
fn has_scattered_declarations(ast: &Ast, entity: DeclId) -> bool {
    let mut scopes = ast.redecls_of(entity).map(|d| default_argument_scope(ast, d));
    let Some(first) = scopes.next() else { return false };
    scopes.any(|scope| scope != first)
}

/// The scope whose declarations of the function give `raw` its default
/// arguments: for a using-shadow, its target's ([dcl.fct.default]/9); for
/// a block-scope declaration, the function whose body holds it; else the
/// namespace the declaration targets (also for an out-of-line definition
/// or a friend declaration), as a primary context.
fn default_argument_scope(ast: &Ast, mut raw: DeclId) -> DeclId {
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
