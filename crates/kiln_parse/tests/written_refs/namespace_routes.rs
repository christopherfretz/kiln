//! Namespace-qualified lookup starts and raw result paths (WP-4142).

use std::fmt::Write as _;

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::types::TypeNames as _;
use kiln_ast::written_refs::{
    QualLink, QualStep, RefRole, Route, RouteKind, RouteState, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_parse::ParseOptions;
use kiln_source::SourceManager;

use super::{line_col, with_ast, with_ast_errors, with_ast_options, with_keys};

fn name(ast: &Ast, decl: DeclId) -> String {
    let mut result = String::new();
    ast.write_decl_name(decl, true, &mut result);
    result
}

fn row(ast: &Ast, sm: &SourceManager, line: u32, spelling: &str) -> WrittenRefId {
    ast.written_refs
        .iter()
        .find(|(_, r)| {
            line_col(sm, r.range.lo).0 == line && sm.span_text(r.range) == Some(spelling)
        })
        .map_or_else(|| panic!("missing {spelling} on line {line}"), |(id, _)| id)
}

fn steps(ast: &Ast, route: &Route) -> Vec<String> {
    ast.qual_steps(route)
        .iter()
        .map(|step| match *step {
            QualStep::Udir(dir) => {
                let (_, target) = ast.using_directive_scopes(dir).expect("a using-directive edge");
                format!("udir:{}", name(ast, target))
            }
            QualStep::Inline(ns) => format!("inline:{}", name(ast, ns)),
            QualStep::AnonRecord(rec) => {
                let tag = match ast.decls.record(rec).map(|r| r.tag) {
                    Some(kiln_ast::decl::TagKind::Union) => "union",
                    Some(kiln_ast::decl::TagKind::Class) => "class",
                    _ => "struct",
                };
                format!("anon:{tag}")
            }
        })
        .collect()
}

fn qualified(ast: &Ast, route: &Route, start: &str, want: &[&str]) {
    let RouteKind::Qualified { ns, .. } = route.kind else {
        panic!("expected Qualified in {start}, got {route:?}");
    };
    assert_eq!(ast.decls.get(ns).kind(), DeclKind::Namespace);
    assert_eq!(name(ast, ns), start);
    assert_eq!(steps(ast, route), want);
}

const OVERLOADS: &str = concat!(
    include_str!("../../../../tests/conformance/written_refs/Inputs/wp4142-dep.h"),
    include_str!("../../../../tests/conformance/written_refs/Inputs/wp4142-own.h"),
    "namespace short_name = legacy;\n",
    "int narrow() { return short_name::f(1); }\n",
    "int wide() { return legacy::f(1L); }\n",
    "int (*address)(long) = &legacy::f;\n",
    "namespace imported { using x::f; }\n",
    "int shadow() { return imported::f(1); }\n",
);

#[test]
fn namespace_qualified_overloads_keep_both_raw_routes() {
    with_ast(OVERLOADS, |ast, sm| {
        let refs = &ast.written_refs;
        for (line, selected) in [(6, "x::f"), (7, "y::f"), (8, "y::f")] {
            let id = row(ast, sm, line, "f");
            assert_eq!(name(ast, refs.get(id).entity.expect("selected overload")), selected);
            assert_eq!(refs.route_state(id), RouteState::Complete);
            assert!(refs.adl_set(id).is_none());
            let routes = refs.routes(id);
            assert_eq!(routes.len(), 2);
            for (candidate, path) in [("x::f", "udir:x"), ("y::f", "udir:y")] {
                let route = routes.iter().find(|r| name(ast, r.found) == candidate).unwrap();
                qualified(ast, route, "legacy", &[path]);
                assert_eq!(refs.route_selected(id, route), candidate == selected);
            }
        }

        let id = row(ast, sm, 10, "f");
        assert_eq!(refs.route_state(id), RouteState::Complete);
        let [route] = refs.routes(id) else { panic!("expected one using-shadow route") };
        qualified(ast, route, "imported", &[]);
        assert_eq!(ast.decls.get(route.found).kind(), DeclKind::UsingShadow);
        assert!(refs.route_selected(id, route));
        assert_eq!(name(ast, refs.get(id).entity.expect("using-shadow target")), "x::f");
    });
}

#[test]
fn qualified_and_ordinary_routes_preserve_mixed_namespace_steps() {
    let src = include_str!("../../../../tests/conformance/written_refs/qualified-route-paths.cpp");
    with_ast(src, |ast, sm| {
        let refs = &ast.written_refs;
        let through_inline = ["udir:hop", "inline:hop::v1", "udir:data"];
        for (line, spelling, start, want) in [
            (17, "value", "surface", &through_inline[..]),
            (18, "leaf", "surface", &through_inline[..]),
            (18, "entry", "data::leaf", &[][..]),
            (19, "version", "surface", &through_inline[..2]),
            (30, "value", "cycle_a", &["udir:cycle_b", "udir:data"][..]),
        ] {
            let id = row(ast, sm, line, spelling);
            assert_eq!(refs.route_state(id), RouteState::Complete, "{line}: {spelling}");
            let [route] = refs.routes(id) else {
                panic!("expected one route for {line}: {spelling}")
            };
            qualified(ast, route, start, want);
        }

        for (spelling, want) in [("value", &through_inline[..]), ("version", &through_inline[..2])]
        {
            let id = row(ast, sm, 21, spelling);
            assert_eq!(refs.route_state(id), RouteState::Complete, "{spelling}");
            let [route] = refs.routes(id) else {
                panic!("expected one ordinary route for {spelling}")
            };
            assert!(matches!(route.kind, RouteKind::Ordinary { .. }));
            assert_eq!(steps(ast, route), want);
            let directives = ast.qual_steps(route).iter().filter_map(|step| match *step {
                QualStep::Udir(dir) => Some(dir),
                QualStep::Inline(_) | QualStep::AnonRecord(_) => None,
            });
            assert!(refs.route_udirs(route).iter().copied().eq(directives));
        }
    });
}

#[test]
fn ambiguous_qualified_lookup_keeps_each_raw_route() {
    let src =
        include_str!("../../../../tests/conformance/written_refs/qualified-route-ambiguity.cpp");
    with_ast_errors(src, 2, |ast, sm| {
        let refs = &ast.written_refs;
        for (line, spelling) in [(17, "value"), (18, "f")] {
            let id = row(ast, sm, line, spelling);
            assert_eq!(refs.get(id).entity, None);
            assert_eq!(refs.route_state(id), RouteState::Complete);
            let routes = refs.routes(id);
            assert_eq!(routes.len(), 2);
            for (ns, step) in [("left", "udir:left"), ("right", "udir:right")] {
                let candidate = format!("{ns}::{spelling}");
                let route = routes.iter().find(|r| name(ast, r.found) == candidate).unwrap();
                qualified(ast, route, "both", &[step]);
                assert!(!refs.route_selected(id, route));
            }
        }
    });
}

#[test]
fn qualified_templates_and_inline_redeclarations_keep_raw_routes() {
    let src =
        include_str!("../../../../tests/conformance/written_refs/qualified-route-templates.cpp");
    with_ast(src, |ast, sm| {
        let refs = &ast.written_refs;
        for line in [21, 22, 23, 39] {
            let id = row(ast, sm, line, "exact");
            assert_eq!(refs.route_state(id), RouteState::Complete, "line {line}");
            let [first, second] = refs.routes(id) else {
                panic!("expected both template candidates on line {line}")
            };
            assert_ne!(first.found, second.found);
            let mut targets = [first, second].map(|route| {
                qualified(ast, route, "front", &[]);
                assert_eq!(ast.decls.get(route.found).kind(), DeclKind::UsingShadow);
                let target = ast.strip_shadow(route.found);
                line_col(sm, ast.decls.get(target).loc()).0
            });
            targets.sort_unstable();
            assert_eq!(targets, [5, 6]);

            if line == 23 || line == 39 {
                let (_, spec) = refs.specs_of(id).next().expect("instantiation of the call");
                assert_eq!(refs.spec_route_state(spec), RouteState::Complete);
                assert_eq!(refs.spec_routes(spec), refs.routes(id));
                assert!(!refs.route_selected(id, first));
                assert!(!refs.route_selected(id, second));
                assert_ne!(
                    refs.spec_route_selected(spec, first),
                    refs.spec_route_selected(spec, second),
                    "line {line}: the specialization selects one raw using-shadow"
                );
            } else {
                assert_ne!(refs.route_selected(id, first), refs.route_selected(id, second));
            }
        }

        for line in [25, 39] {
            let id = row(ast, sm, line, "value");
            assert_eq!(refs.route_state(id), RouteState::NotInScope, "line {line}");
            let (_, spec) = refs.specs_of(id).next().expect("instantiation of the member");
            assert_eq!(refs.spec_route_state(spec), RouteState::NotInScope);
        }

        for (line, prior, spelling) in
            [(36, 31, "Value"), (37, 32, "variable"), (38, 33, "function")]
        {
            let id = row(ast, sm, line, spelling);
            assert_eq!(refs.route_state(id), RouteState::Complete, "{spelling}");
            let [route] = refs.routes(id) else {
                panic!("expected one route to the earlier declaration of {spelling}")
            };
            qualified(ast, route, "owned", &["inline:owned::v1"]);
            assert_eq!(line_col(sm, ast.decls.get(route.found).loc()).0, prior);
        }
    });
}

#[test]
fn qualified_route_resolves_a_long_namespace_alias_chain() {
    let links = 25;
    let mut src = String::from("namespace source { int value; }\nnamespace a0 = source;\n");
    for next in 1..=links {
        writeln!(src, "namespace a{next} = a{};", next - 1).unwrap();
    }
    writeln!(src, "int read() {{ return a{links}::value; }}").unwrap();
    with_ast(&src, |ast, sm| {
        let refs = &ast.written_refs;
        let id = row(ast, sm, links + 3, "value");
        assert_eq!(refs.route_state(id), RouteState::Complete);
        let [route] = refs.routes(id) else { panic!("expected one route through the alias chain") };
        qualified(ast, route, "source", &[]);
    });
}

const CLIENT: &str =
    include_str!("../../../../tests/conformance/written_refs/qualified-route-client.cpp");

fn only_route(ast: &Ast, id: WrittenRefId) -> &Route {
    let refs = &ast.written_refs;
    assert_eq!(refs.route_state(id), RouteState::Complete);
    let [route] = refs.routes(id) else { panic!("expected one route for {id:?}") };
    route
}

#[test]
fn global_qualifiers_and_namespace_components_keep_directive_paths() {
    with_ast(CLIENT, |ast, sm| {
        let refs = &ast.written_refs;
        for (line, spelling) in [(12, "f"), (13, "a")] {
            let id = row(ast, sm, line, spelling);
            let route = only_route(ast, id);
            assert!(matches!(route.kind, RouteKind::Qualified { ns, .. } if ns == ast.tu));
            assert_eq!(steps(ast, route), ["udir:through", "udir:x"]);
            assert!(refs.route_selected(id, route));
        }

        let id = row(ast, sm, 16, "a");
        let route = only_route(ast, id);
        qualified(ast, route, "legacy", &["udir:x"]);
        let &[QualStep::Udir(dir)] = ast.qual_steps(route) else {
            panic!("expected one directive introducing the namespace component")
        };
        assert_eq!(refs.using_directive(id), Some(dir));
        assert_eq!(line_col(sm, ast.decls.get(dir).loc()).0, 15);
        let id = row(ast, sm, 16, "f");
        qualified(ast, only_route(ast, id), "x::a", &[]);
        assert!(refs.using_directive(id).is_none());

        let ordinary = only_route(ast, row(ast, sm, 14, "f"));
        assert!(matches!(ordinary.kind, RouteKind::Ordinary { .. }));
        let dirs = refs.route_udirs(ordinary);
        assert_eq!(dirs.len(), 2);
        assert!(
            ast.qual_steps(ordinary).iter().copied().eq(dirs.iter().copied().map(QualStep::Udir))
        );
    });
}

#[test]
fn anonymous_namespace_paths_keep_the_implicit_directive() {
    with_ast(CLIENT, |ast, sm| {
        let refs = &ast.written_refs;
        for (line, spelling) in [(22, "hidden"), (23, "hidden_inner"), (24, "hidden")] {
            let id = row(ast, sm, line, spelling);
            let route = only_route(ast, id);
            let &[QualStep::Udir(dir)] = ast.qual_steps(route) else {
                panic!("expected the anonymous-namespace directive on line {line}")
            };
            let decl = ast.decls.get(dir);
            assert_eq!(decl.kind(), DeclKind::UsingDirective);
            assert!(decl.has(DeclFlags::IMPLICIT));
            let (from, to) = ast.using_directive_scopes(dir).expect("an implicit directive");
            assert_eq!(from, ast.tu);
            assert_eq!(ast.decls.get(route.found).ctx(), Some(to));
            assert_eq!(refs.using_directive(id), Some(dir));
            if line == 24 {
                assert!(matches!(route.kind, RouteKind::Ordinary { .. }));
                assert_eq!(refs.route_udirs(route), [dir]);
            } else {
                assert!(matches!(route.kind, RouteKind::Qualified { ns, .. } if ns == ast.tu));
            }
        }
    });
}

#[test]
fn qualified_template_routes_select_the_raw_winner_per_resolution() {
    with_keys(CLIENT, |ast, sm| {
        let refs = &ast.written_refs;
        let function = row(ast, sm, 32, "select");
        let partial = row(ast, sm, 36, "select");
        for id in [function, partial] {
            let candidates = refs.routes(id);
            assert_eq!(candidates.len(), 2);
            assert!(candidates.iter().all(|rt| !refs.route_selected(id, rt)));
        }

        let selected = |routes: &[Route], is_selected: &dyn Fn(&Route) -> bool| -> Vec<String> {
            routes.iter().filter(|rt| is_selected(rt)).map(|rt| name(ast, rt.found)).collect()
        };

        let mut spec_winners = Vec::new();
        for (_, spec) in refs.specs_of(function) {
            let routes = refs.spec_routes(spec);
            assert_eq!(routes, refs.routes(function));
            let names = selected(routes, &|route| refs.spec_route_selected(spec, route));
            assert_eq!(names.len(), 1);
            spec_winners.extend(names);
        }
        spec_winners.sort_unstable();
        assert_eq!(spec_winners, ["l::select", "r::select"]);

        let mut subst_winners = Vec::new();
        for (key, _) in refs.subst_keys() {
            for subst in refs.subst_rows(key).iter().filter(|r| r.entry == partial) {
                let routes = refs.subst_routes(subst);
                assert_eq!(routes, refs.routes(partial));
                let names = selected(routes, &|route| refs.subst_route_selected(subst, route));
                assert_eq!(names.len(), 1);
                subst_winners.extend(names);
            }
        }
        subst_winners.sort_unstable();
        assert_eq!(subst_winners, ["l::select", "r::select"]);
    });
}

#[test]
fn qualified_redeclaration_reports_its_raw_selected_declaration() {
    with_ast(CLIENT, |ast, sm| {
        let refs = &ast.written_refs;
        let id = row(ast, sm, 46, "Tag");
        let route = only_route(ast, id);
        qualified(ast, route, "redeclared", &[]);
        let entry = refs.get(id);
        let entity = entry.entity.expect("the canonical tag");
        assert_eq!(line_col(sm, ast.decls.get(entity).loc()).0, 43);
        assert_eq!(line_col(sm, ast.decls.get(route.found).loc()).0, 44);
        assert!(entry.found.is_none());
        assert!(refs.route_selected(id, route));
    });
}

#[test]
fn namespace_splices_keep_distinct_routes_and_selection() {
    let src = include_str!("../../../../tests/conformance/basic.splice/qualified-route-splice.cpp");
    let opts = ParseOptions { reflection: true, written_refs: true, ..ParseOptions::default() };
    with_ast_options(src, &opts, 0, |ast, sm| {
        let refs = &ast.written_refs;
        for (line, selected) in [(14, 8), (15, 9)] {
            let id = row(ast, sm, line, "f");
            assert_eq!(refs.get(id).qualifier.link(), QualLink::Specifier);
            let scope = refs.specifier_namespace(id).expect("namespace splice scope");
            assert_eq!(name(ast, scope), "legacy");
            assert_eq!(refs.route_state(id), RouteState::Complete);
            let routes = refs.routes(id);
            assert_eq!(routes.len(), 2);
            assert_ne!(routes[0].found, routes[1].found);
            for route in routes {
                qualified(ast, route, "legacy", &["udir:d"]);
                let candidate = line_col(sm, ast.decls.get(route.found).loc()).0;
                assert_eq!(refs.route_selected(id, route), candidate == selected);
            }
        }
        let id = row(ast, sm, 17, "v");
        assert_eq!(refs.get(id).qualifier.link(), QualLink::Specifier);
        assert!(refs.specifier_namespace(id).is_none());
        let route = only_route(ast, id);
        let RouteKind::Member { class } = route.kind else { panic!("{route:?}") };
        assert_eq!(name(ast, class), "Class");
        assert_eq!(name(ast, route.found), "Class::v");
        assert!(refs.route_selected(id, route));
    });
}

fn assert_member_route_naming_class(ast: &Ast, route: &Route) -> DeclId {
    let RouteKind::Member { class } = route.kind else { panic!("{route:?}") };
    assert_eq!(class, ast.first(class));
    assert_eq!(name(ast, class), "W");
    let (_, specialization) = ast.spec_info(class).expect("the naming specialization");
    let [argument] = ast.types.args(specialization.args) else {
        panic!("the naming class must have one template argument");
    };
    let kiln_ast::types::ArgView::Type(ty) = argument.view() else {
        panic!("the naming class must have a type argument");
    };
    assert_eq!(ast.types.builtin(ty), Some(kiln_ast::types::BuiltinType::Int));
    assert!(ast.qual_steps(route).is_empty());
    class
}

#[test]
fn type_specifiers_keep_the_naming_class_and_raw_overload_candidates() {
    let src =
        include_str!("../../../../tests/conformance/written_refs/type-specifier-member-routes.cpp");
    for clang_compat in [19, 22] {
        let opts = ParseOptions {
            clang_compat,
            reflection: true,
            written_refs: true,
            written_ref_keys: true,
            verify_written_refs: true,
            ..ParseOptions::default()
        };
        with_ast_options(src, &opts, 0, |ast, sm| {
            let refs = &ast.written_refs;
            for (line, spelling, target) in [
                (17, "value", "Base::value"),
                (18, "result", "Base::result"),
                (21, "value", "Base::value"),
                (22, "result", "Base::result"),
            ] {
                let id = row(ast, sm, line, spelling);
                let route = only_route(ast, id);
                assert_member_route_naming_class(ast, route);
                assert_eq!(refs.get(id).qualifier.link(), QualLink::Specifier);
                assert_eq!(name(ast, route.found), target);
                assert!(refs.route_selected(id, route));
            }
            for (line, found_line, shadow) in [(19, 13, true), (20, 14, false)] {
                let id = row(ast, sm, line, "call");
                assert_eq!(refs.route_state(id), RouteState::Complete);
                assert_eq!(refs.routes(id).len(), 2);
                for route in refs.routes(id) {
                    assert_member_route_naming_class(ast, route);
                    assert_eq!(
                        refs.route_selected(id, route),
                        (ast.decls.get(route.found).kind() == DeclKind::UsingShadow) == shadow
                    );
                    if refs.route_selected(id, route) {
                        assert_eq!(line_col(sm, ast.decls.get(route.found).loc()).0, found_line);
                    }
                }
            }
            for line in [25, 28] {
                let id = row(ast, sm, line, "value");
                assert_eq!(refs.route_state(id), RouteState::NotInScope);
                let specs = refs.specs_of(id).map(|(_, row)| row).collect::<Vec<_>>();
                let [spec] = specs.as_slice() else { panic!("line {line}: {specs:?}") };
                assert_eq!(refs.spec_route_state(spec), RouteState::Complete);
                let [route] = refs.spec_routes(spec) else { panic!("line {line}: {spec:?}") };
                assert_eq!(spec.naming_class, Some(assert_member_route_naming_class(ast, route)));
                assert_eq!(name(ast, route.found), "Base::value");
                assert!(refs.spec_route_selected(spec, route));
            }
            let alias = row(ast, sm, 40, "result");
            let QualLink::Entry(pack) = refs.get(alias).qualifier.link() else {
                panic!("pack indexing should keep its link to the pack name");
            };
            assert!(refs.get(pack).is_pack_index_qualifier());
            let keyed = refs
                .subst_keys()
                .flat_map(|(key, _)| refs.subst_rows(key))
                .filter(|r| r.entry == alias)
                .collect::<Vec<_>>();
            let [keyed] = keyed.as_slice() else { panic!("alias lookup: {keyed:?}") };
            assert_eq!(refs.subst_route_state(keyed), RouteState::Complete);
            let [route] = refs.subst_routes(keyed) else { panic!("alias lookup: {keyed:?}") };
            assert_eq!(keyed.naming_class, Some(assert_member_route_naming_class(ast, route)));
            assert_eq!(name(ast, route.found), "Base::result");
            assert!(refs.subst_route_selected(keyed, route));
            let ordinary = row(ast, sm, 44, "result");
            let QualLink::Entry(pack) = refs.get(ordinary).qualifier.link() else {
                panic!("ordinary pack expansion should link to its pack name");
            };
            assert!(!refs.get(pack).is_pack_index_qualifier());
            for (_, spec) in refs.specs_of(ordinary) {
                assert_eq!(refs.spec_route_state(spec), RouteState::NotInScope);
            }
            let ordinary_keyed = refs
                .subst_keys()
                .flat_map(|(key, _)| refs.subst_rows(key))
                .find(|r| r.entry == ordinary)
                .expect("the ordinary expansion was substituted");
            assert_eq!(refs.subst_route_state(ordinary_keyed), RouteState::NotInScope);
            for (line, spelling) in [(35, "value"), (37, "item")] {
                assert_eq!(refs.route_state(row(ast, sm, line, spelling)), RouteState::NotInScope);
            }
        });
    }
}

#[test]
fn qualified_friend_class_templates_keep_namespace_lookup_routes() {
    let src = include_str!("../../../../tests/conformance/written_refs/qualified-route-friend.cpp");
    with_ast(src, |ast, sm| {
        for (line, spelling, path) in [(16, "MB", &[][..]), (17, "IB", &["inline:d::v1"][..])] {
            let id = row(ast, sm, line, spelling);
            let route = only_route(ast, id);
            qualified(ast, route, "d", path);
            assert!(ast.written_refs.route_selected(id, route));
        }
    });
}

#[test]
fn ambiguous_tag_and_failed_qualified_name_have_no_selected_route() {
    let src = include_str!(
        "../../../../tests/conformance/written_refs/qualified-route-ambiguous-tag.cpp"
    );
    with_ast_errors(src, 3, |ast, sm| {
        let refs = &ast.written_refs;
        let id = row(ast, sm, 14, "T");
        assert_eq!(refs.route_state(id), RouteState::Complete);
        let routes = refs.routes(id);
        assert_eq!(routes.len(), 2);
        for (candidate, edge) in [("l1::T", "udir:l1"), ("r1::T", "udir:r1")] {
            let route = routes.iter().find(|r| name(ast, r.found) == candidate).unwrap();
            qualified(ast, route, "l2", &[edge]);
            assert!(!refs.route_selected(id, route));
        }

        for (line, spelling) in [(15, "missing"), (16, "absent")] {
            let missing = row(ast, sm, line, spelling);
            assert!(refs.get(missing).entity.is_none());
            assert_eq!(refs.route_state(missing), RouteState::Complete);
            assert!(refs.routes(missing).is_empty());
        }
    });
}

#[test]
fn mixed_tag_ambiguity_keeps_the_non_type_candidate() {
    let src = r"namespace L { struct X {}; }
namespace R { void X(); }
namespace Q { using namespace L; using namespace R; }
Q::X ambiguous;
struct Q::X elaborated;
";
    with_ast_errors(src, 1, |ast, sm| {
        let refs = &ast.written_refs;
        let id = row(ast, sm, 4, "X");
        assert_eq!(refs.route_state(id), RouteState::Complete);
        let candidates = refs.routes(id);
        assert_eq!(candidates.len(), 2);
        for (candidate, edge) in [("L::X", "udir:L"), ("R::X", "udir:R")] {
            let route = candidates.iter().find(|r| name(ast, r.found) == candidate).unwrap();
            qualified(ast, route, "Q", &[edge]);
            assert!(!refs.route_selected(id, route));
        }

        let elaborated = row(ast, sm, 5, "X");
        let route = only_route(ast, elaborated);
        qualified(ast, route, "Q", &["udir:L"]);
        assert!(refs.route_selected(elaborated, route));
    });
}

fn ordinary(ast: &Ast, route: &Route, start: &str, want: &[&str]) {
    let RouteKind::Ordinary { scope, .. } = route.kind else {
        panic!("expected Ordinary in {start}, got {route:?}");
    };
    assert_eq!(name(ast, scope), start);
    assert_eq!(steps(ast, route), want);
}

#[test]
fn unqualified_namespace_lookup_keeps_direct_and_alias_routes() {
    let src =
        include_str!("../../../../tests/conformance/written_refs/ordinary-namespace-routes.cpp");
    with_ast(src, |ast, sm| {
        let refs = &ast.written_refs;
        let id = row(ast, sm, 11, "a");
        assert_eq!(refs.route_state(id), RouteState::Complete);
        let routes = refs.routes(id);
        assert_eq!(routes.len(), 2);
        for (spelling, kind, path, selected) in [
            ("legacy::a", DeclKind::Namespace, &[][..], true),
            ("legacy::P::a", DeclKind::NamespaceAlias, &["udir:legacy::P"][..], false),
        ] {
            let route = routes.iter().find(|r| name(ast, r.found) == spelling).unwrap();
            ordinary(ast, route, "legacy", path);
            assert_eq!(ast.decls.get(route.found).kind(), kind);
            assert_eq!(refs.route_selected(id, route), selected);
        }
        assert!(refs.using_directive(id).is_none());

        for (line, spelling) in [(17, "det"), (18, "det"), (21, "det"), (22, "L")] {
            let entry = row(ast, sm, line, spelling);
            let route = only_route(ast, entry);
            ordinary(ast, route, "own", &[]);
            assert!(refs.route_selected(entry, route));
        }
        for (line, role) in [(19, RefRole::NamespaceAlias), (20, RefRole::UsingDirective)] {
            let entry = row(ast, sm, line, "a");
            assert_eq!(refs.get(entry).role, role);
            let route = only_route(ast, entry);
            ordinary(ast, route, "own", &["udir:own::det"]);
            assert!(refs.route_selected(entry, route));
            assert_eq!(refs.using_directive(entry), refs.route_udirs(route).first().copied());
        }
    });
}

#[test]
fn unqualified_namespace_lookup_keeps_each_directive_to_the_same_namespace() {
    let src = include_str!(
        "../../../../tests/conformance/written_refs/ordinary-namespace-alias-paths.cpp"
    );
    with_ast(src, |ast, sm| {
        let refs = &ast.written_refs;
        let id = row(ast, sm, 16, "a");
        assert_eq!(refs.route_state(id), RouteState::Complete);
        let [first, second] = refs.routes(id) else { panic!("expected both directive routes") };
        assert_eq!(first.found, second.found);
        assert_eq!(name(ast, first.found), "legacy::b::a");
        let mut directive_lines = [first, second].map(|route| {
            ordinary(ast, route, "legacy", &["udir:legacy::b"]);
            assert!(refs.route_selected(id, route));
            let &[QualStep::Udir(dir)] = ast.qual_steps(route) else {
                panic!("expected a single directive")
            };
            assert_eq!(refs.route_udirs(route), [dir]);
            line_col(sm, ast.decls.get(dir).loc()).0
        });
        directive_lines.sort_unstable();
        assert_eq!(directive_lines, [14, 15]);
        assert_eq!(line_col(sm, ast.decls.get(refs.using_directive(id).unwrap()).loc()).0, 14);
    });
}

#[test]
fn unqualified_namespace_route_in_template_template_argument() {
    let src =
        include_str!("../../../../tests/conformance/written_refs/ordinary-namespace-routes.cpp");
    with_ast(src, |ast, sm| {
        let id = row(ast, sm, 29, "lib");
        let route = only_route(ast, id);
        ordinary(ast, route, "template_args", &["udir:template_args::source"]);
        assert_eq!(name(ast, route.found), "template_args::source::lib");
        assert!(ast.written_refs.route_selected(id, route));
    });
}

#[test]
fn qualified_namespace_lookup_keeps_distinct_alias_declarations() {
    let src = include_str!(
        "../../../../tests/conformance/written_refs/qualified-route-distinct-aliases.cpp"
    );
    with_ast(src, |ast, sm| {
        let refs = &ast.written_refs;
        let aliases: Vec<_> = refs
            .iter()
            .filter(|(_, r)| line_col(sm, r.range.lo).0 == 15 && sm.span_text(r.range) == Some("L"))
            .map(|(id, _)| id)
            .collect();
        assert_eq!(aliases.len(), 2);
        for id in aliases {
            assert_eq!(refs.route_state(id), RouteState::Complete);
            let [first, second] = refs.routes(id) else { panic!("expected both alias routes") };
            assert_ne!(first.found, second.found);
            assert_eq!(ast.resolve_alias(first.found), ast.resolve_alias(second.found));
            for (alias, path) in [("P1::L", "udir:P1"), ("legacy::P2::L", "udir:legacy::P2")] {
                let route =
                    [first, second].into_iter().find(|r| name(ast, r.found) == alias).unwrap();
                assert_eq!(ast.decls.get(route.found).kind(), DeclKind::NamespaceAlias);
                qualified(ast, route, "legacy::Q", &[path]);
            }
        }
        for spelling in ["gm", "ka"] {
            let id = row(ast, sm, 15, spelling);
            qualified(ast, only_route(ast, id), "legacy::a", &[]);
        }
    });
}

fn assert_wp4236_multi_and_using_enum(ast: &Ast, sm: &SourceManager) {
    let refs = &ast.written_refs;
    // (a)+(b) Multi-declarator `using legacy::a::f, legacy::b::g;`:
    // one distinct `Using` decl per declarator, each holding its own
    // qualifier + `using-decl` rows and returned by `shadow_using`.
    let first_id = row(ast, sm, 6, "f");
    let second_id = row(ast, sm, 6, "g");
    assert_eq!(refs.get(first_id).role, RefRole::UsingDecl);
    assert_eq!(refs.get(second_id).role, RefRole::UsingDecl);
    let first_decl = refs.get(first_id).enclosing.expect("multi f holder");
    let second_decl = refs.get(second_id).enclosing.expect("multi g holder");
    assert_ne!(first_decl, second_decl, "one Using decl per declarator");
    assert_eq!(ast.decls.get(first_decl).kind(), DeclKind::Using);
    assert_eq!(ast.decls.get(second_decl).kind(), DeclKind::Using);
    assert_eq!(
        refs.enclosed_by(first_decl).map(|(_, r)| r.role).collect::<Vec<_>>(),
        [RefRole::Nns, RefRole::Nns, RefRole::UsingDecl]
    );
    assert_eq!(
        refs.enclosed_by(second_decl).map(|(_, r)| r.role).collect::<Vec<_>>(),
        [RefRole::Nns, RefRole::Nns, RefRole::UsingDecl]
    );
    for s in ast.using_shadows(first_decl) {
        assert_eq!(ast.shadow_using(s), Some(first_decl));
    }
    for s in ast.using_shadows(second_decl) {
        assert_eq!(ast.shadow_using(s), Some(second_decl));
    }
    assert_eq!(refs.routes(first_id).len(), 2);
    assert!(refs.routes(first_id).iter().all(|r| refs.route_selected(first_id, r)));

    // (c) `using enum legacy::b::Color;`: role `using-decl`, all rows
    // held by the `UsingEnum` decl returned by `shadow_using` for each
    // enumerator shadow, and enumerators resolve through it.
    let enum_id = row(ast, sm, 7, "Color");
    let enum_row = refs.get(enum_id);
    assert_eq!(enum_row.role, RefRole::UsingDecl);
    let using_enum_decl = enum_row.enclosing.expect("using enum held by UsingEnum decl");
    assert_eq!(ast.decls.get(using_enum_decl).kind(), DeclKind::UsingEnum);
    assert_eq!(
        refs.enclosed_by(using_enum_decl).map(|(_, r)| r.role).collect::<Vec<_>>(),
        [RefRole::Nns, RefRole::Nns, RefRole::UsingDecl]
    );
    let enum_shadows: Vec<_> = ast.using_shadows(using_enum_decl).collect();
    assert_eq!(enum_shadows.len(), 2, "red and blue shadows");
    for s in &enum_shadows {
        assert_eq!(ast.shadow_using(*s), Some(using_enum_decl));
    }
    let enum_route = only_route(ast, enum_id);
    qualified(ast, enum_route, "legacy::b", &[]);
    assert!(refs.route_selected(enum_id, enum_route));

    let red_id = row(ast, sm, 8, "red");
    let red_found = refs.get(red_id).found.expect("enumerator found through shadow");
    assert_eq!(ast.shadow_using(red_found), Some(using_enum_decl));

    // Ambiguous using-declaration still selects no route.
    let ambig_id = row(ast, sm, 16, "v");
    assert_eq!(refs.get(ambig_id).role, RefRole::UsingDecl);
    assert!(
        refs.routes(ambig_id).iter().all(|r| !refs.route_selected(ambig_id, r)),
        "ambiguous using-decl must select no route"
    );

    // Two typedefs of the same type through separate using-directives are not
    // ambiguous: every found route on `using z::S;` is selected (MED-1).
    let same_ty_id = row(ast, sm, 23, "S");
    assert_eq!(refs.get(same_ty_id).role, RefRole::UsingDecl);
    assert_eq!(refs.route_state(same_ty_id), RouteState::Complete);
    let same_ty_routes = refs.routes(same_ty_id);
    assert_eq!(same_ty_routes.len(), 2, "both typedef routes present");
    assert!(
        same_ty_routes.iter().all(|r| refs.route_selected(same_ty_id, r)),
        "equivalent typedefs via using-directives must select every route"
    );
}

#[test]
fn wp4236_using_decl_holders_multi_using_enum_and_selected_routes() {
    let src = "\
namespace legacy { namespace a { inline int f(int){return 1;} } }
namespace legacy { namespace a { inline int f(long){return 2;} } }
namespace legacy { namespace b { inline int g(){return 3;} enum class Color { red, blue }; } }
namespace legacy { using a::f; inline int h(){ return f(1L); } }
namespace multi {
  using legacy::a::f, legacy::b::g;
  using enum legacy::b::Color;
  inline int use() { return f(1) + g() + static_cast<int>(red); }
}
namespace ambig {
  namespace x { int v = 1; }
  namespace y { int v = 2; }
  namespace z { using namespace x; using namespace y; }
}
namespace use_ambig {
  using ambig::z::v;
}
namespace same_ty {
  namespace x { struct S {}; }
  namespace y { typedef x::S S; }
  namespace y2 { typedef x::S S; }
  namespace z { using namespace y; using namespace y2; }
  using z::S;
}
";
    let mut specs_by_mode: Vec<Vec<_>> = Vec::new();
    for keys in [false, true] {
        let opts =
            ParseOptions { written_refs: true, written_ref_keys: keys, ..ParseOptions::default() };
        with_ast_options(src, &opts, 1, |ast, sm| {
            let refs = &ast.written_refs;
            specs_by_mode.push(refs.specs().map(|(id, r)| (id, *r)).collect());

            // (addition) Split-namespace overload `using a::f;` in `legacy`:
            // two found routes, BOTH marked `route_selected`, held by the
            // `Using` decl returned by `shadow_using` for every shadow.
            let using_f_id = row(ast, sm, 4, "f");
            let using_f = refs.get(using_f_id);
            assert_eq!(using_f.role, RefRole::UsingDecl);
            let using_f_decl = using_f.enclosing.expect("using a::f held by Using decl");
            assert_eq!(ast.decls.get(using_f_decl).kind(), DeclKind::Using);
            let shadows: Vec<_> = ast.using_shadows(using_f_decl).collect();
            assert_eq!(shadows.len(), 2, "two overload shadows for using a::f");
            for s in &shadows {
                assert_eq!(ast.shadow_using(*s), Some(using_f_decl));
            }
            let held_roles: Vec<_> = refs.enclosed_by(using_f_decl).map(|(_, r)| r.role).collect();
            assert_eq!(held_roles, [RefRole::Nns, RefRole::UsingDecl]);
            assert_eq!(refs.route_state(using_f_id), RouteState::Complete);
            let routes = refs.routes(using_f_id);
            assert_eq!(routes.len(), 2, "both split-namespace overloads must appear in routes");
            assert_ne!(routes[0].found, routes[1].found);
            for route in routes {
                qualified(ast, route, "legacy::a", &[]);
                assert!(
                    refs.route_selected(using_f_id, route),
                    "every found declaration on a using-decl row must be selected (keys={keys})"
                );
            }

            // Contrast: the call `f(1L)` inside `legacy::h()` still selects
            // only the winning overload (not both).
            let call_f_id = refs
                .iter()
                .find(|(_, r)| {
                    line_col(sm, r.range.lo).0 == 4
                        && r.role == RefRole::Expr
                        && sm.span_text(r.range) == Some("f")
                })
                .map(|(id, _)| id)
                .expect("call to f(1L)");
            let call_selected =
                refs.routes(call_f_id).iter().filter(|r| refs.route_selected(call_f_id, r)).count();
            assert_eq!(call_selected, 1, "overload call selects only the winner");

            assert_wp4236_multi_and_using_enum(ast, sm);
        });
    }
    assert_eq!(specs_by_mode[0], specs_by_mode[1], "specs() must stay identical with keys on/off");
}

fn find_decl_at(
    ast: &Ast,
    sm: &SourceManager,
    line: u32,
    spelling: &str,
    kind: DeclKind,
) -> DeclId {
    (1..=ast.decls.len() as u32)
        .map(DeclId::new)
        .find(|&d| {
            let n = ast.decls.get(d);
            n.kind() == kind
                && n.loc().is_valid()
                && line_col(sm, n.loc()).0 == line
                && sm.span_text(kiln_source::Span::new(
                    n.loc(),
                    n.loc().with_offset(spelling.len() as u32),
                )) == Some(spelling)
        })
        .unwrap_or_else(|| panic!("missing {kind:?} '{spelling}' at line {line}"))
}

fn assert_wp4235_qual_cases(
    ast: &Ast,
    sm: &SourceManager,
    cases: &[(&str, u32, u32, u32, DeclKind)],
    lex_ctx: DeclId,
    enc_ns: DeclId,
) {
    for &(sp, first_ln, redecl_ln, use_ln, kind) in cases {
        let first = find_decl_at(ast, sm, first_ln, sp, kind);
        let redecl = find_decl_at(ast, sm, redecl_ln, sp, kind);
        assert_eq!(ast.decls.lexical_ctx(redecl), Some(lex_ctx), "{sp} lexical_ctx");
        assert_eq!(ast.prev(redecl), Some(first), "{sp} prev");
        assert_eq!(ast.enclosing_namespace(redecl), enc_ns, "{sp} enc_ns");
        let r = only_route(ast, row(ast, sm, use_ln, sp));
        assert_eq!(r.found, redecl, "qualified {sp} Route::found is latest redecl");
        assert!(matches!(r.kind, RouteKind::Qualified { ns, .. } if ns == enc_ns));
    }
}

#[test]
fn wp4235_qualified_redecl_context_and_route_found() {
    // WP-4235 items 1 & 5 (p1, p4, p7 + var/opaque-enum/class-template/variable-template variants).
    let src = "\
namespace legacy {
  int f();
  extern int v;
  struct C;
  enum E : int;
  template <class T> T tf(T);
  template <class T> extern T tv;
  template <class T> struct TC;
  namespace a {
    int af();
    extern int av;
    struct AC;
    enum AE : int;
    template <class T> T atf(T);
    template <class T> extern T atv;
    template <class T> struct ATC;
  }
}
int legacy::f() { return 1; }
int legacy::v = 2;
struct legacy::C { int k = 3; };
enum legacy::E : int { e1 = 4 };
template <class T> T legacy::tf(T t) { return t; }
template <class T> T legacy::tv = T(5);
template <class T> struct legacy::TC { T m; };
int use_p1_p7() {
  legacy::C c;
  legacy::E e = legacy::e1;
  legacy::TC<int> tc{1};
  return legacy::f() + legacy::v + c.k + static_cast<int>(e) + legacy::tf(c.k) + legacy::tv<int> + tc.m;
}
namespace legacy {
  int a::af() { return 5; }
  int a::av = 6;
  struct a::AC { int k = 7; };
  enum a::AE : int { ae1 = 8 };
  template <class T> T a::atf(T t) { return t; }
  template <class T> T a::atv = T(9);
  template <class T> struct a::ATC { T m; };
  inline int use_p1_in_ns() { return f() + v; }
  inline int use_p4() {
    a::AC ac;
    a::AE ae = a::ae1;
    a::ATC<int> atc{1};
    return a::af() + a::av + ac.k + static_cast<int>(ae) + a::atf(1) + a::atv<int> + atc.m;
  }
}
";
    with_ast(src, |ast, sm| {
        let legacy_ns1 = find_decl_at(ast, sm, 1, "legacy", DeclKind::Namespace);
        let a_ns = find_decl_at(ast, sm, 9, "a", DeclKind::Namespace);
        let legacy_ns2 = find_decl_at(ast, sm, 32, "legacy", DeclKind::Namespace);
        let file_cases = [
            ("f", 2, 19, 30, DeclKind::Function),
            ("v", 3, 20, 30, DeclKind::Var),
            ("C", 4, 21, 27, DeclKind::CXXRecord),
            ("E", 5, 22, 28, DeclKind::Enum),
            ("tf", 6, 23, 30, DeclKind::FunctionTemplate),
            ("tv", 7, 24, 30, DeclKind::VarTemplate),
            ("TC", 8, 25, 29, DeclKind::ClassTemplate),
        ];
        assert_wp4235_qual_cases(ast, sm, &file_cases, ast.tu, legacy_ns1);
        let f_redecl = find_decl_at(ast, sm, 19, "f", DeclKind::Function);
        let unqual_f = only_route(ast, row(ast, sm, 40, "f"));
        assert_eq!(unqual_f.found, f_redecl);
        assert!(
            matches!(unqual_f.kind, RouteKind::Ordinary { scope, udir: None, .. } if scope == legacy_ns1)
        );
        let ns_cases = [
            ("af", 10, 33, 45, DeclKind::Function),
            ("av", 11, 34, 45, DeclKind::Var),
            ("AC", 12, 35, 42, DeclKind::CXXRecord),
            ("AE", 13, 36, 43, DeclKind::Enum),
            ("atf", 14, 37, 45, DeclKind::FunctionTemplate),
            ("atv", 15, 38, 45, DeclKind::VarTemplate),
            ("ATC", 16, 39, 44, DeclKind::ClassTemplate),
        ];
        assert_wp4235_qual_cases(ast, sm, &ns_cases, legacy_ns2, a_ns);
    });
}

