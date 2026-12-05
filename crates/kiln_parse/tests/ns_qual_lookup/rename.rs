//! WP-4534: in-place namespace definitions and point-of-declaration
//! lookup ([namespace.def.general], [namespace.qual], [basic.lookup.unqual]).

use super::*;
use kiln_ast::lookup::LookupKind;
use kiln_ast::ns_lookup::{NamespaceLookupAt, analyze_ns_rename};
use kiln_source::symbol::Symbol;

#[test]
fn merges_descendants_and_reports_collisions_and_source_lookup_changes() {
    let u = parse(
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

    let report = analyze_ns_rename(&u.ast, &u.sm, &cf).unwrap();
    assert_eq!(report.merges.len(), 2, "{report:?}");
    assert!(report.merges.iter().any(|m| m.namespace == NsRef::Real(mason)));
    assert!(report.merges.iter().any(|m| m.namespace == NsRef::Real(yaml)));
    let collisions: Vec<_> = report.collisions.iter().map(|c| c.name).collect();
    assert_eq!(collisions, [u.id("duplicate"), u.id("x"), u.id("CrossKind")], "{report:?}");
    let changed = |scope, holder, spelling| {
        let d = u.decl(scope, holder);
        report.changed_lookups.iter().any(|change| {
            let row = u.ast.written_refs.get(change.entry);
            row.enclosing == Some(d) && u.sm.span_text(row.range) == Some(spelling)
        })
    };
    assert!(!changed("mason::yaml", "earlier", "choose"), "{report:?}");
    assert!(changed("llvm::yaml", "inner", "choose"), "{report:?}");
    assert!(changed("llvm::yaml", "parent", "select"), "{report:?}");
    assert!(changed("", "outer", "choose"), "{report:?}");
    assert!(changed("client", "nominated", "choose"), "{report:?}");
    assert!(changed("", "stale", "llvm"), "{report:?}");
    assert!(changed("", "stale", "choose"), "{report:?}");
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
    let report = analyze_ns_rename(&u.ast, &u.sm, &cf).unwrap();
    assert_eq!(report.merges.len(), 1, "{report:?}");
    assert_eq!(report.merges[0].namespace, NsRef::Real(mason));
    assert_eq!(report.merges[0].wrapper_roots, [llvm]);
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
    assert_eq!(
        resolve_ns_path(&u.ast, &move_body, root, &[mason, u.sym("yaml")]),
        Err(NsViewError::NotPlainText(yaml))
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
fn reports_adl_calls_with_ordinary_winners_and_dependent_candidates() {
    let u = parse(
        "namespace mason { struct S {}; }
         constexpr int k(...) { return 1; }
         constexpr int operator+(mason::S, long) { return 1; }
         constexpr int guide(...) { return 1; }
         namespace llvm {
           constexpr int k(mason::S) { return 2; }
           constexpr int operator+(mason::S, int) { return 2; }
           template<class T> constexpr int guide(T) { return 2; }
         }
         namespace unaffected { struct S {}; }
         template<class T> constexpr int dep(T s) { return k(s); }
         template<class T> constexpr int unknown(T s) { return adl_only(s); }
         static_assert(k(mason::S{}) == 1);
         static_assert(mason::S{} + 0 == 1);
         static_assert(guide(mason::S{}) == 1);
         static_assert(dep(mason::S{}) == 1);
         static_assert(k(unaffected::S{}) == 1);",
    );
    let path = [u.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &path)], ..Default::default() };
    let report = analyze_ns_rename(&u.ast, &u.sm, &cf).unwrap();
    let spellings: Vec<_> = report
        .unverified_lookups
        .iter()
        .map(|&id| u.sm.span_text(u.ast.written_refs.get(id).range).unwrap())
        .collect();
    for s in ["+", "guide", "adl_only"] {
        assert!(spellings.contains(&s), "{spellings:?}");
    }
    assert_eq!(spellings.iter().filter(|&&s| s == "k").count(), 2, "{spellings:?}");
    assert!(!spellings.contains(&"s"), "{spellings:?}");
}

#[test]
fn reports_directive_and_using_changes_without_local_lookup_noise() {
    let u = parse(
        "namespace base { int own(int); int overloaded(int); }
         namespace elsewhere { int value; }
         namespace mason { using namespace base; using base::overloaded; int choose(int); }
         namespace llvm {
           long own(long);
           long overloaded(long);
           long choose(long);
           int value;
           struct S { static int member; };
           template<int T> int probe(int arg) {
             int local = T + arg;
             return local + S::member + ::llvm::S::member;
           }
         }
         auto a = mason::own(0);
         auto b = mason::overloaded(0);
         namespace client {
           using namespace mason;
           using namespace ::elsewhere;
           using ::mason::choose;
           auto c = choose(0);
           auto d = value;
         }",
    );
    let path = [u.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &path)], ..Default::default() };
    let report = analyze_ns_rename(&u.ast, &u.sm, &cf).unwrap();
    let refs = &u.ast.written_refs;
    let changed = |holder, spelling| {
        report
            .changed_lookups
            .iter()
            .find(|change| {
                let r = refs.get(change.entry);
                r.enclosing == Some(holder) && u.sm.span_text(r.range) == Some(spelling)
            })
            .unwrap_or_else(|| panic!("missing change for {spelling}: {report:?}"))
    };
    assert_eq!(
        changed(u.decl("", "a"), "own").after.as_ref().unwrap().found.single(),
        Some(u.decl("llvm", "own"))
    );
    assert_eq!(
        changed(u.decl("", "b"), "overloaded").after.as_ref().unwrap().found.entries().len(),
        2
    );
    assert!(changed(u.decl("client", "d"), "value").after.as_ref().unwrap().found.is_ambiguous());
    assert!(
        report.changed_lookups.iter().any(|change| {
            let r = refs.get(change.entry);
            r.role == kiln_ast::written_refs::RefRole::UsingDecl
                && u.sm.span_text(r.range) == Some("choose")
        }),
        "{report:?}"
    );
    assert!(
        report.changed_lookups.iter().any(|change| {
            let row = refs.get(change.entry);
            row.role == kiln_ast::written_refs::RefRole::Nns
                && u.sm.span_text(row.range) == Some("llvm")
                && change.after.as_ref().is_some_and(|result| result.found.is_not_found())
        }),
        "{report:?}"
    );
    for &id in &report.unverified_lookups {
        let r = refs.get(id);
        assert!(
            !matches!(u.sm.span_text(r.range), Some("T" | "arg" | "local" | "member")),
            "{r:?}"
        );
    }
}

