//! Using-declarator provenance and using-directive witnesses ([namespace.udecl],
//! [namespace.udir], [basic.lookup], [basic.lookup.argdep], [enum.udecl]).

#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::path::Path;

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::{RefLookup, RefRole, WrittenRefId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    AdlUsingRoutes, MovedDeclarations, NamespaceRename, UsingDeclarationBinding,
    UsingDeclarationRoutes, UsingDirectiveWitnessIndex, UsingRouteUnknown, decl_identity_key,
    spec_using_declaration_routes, using_declaration_routes,
};
use scratch::scratch;

const FORWARDERS: &str = "
namespace mason {
  struct N { struct Item {}; };
  template<class T> struct Box { struct Item {}; };
  enum Mode { One };
  constexpr Mode operator~(Mode mode) { return mode; }
  constexpr bool any(Mode mode) { return mode == One; }
}
namespace legacy {
  using ::mason::N;
  using ::mason::Box;
  using ::mason::operator~;
  using ::mason::any;
  N here;
}
namespace bridge {
  inline namespace version {
    using ::legacy::N;
    using ::legacy::Box;
    using ::legacy::operator~;
  }
  Box<int> sample;
}
using namespace bridge;
N through_directive;
N::Item through_directive_nns;
legacy::N qualified;
struct legacy::N elaborated;
struct Inherits : legacy::N { Inherits() : legacy::N{} {} };
template<template<class> class> struct Take {};
Take<legacy::Box> template_arg;
legacy::N::Item nested;
legacy::Box<int>::Item nested_template;
#define FORWARD_NAME legacy::N
FORWARD_NAME macro_use;
struct Base { constexpr int get() const { return 7; } };
struct Derived : Base { using Base::get; };
constexpr Derived object;
static_assert(object.get() == 7);
static_assert(any(mason::One));
static_assert(legacy::any(mason::One));
template<class T> constexpr auto flip(T mode) { return ~mode; }
static_assert(flip(mason::One) == mason::One);
static_assert(~mason::One == mason::One);
";

fn parse(path: &Path, compat: u8, check: impl FnOnce(&FrontEnd<'_, '_>) + Send) {
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    let report = run_front_end("kiln++", &args, opts, check).unwrap();
    assert_eq!(report.errors, 0, "{:?} in {}", report.first_error, path.display());
    assert_witnesses_ignore_the_layout(&args);
}

/// Every using-directive's witnesses, under the options of a tool's judging
/// parse (written references, keys, extents, the full pp record, the lookup
/// log), with the namespace layout recorded or declined: the moved set is
/// every declaration whose semantic parent is a namespace other than the
/// unit's.
fn witness_answers(args: &[String], ns_layout: bool) -> String {
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = true;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts.pp_record_scope = kiln_pp::PpRecordScope::Full;
    opts.record_lookups = true;
    opts.ns_layout = ns_layout;
    let report = run_front_end("kiln++", args, opts, |fe| {
        let ast = fe.ast;
        assert_eq!(ast.written_refs.ns_layout_declined(), !ns_layout);
        let is_ns = |d: DeclId| ast.decls.get(d).kind() == DeclKind::Namespace;
        let moved: Vec<DeclId> = ast
            .decls
            .ids()
            .filter(|&d| {
                !is_ns(d) && ast.semantic_parent(d).is_some_and(|p| p != ast.tu && is_ns(p))
            })
            .collect();
        let mut index =
            UsingDirectiveWitnessIndex::new(ast, fe.sm, MovedDeclarations::Decls(&moved));
        let mut out = format!("moved {}\n", moved.len());
        for d in ast.decls.ids() {
            if ast.decls.get(d).kind() == DeclKind::UsingDirective {
                let _ = writeln!(out, "{d:?} {:?}", index.query(d));
            }
        }
        out
    })
    .unwrap();
    report.value.expect("no translation unit")
}

/// The witness index reads nothing the namespace layout records: a unit
/// parsed with the layout declined (WP-5457) answers byte for byte as the
/// same unit with it, and is not refused.
fn assert_witnesses_ignore_the_layout(args: &[String]) {
    let with = witness_answers(args, true);
    let without = witness_answers(args, false);
    assert_eq!(with, without, "the layout changed a witness answer of {args:?}");
}

