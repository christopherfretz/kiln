//! WP-4534: in-place namespace definitions and point-of-declaration
//! lookup ([namespace.def.general], [namespace.qual], [basic.lookup.unqual]).

use super::*;
use kiln_ast::lookup::LookupKind;
use kiln_ast::ns_lookup::{NamespaceLookupAt, ns_rename_merges};
use kiln_source::symbol::Symbol;

#[test]
fn merges_descendants_and_preserves_positioned_lookup_order() {
    let u = parse(
        "long select(long);
         namespace mason { int select(int); }
         namespace mason::yaml {
           long choose(long);
           int duplicate(int);
           int x = 1;
           auto earlier = choose(0);
         }
         namespace llvm::yaml {
           int choose(int);
           long duplicate(int);
           int x = 2;
           auto inner = choose(0);
           auto parent = select(0);
         }
         auto outer = ::mason::yaml::choose(0);
         namespace client {
           using namespace ::mason::yaml;
           auto nominated = choose(0);
         }
         auto stale = ::llvm::yaml::choose(0);",
    );
    let llvm = u.ns("llvm");
    let mason = u.ns("mason");
    let old_yaml = u.ns("llvm::yaml");
    let yaml = u.ns("mason::yaml");
    let path = [u.sym("mason")];
    let edits = [(llvm, path.as_slice())];
    let cf = NsCounterfactual { rename_ns: &edits, ..Default::default() };
    let root = NsRef::Real(u.ast.tu);
    let resolve = |path: &[Symbol]| resolve_ns_path(&u.ast, &cf, root, path).unwrap();
    assert_eq!(resolve(&[u.sym("mason")]), Some(NsRef::Real(mason)));
    assert_eq!(resolve(&[u.sym("mason"), u.sym("yaml")]), Some(NsRef::Real(yaml)));
    assert_eq!(resolve(&[u.sym("llvm"), u.sym("yaml")]), None);
    let own = |ns, name| {
        lookup_in_namespace(&u.ast, NsRef::Real(ns), u.id(name), &cf)
            .unwrap()
            .decls()
            .map(|d| u.ast.first(d))
            .collect::<Vec<_>>()
    };
    let long = u.ast.first(u.decl("mason::yaml", "choose"));
    let int = u.ast.first(u.decl("llvm::yaml", "choose"));
    assert_eq!(own(yaml, "choose"), [long, int]);
    assert_eq!(own(old_yaml, "choose"), [long, int]);
    let dup_mason = u.ast.first(u.decl("mason::yaml", "duplicate"));
    let dup_llvm = u.ast.first(u.decl("llvm::yaml", "duplicate"));
    assert_eq!(own(yaml, "duplicate"), [dup_mason, dup_llvm]);
    let x_mason = u.ast.first(u.decl("mason::yaml", "x"));
    let x_llvm = u.ast.first(u.decl("llvm::yaml", "x"));
    assert_eq!(own(yaml, "x"), [x_mason, x_llvm]);
    assert_eq!(own(old_yaml, "x"), [x_mason, x_llvm]);

    let exact = NamespaceLookupAt::new(&u.ast, &u.sm, &cf).unwrap();
    assert_eq!(
        exact.path(NsRef::Real(old_yaml)).unwrap(),
        Some(vec![u.sym("mason"), u.sym("yaml")])
    );
    for (scope, holder, expected) in
        [("mason::yaml", "earlier", vec![long]), ("llvm::yaml", "inner", vec![long, int])]
    {
        let d = u.decl(scope, holder);
        let row = u
            .ast
            .written_refs
            .iter()
            .find(|(_, r)| r.enclosing == Some(d) && u.sm.span_text(r.range) == Some("choose"))
            .expect("written choose");
        let lookup = exact
            .lookup(row.1.range.lo, d, &[], false, u.id("choose"), LookupKind::Ordinary)
            .unwrap()
            .unwrap();
        let got: Vec<_> = lookup.found.entries().iter().map(|e| u.ast.first(e.decl)).collect();
        assert_eq!(got, expected, "{holder}");
    }

    let merges = exact.rename_merges();
    assert_eq!(merges, ns_rename_merges(&u.ast, &cf).unwrap());
    assert_eq!(merges.len(), 2, "{merges:?}");
    assert!(merges.iter().any(|m| m.namespace == NsRef::Real(mason)));
    assert!(merges.iter().any(|m| m.namespace == NsRef::Real(yaml)));
    assert_original_cross_kind_fixture_refused();
}