#[test]
fn wp4235_friend_redecl_context_and_route_found() {
    // WP-4235 items 2 & 5 (p3 + friend class, friend class template, and first-decl friends).
    let src = "\
inline int f() { return 9; }
namespace legacy {
  inline int f() { return 1; }
  struct FC;
  template <class T> struct FTC;
}
namespace legacy {
  struct C {
    friend int f();
    friend struct FC;
    template <class T> friend struct FTC;
    friend int hidden_f(C) { return 2; }
    friend struct FirstClass;
    template <class T> friend struct FirstTC;
  };
  struct FirstClass {};
  inline int g() { return f() + legacy::f() + hidden_f(C{}); }
}
";
    with_ast(src, |ast, sm| {
        let legacy_ns = find_decl_at(ast, sm, 2, "legacy", DeclKind::Namespace);
        let f_first = find_decl_at(ast, sm, 3, "f", DeclKind::Function);
        let cls_first = find_decl_at(ast, sm, 4, "FC", DeclKind::CXXRecord);
        let tmpl_first = find_decl_at(ast, sm, 5, "FTC", DeclKind::ClassTemplate);
        let host = find_decl_at(ast, sm, 8, "C", DeclKind::CXXRecord);

        let f_friend = find_decl_at(ast, sm, 9, "f", DeclKind::Function);
        assert_eq!(ast.decls.lexical_ctx(f_friend), Some(host));
        assert_eq!(ast.prev(f_friend), Some(f_first));
        assert_eq!(ast.enclosing_namespace(f_friend), legacy_ns);

        // `friend struct FC;` for an already-declared class keeps a Friend decl targeting FC
        // without creating a duplicate CXXRecord redeclaration.
        let fc_friend_decl = (1..=ast.decls.len() as u32)
            .map(DeclId::new)
            .find(|&d| {
                let n = ast.decls.get(d);
                n.kind() == DeclKind::Friend && n.loc().is_valid() && line_col(sm, n.loc()).0 == 10
            })
            .expect("Friend decl on line 10");
        assert_eq!(ast.decls.get(fc_friend_decl).ctx(), Some(host));
        assert!(matches!(
            ast.decls.friend_target(fc_friend_decl),
            kiln_ast::decl::FriendTarget::Type { ty, .. } if ast.types.as_record(ty) == Some(cls_first)
        ));

        let ftc_friend = find_decl_at(ast, sm, 11, "FTC", DeclKind::ClassTemplate);
        assert_eq!(ast.decls.lexical_ctx(ftc_friend), Some(host));
        assert_eq!(ast.prev(ftc_friend), Some(tmpl_first));
        assert_eq!(ast.enclosing_namespace(ftc_friend), legacy_ns);

        // First-declaration friends have prev == None and lexical_ctx == host.
        let hidden_f = find_decl_at(ast, sm, 12, "hidden_f", DeclKind::Function);
        let first_cls = find_decl_at(ast, sm, 13, "FirstClass", DeclKind::CXXRecord);
        let first_tc = find_decl_at(ast, sm, 14, "FirstTC", DeclKind::ClassTemplate);
        for d in [hidden_f, first_cls, first_tc] {
            assert_eq!(ast.decls.lexical_ctx(d), Some(host));
            assert_eq!(ast.prev(d), None);
            assert_eq!(ast.enclosing_namespace(d), legacy_ns);
        }
        // A later namespace-scope definition links back to the friend's first declaration.
        let first_cls_def = find_decl_at(ast, sm, 16, "FirstClass", DeclKind::CXXRecord);
        assert_eq!(ast.prev(first_cls_def), Some(first_cls));

        // Item 5 after item 2: ordinary and qualified lookups of `f` after `friend int f();`
        // report the earlier namespace-scope declaration (not the friend redeclaration); ADL of a
        // hidden friend reports the friend declaration itself.
        let f_rows: Vec<_> = ast
            .written_refs
            .iter()
            .filter(|(_, r)| line_col(sm, r.range.lo).0 == 17 && sm.span_text(r.range) == Some("f"))
            .map(|(id, _)| id)
            .collect();
        assert_eq!(f_rows.len(), 2, "expected unqualified f() and legacy::f() on line 17");
        let unqual_r = only_route(ast, f_rows[0]);
        assert_eq!(unqual_r.found, f_first);
        assert!(
            matches!(unqual_r.kind, RouteKind::Ordinary { scope, udir: None, .. } if scope == legacy_ns)
        );
        let qual_r = only_route(ast, f_rows[1]);
        assert_eq!(qual_r.found, f_first);
        assert!(matches!(qual_r.kind, RouteKind::Qualified { ns, .. } if ns == legacy_ns));

        let adl_r = only_route(ast, row(ast, sm, 17, "hidden_f"));
        assert_eq!(adl_r.found, hidden_f);
        assert!(matches!(adl_r.kind, RouteKind::AdlFriend { class } if class == host));
    });
}

