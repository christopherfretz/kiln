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

#[test]
fn reports_range_structured_binding_and_defaulted_comparison_adl() {
    use kiln_ast::written_refs::TokenLessRole::{DefaultedCmpMember, Get, RangeBegin, RangeEnd};

    let u = parse(
        "namespace fallback {
           struct Base {};
           constexpr int first[] = {1};
           constexpr const int* begin(const Base&) { return first; }
           constexpr const int* end(const Base&) { return first + 1; }
           template<unsigned I> constexpr int get(const Base&) { return 1; }
           constexpr bool operator==(const Base&, const Base&) { return true; }
         }
         namespace mason { struct S : fallback::Base {}; }
         namespace llvm {
           constexpr int second[] = {2};
           constexpr const int* begin(const mason::S&) { return second; }
           constexpr const int* end(const mason::S&) { return second + 1; }
           template<unsigned I> constexpr int get(const mason::S&) { return 2; }
           constexpr bool operator==(const mason::S&, const mason::S&) { return false; }
         }
         namespace std {
           template<class T> struct tuple_size;
           template<unsigned, class T> struct tuple_element;
           template<> struct tuple_size<mason::S> { static constexpr int value = 1; };
           template<> struct tuple_element<0, mason::S> { using type = int; };
         }
         namespace mason { struct C { S s; constexpr bool operator==(const C&) const = default; }; }
         constexpr int loop() { int sum = 0; for (int n : mason::S{}) sum += n; return sum; }
         constexpr int binding() { auto [v] = mason::S{}; return v; }
         constexpr int unaffected() {
           int sum = 0; for (int n : fallback::Base{}) sum += n; return sum;
         }
         static_assert(loop() == 1);
         static_assert(binding() == 1);
         static_assert(unaffected() == 1);
         static_assert(mason::C{} == mason::C{});",
    );
    let path = [u.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &path)], ..Default::default() };
    let report = analyze_ns_rename(&u.ast, &u.sm, &cf).unwrap();
    let mut roles = report.unverified_token_less.iter().map(|row| row.role).collect::<Vec<_>>();
    roles.sort_unstable();
    assert_eq!(roles, [RangeBegin, RangeEnd, Get, DefaultedCmpMember], "{report:?}");
    for row in report.unverified_token_less {
        assert_eq!(row.index, 0);
        assert_ne!(row.holder, Some(u.decl("", "unaffected")));
        let set = u.ast.written_refs.token_less_adl_set(&row).expect("original ADL set");
        assert!(set.namespaces().contains(&u.ns("mason")));
    }
    assert!(report.collisions.is_empty(), "{:?}", report.collisions);
}

#[test]
fn rejects_incompatible_function_redeclaration_details() {
    use kiln_ast::NsMergeConflictKind::{CompatibleRedeclaration, Conflict, Unverified};

    let u = parse(
        "namespace mason {
           int repeated_default(int = 1);
           constexpr int mismatched();
           consteval int immediate();
           void must_be_noreturn();
           void deleted();
           int late_inline() { return 1; }
           [[noreturn]] void early_noreturn();
           inline int early_inline() { return 1; }
           int add_default(int);
           auto deduced() { return 1; }
         }
         namespace llvm {
           int repeated_default(int = 1);
           int mismatched();
           constexpr int immediate();
           [[noreturn]] void must_be_noreturn();
           void deleted() = delete;
           inline int late_inline();
           void early_noreturn();
           int early_inline();
           int add_default(int = 1);
           int deduced();
         }",
    );
    let path = [u.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &path)], ..Default::default() };
    let report = analyze_ns_rename(&u.ast, &u.sm, &cf).unwrap();
    let actual = report.collisions.iter().map(|c| (c.name, c.kind)).collect::<Vec<_>>();
    let expected = [
        (u.id("repeated_default"), Conflict),
        (u.id("mismatched"), Conflict),
        (u.id("immediate"), Conflict),
        (u.id("must_be_noreturn"), Conflict),
        (u.id("deleted"), Conflict),
        (u.id("late_inline"), Conflict),
        (u.id("early_noreturn"), CompatibleRedeclaration),
        (u.id("early_inline"), CompatibleRedeclaration),
        (u.id("add_default"), CompatibleRedeclaration),
        (u.id("deduced"), Unverified),
    ];
    assert_eq!(actual, expected, "{report:?}");
}