/// With the original `namespace CrossKind {}` vs `struct CrossKind {};` pair
/// present across the merged `mason::yaml` / `llvm::yaml` scopes, the symmetric
/// layout name check refuses the cross-kind conflict (`[basic.scope.scope]/4`).
fn assert_original_cross_kind_fixture_refused() {
    let with_cross_kind = parse(
        "long select(long);
         namespace mason { int select(int); }
         namespace mason::yaml {
           long choose(long);
           int duplicate(int);
           int x = 1;
           namespace CrossKind {}
           auto earlier = choose(0);
         }
         namespace llvm::yaml {
           int choose(int);
           long duplicate(int);
           int x = 2;
           struct CrossKind {};
           auto inner = choose(0);
           auto parent = select(0);
         }",
    );
    let ck_llvm = with_cross_kind.ns("llvm");
    let ck_struct = with_cross_kind.ast.first(with_cross_kind.decl("llvm::yaml", "CrossKind"));
    let ck_path = [with_cross_kind.sym("mason")];
    let ck_edits = [(ck_llvm, ck_path.as_slice())];
    let ck_cf = NsCounterfactual { rename_ns: &ck_edits, ..Default::default() };
    let ck_root = NsRef::Real(with_cross_kind.ast.tu);
    assert_eq!(
        resolve_ns_path(&with_cross_kind.ast, &ck_cf, ck_root, &[with_cross_kind.sym("mason")]),
        Err(NsViewError::Unanswerable(ck_struct))
    );
    assert_eq!(
        NamespaceLookupAt::new(&with_cross_kind.ast, &with_cross_kind.sm, &ck_cf).unwrap_err(),
        NsViewError::Unanswerable(ck_struct)
    );
    assert_eq!(
        ns_rename_merges(&with_cross_kind.ast, &ck_cf),
        Err(NsViewError::Unanswerable(ck_struct))
    );
}

/// `[basic.scope.scope]/4`: namespace vs non-namespace layout conflicts refuse
/// symmetrically (`NsViewError::Unanswerable`) in both directions: whether a
/// moved namespace meets a destination variable/class or an existing
/// destination namespace in a merged parent meets a variable/class carried in by
/// the renamed subtree.
#[test]
fn rejects_namespace_vs_non_namespace_conflicts_symmetrically() {
    let cases = [
        (
            "existing-ns-vs-moved-var",
            "namespace mason::yaml { int y; }
             namespace llvm { int yaml; }",
            "llvm",
            "yaml",
        ),
        (
            "moved-ns-vs-existing-var",
            "namespace mason { int yaml; }
             namespace llvm::yaml { int y; }",
            "mason",
            "yaml",
        ),
        (
            "existing-nested-ns-vs-moved-struct",
            "namespace mason::yaml { namespace CrossKind {} }
             namespace llvm::yaml { struct CrossKind {}; }",
            "llvm::yaml",
            "CrossKind",
        ),
        (
            "moved-nested-ns-vs-existing-struct",
            "namespace mason::yaml { struct CrossKind {}; }
             namespace llvm::yaml { namespace CrossKind {} }",
            "mason::yaml",
            "CrossKind",
        ),
    ];
    for (label, src, blame_scope, blame_name) in cases {
        let u = parse(src);
        let llvm = u.ns("llvm");
        let blame = u.ast.first(u.decl(blame_scope, blame_name));
        let path = [u.sym("mason")];
        let edits = [(llvm, path.as_slice())];
        let cf = NsCounterfactual { rename_ns: &edits, ..Default::default() };
        let root = NsRef::Real(u.ast.tu);
        assert_eq!(
            resolve_ns_path(&u.ast, &cf, root, &[u.sym("mason")]),
            Err(NsViewError::Unanswerable(blame)),
            "{label}: resolve_ns_path"
        );
        assert_eq!(
            lookup_in_namespace(&u.ast, NsRef::Real(u.ns("mason")), u.id(blame_name), &cf)
                .unwrap_err(),
            NsViewError::Unanswerable(blame),
            "{label}: lookup_in_namespace"
        );
        assert_eq!(
            NamespaceLookupAt::new(&u.ast, &u.sm, &cf).unwrap_err(),
            NsViewError::Unanswerable(blame),
            "{label}: NamespaceLookupAt::new"
        );
        assert_eq!(
            ns_rename_merges(&u.ast, &cf),
            Err(NsViewError::Unanswerable(blame)),
            "{label}: ns_rename_merges"
        );
    }
}

