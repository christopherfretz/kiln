//! The refusal reason of a row through a `using`-declaration of a scoped or
//! class-scope enumerator in a session with `NsCounterfactual::remove` or
//! `add` entries (`[namespace.udecl]`, `[enum.udecl]`, `[basic.lookup.qual]`,
//! WP-5642): it has no owner, and keeps `QualifierUnstable` where its routes
//! reach two namespaces.

use kiln_ast::written_refs::{RefRole, RouteKind};
use kiln_driver::{Io, SharedWriter, projected_respell_target, respell_admissible_projected};

use super::wp5231::{Unit, with_restored_pch};
use super::wp5642_random::{Program, with_session};
use super::*;

const ARGS_20: &[&str] = &["-std=c++20", "--target=x86_64-unknown-linux-gnu"];
const ARGS_17: &[&str] = &["-std=c++17", "--target=x86_64-unknown-linux-gnu"];
const UNSTABLE: &str = "QualifierUnstable";
const NO_MEMBER: &str = "NotNamespaceMember";

/// The entries of one session and the answers of rows. A row is written as
/// text around it, with `^` in front of its name.
type Session<'a> = (&'a str, &'a [(&'a str, &'a str)]);

fn row_at(program: Program<'_>, marked: &str) -> WrittenRefId {
    let (before, name) = marked.split_once('^').unwrap();
    let offset = program.text.find(&format!("{before}{name}"));
    let offset = offset.unwrap_or_else(|| panic!("no {marked}")) + before.len();
    let lo = program.sm.loc(program.file, u32::try_from(offset).unwrap());
    let mut rows = program.ast.written_refs.iter().filter(|(_, row)| {
        row.range.lo == lo
            && matches!(row.role, RefRole::Expr | RefRole::UsingDecl | RefRole::Type | RefRole::Nns)
    });
    let (id, _) = rows.next().unwrap_or_else(|| panic!("no row at {marked}"));
    assert!(rows.next().is_none(), "two rows at {marked}");
    id
}

fn check(name: &str, args: &[&str], source: &str, sessions: &[Session<'_>]) {
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check_with_args(compat, args, |fe| {
            let program = Program::new(fe, source);
            for (session, rows) in sessions {
                with_session(program, session, |s| {
                    for (marked, want) in *rows {
                        let got = program.show(s.projected_ref_owner(row_at(program, marked)));
                        assert_eq!(got, *want, "{name} c{compat} [{session}] {marked}");
                    }
                });
            }
        });
    }
}

const TWO: &str = "\
namespace ext { enum class E { a = 4 }; int f(); }
namespace p { using ext::E::a; }
namespace q { using ext::E::a; }
namespace u { using namespace p; using namespace q; }
int use() { return int(u::a); }
int unq() { using namespace p; using namespace q; return 1 + int(a); }
template <int N> struct X {}; X<2 * int(u::a)> x;
";
const TWO_UNSTABLE: &[(&str, &str)] =
    &[("return int(u::^a", UNSTABLE), ("1 + int(^a", UNSTABLE), ("2 * int(u::^a", UNSTABLE)];
const TWO_NO_MEMBER: &[(&str, &str)] =
    &[("return int(u::^a", NO_MEMBER), ("1 + int(^a", NO_MEMBER), ("2 * int(u::^a", NO_MEMBER)];

