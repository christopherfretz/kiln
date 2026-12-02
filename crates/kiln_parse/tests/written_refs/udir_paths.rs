//! Verified using-directive paths on written-reference rows (WP-4004).

use std::fmt::Write as _;

use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::{RefUdirPath, RouteState, WrittenRefId};
use kiln_ast::{Ast, DeclId};
use kiln_source::SourceManager;

use super::{entry_at, line_col, with_ast};

fn path_locations(ast: &Ast, sm: &SourceManager, path: &[DeclId]) -> Vec<(u32, u32)> {
    path.iter()
        .map(|&d| {
            let decl = ast.decls.get(d);
            assert_eq!(decl.kind(), DeclKind::UsingDirective);
            line_col(sm, decl.loc())
        })
        .collect()
}

fn complete_path(ast: &Ast, id: WrittenRefId) -> &[DeclId] {
    let status = ast.udir_path_status(id);
    let RefUdirPath::Complete(path) = status else {
        panic!("expected a complete using-directive path for {id:?}, got {status:?}");
    };
    let dirs = ast.udir_path(id);
    assert_eq!(dirs, ast.written_refs.udir_path(&path));
    dirs
}

const PATHS: &str = r"namespace ext {
struct E { int e; };
namespace nested { inline constexpr int value = 2; }
inline constexpr int outer = 3;
constexpr int select(int x) { return x; }
}
namespace legacy {
namespace hub { using namespace ::ext; }
using namespace hub;
struct S { E x; };
E qualified = legacy::E{1};
int variable() { return outer + nested::value; }
template<class T> struct Pattern { E x; T y; };
template<class T> constexpr int dependent(T t) { return select(t); }
}
namespace single {
using namespace ext;
E object{1};
}
namespace deep {
namespace relay { using namespace ::legacy::hub; }
using namespace relay;
E object{2};
}
namespace inline_only { inline namespace v1 { struct Type {}; } Type object; }
namespace duplicate {
namespace second { using namespace ::ext; }
namespace first { using namespace ::ext; }
using namespace first;
using namespace second;
E object{3};
}
int block() {
  using namespace legacy::hub;
  E x{4};
  return x.e;
}
static_assert(legacy::dependent(1) == 1);
legacy::Pattern<int> instantiate{{5}, 6};
int qualified_variable() { return legacy::outer + legacy::nested::value; }
namespace legacy {
namespace alias = nested;
}
namespace shadowed {
using namespace ::legacy::hub;
struct E {};
E object;
}
int local_shadow() {
  using namespace ::legacy::hub;
  int outer = 0;
  return outer;
}
namespace imported { using ext::select; }
namespace import_user {
using namespace ::imported;
int read() { return select(1); }
}
";

#[test]
fn written_names_report_the_first_verified_directive_path() {
    with_ast(PATHS, |ast, sm| {
        let refs = &ast.written_refs;
        let via_hub = [(9, 1), (8, 17)];
        for (at, want) in [
            ((10, 12), &via_hub[..]),                     // unqualified type
            ((11, 23), &via_hub[..]),                     // qualified type
            ((12, 25), &via_hub[..]),                     // unqualified variable
            ((12, 33), &via_hub[..]),                     // unqualified namespace component
            ((13, 36), &via_hub[..]),                     // type in a template pattern
            ((18, 1), &[(17, 1)][..]),                    // one directive
            ((23, 1), &[(22, 1), (21, 19), (8, 17)][..]), // three directives
            ((31, 1), &[(29, 1), (28, 19)][..]),          // first path despite the later terminal
            ((35, 3), &[(34, 3), (8, 17)][..]),           // block-scope directive
            ((40, 43), &via_hub[..]),                     // qualified variable
            ((40, 59), &via_hub[..]),                     // qualified namespace component
            ((42, 19), &via_hub[..]),                     // namespace alias target
            ((57, 21), &[(56, 1)][..]),                   // directive finds a using-shadow
        ] {
            let id = entry_at(refs, sm, at);
            let dirs = complete_path(ast, id);
            assert_eq!(path_locations(ast, sm, dirs), want, "reference at {at:?}");
        }
        for at in [(12, 41), (25, 65), (36, 10), (40, 67), (47, 1), (52, 10)] {
            let id = entry_at(refs, sm, at);
            assert_eq!(ast.udir_path_status(id), RefUdirPath::Absent, "reference at {at:?}");
            assert!(ast.udir_path(id).is_empty(), "reference at {at:?}");
        }
    });
}

