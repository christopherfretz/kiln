//! Which discriminators of static locals the unit settles.
//!
//! clang numbers the static locals of one name by their declaration, those
//! that are never emitted included, when other units can name them, and by
//! their first use otherwise; kiln numbers them as it emits them. The two
//! agree on the first ones of a function, up to the first statement that
//! may keep one from being emitted, and on the only one of its name.

use kiln_ast::Ast;
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{DeclId, ExprId, StmtId};
use kiln_ast::side_effects::callee_decl;
use kiln_ast::stmt::StmtKind;
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::emission::Emit;
use crate::mangle::{self, StaticLocalNumbers};

/// The static locals of the unit whose discriminator is settled, with
/// their index.
pub(super) fn settled_indices(ast: &Ast, emit: &Emit<'_>) -> FxHashMap<DeclId, u32> {
    // The static locals of each function and name, as declared.
    let mut declared: FxHashMap<(DeclId, String), Vec<DeclId>> = FxHashMap::default();
    let mut order = Vec::new();
    for d in ast.decls.ids() {
        if matches!(ast.decls.get(d).kind(), DeclKind::Var)
            && ast.first(d) == d
            && ast.is_static_local(d)
            && let Some(f) = mangle::enclosing_function(ast, d)
        {
            let key = (ast.first(f), mangle::decl_name(ast, d));
            declared.entry(key.clone()).or_default().push(d);
            order.push((d, key));
        }
    }
    let mut numbers = StaticLocalNumbers::default();
    let mut straight: FxHashMap<DeclId, Vec<DeclId>> = FxHashMap::default();
    // The index at each place a static local is declared at: none where a
    // function counts otherwise. The pattern of an instantiated function
    // has its static locals at the same places, and those of a discarded
    // statement, which is not instantiated, but which clang counts.
    let mut places: FxHashMap<Loc, Option<u32>> = FxHashMap::default();
    let mut indices = Vec::new();
    for (d, key) in order {
        let index = numbers.number(ast, d);
        let all = &declared[&key];
        let (f, name) = key;
        let settled = all.len() == 1 || {
            let reached = straight.entry(f).or_insert_with(|| straight_statics(ast, f));
            let i = index as usize;
            // C names the second one by what the module holds already.
            !ast.lang_c
                && reached
                    .iter()
                    .copied()
                    .filter(|&s| mangle::decl_name(ast, s) == name)
                    .take(i + 1)
                    .eq(all.iter().copied().take(i + 1))
                && all.len() > i
        };
        let at = ast.decls.get(d).loc();
        let place = places.entry(at).or_insert(Some(index));
        *place = place.filter(|&p| settled && p == index);
        if !emit.is_templated(f) {
            indices.push((d, at));
        }
    }
    indices.into_iter().filter_map(|(d, at)| Some((d, places[&at]?))).collect()
}

/// The declarations of functions whose local entities no other unit can name
/// (an internal function, or one neither inline nor instantiated) that clang
/// numbers together, in the order it names them first: the local classes and
/// enumerations of one name, with the static locals of that name, and the
/// unnamed ones a typedef names, with the static structured bindings and the
/// static anonymous unions. kiln numbers each kind in declaration order.
/// Static locals alone are not among them ([`settled_indices`]), but for
/// structured bindings: clang does not number those of a function other units
/// can name, kiln counts them there with the anonymous unions.
pub(super) fn shared_numbers(ast: &Ast, emit: &Emit<'_>) -> FxHashSet<DeclId> {
    let mut groups: FxHashMap<(DeclId, Option<String>), (Vec<DeclId>, bool)> = FxHashMap::default();
    for d in ast.decls.ids().filter(|&d| ast.first(d) == d) {
        let bindings = ast.decls.decomp_bindings(d).is_some();
        let union = ast.is_static_local(d) && anonymous_union(ast, d).is_some();
        let (is_tag, internal) = match ast.decls.get(d).kind() {
            DeclKind::CXXRecord | DeclKind::Enum => (true, !mangle::tag_externally_visible(ast, d)),
            DeclKind::Var if ast.is_static_local(d) => (false, mangle::is_internal_symbol(ast, d)),
            _ => continue,
        };
        let Some(f) = mangle::effective_ctx(ast, d)
            .filter(|&c| mangle::is_function_kind(ast.decls.get(c).kind()))
            .filter(|&c| bindings || union || internal || !is_shared_function(ast, emit, c))
        else {
            continue;
        };
        let name = mangle::decl_name(ast, d);
        if name.is_empty() && !bindings && !union {
            continue;
        }
        let unnamed = bindings || union || ast.decls.typedef_for_anon(d).is_some();
        let group = groups.entry((ast.first(f), (!unnamed).then_some(name))).or_default();
        group.0.push(d);
        group.1 |= is_tag || unnamed;
    }
    groups
        .into_values()
        .filter(|(all, tags)| *tags && all.len() > 1)
        .flat_map(|(all, _)| all)
        .collect()
}

/// The anonymous union static local `d` is the unnamed variable of.
fn anonymous_union(ast: &Ast, d: DeclId) -> Option<DeclId> {
    if !mangle::decl_name(ast, d).is_empty() || ast.decls.decomp_bindings(d).is_some() {
        return None;
    }
    ast.types.as_record(ast.decls.get(d).ty()?)
}