#[test]
fn wraps_all_openings_in_place_without_pp1() {
    let u = parse_checked_at(
        "#define ADD(n) int n;
         namespace std { int unrelated; }
         namespace llvm { namespace yaml { ADD(first) } }
         namespace llvm { namespace yaml { ADD(second) } }",
        false,
        &[],
        Arch::AArch64,
    )
    .unwrap();
    let target = [u.sym("outer"), u.sym("mason"), u.sym("llvm")];
    let edits = [(u.ns("llvm"), target.as_slice())];
    let cf = NsCounterfactual { rename_ns: &edits, ..Default::default() };
    let root = NsRef::Real(u.ast.tu);
    let path = [target[0], target[1], target[2], u.sym("yaml")];
    let yaml = resolve_ns_path(&u.ast, &cf, root, &path).unwrap().unwrap();
    assert_eq!(yaml, NsRef::Real(u.ns("llvm::yaml")));
    for member in ["first", "second"] {
        let found = lookup_in_namespace(&u.ast, yaml, u.id(member), &cf).unwrap();
        assert_eq!(found.decls().count(), 1);
    }
    let exact = NamespaceLookupAt::new(&u.ast, &u.sm, &cf).unwrap();
    assert_eq!(exact.path(yaml).unwrap(), Some(path.to_vec()));
    assert_eq!(
        resolve_ns_path(&u.ast, &cf, root, &[u.sym("std")]).unwrap(),
        Some(NsRef::Real(u.ns("std")))
    );
}

#[test]
fn composes_with_explicit_creation_and_a_descendant_rehome() {
    let u = parse("namespace llvm { namespace yaml { int x; } namespace kept {} }\n");
    let llvm = u.ns("llvm");
    let yaml = u.ns("llvm::yaml");
    let root = NsRef::Real(u.ast.tu);
    let new_ns = [NewNs { parent: root, name: u.sym("tools"), inline: false }];
    let path = [u.sym("mason")];
    let rename_ns = [(llvm, path.as_slice())];
    let cf = NsCounterfactual {
        new_ns: &new_ns,
        rename_ns: &rename_ns,
        rehome_ns: &[(yaml, NsRef::New(0))],
        ..Default::default()
    };
    let resolve = |path: &[Symbol]| resolve_ns_path(&u.ast, &cf, root, path).unwrap();
    assert_eq!(resolve(&[u.sym("tools"), u.sym("yaml")]), Some(NsRef::Real(yaml)));
    assert_eq!(resolve(&[u.sym("mason"), u.sym("yaml")]), None);
    assert_eq!(resolve(&[u.sym("mason"), u.sym("kept")]), Some(NsRef::Real(u.ns("llvm::kept"))));
}