fn at(fe: &FrontEnd<'_, '_>, src: &str, phrase: &str, name: &str, role: RefRole) -> WrittenRefId {
    let offset = src.find(phrase).unwrap() + phrase.find(name).unwrap();
    let mut rows = fe.ast.written_refs.iter().filter(|(_, row)| {
        row.role == role
            && fe.sm.offset_of(fe.sm.spelling_loc(row.range.lo))
                == Some((fe.main_file.unwrap(), u32::try_from(offset).unwrap()))
    });
    let id = rows.next().unwrap_or_else(|| panic!("{phrase:?} {name:?} {role:?}")).0;
    assert!(rows.next().is_none(), "{phrase:?} {name:?} {role:?}");
    id
}

fn chain<'a>(fe: &'a FrontEnd<'_, '_>, binding: &UsingDeclarationBinding) -> Vec<&'a str> {
    binding
        .chain
        .iter()
        .map(|step| {
            let ast = fe.ast;
            assert_eq!(*step.key, *decl_identity_key(ast, fe.sm, step.decl, None).unwrap());
            let parent = ast.semantic_parent(step.decl).unwrap();
            ast.symbols().as_str(ast.decls.get(parent).name().as_ident().unwrap())
        })
        .collect()
}

fn selected(result: UsingDeclarationRoutes) -> (UsingDeclarationBinding, AdlUsingRoutes) {
    let UsingDeclarationRoutes::Selected { binding, adl } = result else { panic!("{result:?}") };
    (binding, adl)
}

fn check_spelled_forwarders(fe: &FrontEnd<'_, '_>) {
    let refs = &fe.ast.written_refs;
    for (phrase, name, role, owners) in [
        ("N here", "N", RefRole::Type, &["legacy"][..]),
        ("Box<int> sample", "Box", RefRole::Template, &["version", "legacy"]),
        ("N through_directive", "N", RefRole::Type, &["version", "legacy"]),
        ("legacy::N qualified", "N", RefRole::Type, &["legacy"]),
        ("legacy::N elaborated", "N", RefRole::Type, &["legacy"]),
        ("Inherits : legacy::N", "N", RefRole::Base, &["legacy"]),
        ("legacy::N{}", "N", RefRole::MemInit, &["legacy"]),
        ("Take<legacy::Box>", "Box", RefRole::Template, &["legacy"]),
        ("legacy::N::Item nested", "N", RefRole::Nns, &["legacy"]),
        ("N::Item through_directive_nns", "N", RefRole::Nns, &["version", "legacy"]),
        ("legacy::Box<int>::Item nested_template", "Box", RefRole::Nns, &["legacy"]),
        ("legacy::N\nFORWARD_NAME", "N", RefRole::Type, &["legacy"]),
        ("object.get()", "get", RefRole::Member, &["Derived"]),
        ("legacy::any(mason::One)", "any", RefRole::Expr, &["legacy"]),
    ] {
        let id = at(fe, FORWARDERS, phrase, name, role);
        let (binding, adl) = selected(using_declaration_routes(fe.ast, fe.sm, id, None));
        assert_eq!(chain(fe, &binding), owners, "{phrase}");
        assert_eq!(adl, AdlUsingRoutes::NotUsed, "{phrase}");
        assert_eq!(binding.entity, refs.get(id).entity.unwrap(), "{phrase}");
    }
}

fn check_operator_routes(fe: &FrontEnd<'_, '_>) -> Box<[u8]> {
    let id = at(fe, FORWARDERS, "return ~mode", "~", RefRole::Operator);
    let answer = using_declaration_routes(fe.ast, fe.sm, id, None);
    let UsingDeclarationRoutes::Definition { candidates, open } = answer else {
        panic!("{answer:?}")
    };
    assert!(open.adl);
    assert!(!open.dependent_base && !open.unresolved_using);
    let [candidate] = candidates.as_slice() else { panic!("{candidates:?}") };
    assert_eq!(chain(fe, candidate.as_ref().unwrap()), ["version", "legacy"]);

    let direct = at(fe, FORWARDERS, "~mason::One", "~", RefRole::Operator);
    let (binding, adl) = selected(using_declaration_routes(fe.ast, fe.sm, direct, None));
    assert_eq!(binding.how, RefLookup::Both);
    assert_eq!(chain(fe, &binding), ["version", "legacy"]);
    let AdlUsingRoutes::Known(alternatives) = adl else { panic!("{adl:?}") };
    assert_eq!(alternatives.len(), 1);
    assert!(alternatives[0].chain.is_empty());
    assert_eq!(alternatives[0].entity_key, binding.entity_key);

    let rows: Vec<_> = fe.ast.written_refs.specs_of(id).collect();
    assert_eq!(rows.len(), 1);
    let (binding, _) = selected(spec_using_declaration_routes(fe.ast, fe.sm, rows[0].0, None));
    assert_eq!(chain(fe, &binding), ["version", "legacy"]);
    binding.entity_key
}