/// Two routes through `using`-declarations whose namespaces both move to
/// different places: `QualifierUnstable`, whatever the session removes or
/// adds. One namespace for both, or one that stays, is `NotNamespaceMember`.
#[test]
fn wp5642_two_moved_routes_keep_qualifier_unstable_for_each_entry_kind() {
    let own: &[(&str, &str)] = &[
        ("namespace p { using ext::E::^a", NO_MEMBER),
        ("namespace q { using ext::E::^a", NO_MEMBER),
    ];
    check(
        "two",
        ARGS_20,
        TWO,
        &[
            ("rename p y; rename q z; remove int f", TWO_UNSTABLE),
            ("rename p y; rename q z; remove int f", own),
            ("rename p y; rename q z; new :: mason; add N0 int f", TWO_UNSTABLE),
            ("rename p y; rename q z; remove using namespace p", TWO_UNSTABLE),
            ("rename p y; rename q z; remove using namespace q", TWO_UNSTABLE),
            ("rename p y; rename q z; remove using ext::E::a", TWO_UNSTABLE),
            (
                "rename p y; rename q z; remove using ext::E::a; remove using ext::E::a@1",
                TWO_UNSTABLE,
            ),
            ("rename p y; rename q z; remove enum class E", TWO_UNSTABLE),
            ("rename p y; rename q z; new :: mason; add N0 using ext::E::a", TWO_UNSTABLE),
            (
                "rename p y; rename q z; new :: mason; remove using ext::E::a; \
                 add N0 using ext::E::a",
                TWO_UNSTABLE,
            ),
            // A re-home of both, and a re-home against a rename.
            ("new :: mason; rehome p N0; rehome q N0; remove int f", TWO_UNSTABLE),
            ("new :: mason; rehome p N0; rename q z; remove int f", TWO_UNSTABLE),
            ("new :: mason; rename p y; rehome q N0; remove int f", TWO_UNSTABLE),
            // One place for both, one namespace that stays, or two.
            ("rename p m; rename q m; remove int f", TWO_NO_MEMBER),
            ("rename p y; remove int f", TWO_NO_MEMBER),
            ("rename q z; remove int f", TWO_NO_MEMBER),
            ("new :: mason; rehome p N0; remove int f", TWO_NO_MEMBER),
            ("rename u w; remove int f", TWO_NO_MEMBER),
            ("remove int f", TWO_NO_MEMBER),
            // Without entries the rows answer as before.
            ("rename p y; rename q z", TWO_UNSTABLE),
            ("rename p m; rename q m", &[("return int(u::^a", "Ok(p)")]),
            ("", TWO_UNSTABLE),
        ],
    );
}

/// The same for an enclosing namespace that moves, inline namespaces, `using
/// enum`, class-scope enumerators, chains, own rows, and C++17.
#[test]
fn wp5642_two_moved_routes_in_nested_inline_chained_and_using_enum_forms() {
    check(
        "enclosing",
        ARGS_20,
        "\
namespace ext { enum class E { a = 4 }; int f(); }
namespace o {
namespace p { using ext::E::a; }
namespace q { using ext::E::a; }
using namespace p; using namespace q;
}
namespace l { using ext::E::a; namespace r { using ext::E::a; } using namespace r;
int g() { return int(a); } }
int use() { return int(o::a) + int(l::a); }
",
        &[
            ("rename o w; remove int f", &[("int(o::^a", UNSTABLE), ("int(l::^a", NO_MEMBER)]),
            ("new :: mason; rehome o N0; remove int f", &[("int(o::^a", UNSTABLE)]),
            ("rename l w; remove int f", &[("int(^a", UNSTABLE), ("int(l::^a", NO_MEMBER)]),
        ],
    );
    check(
        "inline",
        ARGS_20,
        "\
namespace ext { enum class E { a = 4 }; int f(); }
namespace o { inline namespace v1 { using ext::E::a; } inline namespace v2 { using ext::E::a; } }
int use() { return int(o::a); }
",
        &[
            ("rename o w; remove int f", &[("int(o::^a", UNSTABLE)]),
            ("new :: mason; rehome o N0; remove int f", &[("int(o::^a", UNSTABLE)]),
            ("remove int f", &[("int(o::^a", NO_MEMBER)]),
        ],
    );
    let enums: &[(&str, &str)] = &[("int(u::^a", UNSTABLE), ("int(u::^c", UNSTABLE)];
    check(
        "using enum and class scope",
        ARGS_20,
        "\
namespace ext { enum class E { a = 4 }; struct S { enum U { c = 5 }; }; int f(); }
namespace p { using enum ext::E; using ext::S::c; }
namespace q { using enum ext::E; using enum ext::S::U; }
namespace u { using namespace p; using namespace q; }
int use() { return int(u::a) + int(u::c); }
",
        &[
            ("rename p y; rename q z; remove using enum ext::E", enums),
            ("rename p y; rename q z; remove struct S", enums),
            ("rename p y; rename q z; new :: mason; add N0 using enum ext::S::U", enums),
        ],
    );
    let chain: &[(&str, &str)] = &[
        ("int(u::^a", UNSTABLE),
        ("using u::^a", UNSTABLE),
        ("int(w::^a", NO_MEMBER),
        ("namespace r { using p::^a", NO_MEMBER),
    ];
    check(
        "chain and own row",
        ARGS_20,
        "\
namespace ext { enum class E { a = 4 }; int f(); }
namespace p { using ext::E::a; }
namespace r { using p::a; }
namespace s { using p::a; }
namespace u { using namespace r; using namespace s; }
namespace w { using u::a; }
int use() { return int(u::a) + int(w::a); }
",
        &[
            ("rename r y; rename s z; remove int f", chain),
            ("rename r y; rename s z; remove using ext::E::a", chain),
            ("rename r y; rename s z; rename w v; remove int f", chain),
            ("rename p y; remove int f", &[("int(u::^a", NO_MEMBER), ("using u::^a", NO_MEMBER)]),
        ],
    );
    check(
        "c++17",
        ARGS_17,
        "\
namespace ext { enum class E { a = 4 }; int f(); }
namespace p { using ext::E::a; }
namespace q { using ext::E::a; }
namespace u { using namespace p; using namespace q; }
int use() { return int(u::a); }
",
        &[("rename p y; rename q z; remove int f", &[("int(u::^a", UNSTABLE)])],
    );
}