#[test]
fn wp4235_block_and_reopened_ns_redecl_context_and_route_found() {
    // WP-4235 items 3, 4 & 5 (p5 + extern var, first-decl block fn/var, reopened namespace).
    let src = "\
namespace legacy {
  inline int f() { return 1; }
  extern int v;
}
namespace legacy {
  inline int g() {
    int f();
    extern int v;
    int first_blk_fn();
    extern int first_blk_var;
    return f() + v + first_blk_fn() + first_blk_var + legacy::f();
  }
}
namespace reopen {
  int rf();
}
namespace reopen {
  int rf() { return 1; }
  inline int use_rf() { return rf(); }
}
";
    with_ast(src, |ast, sm| {
        let legacy_ns = find_decl_at(ast, sm, 1, "legacy", DeclKind::Namespace);
        let f_first = find_decl_at(ast, sm, 2, "f", DeclKind::Function);
        let v_first = find_decl_at(ast, sm, 3, "v", DeclKind::Var);
        let g_fn = find_decl_at(ast, sm, 6, "g", DeclKind::Function);
        let f_local = find_decl_at(ast, sm, 7, "f", DeclKind::Function);
        let v_local = find_decl_at(ast, sm, 8, "v", DeclKind::Var);
        let first_blk_fn = find_decl_at(ast, sm, 9, "first_blk_fn", DeclKind::Function);
        let first_blk_var = find_decl_at(ast, sm, 10, "first_blk_var", DeclKind::Var);

        for d in [f_local, v_local, first_blk_fn, first_blk_var] {
            let lctx = ast.decls.lexical_ctx(d).expect("block decl has lexical_ctx");
            assert_eq!(lctx, g_fn);
            assert!(!matches!(
                ast.decls.get(lctx).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            ));
            assert_eq!(ast.enclosing_namespace(d), legacy_ns);
        }
        assert_eq!(ast.prev(f_local), Some(f_first));
        assert_eq!(ast.prev(v_local), Some(v_first));
        assert_eq!(ast.prev(first_blk_fn), None);
        assert_eq!(ast.prev(first_blk_var), None);

        // Item 5 after item 3: unqualified lookup inside the block reports the block-scope decl;
        // qualified lookup into the namespace reports the namespace-scope decl.
        let f_rows: Vec<_> = ast
            .written_refs
            .iter()
            .filter(|(_, r)| line_col(sm, r.range.lo).0 == 11 && sm.span_text(r.range) == Some("f"))
            .map(|(id, _)| id)
            .collect();
        assert_eq!(f_rows.len(), 2, "expected f() and legacy::f() on line 11");
        let blk_r = only_route(ast, f_rows[0]);
        assert_eq!(blk_r.found, f_local);
        assert!(
            matches!(blk_r.kind, RouteKind::Ordinary { scope, udir: None, .. } if scope == g_fn)
        );
        let qual_r = only_route(ast, f_rows[1]);
        assert_eq!(qual_r.found, f_first);
        assert!(matches!(qual_r.kind, RouteKind::Qualified { ns, .. } if ns == legacy_ns));

        let first_blk_r = only_route(ast, row(ast, sm, 11, "first_blk_fn"));
        assert_eq!(first_blk_r.found, first_blk_fn);
        assert!(
            matches!(first_blk_r.kind, RouteKind::Ordinary { scope, udir: None, .. } if scope == g_fn)
        );

        // Item 4: redeclaration in a reopened namespace.
        let reopen_ns1 = find_decl_at(ast, sm, 14, "reopen", DeclKind::Namespace);
        let reopen_ns2 = find_decl_at(ast, sm, 17, "reopen", DeclKind::Namespace);
        let rf_first = find_decl_at(ast, sm, 15, "rf", DeclKind::Function);
        let rf_second = find_decl_at(ast, sm, 18, "rf", DeclKind::Function);
        assert_eq!(ast.decls.lexical_ctx(rf_second), Some(reopen_ns2));
        assert_eq!(ast.prev(rf_second), Some(rf_first));
        assert_eq!(
            ast.enclosing_namespace(ast.decls.lexical_ctx(rf_second).unwrap()),
            ast.enclosing_namespace(rf_second)
        );
        assert_eq!(ast.enclosing_namespace(rf_second), reopen_ns1);
        let rf_r = only_route(ast, row(ast, sm, 19, "rf"));
        assert_eq!(rf_r.found, rf_second);
    });
}