#[test]
fn records_forwarders_for_each_written_binding() {
    let dir = scratch("using-routes");
    let path = dir.join("uses.cpp");
    let direct = FORWARDERS
        .replace("  using ::mason::operator~;\n", "")
        .replace("    using ::legacy::operator~;\n", "");
    for compat in [19, 22] {
        let mut operator_key = None;
        std::fs::write(&path, FORWARDERS).unwrap();
        parse(&path, compat, |fe| {
            check_spelled_forwarders(fe);
            operator_key = Some(check_operator_routes(fe));
        });
        std::fs::write(&path, &direct).unwrap();
        parse(&path, compat, |fe| {
            let pat = at(fe, &direct, "return ~mode", "~", RefRole::Operator);
            let answer = using_declaration_routes(fe.ast, fe.sm, pat, None);
            let UsingDeclarationRoutes::Definition { candidates, open } = answer else {
                panic!("{answer:?}");
            };
            assert!(open.adl);
            assert!(candidates.is_empty());

            let id = at(fe, &direct, "~mason::One", "~", RefRole::Operator);
            let (binding, adl) = selected(using_declaration_routes(fe.ast, fe.sm, id, None));
            assert_eq!(binding.how, RefLookup::Adl);
            assert!(binding.chain.is_empty());
            assert_eq!(Some(binding.entity_key), operator_key);
            let AdlUsingRoutes::Known(routes) = adl else { panic!("{adl:?}") };
            assert_eq!(routes.len(), 1);
            assert!(routes[0].chain.is_empty());
        });
    }
}

#[test]
fn compares_entity_and_introducer_keys_after_a_rename_and_include_reorder() {
    let dir = scratch("using-route-compare");
    let source = dir.join("source.h");
    let head_a = dir.join("a.h");
    let head_b = dir.join("b.h");
    let use_file = dir.join("use.cpp");
    std::fs::write(&head_a, "namespace kept { struct First {}; }\n").unwrap();
    std::fs::write(&head_b, "namespace kept { struct Second {}; }\n").unwrap();
    let src = "#include \"source.h\"\nnamespace kept { using moved::N; }\nkept::N use;\n";
    for compat in [19, 22] {
        let read = |text, rename| {
            let mut keys = None;
            std::fs::write(&use_file, text).unwrap();
            parse(&use_file, compat, |fe| {
                let id = at(fe, text, "kept::N use", "N", RefRole::Type);
                let (binding, _) = selected(using_declaration_routes(fe.ast, fe.sm, id, rename));
                assert_eq!(binding.chain.len(), 1);
                keys = Some((binding.entity_key, binding.chain[0].key.clone()));
            });
            keys.unwrap()
        };
        std::fs::write(&source, "namespace old { struct N {}; }").unwrap();
        let before =
            format!("#include \"a.h\"\n#include \"b.h\"\n{}", src.replace("moved::", "old::"));
        let rename = NamespaceRename { from: &["old"], to: &["moved"] };
        let before = read(&before, Some(rename));
        std::fs::write(&source, "namespace moved { struct N {}; }").unwrap();
        let after = format!("#include \"b.h\"\n#include \"a.h\"\n{src}");
        assert_eq!(before, read(&after, None));
    }
}