/// A qualified call of an enumerator with a dependent argument. Its row names
/// the enumerator and has routes: the found set of a dependent call
/// (`closed_qualified_call`) holds functions and function templates only.
#[test]
fn wp5642_qualified_call_with_a_dependent_argument_keeps_qualifier_unstable() {
    let source = "\
namespace ext { enum class E { a = 4 }; int f(); }
namespace p { using ext::E::a; }
namespace q { using ext::E::a; }
namespace u { using namespace p; using namespace q; }
template <class T> int g(T t) { return u::a(t); }
template <class T> int h(T t) { return p::a(t); }
";
    for compat in ["19", "22"] {
        Sources::new("", source).check_with_args(compat, ARGS_20, |fe| {
            let refs = &fe.ast.written_refs;
            for marked in ["return u::^a", "return p::^a"] {
                let row = row_at(Program::new(fe, source), marked);
                assert!(refs.found_at_definition(row).is_none(), "c{compat} {marked}");
                assert!(!refs.routes(row).is_empty(), "c{compat} {marked}");
            }
        });
    }
    check(
        "dependent call",
        ARGS_20,
        source,
        &[
            (
                "rename p y; rename q z; remove int f",
                &[("return u::^a", UNSTABLE), ("return p::^a", NO_MEMBER)],
            ),
            ("rename p y; rename q z; remove using ext::E::a", &[("return u::^a", UNSTABLE)]),
            ("rename p y; rename q z; new :: mason; add N0 int f", &[("return u::^a", UNSTABLE)]),
            ("rename p m; rename q m; remove int f", &[("return u::^a", NO_MEMBER)]),
            ("rename p y; remove int f", &[("return u::^a", NO_MEMBER)]),
        ],
    );
}