fn assert_prev_chain_acyclic_to_first(ast: &Ast, d: DeclId) {
    let mut seen = Vec::new();
    let mut cur = d;
    loop {
        assert!(!seen.contains(&cur), "cycle in prev chain for {d:?}: {seen:?}");
        seen.push(cur);
        if let Some(p) = ast.prev(cur) {
            cur = p;
        } else {
            assert_eq!(cur, ast.first(d), "prev chain of {d:?} did not end at first");
            break;
        }
    }
}

#[test]
fn wp4235_inline_namespace_qualified_redecls_and_routes() {
    // WP-4235 H1: qualified out-of-line redeclarations/definitions via an outer
    // namespace `L::` for every kind declared inside `L::inline namespace v1`
    // take `v1` as their enclosing_namespace and preserve the `inline:L::v1`
    // route step on subsequent qualified lookups.
    let src = "\
namespace L {
  inline namespace v1 {
    int f();
    template <class T> int ft();
    extern int iv;
    template <class T> extern T tv;
    struct S;
    template <class T> struct TC;
    enum E : int;
    enum class SE : int;
  }
}
int L::f() { return 1; }
template <class T> int L::ft() { return 2; }
int L::iv = 3;
template <class T> T L::tv = T(4);
struct L::S { struct Nested { int k; }; int m; };
template <class T> struct L::TC { T m; };
enum L::E : int { e0 = 5 };
enum class L::SE : int { se0 = 6 };
int use_inline() {
  L::S s{1};
  L::TC<int> tc{2};
  L::E e = L::e0;
  L::SE se = L::SE::se0;
  return L::f() + L::ft<int>() + L::iv + L::tv<int> + s.m + tc.m + int(e) + int(se);
}
";
    with_ast(src, |ast, sm| {
        let outer = find_decl_at(ast, sm, 1, "L", DeclKind::Namespace);
        let v1 = find_decl_at(ast, sm, 2, "v1", DeclKind::Namespace);
        let pairs = [
            (3, 13, "f", DeclKind::Function, 26, true),
            (4, 14, "ft", DeclKind::FunctionTemplate, 26, true),
            (5, 15, "iv", DeclKind::Var, 26, true),
            (6, 16, "tv", DeclKind::VarTemplate, 26, true),
            (7, 17, "S", DeclKind::CXXRecord, 22, false),
            (8, 18, "TC", DeclKind::ClassTemplate, 23, false),
            (9, 19, "E", DeclKind::Enum, 24, false),
            (10, 20, "SE", DeclKind::Enum, 25, false),
        ];
        for (first_line, def_line, spelling, kind, use_line, ctx_is_inline) in pairs {
            let first = find_decl_at(ast, sm, first_line, spelling, kind);
            let def = find_decl_at(ast, sm, def_line, spelling, kind);
            assert_eq!(
                ast.decls.lexical_ctx(def),
                Some(ast.tu),
                "{spelling}: lexical_ctx should be TU"
            );
            let expected_ctx = if ctx_is_inline { v1 } else { outer };
            assert_eq!(
                ast.decls.get(def).ctx().map(|c| ast.primary_context(c)),
                Some(expected_ctx),
                "{spelling}: Decl::ctx() should follow clang's model"
            );
            assert_eq!(ast.prev(def), Some(first), "{spelling}: prev should link to first");
            assert_prev_chain_acyclic_to_first(ast, def);
            assert_eq!(
                ast.enclosing_namespace(def),
                v1,
                "{spelling}: enclosing_namespace should be inline namespace v1"
            );
            let r = only_route(ast, row(ast, sm, use_line, spelling));
            qualified(ast, r, "L", &["inline:L::v1"]);
            assert_eq!(r.found, def, "{spelling}: Route::found should be latest qualified def");
        }

        // WP-4235 M2: unscoped enumerator `e0` of out-of-line `enum L::E` lives
        // in `L` only (matching lookup and routes, where `L::v1::e0` is invalid);
        // scoped enumerator `se0` and nested class `Nested` live in `v1`.
        let e0 = find_decl_at(ast, sm, 19, "e0", DeclKind::EnumConstant);
        assert_eq!(ast.enclosing_namespace(e0), outer);
        let r_e0 = only_route(ast, row(ast, sm, 24, "e0"));
        qualified(ast, r_e0, "L", &[]);
        assert_eq!(r_e0.found, e0);

        let se0 = find_decl_at(ast, sm, 20, "se0", DeclKind::EnumConstant);
        assert_eq!(ast.enclosing_namespace(se0), v1);

        let nested = find_decl_at(ast, sm, 17, "Nested", DeclKind::CXXRecord);
        assert_eq!(ast.enclosing_namespace(nested), v1);
    });
}