#[test]
fn distinguishes_direct_adl_from_a_forwarder_and_unavailable_lookup() {
    let dir = scratch("using-route-direct");
    let path = dir.join("uses.cpp");
    for compat in [19, 22] {
        let src = "
namespace mason {
  struct N {};
  enum Mode { One };
  constexpr bool any(Mode mode) { return mode == One; }
}
namespace legacy { using mason::any; using mason::N; }
namespace arguments { enum Flag { On }; }
namespace helpers { constexpr bool test(arguments::Flag) { return true; } }
namespace arguments { using helpers::test; }
mason::N direct_type;
static_assert(any(mason::One));
static_assert(legacy::any(mason::One));
static_assert(test(arguments::On));
template<class T> void deferred(T value) { T::unknown(value); }
enum class Color { Red, Blue };
namespace color_scope {
  using enum Color;
  static_assert(Red == Color::Red);
}
constexpr Color local_color() {
  using enum Color;
  return Blue;
}
";
        std::fs::write(&path, src).unwrap();
        parse(&path, compat, |fe| {
            for (phrase, origins) in [
                ("static_assert(any", &[][..]),
                ("legacy::any", &["legacy"][..]),
                ("static_assert(test", &["arguments"][..]),
            ] {
                let name = if phrase.ends_with("test") { "test" } else { "any" };
                let id = at(fe, src, phrase, name, RefRole::Expr);
                let (binding, adl) = selected(using_declaration_routes(fe.ast, fe.sm, id, None));
                assert_eq!(chain(fe, &binding), origins);
                if binding.how == RefLookup::Adl {
                    let AdlUsingRoutes::Known(routes) = adl else { panic!("{adl:?}") };
                    assert_eq!(routes.len(), 1);
                    assert_eq!(chain(fe, &routes[0]), origins);
                } else {
                    assert_eq!(adl, AdlUsingRoutes::NotUsed);
                }
            }
            let id = at(fe, src, "mason::N direct_type", "N", RefRole::Type);
            let (binding, _) = selected(using_declaration_routes(fe.ast, fe.sm, id, None));
            assert!(binding.chain.is_empty());
            let unknown = at(fe, src, "T::unknown", "unknown", RefRole::Expr);
            assert_eq!(
                using_declaration_routes(fe.ast, fe.sm, unknown, None),
                UsingDeclarationRoutes::Unknown(UsingRouteUnknown::NoBinding),
            );
            for (phrase, name) in [("Red == Color", "Red"), ("return Blue", "Blue")] {
                let id = at(fe, src, phrase, name, RefRole::Expr);
                let raw = fe.ast.written_refs.get(id).found.unwrap();
                let introducer = fe.ast.shadow_using(raw).unwrap();
                assert_eq!(fe.ast.decls.get(introducer).kind(), DeclKind::UsingEnum);
                assert_eq!(
                    using_declaration_routes(fe.ast, fe.sm, id, None),
                    UsingDeclarationRoutes::Unknown(UsingRouteUnknown::Unkeyable(introducer)),
                );
            }
        });
    }
}

/// The introducer of a name found through `using enum` has no declaration
/// identity key: the reason names it wherever the lookup recorded the route
/// (WP-5587). Class lookup keeps no origin.
#[test]
fn using_enum_names_report_the_introducer_as_unkeyable() {
    let dir = scratch("using-enum-reason");
    let path = dir.join("uses.cpp");
    let src = "
enum class Tu { tu_scope };
using enum Tu;
int a = static_cast<int>(tu_scope);
struct S { enum class E { of_class }; enum U { of_class_plain }; };
namespace n {
  enum class E { ns_scope };
  using enum E;
  int b = static_cast<int>(ns_scope);
  using enum S::E;
  int c = static_cast<int>(of_class);
  using enum S::U;
  int d = of_class_plain;
  enum P { plain };
}
namespace n { int e = static_cast<int>(ns_scope) + 1; }
int f() { using enum n::E; return static_cast<int>(ns_scope) + 2; }
int g() { using enum n::P; return plain + 3; }
int h = static_cast<int>(n::ns_scope) + 4;
struct C { using enum n::E; int m() { return static_cast<int>(ns_scope) + 5; } };
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            for (phrase, name) in [
                ("(tu_scope)", "tu_scope"),
                ("b = static_cast<int>(ns_scope)", "ns_scope"),
                ("(of_class)", "of_class"),
                ("d = of_class_plain", "of_class_plain"),
                ("(ns_scope) + 1", "ns_scope"),
                ("(ns_scope) + 2", "ns_scope"),
                ("return plain", "plain"),
                ("n::ns_scope) + 4", "ns_scope"),
            ] {
                let id = at(fe, src, phrase, name, RefRole::Expr);
                let raw = fe.ast.written_refs.get(id).found.unwrap();
                let introducer = fe.ast.shadow_using(raw).unwrap();
                assert_eq!(fe.ast.decls.get(introducer).kind(), DeclKind::UsingEnum, "{phrase}");
                assert_eq!(
                    using_declaration_routes(fe.ast, fe.sm, id, None),
                    UsingDeclarationRoutes::Unknown(UsingRouteUnknown::Unkeyable(introducer)),
                    "c{compat} {phrase}",
                );
            }
            let id = at(fe, src, "(ns_scope) + 5", "ns_scope", RefRole::Expr);
            assert_eq!(
                using_declaration_routes(fe.ast, fe.sm, id, None),
                UsingDeclarationRoutes::Unknown(UsingRouteUnknown::MissingOrigin),
                "c{compat} class member",
            );
        });
    }
}

