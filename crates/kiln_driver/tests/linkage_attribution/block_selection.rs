//! WP-5356, [basic.link]/6 and [dcl.meaning.general]. Selection above
//! and below the declaration that owns a block extern must agree with
//! an independent parse of the resulting namespace layout.

use super::{compare, dependency, first, key, parse, row};
use kiln_ast::DeclId;
use kiln_driver::front_end::FrontEnd;
use kiln_driver::linkage_names::{DependencySites, SiteCause};
use kiln_driver::{
    DeclIdentityMove, NamespaceRename, TuLinkage, attributed_linkage_names,
    attributed_linkage_names_after_move, decl_identity_key, linkage_names,
};
use std::sync::Mutex;

const MOVE: NamespaceRename<'static> = NamespaceRename { from: &["legacy"], to: &["acme"] };

// Both compatibility levels must give the same key for these ordinary
// namespace entities. Pin the ABI name on each independently parsed image.
fn overlay(src: &str, name: &str, abi: &str) -> Vec<u8> {
    let keys = Mutex::new(Vec::new());
    parse(src, true, |fe| {
        let actual = linkage_names(fe, None);
        assert_eq!(first(&actual, name).name.as_ref(), abi);
        keys.lock().unwrap().push(key(&actual, name).to_vec());
    });
    let mut keys = keys.into_inner().unwrap();
    let result = keys.pop().unwrap();
    assert_eq!(keys, std::slice::from_ref(&result));
    result
}

fn check_hosts(fe: &FrontEnd<'_, '_>, tu: &TuLinkage, name: &str, expected: &[DeclId]) {
    let hosts = DeclIdentityMove::block_extern_hosts(fe.ast, row(tu, name).decl).unwrap();
    assert_eq!(hosts.len(), expected.len(), "{hosts:?} vs {expected:?}");
    assert!(hosts.iter().all(|h| expected.contains(h)), "{hosts:?} vs {expected:?}");
    for &host in expected {
        assert!(hosts.contains(&host), "{hosts:?} lacks {host:?}");
        let original = decl_identity_key(fe.ast, fe.sm, host, None).unwrap();
        let dep = dependency(first(tu, name), &original);
        assert!(dep.occurrences.is_empty() && !dep.tag_conditional);
        assert_eq!(dep.sites, DependencySites::Incomplete(SiteCause::NotWritten));
        compare(tu, &[&original]);
    }
}

/// [temp.expl.spec], [temp.inst]. A retained specialization determines
/// the negative placement decision even when its whole namespace moves.
#[test]
fn retained_specialization_overrides_namespace_for_block_name() {
    let src = "namespace legacy { template<class> int run();
        template<> int run<int>() { void finish(); finish(); return 0; } }
        int call() { return legacy::run<int>(); }";
    let before = format!("{src} namespace legacy {{ int also; }}");
    // The retained specialization still needs a declaration of its template.
    let tail = "namespace acme { int also; template<class> int run(); }";
    let kept = overlay(&format!("{src} {tail}"), "finish", "_ZN6legacy6finishEv");
    let moved = overlay(&src.replace("legacy", "acme"), "finish", "_ZN4acme6finishEv");
    assert_ne!(kept, moved);
    parse(&before, true, |fe| {
        let ast = fe.ast;
        let original = attributed_linkage_names(fe, None);
        let finish = row(&original, "finish").decl;
        let instance = ast.semantic_parent(finish).unwrap();
        let template = ast.spec_info(instance).unwrap().1.template;
        let ns = ast.enclosing_namespace_by_ctx(instance);
        let hosts = [ast.entity_key(instance), ast.entity_key(template)];
        check_hosts(fe, &original, "finish", &hosts);
        assert_eq!(key(&original, "finish"), kept);
        let also = row(&original, "legacy::also").decl;
        let retained = DeclIdentityMove::new(ast, fe.sm, MOVE, &[ns], &[instance]).unwrap();
        assert_ne!(retained.entity_key(also).unwrap().as_ref(), key(&original, "legacy::also"));
        let selected = DeclIdentityMove::new(ast, fe.sm, MOVE, &[template], &[]).unwrap();
        for (plan, expected) in [(&retained, &kept), (&selected, &moved)] {
            let projected = attributed_linkage_names_after_move(fe, plan);
            assert_eq!(plan.entity_key(finish).unwrap().as_ref(), expected);
            assert_eq!(key(&projected, "finish"), expected);
            check_hosts(fe, &projected, "finish", &hosts);
        }
    });
}

