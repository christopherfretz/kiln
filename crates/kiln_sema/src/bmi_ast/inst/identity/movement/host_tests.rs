//! WP-5356. Missing or inconsistent context evidence cannot certify
//! placement ([basic.link]/6, [dcl.meaning.general]). These arena shapes
//! deliberately violate invariants of a completed source parse.

use super::{Fuel, MAX_DEPTH, block_host, block_placement};
use kiln_ast::decl::{
    DeclFlags, DeclKind, DeclMisc, FnSpec, FunctionData, NewDecl, Payload, Redecl, TemplLink,
};
use kiln_ast::lambda::LambdaData;
use kiln_ast::names::DeclName;
use kiln_ast::types::TypeContext;
use kiln_ast::{Ast, DeclHead, DeclId, ListId, QualType};
use kiln_source::Loc;
use kiln_source::symbol::Interner;
use std::sync::Arc;

fn arena() -> Ast {
    Ast::new(Arc::new(Interner::new()), TypeContext::default())
}

fn head(ctx: DeclId) -> DeclHead {
    DeclHead::new(ctx, DeclName::EMPTY, Loc::INVALID)
}

fn function(ast: &mut Ast, ctx: DeclId) -> DeclId {
    ast.builder().function(head(ctx), DeclKind::Function, QualType::ERROR, FnSpec::new(), None)
}

#[test]
fn unsupported_context_cannot_be_walked_through() {
    let mut ast = arena();
    let ns = ast.tu;
    let outer = function(&mut ast, ns);
    let gap = ast.decls.push(
        NewDecl {
            kind: DeclKind::Empty,
            flags: DeclFlags::empty(),
            misc: DeclMisc::new(),
            name: DeclName::EMPTY,
            ctx: Some(outer),
            loc: Loc::INVALID,
            ty: None,
        },
        Payload::None(0),
    );
    let inner = function(&mut ast, gap);
    let block = function(&mut ast, inner);
    assert_eq!(kiln_abi::mangle::local_extern_ns(&ast, block), Some(ns));
    assert!(block_host(&ast, block).is_none());
}

#[test]
fn written_owner_cannot_switch_the_manglers_namespace() {
    let mut ast = arena();
    let ns = ast.tu;
    let other = ast.builder().namespace(head(ns), false, None);
    let first = function(&mut ast, ns);
    // The canonical placement chain leads back to the right namespace.
    // That cannot repair an invalid intermediate owner in the first walk.
    let wrong = ast.builder().function(
        head(other),
        DeclKind::Function,
        QualType::ERROR,
        FnSpec::new(),
        Some(first),
    );
    let closure = ast.builder().closure_record(head(ns).flags(DeclFlags::IMPLICIT), false);
    let lambda = ast.exprs.lambdas.push(LambdaData::new(closure, Loc::INVALID));
    ast.decls.set_closure(closure, lambda);
    ast.set_closure_owner(closure, wrong);
    let call = function(&mut ast, closure);
    let block = function(&mut ast, call);
    assert_eq!(kiln_abi::mangle::local_extern_ns(&ast, block), Some(ns));
    assert_eq!(ast.semantic_parent(wrong), Some(other));
    assert!(block_placement(&ast, wrong, ns, &mut Fuel(MAX_DEPTH)).is_some());
    assert!(block_host(&ast, block).is_none());
}

#[test]
fn placement_chain_must_end_in_the_target_namespace() {
    let mut ast = arena();
    let ns = ast.tu;
    let other = ast.builder().namespace(head(ns), false, None);
    let anchor = function(&mut ast, other);
    let block = function(&mut ast, anchor);
    let result = block_host(&ast, block).unwrap();
    assert_eq!(result.anchor, anchor);
    assert_eq!(result.hosts, [anchor]);
    assert!(block_placement(&ast, anchor, ns, &mut Fuel(MAX_DEPTH)).is_none());
}

#[test]
fn missing_placement_parent_does_not_end_the_walk_successfully() {
    let mut ast = arena();
    let group = ast.redecls.new_group(ast.decls.next_id());
    let detached = ast.decls.push(
        NewDecl {
            kind: DeclKind::Function,
            flags: DeclFlags::empty(),
            misc: DeclMisc::new(),
            name: DeclName::EMPTY,
            ctx: None,
            loc: Loc::INVALID,
            ty: Some(QualType::ERROR),
        },
        Payload::Function(FunctionData {
            redecl: Redecl { prev: None, group },
            params: ListId::EMPTY,
            body: None,
            spec: FnSpec::new(),
            templ: TemplLink::NONE,
        }),
    );
    assert!(super::placement_parent(&ast, detached).is_none());
    assert!(block_placement(&ast, detached, ast.tu, &mut Fuel(MAX_DEPTH)).is_none());
}

#[test]
fn a_block_declaration_is_not_an_anchor() {
    let mut ast = arena();
    let ns = ast.tu;
    let run = function(&mut ast, ns);
    let finish = function(&mut ast, run);
    let nested = function(&mut ast, finish);
    assert!(ast.is_block_scope_extern(finish));
    assert_eq!(super::placement_parent(&ast, finish), Some(ns));
    assert!(block_placement(&ast, finish, ns, &mut Fuel(MAX_DEPTH)).is_none());
    assert_eq!(block_host(&ast, nested).unwrap().anchor, run);
}