#[test]
fn reports_all_winning_chains_independent_of_directive_order() {
    let dir = scratch("using-route-direct-and-forwarder");
    let path = dir.join("uses.cpp");
    let defs = "#pragma once\n\
                namespace mason { struct N { struct Inner {}; }; \
                constexpr int f(int) { return 1; } }\n\
                namespace legacy { using mason::N; using mason::f; }\n";
    let uses = "N both; N::Inner nested; mason::N direct; both_scope::N qualified;\n\
                static_assert(f(1) == 1); static_assert(both_scope::f(1) == 1);\n\
                namespace outer { using legacy::N; using namespace mason; }\n\
                namespace all { using namespace mason; using namespace legacy; \
                using namespace outer; }\n\
                outer::N own; all::N three;\n";
    std::fs::write(dir.join("defs.h"), defs).unwrap();
    for ns in ["mason", "legacy"] {
        std::fs::write(
            dir.join(format!("{ns}.h")),
            format!("#include \"defs.h\"\n{}", directives(ns)),
        )
        .unwrap();
    }
    for compat in [19, 22] {
        let mut expected = None;
        for headers in [false, true] {
            for [first, second] in [["mason", "legacy"], ["legacy", "mason"]] {
                let src = if headers {
                    format!("#include \"{first}.h\"\n#include \"{second}.h\"\n{uses}")
                } else {
                    format!(
                        "{}{}{}{uses}",
                        defs.trim_start_matches("#pragma once\n"),
                        directives(first),
                        directives(second)
                    )
                };
                std::fs::write(&path, &src).unwrap();
                parse(&path, compat, |fe| {
                    let keys = check_winning_chains(fe, &src);
                    assert_eq!(&keys, expected.get_or_insert_with(|| keys.clone()), "{src}");
                });
            }
        }
    }
}

fn directives(ns: &str) -> String {
    format!("using namespace {ns};\nnamespace both_scope {{ using namespace {ns}; }}\n")
}

fn check_winning_chains(fe: &FrontEnd<'_, '_>, src: &str) -> Vec<Box<[u8]>> {
    let mut keys = Vec::new();
    for (phrase, name, role) in [
        ("N both", "N", RefRole::Type),
        ("N::Inner nested", "N", RefRole::Nns),
        ("both_scope::N qualified", "N", RefRole::Type),
        ("static_assert(f(1)", "f", RefRole::Expr),
        ("both_scope::f(1)", "f", RefRole::Expr),
    ] {
        let id = at(fe, src, phrase, name, role);
        let route = using_declaration_routes(fe.ast, fe.sm, id, None);
        let UsingDeclarationRoutes::Several { bindings, adl } = route else {
            panic!("{phrase}: {route:?}");
        };
        let [direct, forwarded] = bindings.as_slice() else { panic!("{phrase}: {bindings:?}") };
        assert_eq!(adl, AdlUsingRoutes::NotUsed);
        assert!(direct.chain.is_empty(), "{phrase}");
        assert_eq!(chain(fe, forwarded), ["legacy"], "{phrase}");
        assert_eq!(direct.entity_key, forwarded.entity_key, "{phrase}");
        keys.extend([forwarded.entity_key.clone(), forwarded.chain[0].key.clone()]);
    }
    let direct = at(fe, src, "mason::N direct", "N", RefRole::Type);
    let (binding, _) = selected(using_declaration_routes(fe.ast, fe.sm, direct, None));
    assert!(binding.chain.is_empty());
    let own = at(fe, src, "outer::N own", "N", RefRole::Type);
    let (binding, _) = selected(using_declaration_routes(fe.ast, fe.sm, own, None));
    assert_eq!(chain(fe, &binding), ["outer", "legacy"]);

    let three = at(fe, src, "all::N three", "N", RefRole::Type);
    let route = using_declaration_routes(fe.ast, fe.sm, three, None);
    let UsingDeclarationRoutes::Several { bindings, .. } = route else { panic!("{route:?}") };
    let [direct, first, second] = bindings.as_slice() else { panic!("{bindings:?}") };
    assert!(direct.chain.is_empty());
    let owners = [chain(fe, first), chain(fe, second)];
    assert!(owners.contains(&vec!["legacy"]));
    assert!(owners.contains(&vec!["outer", "legacy"]));
    assert!(first.chain[0].key < second.chain[0].key);
    for binding in [first, second] {
        keys.extend([binding.entity_key.clone(), binding.chain[0].key.clone()]);
    }
    keys
}