/// An own `using p::a;` row that names a type and an enumerator has no common
/// namespace when `p` moves. The type half reads the entries of the type: when
/// the type is removed, the enumerator is all that is left.
#[test]
fn wp5642_own_row_naming_a_type_and_an_enumerator_keeps_qualifier_unstable() {
    let unstable: &[(&str, &str)] =
        &[("namespace q { using p::^a", UNSTABLE), ("int(p::^a", NO_MEMBER)];
    let no_member: &[(&str, &str)] = &[("namespace q { using p::^a", NO_MEMBER)];
    check(
        "type of the namespace",
        ARGS_20,
        "\
namespace ext { enum class E { a = 4 }; int f(); }
namespace p { struct a {}; using ext::E::a; }
namespace q { using p::a; }
int use() { return int(p::a) + int(q::a); }
",
        &[
            ("rename p y; remove int f", unstable),
            ("rename p y; rename q z; remove int f", unstable),
            ("rename p y; new :: mason; remove struct a; add N0 struct a", unstable),
            ("rename p y; new :: mason; add N0 struct a", unstable),
            ("rename p y; remove struct a", no_member),
            ("remove int f", no_member),
            ("rename q y; remove int f", no_member),
        ],
    );
    let both: &[(&str, &str)] = &[("using p::^a", UNSTABLE), ("using p2::^a", UNSTABLE)];
    check(
        "type through a using-declaration",
        ARGS_20,
        "\
namespace ext { enum class E { a = 4 }; int f(); }
namespace t { struct a {}; }
namespace p { using ext::E::a; using t::a; }
namespace p2 { using t::a; using ext::E::a; }
namespace q { using p::a; using p2::a; }
",
        &[
            ("rename p y; rename p2 y2; remove int f", both),
            ("rename p y; rename p2 y2; new :: mason; remove struct a; add N0 struct a", both),
            (
                "rename p y; rename p2 y2; remove struct a",
                &[("using p::^a", NO_MEMBER), ("using p2::^a", NO_MEMBER)],
            ),
        ],
    );
}

/// An edited view that has an inline-namespace collision refuses every row
/// with `QualifierUnstable`, one route or not, moved or not, at translation
/// unit scope too. One that cannot be built for another reason gives a row
/// through such a `using`-declaration `NotNamespaceMember`.
#[test]
fn wp5642_inline_namespace_collision_refuses_every_row_alike() {
    let every = |answer| [("int(o::^a", answer), ("int(::^a", answer), ("ext::^f()", answer)];
    let gated = [("int(o::^a", NO_MEMBER), ("int(::^a", NO_MEMBER), ("ext::^f()", "NoEvidence")];
    check(
        "collision",
        ARGS_20,
        "\
namespace ext { enum class E { a = 4 }; int f(); int g(); }
namespace o { namespace n { int z(); } inline namespace v1 { using ext::E::a; } }
using ext::E::a;
int use() { return int(o::a) + int(::a) + ext::f(); }
",
        &[
            ("new v1 n; remove int g", &every(UNSTABLE)),
            ("new v1 n; remove using ext::E::a", &every(UNSTABLE)),
            ("new v1 n; add N0 int g", &every(UNSTABLE)),
            ("new v1 n", &every(UNSTABLE)),
            ("new :: ext; remove int g", &gated),
            ("new :: ext", &every("NoEvidence")),
        ],
    );
}

/// A translation unit does not move, so its route ends the comparison.
#[test]
fn wp5642_translation_unit_scope_using_declaration_is_no_member() {
    let rows: &[(&str, &str)] =
        &[("1 + int(^a", NO_MEMBER), ("2 + int(^a", NO_MEMBER), ("int(::^a", NO_MEMBER)];
    check(
        "translation unit",
        ARGS_20,
        "\
namespace ext { enum class E { a = 4 }; int f(); }
using ext::E::a;
namespace p { using ext::E::a; }
namespace q { using ext::E::a; }
int one() { using namespace p; return 1 + int(a); }
int two() { using namespace p; using namespace q; return 2 + int(a); }
int global() { return int(::a); }
",
        &[
            ("rename p y; remove int f", rows),
            ("rename p y; rename q z; remove int f", rows),
            ("rename p y; rename q z; remove using ext::E::a", rows),
            ("rename p y; rename q z; new :: mason; add N0 using ext::E::a", rows),
            (
                "rename p y; rename q z",
                &[("1 + int(^a", UNSTABLE), ("2 + int(^a", UNSTABLE), ("int(::^a", "Ok(::)")],
            ),
        ],
    );
}