#[test]
fn wp4235_m1_friend_binding_and_elaborated_use_keep_ctx_walk() {
    // WP-4235 M1: internal callers (`friend_namespace_binding_rule` and
    // `ns_lookup` elaborated-tag scope checks) use `enclosing_namespace_by_ctx`
    // so `struct L::XD {}` keeps `InnermostNamespace` friend binding and
    // `struct n::C { struct Fresh *p; };` keeps `n` as its ctx namespace.
    let src = "\
namespace L {
  inline namespace v1 {
    struct XD;
    struct C;
  }
}
struct L::XD {};
namespace L {
  struct Host {
    friend struct XD;
  };
}
struct L::C {
  struct Fresh *p;
};
namespace L {
  struct Fresh { int a; };
}
";
    with_ast(src, |ast, sm| {
        let outer = find_decl_at(ast, sm, 1, "L", DeclKind::Namespace);
        let v1 = find_decl_at(ast, sm, 2, "v1", DeclKind::Namespace);
        let xd_def = find_decl_at(ast, sm, 7, "XD", DeclKind::CXXRecord);
        assert_eq!(ast.enclosing_namespace(xd_def), v1);
        assert_eq!(ast.enclosing_namespace_by_ctx(xd_def), outer);

        let friend_decl = ast
            .decls
            .ids()
            .find(|&d| ast.decls.get(d).kind() == DeclKind::Friend)
            .expect("friend struct XD decl");
        assert_eq!(
            ast.friend_binding(friend_decl).rule,
            kiln_ast::FriendBindingRule::InnermostNamespace
        );

        let c_def = find_decl_at(ast, sm, 13, "C", DeclKind::CXXRecord);
        assert_eq!(ast.enclosing_namespace(c_def), v1);
        assert_eq!(ast.enclosing_namespace_by_ctx(c_def), outer);
    });
}