#[test]
fn refuses_a_member_representative_without_all_base_origins() {
    let dir = scratch("using-route-member-origins");
    let path = dir.join("uses.cpp");
    let src = "
struct Base { static constexpr int f(int) { return 1; } struct N {}; };
struct ViaUsing : Base { using Base::f; using Base::N; };
struct Direct : Base {};
struct Join : ViaUsing, Direct {};
struct Reverse : Direct, ViaUsing {};
static_assert(Join::f(0) == 1);
static_assert(Reverse::f(0) == 1);
Join::N object;
Reverse::N reverse;
int main() { return Join{}.f(0) + Reverse{}.f(0) != 2; }
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            for (phrase, name, role) in [
                ("Join::f(0)", "f", RefRole::Expr),
                ("Reverse::f(0)", "f", RefRole::Expr),
                ("Join::N object", "N", RefRole::Type),
                ("Reverse::N reverse", "N", RefRole::Type),
                ("Join{}.f(0)", "f", RefRole::Member),
                ("Reverse{}.f(0)", "f", RefRole::Member),
            ] {
                let id = at(fe, src, phrase, name, role);
                assert_eq!(
                    using_declaration_routes(fe.ast, fe.sm, id, None),
                    UsingDeclarationRoutes::Unknown(UsingRouteUnknown::MissingOrigin),
                    "{phrase}",
                );
            }
        });
    }
}

#[test]
fn only_reports_known_origins_on_instantiated_expression_and_template_names() {
    let dir = scratch("using-route-specialization");
    let path = dir.join("uses.cpp");
    let src = "
struct Base {
  template<class> struct Box {};
  static constexpr int call(int) { return 3; }
};
struct Forward : Base { using Base::Box; using Base::call; };
struct Direct : Base {};
template<class T> constexpr auto use(T) {
  typename T::template Box<int> local;
  return T::call(1);
}
static_assert(use(Forward{}) == 3);
static_assert(use(Direct{}) == 3);
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            for (phrase, name, role) in [
                ("T::template Box<int>", "Box", RefRole::Template),
                ("T::call(1)", "call", RefRole::Expr),
            ] {
                let id = at(fe, src, phrase, name, role);
                let mut known = 0;
                let mut missing_origin = 0;
                for (spec, _) in fe.ast.written_refs.specs_of(id) {
                    match spec_using_declaration_routes(fe.ast, fe.sm, spec, None) {
                        UsingDeclarationRoutes::Selected { binding, .. } => {
                            assert_eq!(chain(fe, &binding), ["Forward"]);
                            known += 1;
                        }
                        UsingDeclarationRoutes::Unknown(UsingRouteUnknown::MissingOrigin) => {
                            missing_origin += 1;
                        }
                        other => panic!("{other:?}"),
                    }
                }
                assert_eq!((known, missing_origin), (1, 1), "{phrase}");
            }
        });
    }
}