#[test]
fn classifies_compatible_redeclarations_and_omits_distinct_template_overloads() {
    use kiln_ast::NsMergeConflictKind::{CompatibleRedeclaration, Conflict};

    let u = parse(
        "namespace mason {
           class Node; using Alias = int; extern int variable; int plain(int);
           template<class T> int h(T);
           int return_only(int); int double_def() { return 0; }
         }
         namespace llvm {
           struct Node; typedef int Alias; extern int variable; int plain(int);
           template<class U> int h(U*);
           long return_only(int); int double_def() { return 0; }
         }",
    );
    let path = [u.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &path)], ..Default::default() };
    let report = analyze_ns_rename(&u.ast, &u.sm, &cf).unwrap();
    let kinds = |kind| {
        report.collisions.iter().filter(|c| c.kind == kind).map(|c| c.name).collect::<Vec<_>>()
    };
    assert_eq!(kinds(Conflict), [u.id("return_only"), u.id("double_def")], "{report:?}");
    let compatible = kinds(CompatibleRedeclaration);
    assert_eq!(compatible.len(), 4, "{report:?}");
    for name in ["Node", "Alias", "variable", "plain"] {
        assert!(compatible.contains(&u.id(name)), "{report:?}");
    }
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
    assert!(analyze_ns_rename(&u.ast, &u.sm, &cf).unwrap().merges.is_empty());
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
    assert_eq!(view.rename_report().unwrap().merges.len(), 1);
    assert_eq!(view.resolve_ns_path(root, &[u.sym("llvm")]).unwrap(), None);
}