#[test]
fn compares_block_scope_declarations_in_their_merged_target_namespace() {
    use kiln_ast::NsMergeConflictKind::{CompatibleRedeclaration, Conflict};

    let u = parse(
        "namespace mason {
           int object;
           int kind_difference;
           void return_type(int);
           void same_type(int);
           void first() { extern int only_in_blocks; }
         }
         namespace llvm {
           void inside() {
             extern double object;
             void kind_difference();
             int return_type(int);
             void same_type(int);
             extern double only_in_blocks;
             int local_only;
           }
           int local_only;
         }",
    );
    let path = [u.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &path)], ..Default::default() };
    let report = analyze_ns_rename(&u.ast, &u.sm, &cf).unwrap();
    let actual = report.collisions.iter().map(|c| (c.name, c.kind)).collect::<Vec<_>>();
    assert_eq!(
        actual,
        [
            (u.id("object"), Conflict),
            (u.id("kind_difference"), Conflict),
            (u.id("return_type"), Conflict),
            (u.id("same_type"), CompatibleRedeclaration),
            (u.id("only_in_blocks"), Conflict),
        ],
        "{report:?}"
    );
    for collision in report.collisions {
        assert!(collision.declarations.into_iter().any(|d| u.ast.is_block_scope_extern(d)));
    }
}

#[test]
fn separates_overload_signatures_and_detects_parameters_whose_tags_merge() {
    use kiln_ast::NsMergeConflictKind::{CompatibleRedeclaration, Conflict};

    let u = parse(
        "struct A { int a; };
         struct B { int b; };
         template<class T> concept Wide = sizeof(T) > 1;
         template<class T> concept More = Wide<T> && sizeof(T) > 2;
         namespace mason {
           int* begin(const A&);
           int* end(const A&);
           A operator co_await(A);
           template<class T> auto returns(T t) -> decltype(t.a);
           template<Wide T> int constraints(T);
           template<class T> int head(T);
           struct Same;
           int formerly_distinct(Same*) { return 1; }
         }
         namespace llvm {
           int* begin(const B&);
           int* end(const B&);
           B operator co_await(B);
           template<class T> auto returns(T t) -> decltype(t.b);
           template<More T> int constraints(T);
           template<class T, int N = 0> int head(T);
           struct Same;
           int formerly_distinct(Same*) { return 2; }
         }",
    );
    let path = [u.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &path)], ..Default::default() };
    let report = analyze_ns_rename(&u.ast, &u.sm, &cf).unwrap();
    let actual = report.collisions.iter().map(|c| (c.name, c.kind)).collect::<Vec<_>>();
    assert_eq!(
        actual,
        [(u.id("Same"), CompatibleRedeclaration), (u.id("formerly_distinct"), Conflict),],
        "{report:?}"
    );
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
    let report = view.rename_report().unwrap();
    assert_eq!(report.merges.len(), 2, "{report:?}");
    assert!(report.merges.iter().any(|m| m.namespace == NsRef::Real(existing)));
    assert!(!report.merges.iter().any(|m| m.namespace == NsRef::Real(u.ns("llvm"))));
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

#[test]
fn reports_ordinary_lookup_changes_in_a_defaulted_comparison() {
    use kiln_ast::names::OverloadedOperator;
    use kiln_ast::written_refs::{RefLookup, TokenLessRole};

    let u = parse(
        r"
        namespace fallback {
        struct Member {};
        constexpr bool operator==(const Member&, const Member&) { return true; }
        }
        namespace mason {
        bool operator==(const fallback::Member&, const fallback::Member&) = delete;
        }
        namespace llvm {
        struct W {
          fallback::Member m;
          constexpr bool operator==(const W&) const = default;
        };
        static_assert(W{}.operator==(W{}));
        }
    ",
    );
    let path = [u.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &path)], ..Default::default() };
    let report = analyze_ns_rename(&u.ast, &u.sm, &cf).unwrap();
    let [change] = report.changed_token_less_lookups.as_slice() else { panic!("{report:?}") };
    assert_eq!(change.selection.role, TokenLessRole::DefaultedCmpMember);
    assert_eq!(change.selection.how, RefLookup::Adl);
    assert_eq!(change.selection.index, 0);
    assert_eq!(change.name, DeclName::operator(OverloadedOperator::EqualEqual));
    assert!(change.before.found.is_not_found());
    assert_eq!(change.after.found.entries().len(), 1);
    assert_eq!(u.ast.decls.get(change.after.found.single().unwrap()).name(), change.name);
    assert!(report.unverified_token_less.is_empty());
}