#[test]
fn class_using_declarations_require_member_route_evidence() {
    let dir = scratch("class-using-routes");
    let path = dir.join("uses.cpp");
    let src = "
struct B {
  struct Ty { struct Inner {}; };
  template<class> struct Tp {};
  static constexpr int sf(int) { return 1; }
};
struct D : B {
  using B::Ty;
  using B::Tp;
  using B::sf;
  int g() { Ty x; Tp<char> y; return sf(1) + 0; }
};
D::Ty a;
D::Tp<int> b;
D::Ty::Inner c;
decltype(D{})::Ty qualified_by_specifier;
static_assert(D::sf(2) == 1);
";
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            for (phrase, name, role) in [
                ("D::Ty a", "Ty", RefRole::Type),
                ("D::Tp<int> b", "Tp", RefRole::Template),
                ("D::Ty::Inner c", "Ty", RefRole::Nns),
                ("Ty x", "Ty", RefRole::Type),
                ("Tp<char> y", "Tp", RefRole::Template),
                ("sf(1)", "sf", RefRole::Expr),
            ] {
                let id = at(fe, src, phrase, name, role);
                assert_eq!(
                    using_declaration_routes(fe.ast, fe.sm, id, None),
                    UsingDeclarationRoutes::Unknown(UsingRouteUnknown::MissingOrigin),
                    "{phrase}",
                );
            }
            let id = at(fe, src, "D::sf(2)", "sf", RefRole::Expr);
            let (binding, adl) = selected(using_declaration_routes(fe.ast, fe.sm, id, None));
            assert_eq!(chain(fe, &binding), ["D"]);
            assert_eq!(adl, AdlUsingRoutes::NotUsed);

            let id = at(fe, src, "decltype(D{})::Ty", "Ty", RefRole::Type);
            let (binding, _) = selected(using_declaration_routes(fe.ast, fe.sm, id, None));
            assert_eq!(chain(fe, &binding), ["D"]);
        });
    }
}

/// WP-5792: the instantiation looks `N` of `l.N::B::ov` up again in the class
/// of an open object, so the definition's set is no closed answer.
#[test]
fn a_member_qualifier_of_an_open_object_is_not_closed() {
    let src = "
struct B1 { int ov(int); int ov(long); };
struct B2 { int ov(int); int ov(long); };
struct HN { struct N { using B = B2; }; };
namespace N { using B = B1; }
struct Has : B2, HN {};
template <class T> int open(T t) { struct L : T, virtual B1 {} l; return l.N::B::ov(+t); }
template <class T> int none(T t) { struct L : T {} l; return l.N::B::ov(1); }
template <class T> int closed(T t) { struct L : B1 {} l; return l.N::B::ov(-t); }
";
    let dir = scratch("open-member-qualifier");
    let path = dir.join("use.cpp");
    std::fs::write(&path, src).unwrap();
    for compat in [19, 22] {
        parse(&path, compat, |fe| {
            for (phrase, dependent_base) in [("l.N::B::ov(+t)", true), ("l.N::B::ov(-t)", false)] {
                let id = at(fe, src, phrase, "ov", RefRole::Member);
                let answer = using_declaration_routes(fe.ast, fe.sm, id, None);
                let UsingDeclarationRoutes::Definition { candidates, open } = answer else {
                    panic!("{phrase}: {answer:?}")
                };
                assert_eq!(candidates.len(), 2, "{phrase}");
                assert_eq!(open.dependent_base, dependent_base, "{phrase}");
                assert!(!open.adl && !open.unresolved_using, "{phrase}");
            }
            let id = at(fe, src, "l.N::B::ov(1)", "ov", RefRole::Member);
            assert!(fe.ast.written_refs.found_at_definition(id).is_none());
        });
    }
}

#[path = "using_declaration_routes/dependent.rs"]
mod dependent;
#[path = "using_declaration_routes/directive_witness.rs"]
mod directive_witness;
#[path = "using_declaration_routes/stay_declarations.rs"]
mod stay_declarations;
#[path = "using_declaration_routes/wp5436.rs"]
mod wp5436;
#[path = "using_declaration_routes/wp5437.rs"]
mod wp5437;
#[path = "using_declaration_routes/wp5437_cmp_return.rs"]
mod wp5437_cmp_return;
#[path = "using_declaration_routes/wp5437_deduction.rs"]
mod wp5437_deduction;