/// A stated limit: the routes are compared in recorded order up to the first
/// `using`-declaration whose namespace stays. With three routes of which one
/// stays, the refusal depends on that order.
#[test]
fn wp5642_route_order_decides_between_two_moved_and_one_unmoved_route() {
    let source = "\
namespace ext { enum class E { a = 4 }; int f(); }
namespace p { using ext::E::a; }
namespace q { using ext::E::a; }
namespace r { using ext::E::a; }
namespace u { using namespace p; using namespace q; using namespace r; }
int use() { return int(u::a); }
";
    for compat in ["19", "22"] {
        Sources::new("", source).check_with_args(compat, ARGS_20, |fe| {
            let ast = fe.ast;
            let row = row_at(Program::new(fe, source), "int(u::^a");
            let homes: Vec<&str> = ast
                .written_refs
                .routes(row)
                .iter()
                .map(|route| {
                    assert!(matches!(route.kind, RouteKind::Qualified { .. }));
                    let using = ast.shadow_using(route.found).unwrap();
                    let ns = ast.decls.get(ast.decls.get(using).ctx().unwrap()).name();
                    ast.symbols().as_str(ns.as_ident().unwrap())
                })
                .collect();
            assert_eq!(homes, ["r", "p", "q"], "c{compat} recorded order");
        });
    }
    check(
        "three routes",
        ARGS_20,
        source,
        &[
            // `q` stays and is recorded last.
            ("rename p y; rename r z; remove int f", &[("int(u::^a", UNSTABLE)]),
            // `p` stays and is recorded between the two; `r` stays and is first.
            ("rename q y; rename r z; remove int f", &[("int(u::^a", NO_MEMBER)]),
            ("rename p y; rename q z; remove int f", &[("int(u::^a", NO_MEMBER)]),
            ("rename p x; rename q y; rename r z; remove int f", &[("int(u::^a", UNSTABLE)]),
        ],
    );
}

/// The listed exception (WP-5578): an unscoped enumerator of a namespace is a
/// namespace member, and a row through its `using`-declarations refuses with
/// the enumerator's own reason once the session removes it.
#[test]
fn wp5642_removed_unscoped_namespace_enumerator_is_no_member() {
    check(
        "unscoped",
        ARGS_20,
        "\
namespace ext { enum V { e = 8 }; int f(); }
namespace p { using ext::e; }
namespace q { using ext::e; }
namespace u { using namespace p; using namespace q; }
int use() { return u::e + p::e; }
",
        &[
            (
                "rename p y; rename q z; remove enum V; remove !e = 8",
                &[("u::^e", NO_MEMBER), ("p::^e", NO_MEMBER)],
            ),
            ("rename p y; rename q z; remove int f", &[("u::^e", UNSTABLE), ("p::^e", "Ok(p)")]),
        ],
    );
}

const ONE: &str = "\
namespace ext { enum class E { a = 4 }; struct S { enum U { c = 5 }; }; int f(); int g(); }
namespace p { using ext::E::a; using ext::S::c; }
namespace p { using ext::E::a; }
namespace q { using enum ext::E; }
namespace r { using p::a; }
namespace o { inline namespace v { using ext::E::a; } }
using ext::S::c;
int use() { return int(p::a) + int(p::c) + int(q::a) + int(r::a) + int(o::a) + int(::c); }
template <class T> int h(T t) { return p::a(t); }
int member() { return ext::f(); }
";

const MERGED: &str = "\
namespace ext { enum class E { a = 4 }; int f(); }
namespace o { namespace q { int in_oq(); } }
namespace p { int only_p(); }
namespace q { using ext::E::a; }
namespace r { using ext::E::a; }
namespace u { using namespace q; using namespace r; }
namespace v { using namespace r; using namespace q; }
int use() { return int(u::a); }
int uv() { return int(v::a); }
";