#[test]
fn dependent_lookup_reports_its_candidate_and_instantiation_paths() {
    with_ast(PATHS, |ast, sm| {
        let refs = &ast.written_refs;
        let call = entry_at(refs, sm, (14, 57));
        let found = refs.found_at_definition(call).expect("definition-time lookup");
        let [candidate] = found.decls else { panic!("expected one ordinary candidate") };
        let pattern_path = refs.pattern_udir_path(call, candidate.decl);
        assert_eq!(path_locations(ast, sm, pattern_path), [(9, 1), (8, 17)]);

        let (_, spec) = refs.specs_of(call).next().expect("instantiated call");
        assert_eq!(spec.entity.map(|d| ast.first(d)), Some(candidate.decl));
        assert_eq!(ast.spec_udir_path(spec), pattern_path);
    });
}

#[test]
fn overload_targets_report_the_selected_candidates_paths() {
    let src = r"namespace i { constexpr int pick(int) { return 1; } }
namespace d { constexpr int pick(double) { return 2; } }
namespace hop { using namespace ::d; }
namespace use {
using namespace ::i;
using namespace ::hop;
constexpr int (*integer)(int) = pick;
constexpr int (*floating)(double) = &pick;
static_assert(integer(0) == 1 && floating(0.0) == 2);
}
";
    with_ast(src, |ast, sm| {
        let refs = &ast.written_refs;
        for (at, want) in [((7, 33), &[(5, 1)][..]), ((8, 38), &[(6, 1), (3, 17)][..])] {
            let id = entry_at(refs, sm, at);
            let dirs = complete_path(ast, id);
            assert_eq!(path_locations(ast, sm, dirs), want, "reference at {at:?}");
            assert!(refs.routes_complete(id));
            let [route] = refs.routes(id) else { panic!("expected one ordinary route at {at:?}") };
            assert_eq!(refs.route_udirs(route), dirs);
        }
    });
}

#[test]
fn directive_path_follows_the_raw_declaration_selected_by_lookup() {
    let src = r"namespace T {
int tf(int);
int tf(long);
int tx;
}
namespace UD {
using T::tf;
using T::tx;
}
namespace Z6 {
using namespace ::T;
using namespace ::UD;
int g() { return tf(1) + tx; }
int (*p)(int) = tf;
int (*q)(long) = &tf;
}
namespace Z7 {
using namespace ::UD;
using namespace ::T;
int g() { return tf(1) + tx; }
int (*p)(int) = tf;
int (*q)(long) = &tf;
}
";
    with_ast(src, |ast, sm| {
        let refs = &ast.written_refs;
        for (line, directive, via_shadow) in [(13, 12, true), (20, 19, false)] {
            for (at, entity_line) in [
                ((line, 18), 2),     // call selects tf(int)
                ((line, 26), 4),     // variable
                ((line + 1, 17), 2), // pointer conversion selects tf(int)
                ((line + 2, 19), 3), // address selects tf(long)
            ] {
                let id = entry_at(refs, sm, at);
                let row = refs.get(id);
                let entity = row.entity.expect("a resolved declaration");
                assert_eq!(line_col(sm, ast.decls.get(entity).loc()).0, entity_line);
                let found = row.found.unwrap_or(entity);
                assert_eq!(
                    ast.decls.get(found).kind() == DeclKind::UsingShadow,
                    via_shadow,
                    "raw declaration at {at:?}"
                );
                let dirs = complete_path(ast, id);
                assert_eq!(path_locations(ast, sm, dirs), [(directive, 1)], "reference at {at:?}");
                assert_eq!(refs.using_directive(id), dirs.last().copied(), "terminal at {at:?}");
                assert_eq!(
                    ast.using_target(dirs[0]),
                    ast.decls.get(found).ctx(),
                    "holder at {at:?}"
                );
            }
        }
    });
}

