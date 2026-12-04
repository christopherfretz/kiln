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
                QualStep::Inline(_) => None,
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
        assert_eq!(refs.route_state(id), RouteState::NotInScope);
    });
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