/// [expr.prim.lambda.closure], [temp.inst]. A retained call-operator
/// specialization has no independently movable spelling in the initializer.
#[test]
fn retaining_lambda_operator_does_not_retain_the_block_name() {
    let src = "namespace legacy { inline int run = [](auto) {
        extern int counter; return counter; }(1); } int call() { return legacy::run; }";
    let moved = overlay(&src.replace("legacy", "acme"), "counter", "_ZN4acme7counterE");
    parse(src, true, |fe| {
        let ast = fe.ast;
        let original = attributed_linkage_names(fe, None);
        let run = row(&original, "legacy::run").decl;
        let call = ast
            .decls
            .ids()
            .find(|&d| ast.spec_info(d).is_some() && ast.call_op_lambda(d).is_some())
            .unwrap();
        let plan = DeclIdentityMove::new(ast, fe.sm, MOVE, &[run], &[call]).unwrap();
        let projected = attributed_linkage_names_after_move(fe, &plan);
        let counter = row(&original, "counter").decl;
        assert_eq!(first(&original, "counter").name.as_ref(), "_ZN6legacy7counterE");
        assert_ne!(key(&original, "counter"), moved);
        assert_eq!(plan.entity_key(counter).unwrap().as_ref(), moved);
        assert_eq!(key(&projected, "counter"), moved);
        for tu in [&original, &projected] {
            check_hosts(fe, tu, "counter", &[ast.entity_key(run)]);
        }
    });
}

/// [class.friend], [basic.lookup.argdep]. Moving just the function leaves
/// the parameter type behind. Moving its defining class moves both names.
#[test]
fn block_name_follows_friend_and_its_defining_class() {
    let src = "namespace legacy { struct S { friend int get(S) {
        extern int counter; return counter; } }; } int call() { return get(legacy::S{}); }";
    let get_only = "namespace legacy { struct S {}; }
        namespace acme { int get(legacy::S) { extern int counter; return counter; } }
        int call() { return acme::get(legacy::S{}); }";
    let both = src.replace("legacy", "acme");
    for (selected, post, abi) in [
        ("legacy::get", get_only, "_ZN4acme3getEN6legacy1SE"),
        ("legacy::S", both.as_str(), "_ZN4acme3getENS_1SE"),
    ] {
        let expected = overlay(post, "counter", "_ZN4acme7counterE");
        let expected_get = overlay(post, "acme::get", abi);
        parse(src, true, |fe| {
            let original = attributed_linkage_names(fe, None);
            let get = row(&original, "legacy::get").decl;
            let class = row(&original, "legacy::S").decl;
            let counter = row(&original, "counter").decl;
            let mover = row(&original, selected).decl;
            let plan = DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[mover], &[]).unwrap();
            let projected = attributed_linkage_names_after_move(fe, &plan);
            assert_eq!(first(&original, "counter").name.as_ref(), "_ZN6legacy7counterE");
            for (d, name, actual) in
                [(counter, "counter", &expected), (get, "legacy::get", &expected_get)]
            {
                assert_ne!(key(&original, name), actual);
                assert_eq!(plan.entity_key(d).unwrap().as_ref(), actual);
                assert_eq!(key(&projected, name), actual);
            }
            for tu in [&original, &projected] {
                check_hosts(fe, tu, "counter", &[fe.ast.entity_key(get), fe.ast.entity_key(class)]);
            }
        });
    }
}