/// The static anonymous unions of functions, and the static locals of the
/// same function that have the name of a member of one. The compilers name
/// such a union after its first named member and count it among the static
/// locals of that name; kiln counts the unnamed variables of a function by
/// themselves.
pub(super) fn beside_anonymous_unions(ast: &Ast) -> FxHashSet<DeclId> {
    let mut out = FxHashSet::default();
    let mut members: FxHashMap<DeclId, FxHashSet<String>> = FxHashMap::default();
    let mut named = Vec::new();
    for d in ast.decls.ids() {
        if matches!(ast.decls.get(d).kind(), DeclKind::Var)
            && ast.first(d) == d
            && ast.is_static_local(d)
            && let Some(f) = mangle::enclosing_function(ast, d).map(|f| ast.first(f))
        {
            match anonymous_union(ast, d) {
                Some(union) => {
                    out.insert(d);
                    member_names(ast, union, members.entry(f).or_default());
                }
                None => named.push((d, f)),
            }
        }
    }
    // A union in a discarded statement of a pattern counts too: a static
    // local made of another is declared at the same place.
    let mut places = FxHashSet::default();
    for &(d, f) in &named {
        if members.get(&f).is_some_and(|m| m.contains(&mangle::decl_name(ast, d))) {
            places.insert(ast.decls.get(d).loc());
        }
    }
    out.extend(
        named.into_iter().map(|(d, _)| d).filter(|&d| places.contains(&ast.decls.get(d).loc())),
    );
    out
}

/// Adds the names of the data members of anonymous record `r`, those of the
/// anonymous records in it included.
fn member_names(ast: &Ast, r: DeclId, out: &mut FxHashSet<String>) {
    for m in ast.members(r).filter(|&m| ast.decls.get(m).kind() == DeclKind::Field) {
        let name = mangle::decl_name(ast, m);
        if !name.is_empty() {
            out.insert(name);
        } else if let Some(inner) = ast.decls.get(m).ty().and_then(|t| ast.types.as_record(t)) {
            member_names(ast, inner, out);
        }
    }
}

/// Whether clang gives the local entities of `f` linkage: the function that
/// holds them all is inline or instantiated.
pub(super) fn is_shared_function(ast: &Ast, emit: &Emit<'_>, f: DeclId) -> bool {
    let mut outer = f;
    while let Some(g) = mangle::enclosing_function(ast, outer) {
        outer = g;
    }
    emit.fn_is_inline(outer) || mangle::fn_is_template_instantiation(ast, outer)
}

/// The local classes and enumerations of a function other units can name that
/// share their name with one declared more than once there: clang counts the
/// declarations, kiln the entities.
pub(super) fn redeclared_tags(ast: &Ast) -> FxHashSet<DeclId> {
    let mut groups: FxHashMap<(DeclId, String), (Vec<DeclId>, bool)> = FxHashMap::default();
    for d in ast.decls.ids().filter(|&d| ast.first(d) == d) {
        if matches!(ast.decls.get(d).kind(), DeclKind::CXXRecord | DeclKind::Enum)
            && let Some(f) = mangle::effective_ctx(ast, d)
                .filter(|&c| mangle::is_function_kind(ast.decls.get(c).kind()))
        {
            let name = mangle::decl_name(ast, d);
            let group = groups.entry((ast.first(f), name)).or_default();
            group.0.push(d);
            group.1 |= ast.redecls_of(d).nth(1).is_some();
        }
    }
    groups.into_values().filter(|(_, again)| *again).flat_map(|(all, _)| all).collect()
}

/// The static locals that are emitted whenever function `f` is, in order:
/// those before the first statement that may leave some out.
fn straight_statics(ast: &Ast, f: DeclId) -> Vec<DeclId> {
    let mut out = Vec::new();
    if let Some(body) = ast.redecls_of(f).find_map(|r| ast.decls.function(r)?.body) {
        straight(ast, body, &mut out);
    }
    out
}

/// Walks `s`; false once control may not reach what follows.
fn straight(ast: &Ast, s: StmtId, out: &mut Vec<DeclId>) -> bool {
    match ast.stmts.get(s).kind() {
        StmtKind::CompoundStmt => {
            let body: Vec<StmtId> = ast.lists.iter(ast.stmts.compound_body(s)).collect();
            body.into_iter().all(|s| straight(ast, s, out))
        }
        StmtKind::NullStmt => true,
        StmtKind::ExprStmt => returns(ast, ast.stmts.expr_stmt_expr(s)),
        StmtKind::DeclStmt => ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(s)).all(|d| {
            if ast.decls.var(d).is_some() && ast.is_static_local(d) {
                out.push(ast.first(d));
            }
            ast.decls.var(d).and_then(|v| v.init).is_none_or(|e| returns(ast, e))
        }),
        _ => false,
    }
}

/// Whether control passes `e`, but for exceptions: it holds no statement,
/// and nothing that is known not to return.
fn returns(ast: &Ast, e: ExprId) -> bool {
    let mut stack = vec![e];
    while let Some(x) = stack.pop() {
        match ast.exprs.get(x).kind() {
            ExprKind::StmtExpr
            | ExprKind::CXXThrowExpr
            | ExprKind::CoawaitExpr
            | ExprKind::CoyieldExpr => return false,
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr => {
                let Some(f) = callee_decl(ast, x) else { return false };
                let noreturn = ast.decls.builtin_id(ast.first(f)).is_some()
                    || ast.redecls_of(f).any(|r| {
                        crate::layout::props::attrs(ast, r).any(|a| a.kind == AttrKind::NORETURN)
                            || ast
                                .decls
                                .get(r)
                                .ty()
                                .and_then(|t| ast.types.proto(ast.types.canonical(t)))
                                .is_some_and(|p| p.info().noreturn())
                    });
                if noreturn {
                    return false;
                }
            }
            _ => {}
        }
        ast.exprs.children_into(x, &ast.lists, &mut stack);
    }
    true
}