#[test]
fn wp4235_block_extern_hidden_cross_fn_and_acyclic_prev() {
    // WP-4235 H2 + category 3 invariants:
    // - block-scope `extern` links to a hidden namespace-scope declaration;
    // - block-scope decls across two different functions chain via `prev`;
    // - first-ever block-scope `extern` var/fn has prev == None and
    //   enclosing_namespace == innermost enclosing namespace;
    // - `extern "C"` blocks act as lexical_ctx when present.
    let src = "\
namespace ns {
  int hidden_v = 1;
  void f1() {
    int hidden_v = 2;
    {
      extern int hidden_v;
      (void)hidden_v;
    }
    extern int cross_v;
    void cross_fn();
    (void)cross_v;
    cross_fn();
  }
  void f2() {
    extern int cross_v;
    void cross_fn();
    (void)cross_v;
    cross_fn();
  }
  extern \"C\" int cf();
  extern \"C\" int qcf();
}
extern \"C\" int ns::qcf() { return 1; }
";
    with_ast(src, |ast, sm| {
        let ns = find_decl_at(ast, sm, 1, "ns", DeclKind::Namespace);
        let f1 = find_decl_at(ast, sm, 3, "f1", DeclKind::Function);
        let f2 = find_decl_at(ast, sm, 14, "f2", DeclKind::Function);

        // Hidden outer namespace-scope `hidden_v`: block `extern int hidden_v;`
        // links past the shadowing local `int hidden_v = 2;`.
        let hidden_ns = find_decl_at(ast, sm, 2, "hidden_v", DeclKind::Var);
        let hidden_blk = find_decl_at(ast, sm, 6, "hidden_v", DeclKind::Var);
        assert_eq!(ast.decls.lexical_ctx(hidden_blk), Some(f1));
        assert_eq!(ast.enclosing_namespace(hidden_blk), ns);
        assert_eq!(ast.prev(hidden_blk), Some(hidden_ns));
        assert_prev_chain_acyclic_to_first(ast, hidden_blk);

        // Cross-function block-scope `extern` variable and function:
        // first has prev == None, second has prev == first (in another function).
        let cross_v1 = find_decl_at(ast, sm, 9, "cross_v", DeclKind::Var);
        let cross_v2 = find_decl_at(ast, sm, 15, "cross_v", DeclKind::Var);
        assert_eq!(ast.decls.lexical_ctx(cross_v1), Some(f1));
        assert_eq!(ast.enclosing_namespace(cross_v1), ns);
        assert_eq!(ast.prev(cross_v1), None);
        assert_eq!(ast.decls.lexical_ctx(cross_v2), Some(f2));
        assert_eq!(ast.enclosing_namespace(cross_v2), ns);
        assert_eq!(ast.prev(cross_v2), Some(cross_v1));
        assert_prev_chain_acyclic_to_first(ast, cross_v2);

        let fn_first = find_decl_at(ast, sm, 10, "cross_fn", DeclKind::Function);
        let fn_second = find_decl_at(ast, sm, 16, "cross_fn", DeclKind::Function);
        assert_eq!(ast.decls.lexical_ctx(fn_first), Some(f1));
        assert_eq!(ast.enclosing_namespace(fn_first), ns);
        assert_eq!(ast.prev(fn_first), None);
        assert_eq!(ast.decls.lexical_ctx(fn_second), Some(f2));
        assert_eq!(ast.enclosing_namespace(fn_second), ns);
        assert_eq!(ast.prev(fn_second), Some(fn_first));
        assert_prev_chain_acyclic_to_first(ast, fn_second);

        // `extern "C"` linkage-specification block is the lexical_ctx,
        // both unqualified inside `ns` and qualified at file scope.
        let cf = find_decl_at(ast, sm, 20, "cf", DeclKind::Function);
        let lctx = ast.decls.lexical_ctx(cf).expect("cf has lexical_ctx");
        assert_eq!(ast.decls.get(lctx).kind(), DeclKind::LinkageSpec);
        assert_eq!(ast.enclosing_namespace(cf), ns);

        let qcf_first = find_decl_at(ast, sm, 21, "qcf", DeclKind::Function);
        let qcf_def = find_decl_at(ast, sm, 23, "qcf", DeclKind::Function);
        let qlctx = ast.decls.lexical_ctx(qcf_def).expect("qcf_def has lexical_ctx");
        assert_eq!(ast.decls.get(qlctx).kind(), DeclKind::LinkageSpec);
        assert_eq!(ast.decls.get(qcf_def).ctx().map(|c| ast.primary_context(c)), Some(ns));
        assert_eq!(ast.enclosing_namespace(qcf_def), ns);
        assert_eq!(ast.prev(qcf_def), Some(qcf_first));
        assert_prev_chain_acyclic_to_first(ast, qcf_def);
    });
}

#[test]
fn wp4235_friend_class_existing_written_ref_and_hidden_first_decl() {
    // WP-4235 category 2:
    // - `friend struct FC;` / `friend struct ns::FC;` / `friend struct L::FC;`
    //   for an already-declared class makes no new CXXRecord redeclaration,
    //   and records a written_refs row resolving to the existing class.
    // - `friend struct HiddenFirst;` when not yet declared introduces a class
    //   in the enclosing namespace that is invisible to ordinary lookup until
    //   declared there.
    let ok_src = "\
namespace ns {
  struct FC;
  inline namespace v1 {
    struct InlineFC;
  }
  struct Host {
    friend struct FC;
    friend struct ns::FC;
    friend struct ns::InlineFC;
    friend struct HiddenFirst;
  };
  struct HiddenFirst {};
  HiddenFirst after_decl;
}
";
    with_ast(ok_src, |ast, sm| {
        let ns = find_decl_at(ast, sm, 1, "ns", DeclKind::Namespace);
        let fc = find_decl_at(ast, sm, 2, "FC", DeclKind::CXXRecord);
        let inline_fc = find_decl_at(ast, sm, 4, "InlineFC", DeclKind::CXXRecord);
        let host = find_decl_at(ast, sm, 6, "Host", DeclKind::CXXRecord);
        let hidden_first = find_decl_at(ast, sm, 10, "HiddenFirst", DeclKind::CXXRecord);
        let hidden_def = find_decl_at(ast, sm, 12, "HiddenFirst", DeclKind::CXXRecord);

        // No new CXXRecord redeclaration for existing FC / InlineFC.
        assert_eq!(ast.latest(fc), fc);
        assert_eq!(ast.latest(inline_fc), inline_fc);

        // Written refs on lines 7, 8, 9 resolve to the existing classes.
        let r7 = row(ast, sm, 7, "FC");
        assert_eq!(ast.written_refs.get(r7).entity, Some(fc));
        let r8 = row(ast, sm, 8, "FC");
        assert_eq!(ast.written_refs.get(r8).entity, Some(fc));
        let route8 = only_route(ast, r8);
        qualified(ast, route8, "ns", &[]);
        assert_eq!(route8.found, fc);
        let r9 = row(ast, sm, 9, "InlineFC");
        assert_eq!(ast.written_refs.get(r9).entity, Some(inline_fc));
        let route9 = only_route(ast, r9);
        qualified(ast, route9, "ns", &["inline:ns::v1"]);
        assert_eq!(route9.found, inline_fc);

        // First-declared friend class lives in ns, lexical_ctx == Host, prev == None.
        assert_eq!(ast.decls.lexical_ctx(hidden_first), Some(host));
        assert_eq!(ast.prev(hidden_first), None);
        assert_eq!(ast.enclosing_namespace(hidden_first), ns);
        assert_eq!(ast.prev(hidden_def), Some(hidden_first));
        assert_prev_chain_acyclic_to_first(ast, hidden_def);
    });

    // Ordinary lookup must NOT find `HiddenFirst` before its namespace-scope declaration.
    let err_src = "\
namespace ns {
  struct Host {
    friend struct HiddenFirst;
  };
  HiddenFirst before_decl;
}
";
    with_ast_errors(err_src, 1, |ast, sm| {
        let ns = find_decl_at(ast, sm, 1, "ns", DeclKind::Namespace);
        let host = find_decl_at(ast, sm, 2, "Host", DeclKind::CXXRecord);
        let hidden_first = find_decl_at(ast, sm, 3, "HiddenFirst", DeclKind::CXXRecord);
        assert_eq!(ast.decls.lexical_ctx(hidden_first), Some(host));
        assert_eq!(ast.enclosing_namespace(hidden_first), ns);
        assert_eq!(ast.prev(hidden_first), None);
    });
}