/// `o::q` (the first namespace `q`) is re-homed to `::q` and `p` is renamed to
/// it. The three merge at that path and `o::q`, declared first, represents
/// them: `::q` keeps its path and still is a place that differs from `z`.
#[test]
fn wp5642_a_namespace_merged_under_another_one_is_a_place() {
    let both = |answer| [("int(u::^a", answer), ("int(v::^a", answer)];
    check(
        "merged",
        ARGS_20,
        MERGED,
        &[
            ("rehome q ::; rename p q; rename r z; remove int f", &both(UNSTABLE)),
            ("rehome q ::; rename p q; rename r z", &both(UNSTABLE)),
            // `r` stays in place.
            ("rehome q ::; rename p q; remove int f", &both(NO_MEMBER)),
        ],
    );
}

/// No owner leaves a row through such a `using`-declaration in a session with
/// entries: each row here has one in the session without them.
#[test]
fn wp5642_no_owner_leaves_a_gated_row() {
    let moved = "rename p y; rename q z; rename o w";
    let owners = [
        ("int(p::^a", "Ok(p)"),
        ("int(p::^c", "Ok(p)"),
        ("int(q::^a", "Ok(q)"),
        ("int(r::^a", "Ok(r)"),
        ("int(o::^a", "Ok(v)"),
        ("int(::^c", "Ok(::)"),
        ("return p::^a", "Ok(p)"),
        ("namespace r { using p::^a", "Ok(p)"),
    ];
    let refused = owners.map(|(row, _)| (row, NO_MEMBER));
    let entries = [
        "remove int f",
        "remove using ext::E::a",
        "remove using enum ext::E",
        "remove using p::a",
        "remove enum class E",
        "remove struct S",
        "new :: mason; add N0 int g",
        "new :: mason; add N0 using ext::E::a",
        "new :: mason; remove using ext::E::a; add N0 using ext::E::a",
    ];
    let edits = [moved, "rehome p q; rename q z; rename o w", "rename p m; rename q m; rename o m"];
    let mut sessions: Vec<(String, &[(&str, &str)])> = vec![(moved.to_owned(), &owners)];
    for edit in edits {
        sessions.extend(entries.map(|e| (format!("{edit}; {e}"), &refused[..])));
    }
    sessions.extend(entries.map(|e| (e.to_owned(), &refused[..])));
    let sessions: Vec<Session<'_>> = sessions.iter().map(|(s, rows)| (&s[..], *rows)).collect();
    check("one route", ARGS_20, ONE, &sessions);
}

/// No refusal but the two leaves such a row: a session whose edited view
/// cannot be built answers `NoEvidence` for every other row.
#[test]
fn wp5642_no_other_refusal_leaves_a_gated_row() {
    let rows: &[(&str, &str)] = &[
        ("int(p::^a", NO_MEMBER),
        ("int(p::^c", NO_MEMBER),
        ("int(q::^a", NO_MEMBER),
        ("int(r::^a", NO_MEMBER),
        ("int(::^c", NO_MEMBER),
        ("return p::^a", NO_MEMBER),
        ("namespace r { using p::^a", NO_MEMBER),
        ("return ext::^f", "NoEvidence"),
    ];
    check(
        "no view",
        ARGS_20,
        ONE,
        // A nested namespace cannot be renamed, and `ext` exists already.
        &[("rename v w; rename p y; remove int g", rows), ("new :: ext; remove int g", rows)],
    );
}

/// The callers of `projected_ref_owner` give its reason on.
#[test]
fn wp5642_respelling_queries_give_the_same_refusal() {
    for compat in ["19", "22"] {
        Sources::new("", TWO).check_with_args(compat, ARGS_20, |fe| {
            let program = Program::new(fe, TWO);
            let row = row_at(program, "return int(u::^a");
            for (session, want) in [
                ("rename p y; rename q z; remove int f", RequalReason::QualifierUnstable),
                ("rename p m; rename q m; remove int f", RequalReason::NotNamespaceMember),
            ] {
                with_session(program, session, |s| {
                    assert_eq!(projected_respell_target(s, row, 0), Err(want), "c{compat}");
                    let respelled = respell_admissible_projected(s, row, 0, false);
                    assert_eq!(respelled.unwrap_err(), want, "c{compat} [{session}]");
                });
            }
        });
    }
}

