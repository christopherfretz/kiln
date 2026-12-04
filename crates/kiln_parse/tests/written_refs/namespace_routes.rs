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