#[test]
fn refuses_only_the_expanded_name_and_rejects_overlapping_or_invalid_inputs() {
    let u = parse(
        "#define NAME llvm\nnamespace llvm {}\nnamespace NAME {}\nnamespace other { namespace kids {} }",
    );
    let llvm = u.ns("llvm");
    let other = u.ns("other");
    let kids = u.ns("other::kids");
    let a = [u.sym("a")];
    let b = [u.sym("b")];
    let root = NsRef::Real(u.ast.tu);
    let resolve = |cf: &NsCounterfactual<'_>| resolve_ns_path(&u.ast, cf, root, &a);
    let cf = NsCounterfactual { rename_ns: &[(llvm, &a)], ..Default::default() };
    assert!(
        matches!(resolve(&cf), Err(NsViewError::MacroNamespaceName { at, .. }) if at.is_macro())
    );
    let cf = NsCounterfactual { rename_ns: &[(other, &a), (kids, &b)], ..Default::default() };
    assert_eq!(resolve(&cf), Err(NsViewError::OverlappingRename(other)));
    let cf = NsCounterfactual {
        rename_ns: &[(other, &a)],
        rehome_ns: &[(other, root)],
        ..Default::default()
    };
    assert_eq!(resolve(&cf), Err(NsViewError::OverlappingRename(other)));
    let far = DeclId::new(u.ast.decls.next_id().index() + 10);
    let cf = NsCounterfactual { rename_ns: &[(far, &a)], ..Default::default() };
    assert_eq!(resolve(&cf), Err(NsViewError::NoSuchDecl(far)));
    let cf = NsCounterfactual {
        rename_ns: &[(other, &a)],
        rehome_ns: &[(kids, NsRef::New(5))],
        ..Default::default()
    };
    assert_eq!(resolve(&cf), Err(NsViewError::NoSuchNewNs(5)));
    let cf =
        NsCounterfactual { rename_ns: &[(other, &a)], add: &[(root, far)], ..Default::default() };
    assert_eq!(resolve(&cf), Err(NsViewError::NoSuchDecl(far)));
}

#[test]
fn composition_still_checks_namespace_layout_names() {
    let u = parse("namespace llvm {} int mason; namespace old {}");
    let rename = [(u.ns("llvm"), &[u.sym("mason")][..])];
    let cf = NsCounterfactual { rename_ns: &rename, ..Default::default() };
    assert_eq!(
        resolve_ns_path(&u.ast, &cf, NsRef::Real(u.ast.tu), &[u.sym("mason")]),
        Err(NsViewError::Unanswerable(u.decl("", "mason")))
    );
}

#[test]
fn wraps_at_the_original_opening_before_an_existing_parent() {
    let u = parse(
        "namespace llvm { struct Type {}; int value; }
         int probe;
         namespace mason { int later; }",
    );
    let llvm = u.ns("llvm");
    let mason = u.ns("mason");
    let target = [u.sym("mason"), u.sym("llvm")];
    let rename = [(llvm, target.as_slice())];
    let cf = NsCounterfactual { rename_ns: &rename, ..Default::default() };
    let exact = NamespaceLookupAt::new(&u.ast, &u.sm, &cf).unwrap();
    let probe = u.decl("", "probe");
    let at = u.ast.decls.get(probe).loc();
    let result = exact
        .lookup(at, probe, &target, true, u.id("value"), LookupKind::Ordinary)
        .unwrap()
        .unwrap();
    assert_eq!(result.found.single(), Some(u.decl("llvm", "value")));
    let merges = exact.rename_merges();
    assert_eq!(merges, ns_rename_merges(&u.ast, &cf).unwrap());
    assert_eq!(merges.len(), 1, "{merges:?}");
    assert_eq!(merges[0].namespace, NsRef::Real(mason));
    assert_eq!(merges[0].wrapper_roots, [llvm]);
}