const ENUMS: &str = "\
namespace ext { enum class E { a = 4 }; struct S { enum U { c = 5 }; }; }
";
const HOLDERS: &str = "\
namespace ext { int f(); }
namespace p { using ext::E::a; using enum ext::S::U; }
namespace q { using ext::E::a; using ext::S::c; }
namespace u { using namespace p; using namespace q; }
namespace t { struct a {}; using ext::E::a; }
namespace o { namespace n { int z(); } inline namespace v { using ext::E::a; } }
";
const CONSUMER: &str = "\
namespace w { using t::a; }
int use() { return int(u::a) + int(u::c) + int(p::a) + int(o::a) + ext::f(); }
template <class T> int g(T t) { return u::a(t); }
";
const MOVES: [&str; 6] = [
    "rename p y; rename q z; remove &ext::f",
    "rename p y; rename q z; rename t x; remove &p::a",
    "rename p m; rename q m; new :: mason; add N0 &ext::f",
    "rename p y; rename q z",
    "new :: mason; rehome p N0; rehome q N0; remove &ext::f",
    "new :: mason; rehome p N0; rehome q N0; rehome t N0; remove &ext::f; add N0 &ext::f",
];
const COLLISION: &str = "new v n; remove &q::a";

/// The answers, in sessions, of the rows of `CONSUMER` in a unit whose main
/// file is `main`: six through such `using`-declarations, and `ext::f`.
fn consumer_answers(unit: Unit<'_>, main: &str, sessions: &[&str]) -> Vec<String> {
    let Unit { ast, sm, pp, main_file: file } = unit;
    let program = Program { ast, sm, pp, file, text: main };
    let mut out = Vec::new();
    for session in sessions {
        with_session(program, session, |s| {
            for marked in [
                "int(u::^a",
                "int(u::^c",
                "int(p::^a",
                "int(o::^a",
                "return u::^a",
                "using t::^a",
                "ext::^f()",
            ] {
                let answer = program.show(s.projected_ref_owner(row_at(program, marked)));
                out.push(format!("[{session}] {marked}: {answer}"));
            }
        });
    }
    out
}