#[test]
fn first_path_capture_scales_with_namespace_overload_candidates() {
    // Count search work for one overload set at N and 4N. Qualifying
    // the directives keeps their own lookup out of the provenance walk.
    let cost = |n: usize, qualified: bool| {
        let mut src = String::from("template<int> struct Tag;\n");
        for i in 0..n {
            writeln!(src, "namespace N{i} {{ int pick(::Tag<{i}>*); }}").unwrap();
        }
        src.push_str("namespace Overloads {\n");
        for i in 0..n {
            writeln!(src, "using namespace ::N{i};").unwrap();
        }
        src.push_str("}\n");
        let mut want = Vec::new();
        if !qualified {
            want.push((u32::try_from(src.lines().count() + 1).unwrap(), 1));
            src.push_str("using namespace ::Overloads;\n");
        }
        want.push((u32::try_from(n + 3).unwrap(), 1));
        let spelling = if qualified { "::Overloads::pick" } else { "pick" };
        let result = format!("int (*result)(::Tag<0>*) = {spelling};");
        let row = u32::try_from(src.lines().count() + 1).unwrap();
        let col = u32::try_from(result.find("pick").unwrap() + 1).unwrap();
        writeln!(src, "{result}").unwrap();
        let before = kiln_ast::expr::search_steps();
        with_ast(&src, |ast, sm| {
            let id = entry_at(&ast.written_refs, sm, (row, col));
            assert_eq!(path_locations(ast, sm, complete_path(ast, id)), want);
        });
        let after = kiln_ast::expr::search_steps();
        before.zip(after).map(|(before, after)| after - before)
    };
    for (lookup, qualified) in [("qualified", true), ("unqualified", false)] {
        if let (Some(small), Some(large)) = (cost(64, qualified), cost(256, qualified)) {
            eprintln!(
                "{lookup} directive path search steps for 64 and 256 candidates: {small}, {large}"
            );
            assert!(small > 0, "search steps are counted in debug builds");
            assert!(
                large <= 5 * small,
                "{lookup} path capture for 4x the candidates grew from {small} to {large} search steps"
            );
        }
    }
}

#[test]
fn first_directive_path_survives_the_exhaustive_route_cap() {
    const N: usize = 23;
    let base = "namespace base { constexpr int pick(int x) { return x; } }\n";
    let mut sparse = String::from(base);
    let mut dense = String::from(base);
    let mut want = Vec::new();
    for i in 0..N {
        for src in [&mut sparse, &mut dense] {
            writeln!(src, "namespace hop{i} {{").unwrap();
        }
        want.push((u32::try_from(sparse.lines().count()).unwrap() + 1, 1));
        let first_target =
            i.checked_sub(1).map_or_else(|| "base".to_owned(), |j| format!("hop{j}"));
        for src in [&mut sparse, &mut dense] {
            writeln!(src, "using namespace ::{first_target};").unwrap();
        }
        if i > 0 {
            for j in (0..i - 1).rev() {
                writeln!(dense, "using namespace ::hop{j};").unwrap();
                sparse.push('\n');
            }
            dense.push_str("using namespace ::base;\n");
            sparse.push('\n');
        }
        for src in [&mut sparse, &mut dense] {
            src.push_str("}\n");
        }
    }
    want.push((u32::try_from(sparse.lines().count()).unwrap() + 2, 1));
    want.reverse();
    let call_at = (want[0].0 + 1, 30);
    for (src, route_state) in
        [(&mut sparse, RouteState::Complete), (&mut dense, RouteState::Incomplete)]
    {
        src.push_str("namespace test {\n");
        writeln!(src, "using namespace ::hop{};", N - 1).unwrap();
        src.push_str("constexpr int use() { return pick(42); }\n}\n");
        with_ast(src, |ast, sm| {
            let refs = &ast.written_refs;
            let call = entry_at(refs, sm, call_at);
            assert_eq!(refs.route_state(call), route_state);
            let dirs = complete_path(ast, call);
            assert_eq!(path_locations(ast, sm, dirs), want, "{route_state:?}");
            if route_state == RouteState::Complete {
                let [route] = refs.routes(call) else { panic!("expected one sparse route") };
                assert_eq!(refs.route_udirs(route), dirs);
            } else {
                assert!(refs.routes(call).is_empty(), "cap discards the exhaustive routes");
            }
        });
    }
}

#[test]
fn unverified_directive_does_not_report_a_partial_path() {
    const DEPTH: usize = 35;
    let mut src = String::from("namespace Leaf { struct T {}; }\nnamespace Holder {\n");
    for i in 0..DEPTH {
        writeln!(src, "inline namespace v{i} {{").unwrap();
    }
    src.push_str("using namespace ::Leaf;\n");
    for _ in 0..DEPTH {
        src.push_str("}\n");
    }
    let row = (u32::try_from(src.lines().count()).unwrap() + 1, 1);
    src.push_str("T object;\n}\n");
    // Lookup sees the directive propagated into Holder. The directive-decl
    // scan cannot verify a directive at this depth.
    with_ast(&src, |ast, sm| {
        let id = entry_at(&ast.written_refs, sm, row);
        let target = ast.written_refs.get(id).entity.expect("lookup finds Leaf::T");
        assert_eq!(line_col(sm, ast.decls.get(target).loc()), (1, 25));
        assert_eq!(ast.udir_path_status(id), RefUdirPath::FailClosed);
        assert!(ast.udir_path(id).is_empty());
    });
}