#[test]
fn in_place_wrap_keeps_a_partial_macro_invocation_in_its_body() {
    let u = parse(
        "#define BODY int value; } int sibling;\n
         namespace llvm { namespace yaml { BODY }",
    );
    let root = NsRef::Real(u.ast.tu);
    let llvm = u.ns("llvm");
    let yaml = u.ns("llvm::yaml");
    let mason = u.sym("mason");
    let new_ns = [NewNs { parent: root, name: mason, inline: false }];
    let move_body = NsCounterfactual {
        new_ns: &new_ns,
        rehome_ns: &[(yaml, NsRef::New(0))],
        ..Default::default()
    };
    let yaml_def = u.ast.namespace_def(yaml).expect("namespace def for yaml");
    let rbrace = yaml_def.rbrace.expect("rbrace for yaml");
    assert_eq!(
        resolve_ns_path(&u.ast, &move_body, root, &[mason, u.sym("yaml")]),
        Err(NsViewError::MacroProducedOpening {
            opening: yaml,
            macro_name: u.sym("BODY"),
            site: u.sm.expansion_loc(rbrace),
            spelled: u.sm.spelling_loc(rbrace),
        })
    );
    let target = [mason, u.sym("llvm")];
    let rename = [(llvm, target.as_slice())];
    let cf = NsCounterfactual { rename_ns: &rename, ..Default::default() };
    assert_eq!(
        resolve_ns_path(&u.ast, &cf, root, &[mason, u.sym("llvm"), u.sym("yaml")]),
        Ok(Some(NsRef::Real(yaml)))
    );
}

#[test]
fn merged_scope_keeps_rooted_directives_and_hides_same_scope_tags() {
    let u = parse(
        "namespace shared { int reachable; }
         namespace mason { struct Name {}; }
         namespace llvm { int Name; using namespace ::shared; }
         int probe;",
    );
    let llvm = u.ns("llvm");
    let mason = u.ns("mason");
    let path = [u.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(llvm, &path)], ..Default::default() };
    let reached = lookup_in_namespace(&u.ast, NsRef::Real(mason), u.id("reachable"), &cf).unwrap();
    assert_eq!(reached.decls().collect::<Vec<_>>(), [u.decl("shared", "reachable")]);
    let exact = NamespaceLookupAt::new(&u.ast, &u.sm, &cf).unwrap();
    let probe = u.decl("", "probe");
    let at = u.ast.decls.get(probe).loc();
    let query = |kind| exact.lookup(at, probe, &path, true, u.id("Name"), kind).unwrap().unwrap();
    assert_eq!(query(LookupKind::Ordinary).found.single(), Some(u.decl("llvm", "Name")));
    assert_eq!(query(LookupKind::Tag).found.single(), Some(u.decl("mason", "Name")));
}

#[test]
fn nested_rename_keeps_its_lexical_parent() {
    let u = parse("namespace llvm::yaml { int member; } namespace other {}");
    let yaml = u.ns("llvm::yaml");
    for target in [[u.sym("other"), u.sym("yaml")], [u.sym("yaml"), u.sym("leaf")]] {
        let cf = NsCounterfactual { rename_ns: &[(yaml, &target)], ..Default::default() };
        assert_eq!(
            resolve_ns_path(&u.ast, &cf, NsRef::Real(u.ast.tu), &target),
            Err(NsViewError::InvalidRename(yaml))
        );
    }
    let target = [u.sym("llvm"), u.sym("leaf")];
    let cf = NsCounterfactual { rename_ns: &[(yaml, &target)], ..Default::default() };
    assert_eq!(
        resolve_ns_path(&u.ast, &cf, NsRef::Real(u.ast.tu), &target),
        Ok(Some(NsRef::Real(yaml)))
    );
    assert!(ns_rename_merges(&u.ast, &cf).unwrap().is_empty());
}