#[test]
fn reports_new_ordinary_co_await_candidates_at_implicit_suspend_sites() {
    use kiln_ast::names::OverloadedOperator;
    use kiln_ast::written_refs::{RefLookup, TokenLessRole};

    let u = parse(
        r"
        namespace std {
        template<class R, class... A> struct coroutine_traits { using promise_type = typename R::promise_type; };
        template<class P = void> struct coroutine_handle;
        template<> struct coroutine_handle<void> {
          static coroutine_handle from_address(void*) noexcept { return {}; }
          void* address() const noexcept { return nullptr; }
        };
        template<class P> struct coroutine_handle : coroutine_handle<> {
          static coroutine_handle from_address(void*) noexcept { return {}; }
          static coroutine_handle from_promise(P&) noexcept { return {}; }
        };
        }
        struct Never {
          bool await_ready() const noexcept;
          void await_suspend(std::coroutine_handle<>) const noexcept;
          void await_resume() const noexcept;
        };
        struct Awaitable {
          constexpr bool await_ready() const noexcept { return true; }
          constexpr void await_suspend(std::coroutine_handle<>) const noexcept {}
          constexpr void await_resume() const noexcept {}
        };
        namespace mason { int operator co_await(Awaitable); }
        namespace llvm {
        struct Task {
          struct promise_type {
            Task get_return_object() { return {}; }
            Awaitable initial_suspend() noexcept { return {}; }
            Never final_suspend() noexcept { return {}; }
            void return_void() noexcept {}
            void unhandled_exception() {}
          };
        };
        Task probe() { co_return; }
        }
    ",
    );
    let path = [u.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &path)], ..Default::default() };
    let report = analyze_ns_rename(&u.ast, &u.sm, &cf).unwrap();
    assert_eq!(report.changed_token_less_lookups.len(), 2, "{report:?}");
    for change in report.changed_token_less_lookups {
        assert_eq!(change.selection.role, TokenLessRole::OperatorCoAwait);
        assert_eq!(change.selection.how, RefLookup::Builtin);
        assert_eq!(change.selection.holder, Some(u.decl("llvm", "probe")));
        assert!(change.selection.entity.is_none());
        assert_eq!(change.name, DeclName::operator(OverloadedOperator::Coawait));
        assert!(change.before.found.is_not_found());
        assert_eq!(change.after.found.entries().len(), 1);
        assert_eq!(u.ast.decls.get(change.after.found.single().unwrap()).name(), change.name);
    }
    assert!(report.unverified_token_less.is_empty());
}

#[test]
fn rejects_conflicting_variable_redeclarations_and_flags_unproved_initialization() {
    use kiln_ast::NsMergeConflictKind::{Conflict, Unverified};

    let u = parse(
        r"
        namespace mason {
          alignas(16) extern int aligned;
          int initialized = 1;
          extern thread_local int tls;
          int inline_late = 1;
          extern int different_bound[2];
          extern int static_late;
          extern int const_late;
        }
        namespace llvm {
          int aligned;
          constinit extern int initialized;
          int tls;
          inline extern int inline_late;
          int different_bound[3];
          static int static_late;
          extern constexpr int const_late = 1;
        }
        int runtime();
        namespace mason {
          constinit extern int dynamic;
          alignas(16) extern int mismatched_align;
          int late_align;
        }
        namespace llvm {
          int dynamic = runtime();
          alignas(32) extern int mismatched_align;
          alignas(16) extern int late_align;
        }
    ",
    );
    let path = [u.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &path)], ..Default::default() };
    let report = analyze_ns_rename(&u.ast, &u.sm, &cf).unwrap();
    let findings = report.collisions.iter().map(|c| (c.name, c.kind)).collect::<Vec<_>>();
    assert_eq!(
        findings,
        [
            (u.id("aligned"), Conflict),
            (u.id("initialized"), Conflict),
            (u.id("tls"), Conflict),
            (u.id("inline_late"), Conflict),
            (u.id("different_bound"), Conflict),
            (u.id("static_late"), Conflict),
            (u.id("const_late"), Conflict),
            (u.id("dynamic"), Unverified),
            (u.id("mismatched_align"), Conflict),
            (u.id("late_align"), Conflict),
        ],
        "{report:?}"
    );
}