#[test]
fn namespace_scope_anonymous_union_routes_record_transparent_steps() {
    let src = include_str!("../../../../tests/conformance/written_refs/anon-union-routes.cpp");
    with_ast(src, |ast, sm| {
        let refs = &ast.written_refs;

        // Unqualified `au` inside `namespace legacy`.
        let unqual_au = row(ast, sm, 9, "au");
        let route = only_route(ast, unqual_au);
        assert!(
            matches!(route.kind, RouteKind::Ordinary { scope, udir: None, .. } if name(ast, scope) == "legacy")
        );
        assert_eq!(ast.decls.get(route.found).kind(), DeclKind::Field);
        assert_eq!(Some(route.found), refs.get(unqual_au).entity);
        assert!(refs.route_selected(unqual_au, route));
        assert_eq!(steps(ast, route), ["anon:union"]);
        let &[QualStep::AnonRecord(rec)] = ast.qual_steps(route) else {
            panic!("expected single AnonRecord step, got {:?}", ast.qual_steps(route));
        };
        assert!(ast.is_anonymous_record(rec));

        // Qualified `legacy::au`.
        let qual_au = row(ast, sm, 11, "au");
        let route = only_route(ast, qual_au);
        qualified(ast, route, "legacy", &["anon:union"]);
        assert_eq!(Some(route.found), refs.get(qual_au).entity);
        assert!(refs.route_selected(qual_au, route));
        assert_eq!(ast.qual_steps(route), &[QualStep::AnonRecord(rec)]);

        // Nested anonymous struct and union inside a namespace-scope anonymous union.
        for (line, spelling, is_qual, want) in [
            (20, "s_mem", false, &["anon:union", "anon:struct"][..]),
            (20, "deep", false, &["anon:union", "anon:struct", "anon:union"][..]),
            (22, "s_mem", true, &["anon:union", "anon:struct"][..]),
            (22, "deep", true, &["anon:union", "anon:struct", "anon:union"][..]),
        ] {
            let id = row(ast, sm, line, spelling);
            let route = only_route(ast, id);
            assert_eq!(ast.decls.get(route.found).kind(), DeclKind::Field);
            assert_eq!(Some(route.found), refs.get(id).entity);
            assert!(refs.route_selected(id, route));
            if is_qual {
                qualified(ast, route, "nested_ns", want);
            } else {
                assert!(
                    matches!(route.kind, RouteKind::Ordinary { scope, udir: None, .. } if name(ast, scope) == "nested_ns")
                );
                assert_eq!(steps(ast, route), want);
            }
        }

        // Non-static anonymous union in an unnamed namespace: direct inside it,
        // and via its implicit using-directive outside it (unqualified and `::`).
        let in_anon = row(ast, sm, 29, "anon_mem");
        let route = only_route(ast, in_anon);
        assert!(
            matches!(route.kind, RouteKind::Ordinary { scope, udir: None, .. } if ast.decls.get(scope).name().is_empty())
        );
        assert_eq!(steps(ast, route), ["anon:union"]);
        assert!(refs.route_selected(in_anon, route));

        let global_refs: Vec<_> = refs
            .iter()
            .filter(|(_, r)| {
                line_col(sm, r.range.lo).0 == 32 && sm.span_text(r.range) == Some("anon_mem")
            })
            .map(|(id, _)| id)
            .collect();
        assert_eq!(global_refs.len(), 2);
        for (id, expect_qual) in [(global_refs[0], false), (global_refs[1], true)] {
            let route = only_route(ast, id);
            assert_eq!(Some(route.found), refs.get(id).entity);
            assert!(refs.route_selected(id, route));
            let [QualStep::Udir(dir), QualStep::AnonRecord(anon_rec)] = ast.qual_steps(route)
            else {
                panic!("unexpected steps: {:?}", ast.qual_steps(route));
            };
            assert!(ast.decls.get(*dir).has(DeclFlags::IMPLICIT));
            assert!(ast.is_anonymous_record(*anon_rec));
            assert_eq!(ast.udir_path(id), &[*dir]);
            if expect_qual {
                assert!(matches!(route.kind, RouteKind::Qualified { ns, .. } if ns == ast.tu));
            } else {
                assert!(
                    matches!(route.kind, RouteKind::Ordinary { scope, udir: Some(_), .. } if scope == ast.tu)
                );
                assert_eq!(refs.route_udirs(route), &[*dir]);
            }
        }
    });
}

#[test]
fn anonymous_union_routes_cover_inline_udir_global_and_exclude_class_block() {
    let src = include_str!("../../../../tests/conformance/written_refs/anon-union-routes.cpp");
    with_ast(src, |ast, sm| {
        let refs = &ast.written_refs;

        // Inline namespace + using-directive + anonymous union.
        let via_v = refs
            .iter()
            .filter(|(_, r)| {
                line_col(sm, r.range.lo).0 == 42 && sm.span_text(r.range) == Some("v_mem")
            })
            .map(|(id, _)| id)
            .collect::<Vec<_>>();
        assert_eq!(via_v.len(), 2);
        qualified(
            ast,
            only_route(ast, via_v[0]),
            "versioned",
            &["inline:versioned::v1", "anon:union"],
        );
        qualified(
            ast,
            only_route(ast, via_v[1]),
            "via",
            &["udir:versioned", "inline:versioned::v1", "anon:union"],
        );

        let block_udir_v = row(ast, sm, 43, "v_mem");
        let route = only_route(ast, block_udir_v);
        assert!(
            matches!(route.kind, RouteKind::Ordinary { scope, udir: Some(_), .. } if scope == ast.tu)
        );
        assert_eq!(steps(ast, route), ["udir:versioned", "inline:versioned::v1", "anon:union"]);

        // Global-scope static anonymous union.
        let global_mems: Vec<_> = refs
            .iter()
            .filter(|(_, r)| {
                line_col(sm, r.range.lo).0 == 46 && sm.span_text(r.range) == Some("global_mem")
            })
            .map(|(id, _)| id)
            .collect();
        assert_eq!(global_mems.len(), 2);
        let ord_g = only_route(ast, global_mems[0]);
        assert!(
            matches!(ord_g.kind, RouteKind::Ordinary { scope, udir: None, .. } if scope == ast.tu)
        );
        assert_eq!(steps(ast, ord_g), ["anon:union"]);
        let qual_g = only_route(ast, global_mems[1]);
        assert!(matches!(qual_g.kind, RouteKind::Qualified { ns, .. } if ns == ast.tu));
        assert_eq!(steps(ast, qual_g), ["anon:union"]);

        // Class-scope and block-scope anonymous unions remain outside namespace routes.
        for (line, spelling) in [
            (53, "cls_au"),
            (53, "cls_nested"),
            (55, "cls_au"),
            (55, "cls_nested"),
            (56, "cls_au"),
            (60, "local_au"),
        ] {
            for (id, r) in refs.iter() {
                if line_col(sm, r.range.lo).0 == line && sm.span_text(r.range) == Some(spelling) {
                    assert_eq!(
                        refs.route_state(id),
                        RouteState::NotInScope,
                        "expected NotInScope for {spelling} on line {line}"
                    );
                }
            }
        }
    });
}

#[test]
fn ambiguous_qualified_anonymous_union_lookup_keeps_both_routes() {
    let src = "\
namespace left { static union { int au; }; }
namespace right { static union { int au; }; }
namespace both { using namespace left; using namespace right; }
int f() { return both::au; }
";
    with_ast_errors(src, 1, |ast, sm| {
        let refs = &ast.written_refs;
        let id = row(ast, sm, 4, "au");
        assert_eq!(refs.get(id).entity, None);
        assert_eq!(refs.route_state(id), RouteState::Complete);
        let routes = refs.routes(id);
        assert_eq!(routes.len(), 2);
        for ns in ["left", "right"] {
            let want = [format!("udir:{ns}"), "anon:union".to_owned()];
            let route = routes.iter().find(|r| steps(ast, r) == want).unwrap();
            assert_eq!(ast.decls.get(route.found).kind(), DeclKind::Field);
            assert!(!refs.route_selected(id, route));
        }
    });
}

#[test]
fn unqualified_namespace_anon_union_found_from_member_function() {
    let src = "\
namespace legacy {
  static union { int ns_au; };
  struct S {
    int m() { return ns_au; }
  };
}
";
    with_ast(src, |ast, sm| {
        let id = row(ast, sm, 4, "ns_au");
        let route = only_route(ast, id);
        assert!(
            matches!(route.kind, RouteKind::Ordinary { scope, udir: None, .. } if name(ast, scope) == "legacy")
        );
        assert_eq!(steps(ast, route), ["anon:union"]);
        assert_eq!(Some(route.found), ast.written_refs.get(id).entity);
        assert!(ast.written_refs.route_selected(id, route));
    });
}

#[test]
fn block_and_namespace_using_of_anon_union_member_record_complete_routes() {
    let src = "\
namespace legacy { static union { int au; }; }
namespace importer {
  using legacy::au;
  int use_ns() { return au; }
}
int use_block() {
  using legacy::au;
  return au;
}
";
    with_ast(src, |ast, sm| {
        let refs = &ast.written_refs;

        // Namespace-scope `using legacy::au;` targets the IndirectField while
        // the qualified route's `found` is the leaf Field.
        let ns_using = row(ast, sm, 3, "au");
        let ns_using_ent = refs.get(ns_using).entity.unwrap();
        assert_eq!(ast.decls.get(ns_using_ent).kind(), DeclKind::IndirectField);
        let r_ns_using = only_route(ast, ns_using);
        qualified(ast, r_ns_using, "legacy", &["anon:union"]);
        assert_eq!(ast.decls.get(r_ns_using.found).kind(), DeclKind::Field);
        assert!(refs.route_selected(ns_using, r_ns_using));

        // Unqualified `au` via namespace-scope using-shadow.
        let ns_use = row(ast, sm, 4, "au");
        let r_ns_use = only_route(ast, ns_use);
        assert!(
            matches!(r_ns_use.kind, RouteKind::Ordinary { scope, udir: None, .. } if name(ast, scope) == "importer")
        );
        assert_eq!(ast.decls.get(r_ns_use.found).kind(), DeclKind::UsingShadow);
        assert!(steps(ast, r_ns_use).is_empty());
        assert!(refs.route_selected(ns_use, r_ns_use));

        // Block-scope `using legacy::au;` and subsequent unqualified `au`.
        let blk_using = row(ast, sm, 7, "au");
        let blk_using_ent = refs.get(blk_using).entity.unwrap();
        assert_eq!(ast.decls.get(blk_using_ent).kind(), DeclKind::IndirectField);
        let r_blk_using = only_route(ast, blk_using);
        qualified(ast, r_blk_using, "legacy", &["anon:union"]);
        assert_eq!(ast.decls.get(r_blk_using.found).kind(), DeclKind::Field);
        assert!(refs.route_selected(blk_using, r_blk_using));

        let blk_use = row(ast, sm, 8, "au");
        let r_blk_use = only_route(ast, blk_use);
        assert!(
            matches!(r_blk_use.kind, RouteKind::Ordinary { scope, udir: None, .. } if name(ast, scope) == "use_block")
        );
        assert_eq!(ast.decls.get(r_blk_use.found).kind(), DeclKind::UsingShadow);
        assert!(steps(ast, r_blk_use).is_empty());
        assert!(refs.route_selected(blk_use, r_blk_use));
    });
}