#[test]
fn inline_opening_must_precede_plain_wrappers_and_reopenings() {
    for (src, valid) in [
        ("inline namespace mason {} namespace llvm { int x; }", true),
        ("namespace llvm { int x; } inline namespace mason {}", false),
    ] {
        let u = parse(src);
        let llvm = u.ns("llvm");
        let target = [u.sym("mason"), u.sym("llvm")];
        let cf = NsCounterfactual { rename_ns: &[(llvm, &target)], ..Default::default() };
        let result = resolve_ns_path(&u.ast, &cf, NsRef::Real(u.ast.tu), &target);
        if valid {
            assert_eq!(result, Ok(Some(NsRef::Real(llvm))));
        } else {
            assert!(matches!(result, Err(NsViewError::Unanswerable(_))), "{result:?}");
        }
    }
    let bad = parse("namespace llvm { int x; } inline namespace mason {}");
    let target = [bad.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(bad.ns("llvm"), &target)], ..Default::default() };
    assert!(matches!(
        resolve_ns_path(&bad.ast, &cf, NsRef::Real(bad.ast.tu), &target),
        Err(NsViewError::Unanswerable(_))
    ));
    let u = parse("inline namespace mason {} namespace llvm { int x; }");
    let target = [u.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &target)], ..Default::default() };
    let view = NamespaceLookupAt::new(&u.ast, &u.sm, &cf).unwrap();
    let root = NsRef::Real(u.ast.tu);
    assert_eq!(view.resolve_ns_path(root, &target).unwrap(), Some(NsRef::Real(u.ns("mason"))));
    assert_eq!(
        view.lookup_in_namespace(root, u.id("x")).unwrap().decls().collect::<Vec<_>>(),
        [u.decl("llvm", "x")]
    );
    assert!(view.ns_closure(root).unwrap().is_empty());
    assert_eq!(view.rename_merges().len(), 1);
    assert_eq!(view.resolve_ns_path(root, &[u.sym("llvm")]).unwrap(), None);
}

#[test]
fn wraps_nested_openings_below_their_original_lexical_parent() {
    let u = parse(
        "namespace llvm {
           namespace yaml { int early; }
           namespace mason { namespace yaml { int existing; } }
         }
         namespace llvm::yaml { int later; }",
    );
    let yaml = u.ns("llvm::yaml");
    let existing = u.ns("llvm::mason::yaml");
    let target = [u.sym("llvm"), u.sym("mason"), u.sym("yaml")];
    let cf = NsCounterfactual { rename_ns: &[(yaml, &target)], ..Default::default() };
    let view = NamespaceLookupAt::new(&u.ast, &u.sm, &cf).unwrap();
    let root = NsRef::Real(u.ast.tu);
    assert_eq!(view.resolve_ns_path(root, &target).unwrap(), Some(NsRef::Real(existing)));
    assert_eq!(view.resolve_ns_path(root, &[target[0], target[2]]).unwrap(), None);
    for (name, owner) in
        [("early", "llvm::yaml"), ("later", "llvm::yaml"), ("existing", "llvm::mason::yaml")]
    {
        let rows = view.lookup_in_namespace(NsRef::Real(existing), u.id(name)).unwrap();
        assert_eq!(rows.decls().collect::<Vec<_>>(), [u.decl(owner, name)]);
    }
    let merges = view.rename_merges();
    assert_eq!(merges.len(), 2, "{merges:?}");
    assert!(merges.iter().any(|m| m.namespace == NsRef::Real(existing)));
    assert!(!merges.iter().any(|m| m.namespace == NsRef::Real(u.ns("llvm"))));
}

#[test]
fn warm_path_lookup_ignores_unrelated_namespace_children() {
    use kiln_ast::ns_lookup::view_steps;
    use std::fmt::Write;

    let work = |count| {
        let mut source =
            String::from("namespace llvm::yaml { int a; } namespace mason::yaml { int b; }");
        for i in 0..count {
            writeln!(source, "namespace unrelated_{i} {{}}").unwrap();
        }
        let u = parse(&source);
        let target = [u.sym("mason"), u.sym("yaml")];
        let cf =
            NsCounterfactual { rename_ns: &[(u.ns("llvm"), &target[..1])], ..Default::default() };
        let view = NamespaceLookupAt::new(&u.ast, &u.sm, &cf).unwrap();
        let root = NsRef::Real(u.ast.tu);
        let yaml = Some(NsRef::Real(u.ns("mason::yaml")));
        assert_eq!(view.resolve_ns_path(root, &target).unwrap(), yaml);
        view_steps();
        for _ in 0..20 {
            assert_eq!(view.resolve_ns_path(root, &target).unwrap(), yaml);
        }
        view_steps()
    };
    let small = work(8);
    assert!(small > 0);
    assert_eq!(work(4_000), small);
}
