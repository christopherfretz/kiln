//! The scope and selected declaration of a nested local class's class-key friend.

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::friend_form::FriendBindingRule::{EnclosingClass, InnermostNamespace};
use kiln_ast::types::TypeNames;
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn with_ast(src: &str, check: impl FnOnce(&Ast)) -> Vec<String> {
    let sm = SourceManager::new();
    let main = sm.add_virtual("local-friends.cpp", src.to_owned()).unwrap();
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let unit = parse_tu(
        &sm,
        &interner,
        main,
        &engine,
        Target::for_arch(Arch::X86_64),
        &ParseOptions::default(),
        ConstexprLimits::default(),
    );
    check(&unit.ast);
    sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect()
}

#[test]
fn enclosing_class_lookup_keeps_the_base_tag_and_using_owner() {
    let src = include_str!(
        "../../../tests/conformance/class.friend/local-class-friend-base-member-run.cpp"
    );
    let errors = with_ast(src, |ast| {
        let friends: Vec<_> = ast
            .decls
            .ids()
            .filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
            .map(|d| ast.friend_binding(d))
            .collect();
        assert_eq!(friends.len(), 2);
        let names = AstNames::new(ast);
        let mut bound = String::new();
        let target = friends[0].bound.expect("unique befriended base member");
        names.write_decl_name(target, true, &mut bound);
        assert_eq!(bound, "B::X");
        for b in &friends {
            assert_eq!(b.bound, Some(ast.first(target)));
            assert_eq!(b.rule, EnclosingClass);
            assert!(!b.introduces);
        }
        let via = friends[0].via.expect("using-declaration that brought in B::X");
        let mut using = String::new();
        names.write_decl_name(via, true, &mut using);
        assert_eq!(using, "Outer::X");
        assert_eq!(ast.decls.get(via).kind(), DeclKind::Using);
        assert!(friends[1].via.is_none());
    });
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn enclosing_class_search_stops_at_the_innermost_block() {
    let errors = with_ast(
        "namespace N { struct X; }
        void f() { using N::X; { struct Outer { struct Inner { friend struct X; }; }; } }",
        |ast| {
            let f = ast.decls.ids().find(|&d| ast.decls.get(d).kind() == DeclKind::Friend).unwrap();
            let b = ast.friend_binding(f);
            assert_eq!(b.rule, InnermostNamespace);
            assert!(b.introduces);
            assert!(b.via.is_none());
            let t = b.bound.expect("tag introduced in the inner block");
            assert_eq!(
                ast.decls.get(t).ctx().map(|c| ast.decls.get(c).kind()),
                Some(DeclKind::Function)
            );
        },
    );
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn ambiguous_enclosing_base_lookup_has_no_bound_entity() {
    let src = include_str!(
        "../../../tests/conformance/class.friend/local-class-friend-base-member-ambiguous.cpp"
    );
    let errors = with_ast(src, |ast| {
        let f = ast.decls.ids().find(|&d| ast.decls.get(d).kind() == DeclKind::Friend).unwrap();
        let b = ast.friend_binding(f);
        assert_eq!(b.rule, EnclosingClass);
        assert!(b.bound.is_none());
        assert!(b.via.is_none());
        assert!(!b.introduces);
    });
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("found in multiple base classes"), "{errors:?}");
}
