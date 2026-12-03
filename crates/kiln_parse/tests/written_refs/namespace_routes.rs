//! Namespace-qualified lookup starts and raw result paths (WP-4142).

use std::fmt::Write as _;

use kiln_ast::decl::DeclKind;
use kiln_ast::types::TypeNames as _;
use kiln_ast::written_refs::{QualStep, Route, RouteKind, RouteState, WrittenRefId};
use kiln_ast::{Ast, DeclId};
use kiln_source::SourceManager;

use super::{line_col, with_ast, with_ast_errors};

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
            }
        }

        let id = row(ast, sm, 10, "f");
        assert_eq!(refs.route_state(id), RouteState::Complete);
        let [route] = refs.routes(id) else { panic!("expected one using-shadow route") };
        qualified(ast, route, "imported", &[]);
        assert_eq!(ast.decls.get(route.found).kind(), DeclKind::UsingShadow);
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