/// Runs `check` on `main` after a module interface `m` that exports `exported`.
fn with_module(compat: &str, exported: &str, main: &str, check: impl FnOnce(Unit<'_>) + Send) {
    let sources = Sources::new("", main);
    let (source, image) = (sources.0.join("m.cppm"), sources.0.join("m.pcm"));
    std::fs::write(&source, format!("export module m;\nexport {{\n{exported}}}\n")).unwrap();
    let mut args: Vec<String> = ARGS_20.iter().map(|&arg| arg.to_owned()).collect();
    args.push(format!("-fclang-compat={compat}"));
    args.extend(["-fkiln-bmi-image", "--precompile", "-x", "c++-module"].map(str::to_owned));
    args.extend([source.to_str().unwrap(), "-o", image.to_str().unwrap()].map(str::to_owned));
    let io = Io {
        stdout: Box::new(std::io::sink()),
        stderr: SharedWriter::new(std::io::sink()),
        stdin: Box::new(std::io::empty()),
    };
    assert_eq!(kiln_driver::run_as("kiln++", &args, io), 0, "c{compat} module interface");
    let module = format!("-fmodule-file=m={}", image.display());
    let args = [ARGS_20[0], ARGS_20[1], "-fkiln-bmi-image", &module];
    sources.check_with_args(compat, &args, |fe| check(Unit::from_front_end(fe)));
}

/// The textual unit's answers to `sessions`.
fn textual_answers(compat: &str, sessions: &[&str]) -> Vec<String> {
    let textual = format!("#include \"lookup.h\"\n{CONSUMER}");
    let mut answers = Vec::new();
    Sources::new(&format!("{ENUMS}{HOLDERS}"), &textual).check_with_args(compat, ARGS_20, |fe| {
        answers = consumer_answers(Unit::from_front_end(fe), &textual, sessions);
    });
    answers
}

/// A unit restored from a precompiled header that writes the namespaces
/// answers as the textual unit does. The harness records the consumer's
/// namespace layout itself: the front-end entry refuses `-include-pch`.
#[test]
fn wp5642_restored_precompiled_header_answers_as_the_textual_unit() {
    let header = format!("{ENUMS}{HOLDERS}");
    let sessions = [&MOVES[..], &[COLLISION]].concat();
    for compat in ["19", "22"] {
        let want = textual_answers(compat, &sessions);
        let of = |answer: &str| want.iter().filter(|line| line.ends_with(answer)).count();
        assert_eq!([of(UNSTABLE), of(NO_MEMBER), of("Ok(p)")], [26, 18, 1], "c{compat} {want:#?}");
        let dir = Sources::new("", "");
        with_restored_pch(&dir.0, &header, CONSUMER, compat, |unit| {
            assert_eq!(consumer_answers(unit, CONSUMER, &sessions), want, "c{compat}");
        });
    }
}

/// In a unit that imports a module, an edited view with a new or re-homed
/// namespace or a `remove` / `add` entry refuses for want of the macro history
/// (spec/ast.md section 4.3.1), also for declarations the unit writes itself.
/// So does one that renames an imported namespace. In a session with entries,
/// a row through the `using`-declarations is `NotNamespaceMember` then, but
/// `using t::a;` keeps the refusal of the type, whose route is recorded first.
/// The collision is found before that, and a rename of the unit's own
/// namespaces is answered: both answer as in the textual unit.
#[test]
fn wp5642_importing_units_refuse_and_give_no_owner() {
    let all = format!("{ENUMS}{HOLDERS}");
    for compat in ["19", "22"] {
        for (exported, own) in [(ENUMS, HOLDERS), (&all[..], "")] {
            let importer = format!("import m;\n{own}{CONSUMER}");
            for session in MOVES.into_iter().chain([COLLISION]) {
                let mut want = textual_answers(compat, &[session]);
                let entries = session.contains('&');
                if session != COLLISION && (entries || own.is_empty()) {
                    for (k, line) in want.iter_mut().enumerate() {
                        let refusal = if entries && k < 5 { NO_MEMBER } else { "NoEvidence" };
                        *line = format!("{}: {refusal}", line.rsplit_once(": ").unwrap().0);
                    }
                }
                with_module(compat, exported, &importer, |unit| {
                    let got = consumer_answers(unit, &importer, &[session]);
                    assert_eq!(got, want, "c{compat}, own text {own:?}");
                });
            }
        }
    }
}

/// The enumerator's own refusal beside the refusal of a qualifier whose
/// object has an open class (spec/ast.md §18.16.9, WP-5770): neither turns the
/// other into an owner.
#[test]
fn wp5642_enumerator_beside_the_qualifier_of_an_open_class() {
    let rows: &[(&str, &str)] = &[
        ("return l.^legacy", "DependentMemberQualifier"),
        ("return l.legacy::^B", "DependentMemberQualifier"),
        ("(int)^legacy", "Ok(::)"),
        ("(int)legacy::^b", NO_MEMBER),
        ("(int)y.^legacy", "Ok(::)"),
    ];
    check(
        "open class",
        ARGS_20,
        "\
namespace ext { struct S { enum { b = 4 }; }; int f(); }
namespace legacy { struct B { enum { b }; }; using ext::S::b; }
struct Y : legacy::B {} y;
template <class T> int f(T) {
  struct L : T, legacy::B {} l;
  return l.legacy::B::b + (int)legacy::b + (int)y.legacy::B::b;
}
struct H {};
int main() { return f(H{}); }
",
        &[
            ("rename legacy acme; remove int f", rows),
            ("rename legacy acme; new :: mason; add N0 using ext::S::b", rows),
        ],
    );
}
