//! How g++ numbers the closure types of a unit.
//!
//! g++ gives every closure type a number, also those no other unit can name
//! (`$_N` for clang). It counts those of one signature apart in what holds
//! the lambda-expression: the body of a function, or the initializer of a
//! variable or of a data member. A lambda-expression takes its number where
//! its declarator ends: one in an init-capture or in the trailing return
//! type comes before the one around it, one in the body belongs to the call
//! operator.
//!
//! Before 16, a lambda with a `static` call operator is counted by its
//! parameters without the first one. That is not written here: what holds
//! such a lambda gives none of its closure types a number.

use std::collections::hash_map::Entry;

use kiln_ast::Ast;
use kiln_ast::decl::{DeclKind, FnStorage};
use kiln_ast::ids::DeclId;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::emission::Emit;
use crate::mangle::{self, gnu::GnuClosure};

/// The closure types of a unit.
#[derive(Default)]
pub(super) struct Closures {
    /// The numbers of those whose place g++ is known to count so: not those
    /// of `apart`, nor any that shares its place with one of these.
    pub(super) numbers: FxHashMap<DeclId, GnuClosure>,
    /// Those beside a lambda with a `static` call operator, itself included,
    /// which the version counts otherwise.
    pub(super) beside_static: FxHashSet<DeclId>,
}

/// The first g++ that counts a lambda with a `static` call operator as any
/// other.
const COUNTS_STATIC: u32 = 16;

/// How g++ `version` counts the closure types of `ast`. Those in the
/// initializer of a variable or member of `shifted` share their numbers with
/// one that is not among them ([`super::places::shifted`]).
pub(super) fn numbers(
    ast: &Ast,
    emit: &Emit<'_>,
    version: u32,
    apart: &FxHashSet<DeclId>,
    shifted: FxHashSet<DeclId>,
) -> Closures {
    let mut places: FxHashMap<DeclId, Vec<(DeclId, DeclId)>> = FxHashMap::default();
    let mut unsettled = shifted;
    for d in ast.decls.ids().filter(|&d| ast.first(d) == d) {
        let Some(l) = ast.closure_lambda(d) else { continue };
        if emit.is_templated(d) {
            continue;
        }
        let Some(written) = ast.closure_owner(d) else { continue };
        let owner = ast.first(written);
        // One in a type or signature is parsed before what is declared.
        let inside = written < d && holds(ast, owner, d) && !apart.contains(&d);
        match ast.exprs.lambdas.get(l).call_op {
            Some(op) if inside => {
                places.entry(owner).or_default().push((op, d));
            }
            _ => {
                unsettled.insert(owner);
                unsettle_around(ast, d, &mut unsettled);
            }
        }
    }
    let mut out = Closures::default();
    for (owner, mut closures) in places {
        if version < COUNTS_STATIC && closures.iter().any(|&(op, _)| is_static(ast, op)) {
            out.beside_static.extend(closures.iter().map(|&(_, d)| d));
            continue;
        }
        if unsettled.contains(&owner) {
            continue;
        }
        // The call operator is declared where the declarator ends.
        closures.sort_unstable();
        let mut counts: FxHashMap<String, u32> = FxHashMap::default();
        let mut signatures = Vec::new();
        for &(op, _) in &closures {
            signatures.push(mangle::gnu::closure_signature(ast, op));
        }
        // A signature that names a closure type tells two apart that are
        // spelled alike here.
        if closures.len() > 1 && signatures.iter().any(Option::is_none) {
            continue;
        }
        let in_function = mangle::is_function_kind(ast.decls.get(owner).kind());
        for (&(_, d), signature) in closures.iter().zip(signatures) {
            let number = match counts.entry(signature.unwrap_or_default()) {
                Entry::Occupied(mut e) => {
                    *e.get_mut() += 1;
                    *e.get()
                }
                Entry::Vacant(e) => *e.insert(1),
            };
            out.numbers.insert(d, GnuClosure { number, owner: (!in_function).then_some(owner) });
        }
    }
    out
}

/// Whether call operator `op` is `static`.
fn is_static(ast: &Ast, op: DeclId) -> bool {
    ast.decls.function(op).is_some_and(|f| f.spec.storage() == FnStorage::Static)
}

/// Whether `owner` holds closure type `d` in a place g++ counts by: the body
/// of a function, the initializer of a variable of a namespace, or that of a
/// non-static data member. Not a default argument, a signature, a static
/// data member (counted in its class before g++ 16) or an expression of a
/// namespace.
fn holds(ast: &Ast, owner: DeclId, d: DeclId) -> bool {
    let within = |x: DeclId| ast.decls.get(x).ctx().map(|c| ast.first(c));
    match ast.decls.get(owner).kind() {
        k if mangle::is_function_kind(k) => {
            within(d) == Some(owner)
                && ast
                    .closure_lambda(d)
                    .is_some_and(|l| ast.exprs.lambdas.get(l).mangling.context.is_none())
        }
        DeclKind::Var | DeclKind::VarTemplateSpecialization => {
            mangle::effective_ctx(ast, owner).is_some_and(|c| {
                matches!(
                    ast.decls.get(c).kind(),
                    DeclKind::TranslationUnit | DeclKind::Namespace | DeclKind::LinkageSpec
                )
            }) && ast.decls.decomp_bindings(owner).is_none()
        }
        DeclKind::Field => within(d).is_some() && within(d) == within(owner),
        _ => false,
    }
}

/// Adds what may count closure type `d` with its own: every function around
/// it, and what holds the lambda-expressions around it. g++ counts a lambda
/// in the declarator of another with that one.
fn unsettle_around(ast: &Ast, d: DeclId, out: &mut FxHashSet<DeclId>) {
    let mut next = vec![d];
    let mut seen = FxHashSet::default();
    while let Some(x) = next.pop() {
        if !seen.insert(x) {
            continue;
        }
        if mangle::is_function_kind(ast.decls.get(x).kind()) || ast.closure_lambda(x).is_some() {
            out.insert(ast.first(x));
        }
        if let Some(o) = ast.closure_owner(x) {
            out.insert(ast.first(o));
            next.push(o);
        }
        next.extend(ast.decls.get(x).ctx());
    }
}