/// The line of a row's only route's `found`, after checking the namespace
/// the route starts from, its steps, and that the row selects it.
fn selected_line(
    ast: &Ast,
    sm: &SourceManager,
    id: WrittenRefId,
    start: &str,
    want: &[&str],
) -> u32 {
    let route = only_route(ast, id);
    qualified(ast, route, start, want);
    assert!(ast.written_refs.route_selected(id, route));
    line_col(sm, ast.decls.get(route.found).loc()).0
}

/// WP-6391 ([namespace.memdef]/3, [dcl.meaning.general]/2): a qualified
/// declarator that redeclares a function only friend declarations declare
/// records one route to the declaration the namespace's table holds, and
/// no other hidden friend of the name; one that matches nothing lists none.
#[test]
fn qualified_redeclarations_of_hidden_friends_record_one_selected_route() {
    let src = "\
namespace legacy {
struct Later;
struct Engine {
  friend void both(Engine &, Later &);
  friend void helper(Engine &);
  friend void helper(Engine &, int);
  friend bool operator==(const Engine &, const Engine &);
  template <class T> friend void each(Engine &, T);
  friend void mixed(Engine &);
  friend void part(Engine &);
};
void mixed(int);
void part(int);
struct Later {
  friend void both(Engine &, Later &);
};
inline namespace v1 {
struct Inner { friend void inner(Inner &); };
}
}
void legacy::both(Engine &, Later &) {}
void legacy::helper(Engine &) {}
bool legacy::operator==(const Engine &, const Engine &) { return true; }
template <class T> void legacy::each(Engine &, T) {}
void legacy::mixed(Engine &) {}
void legacy::inner(Inner &) {}
struct Friends {
  friend void legacy::helper(legacy::Engine &, int);
  friend void legacy::part(legacy::Engine &);
};
void legacy::helper(Engine &);
";
    with_ast(src, |ast, sm| {
        let refs = &ast.written_refs;
        // Two classes declare `both`: the entity is the first friend, the
        // route reaches the second one, which replaced it in the table.
        let both = row(ast, sm, 21, "both");
        let first = refs.get(both).entity.expect("the first friend");
        assert_eq!(line_col(sm, ast.decls.get(first).loc()).0, 4);
        assert_eq!(selected_line(ast, sm, both, "legacy", &[]), 15);

        for (line, spelling, friend) in [(22, "helper", 5), (23, "operator==", 7), (24, "each", 8)]
        {
            let id = row(ast, sm, line, spelling);
            assert_eq!(selected_line(ast, sm, id, "legacy", &[]), friend, "{spelling}");
        }
        let inner = row(ast, sm, 26, "inner");
        assert_eq!(selected_line(ast, sm, inner, "legacy", &["inline:legacy::v1"]), 18);
        // The definition on line 22 made `helper(Engine &)` visible.
        let again = row(ast, sm, 31, "helper");
        assert_eq!(selected_line(ast, sm, again, "legacy", &[]), 22);

        // Beside a visible overload the friend is one more route, and the
        // selected one.
        let selected = |line, spelling| {
            let id = row(ast, sm, line, spelling);
            assert_eq!(refs.route_state(id), RouteState::Complete);
            let mut lines: Vec<(u32, bool)> = refs
                .routes(id)
                .iter()
                .map(|rt| {
                    (line_col(sm, ast.decls.get(rt.found).loc()).0, refs.route_selected(id, rt))
                })
                .collect();
            lines.sort_unstable();
            lines
        };
        assert_eq!(selected(25, "mixed"), [(9, true), (12, false)]);
        assert_eq!(selected(28, "helper"), [(6, true), (22, false)]);
        assert_eq!(selected(29, "part"), [(10, true), (13, false)]);
    });

    // No declarator below matches a friend: a complete set without routes.
    let miss = "\
namespace legacy { struct Engine { friend void helper(Engine &); }; }
struct Friends { friend void legacy::helper(long); };
void legacy::helper(int) {}
";
    with_ast_errors(miss, 2, |ast, sm| {
        for line in [2, 3] {
            let id = row(ast, sm, line, "helper");
            assert_eq!(ast.written_refs.get(id).entity, None);
            assert_eq!(ast.written_refs.route_state(id), RouteState::Complete, "line {line}");
            assert!(ast.written_refs.routes(id).is_empty(), "line {line}");
        }
    });
}

/// WP-6391, [temp.friend]/1: a friend of a class template that its pattern
/// declares first keys the entity; the routes of a qualified redeclaration,
/// keyed by the declarations the table holds, still select it.
#[test]
fn qualified_redeclarations_select_an_entity_a_template_friend_keys() {
    let src = "\
namespace legacy {
struct Plain {};
template <class T> struct Used {
  friend void once(Plain &);
  friend void joined(Plain &);
  friend void own(Used &);
};
template struct Used<int>;
void joined(Plain &);
template <class T> struct Unused { friend void pattern(Plain &); };
void pattern(Plain &);
}
void legacy::once(Plain &) {}
void legacy::own(Used<int> &) {}
void legacy::joined(Plain &) {}
void legacy::pattern(Plain &) {}
struct Friend { friend void legacy::pattern(legacy::Plain &); };
void call(legacy::Plain &p) { legacy::pattern(p); }
";
    with_ast(src, |ast, sm| {
        for (line, spelling, entity, found) in [
            (13, "once", 4, 4),
            (14, "own", 6, 6),
            (15, "joined", 5, 9),
            (16, "pattern", 10, 11),
            (17, "pattern", 10, 16),
            (18, "pattern", 16, 16),
        ] {
            let id = row(ast, sm, line, spelling);
            let e = ast.written_refs.get(id).entity.expect("a function");
            assert_eq!(line_col(sm, ast.decls.get(e).loc()).0, entity, "{spelling} on {line}");
            assert_eq!(selected_line(ast, sm, id, "legacy", &[]), found, "{spelling} on {line}");
        }
    });
}

/// The control of WP-6391: the route of a redeclaration does not make a
/// hidden friend visible. Before the definition qualified and ordinary
/// lookup miss it, and argument-dependent lookup alone finds it.
#[test]
fn a_hidden_friend_stays_invisible_to_ordinary_lookup() {
    let src = "\
namespace legacy {
struct Engine { friend void helper(Engine &); friend void other(int); };
void inside(Engine &e) { helper(e); }
void misses() { other(1); }
}
void outside(legacy::Engine &e) { legacy::helper(e); }
void legacy::helper(Engine &) {}
";
    with_ast_errors(src, 2, |ast, sm| {
        let refs = &ast.written_refs;
        let inside = row(ast, sm, 3, "helper");
        assert_eq!(refs.get(inside).how, kiln_ast::written_refs::RefLookup::Adl);
        assert_eq!(refs.route_state(inside), RouteState::Complete);
        assert!(refs.routes(inside).iter().all(|rt| {
            !matches!(rt.kind, RouteKind::Ordinary { .. } | RouteKind::Qualified { .. })
        }));
        for (line, spelling) in [(4, "other"), (6, "helper")] {
            let id = row(ast, sm, line, spelling);
            assert_eq!(refs.get(id).entity, None, "{spelling} on {line}");
            assert!(refs.routes(id).is_empty(), "{spelling} on {line}");
        }
        assert_eq!(selected_line(ast, sm, row(ast, sm, 7, "helper"), "legacy", &[]), 2);
    });
}

/// WP-6391: a friend declaration that names a specialization of a hidden
/// friend template has the route to that template.
#[test]
fn a_friend_specialization_of_a_hidden_friend_template_has_its_route() {
    for before in ["", "void every(int);"] {
        let source = format!(
            "namespace legacy {{ {before}\nclass Engine;\nclass Engine {{\n  \
             template <class T> friend void every(Engine &, T);\n  \
             template <class T> friend void every(Engine &, T *, T *);\n}};\n}}\n\
             struct Friends {{\n  friend void legacy::every(legacy::Engine &, int);\n}};\n"
        );
        with_ast(&source, |ast, sm| {
            let id = row(ast, sm, 9, "every");
            let refs = &ast.written_refs;
            assert_eq!(refs.get(id).role, RefRole::SpecTarget);
            assert!(refs.routes_complete(id));
            let found: Vec<(u32, bool)> = refs
                .routes(id)
                .iter()
                .map(|r| (line_col(sm, ast.decls.get(r.found).loc()).0, refs.route_selected(id, r)))
                .collect();
            let friend = (4, true);
            if before.is_empty() {
                assert_eq!(found, [friend]);
            } else {
                assert_eq!(found, [(1, false), friend]);
            }
        });
    }
}

/// WP-6391: the same key for a class template that a friend of a class
/// template declares first, as libstdc++'s `<forward_list>` does. A class
/// that only a friend declaration declares stays without a route (WP-6397).
#[test]
fn a_class_template_a_template_friend_keys_has_its_route() {
    let src = "\
namespace legacy {
template <class T> struct Iterator {
  template <class> friend class List;
  friend class Plain;
};
template <class T> class List;
class Plain;
}
template <class T> struct Dependent { template <class> friend class legacy::List; };
struct Host {
  template <class> friend class legacy::List;
  friend class legacy::Plain;
};
template <class T> class legacy::List {};
";
    with_ast(src, |ast, sm| {
        for (line, spelling, found) in
            [(9, "List", 6), (11, "List", 6), (12, "Plain", 7), (14, "List", 6)]
        {
            let id = row(ast, sm, line, spelling);
            assert_eq!(selected_line(ast, sm, id, "legacy", &[]), found, "{spelling} on {line}");
            let entity = ast.written_refs.get(id).entity.expect("an entity");
            assert!([3, 4].contains(&line_col(sm, ast.decls.get(entity).loc()).0));
        }
    });
}

#[test]
fn type_only_template_names_keep_the_directive_past_a_hidden_name() {
    let src = "namespace n { template<class> struct B {}; }
using namespace n;
struct Plain { friend struct B<int>; struct B<int> x; };
struct Data { int B; friend struct B<int>; struct B<int> x; };
struct Function { void B(); friend struct B<int>; struct B<int> x; };
struct Enum { enum { B }; friend struct B<int>; struct B<int> x; };
struct Base : B<int> {};
void f() {
  int B = 0;
  struct Local { friend struct B<int>; struct B<int> x; };
  struct D : B<int> {};
}
";
    with_ast(src, |ast, sm| {
        let refs = &ast.written_refs;
        let members = [3, 4, 5, 6, 10]
            .into_iter()
            .flat_map(|line| [(line, RefRole::Elaborated), (line, RefRole::Template)]);
        for (line, role) in members.chain([(7, RefRole::Base), (11, RefRole::Base)]) {
            let (id, r) = refs
                .iter()
                .find(|(_, r)| {
                    r.role == role
                        && line_col(sm, r.range.lo).0 == line
                        && sm.span_text(r.range) == Some("B")
                })
                .unwrap_or_else(|| panic!("missing {role:?} on line {line}"));
            assert_eq!(name(ast, r.entity.unwrap()), "n::B");
            assert_eq!(refs.route_state(id), RouteState::Complete);
            let [route] = refs.routes(id) else { panic!("expected one directive route") };
            assert!(refs.route_selected(id, route));
            let [dir] = refs.route_udirs(route) else { panic!("expected one directive") };
            assert_eq!(refs.using_directive(id), Some(*dir));
            assert_eq!(line_col(sm, ast.decls.get(*dir).loc()).0, 2);
        }
    });
}