#[test]
fn distinguishes_structural_overloads_and_compatible_variable_and_tag_declarations() {
    use kiln_ast::NsMergeConflictKind::CompatibleRedeclaration;

    let u = parse(
        r"
        struct Host {
          int a;
          long b;
        };
        template<class T> struct V {};
        template<class T> using Ref = V<T>;
        template<int N> struct Number {};
        namespace mason {
          void vector(V<int>);
          void alias(Ref<int>);
          template<class T> void dependent(V<T>);
          void array(const int (&)[2]);
          void member(int Host::*);
          template<class T> struct Forward;
          template<class T> struct Defined;
          enum class Opaque : int;
          extern int delayed_align;
          extern constinit int before;
          extern int incomplete[];
          extern const int still_const;
        }
        namespace llvm {
          void vector(V<long>);
          void alias(Ref<char>);
          template<class T> void dependent(V<T*>);
          void array(const int (&)[3]);
          void member(long Host::*);
          template<class U> struct Forward;
          template<class U> struct Defined { int value; };
          enum class Opaque : int;
          alignas(16) int delayed_align;
          int before = 1;
          int incomplete[3];
          extern constexpr int still_const = 1;
        }
        namespace mason {
          enum class DefinedEnum : int;
          extern thread_local int tls_valid;
          inline extern int inline_before;
          int inline_before;
          alignas(32) extern int same_align;
          static int earlier_static = 1;
          extern const int earlier_external;
          void numeric(Number<1>);
        }
        namespace llvm {
          enum class DefinedEnum : int { E };
          thread_local int tls_valid;
          extern int inline_before;
          alignas(32) int same_align;
          extern int earlier_static;
          constexpr int earlier_external = 1;
          void numeric(Number<2>);
        }
    ",
    );
    let path = [u.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &path)], ..Default::default() };
    let report = analyze_ns_rename(&u.ast, &u.sm, &cf).unwrap();
    let findings = report.collisions.iter().map(|c| (c.name, c.kind)).collect::<Vec<_>>();
    let names = [
        "Forward",
        "Defined",
        "Opaque",
        "delayed_align",
        "before",
        "incomplete",
        "still_const",
        "DefinedEnum",
        "tls_valid",
        "inline_before",
        "same_align",
        "earlier_static",
        "earlier_external",
    ];
    assert_eq!(findings, names.map(|n| (u.id(n), CompatibleRedeclaration)), "{report:?}");
}

#[test]
fn flags_conflicting_template_defaults_and_unverified_specializations() {
    use kiln_ast::NsMergeConflictKind::{Conflict, Unverified};

    let u = parse(
        r"
        namespace mason {
          template<class T = int> struct Repeated;
          template<class T> struct Special;
          template<> struct Special<int> {};
          template<class T> struct Partial;
          template<class T> struct Partial<T*> {};
          enum class EnumBase : int;
        }
        namespace llvm {
          template<class U = long> struct Repeated;
          template<class U> struct Special;
          template<> struct Special<int> {};
          template<class U> struct Partial;
          template<class U> struct Partial<U*> {};
          enum class EnumBase : unsigned;
        }
    ",
    );
    let path = [u.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &path)], ..Default::default() };
    let report = analyze_ns_rename(&u.ast, &u.sm, &cf).unwrap();
    let findings = report.collisions.iter().map(|c| (c.name, c.kind)).collect::<Vec<_>>();
    assert_eq!(
        findings,
        [
            (u.id("Repeated"), Conflict),
            (u.id("Special"), Unverified),
            (u.id("Partial"), Unverified),
            (u.id("EnumBase"), Conflict),
        ],
        "{report:?}"
    );
}
