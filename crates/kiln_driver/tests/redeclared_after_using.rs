//! A using-declaration names the entity: what a redeclaration adds after it
//! (a default argument, an array bound) is seen through it
//! ([namespace.udecl]/9 note 4, [over.match.viable]/2.3;
//! spec/sema-overload.md §7, WP-5941). The value of each call is checked by
//! the program's own `static_assert`s; here, that the written-reference
//! rows still name what lookup found, and that a precompiled header and a
//! module image answer as the source does.

#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::DeclId;
use kiln_ast::written_refs::{RefRole, RouteKind, WrittenRefId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use scratch::scratch;

/// `n` in namespace `v`, inline in `q`, is found directly and through the
/// using-declaration; `f` through using-declarations only.
const NAMES: &str = "
namespace p {
struct T {};
constexpr int f(int, int b) { return b; }
constexpr int f(long) { return 2; }
constexpr int g(T, int b) { return b; }
template<class... A> constexpr int g(T, A...) { return 2; }
extern const int x[];
}
namespace q {
using p::f;
using p::x;
inline namespace v {
constexpr int n(int, int b) { return b; }
constexpr int n(long) { return 2; }
}
using v::n;
}
namespace r { using q::f; }
using p::g;
namespace p {
constexpr int f(int, int = 5);
constexpr int g(T, int = 5);
extern const int x[3];
}
namespace q { inline namespace v { constexpr int n(int, int = 5); } }
";

const USES: &str = "
static_assert(q::f(0) == 5);
static_assert(r::f(0) == 5);
static_assert(q::n(0) == 5);
static_assert(g(p::T{}) == 5);
static_assert(p::f(0) == 5);
namespace q { static_assert(f(0) == 5); static_assert(n(0) == 5); }
static_assert(sizeof(q::x) == 3 * sizeof(int));
";

/// Member functions found through using-declarations, from templates that
/// precede the redeclarations: a call that does not depend on the template's
/// parameters keeps what the definition saw ([temp.nondep]/1), a dependent
/// one sees what the instantiation does, also where the using-declaration
/// is dependent and its class was instantiated before.
const MEMBERS: &str = "
struct B {
constexpr int m(int, int) const;
constexpr int m(long) const;
};
struct D : B { using B::m; };
template <class T> constexpr int object(T) { return D().m(0); }
template <class T> constexpr int argument(T t) { return D().m(t); }
template <class T> struct X : D {
constexpr int self() const { return this->m(0); }
constexpr int bare() const { return m(0); }
constexpr int given(T t) const { return m(t); }
};
template <class T> struct U : T {
using T::m;
constexpr int own() const { return this->m(0); }
};
constexpr U<B> before;
constexpr int B::m(int, int b = 5) const { return b; }
constexpr int B::m(long) const { return 2; }
";

const MEMBER_USES: &str = "
static_assert(object(0) == 2);
static_assert(argument(0) == 5);
static_assert(X<int>().self() == 2);
static_assert(X<int>().bare() == 2);
static_assert(X<int>().given(0) == 5);
static_assert(before.own() == 5);
static_assert(before.m(0) == 5);
static_assert(D().m(0) == 5);
";

fn front_end<T: Send>(
    path: &Path,
    compat: u8,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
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
    report.value.expect("no translation unit")
}

/// The expression or member row of the first `name` in `phrase`.
fn row(fe: &FrontEnd<'_, '_>, src: &str, phrase: &str, name: &str) -> WrittenRefId {
    let at = src.find(phrase).unwrap() + phrase.find(name).unwrap();
    let want = Some((fe.main_file.unwrap(), u32::try_from(at).unwrap()));
    let mut rows = fe.ast.written_refs.iter().filter(|(_, r)| {
        matches!(r.role, RefRole::Expr | RefRole::Member)
            && fe.sm.offset_of(fe.sm.spelling_loc(r.range.lo)) == want
    });
    let id = rows.next().unwrap_or_else(|| panic!("no row at {phrase:?}")).0;
    assert!(rows.next().is_none(), "{phrase:?}");
    id
}

/// `d` as `line N`, or `using at line N of line M` for a using-shadow whose
/// target is the declaration at line M.
fn describe(fe: &FrontEnd<'_, '_>, d: DeclId) -> String {
    let line = |d: DeclId| fe.sm.line_col(fe.ast.decls.get(d).loc()).unwrap().line;
    let target = fe.ast.strip_shadow(d);
    if target == d {
        format!("line {}", line(d))
    } else {
        format!("using at line {} of line {}", line(d), line(target))
    }
}

/// What each row must say, read off the program (`NAMES`' first line is
/// empty, so `namespace p` is line 2), not off kiln's output:
/// - a using-shadow names the declaration there was at its using-declaration:
///   4 for `f`, 6 for `g`, 8 for `x`, 14 for `n`. `using q::f;` in `r` brings
///   in what `q::f` names, also 4 ([namespace.udecl]/1);
/// - the entity of a name found through one is that declaration, as in
///   clang's `DeclRefExpr`, though the use reads the redeclaration (`USES`
///   checks that);
/// - `p::f(0)`: `p` declares `f` itself, so one direct route;
/// - `q::f`, `r::f`, `q::x`: the qualifying namespace holds the name only
///   through its using-declaration (11, 19, 12), so one route;
/// - `q::n`: `q` holds the using-declaration (17), and its inline namespace
///   `v` the function ([namespace.qual]/2 searches both), so two routes;
/// - `f(0)`, `n(0)` in `q`: the same scopes by ordinary lookup, and nothing by
///   argument-dependent lookup for an `int`;
/// - `g(p::T{})`: ordinary lookup finds the global using-declaration (20),
///   argument-dependent lookup the function in `p`, `T`'s namespace;
/// - with two routes `found` is one of the two, both true: the using-shadow
///   for `n`, whose entry in `q` is newer than that of `v::n` (a
///   redeclaration keeps its entry's place), and for `g`, whose ordinary
///   lookup comes first. clang names the redeclaration, line 26, for `n`.
const EXPECTED_ROWS: &[(&str, &str, &str, &str, &[&str])] = &[
    (
        "q::f(0)",
        "f",
        "line 4",
        "using at line 11 of line 4",
        &["qualified using at line 11 of line 4"],
    ),
    (
        "r::f(0)",
        "f",
        "line 4",
        "using at line 19 of line 4",
        &["qualified using at line 19 of line 4"],
    ),
    (
        "q::n(0)",
        "n",
        "line 14",
        "using at line 17 of line 14",
        &["qualified line 26", "qualified using at line 17 of line 14"],
    ),
    (
        "g(p::T{})",
        "g",
        "line 6",
        "using at line 20 of line 6",
        &["adl line 23", "ordinary using at line 20 of line 6"],
    ),
    ("p::f(0)", "f", "line 22", "-", &["qualified line 22"]),
    (
        "{ static_assert(f(0)",
        "f(0)",
        "line 4",
        "using at line 11 of line 4",
        &["ordinary using at line 11 of line 4"],
    ),
    (
        "static_assert(n(0)",
        "n(0)",
        "line 14",
        "using at line 17 of line 14",
        &["ordinary line 26", "ordinary using at line 17 of line 14"],
    ),
    (
        "sizeof(q::x)",
        "x",
        "line 8",
        "using at line 12 of line 8",
        &["qualified using at line 12 of line 8"],
    ),
];

/// The routes of `id` that lead to `e`, in their order. The set holds the
/// routes to the other overloads too.
fn routes_to(fe: &FrontEnd<'_, '_>, id: WrittenRefId, e: DeclId) -> Vec<String> {
    let ast = fe.ast;
    ast.written_refs
        .routes(id)
        .iter()
        .filter(|r| ast.first(ast.strip_shadow(r.found)) == ast.first(e))
        .map(|route| {
            let by = match route.kind {
                RouteKind::Ordinary { .. } => "ordinary",
                RouteKind::AdlNamespace { .. } | RouteKind::AdlFriend { .. } => "adl",
                _ => "qualified",
            };
            format!("{by} {}", describe(fe, route.found))
        })
        .collect()
}

#[test]
fn rows_name_what_lookup_found() {
    let dir = scratch("redeclared-after-using-rows");
    let src = format!("{NAMES}{USES}");
    let path = dir.join("rows.cpp");
    std::fs::write(&path, &src).unwrap();
    for compat in [22, 19] {
        front_end(&path, compat, |fe| {
            let ast = fe.ast;
            for &(phrase, name, entity, found, want) in EXPECTED_ROWS {
                let id = row(fe, &src, phrase, name);
                let r = ast.written_refs.get(id);
                let e = r.entity.unwrap();
                let got_found = r.found.map_or_else(|| "-".to_owned(), |d| describe(fe, d));
                let mut routes = routes_to(fe, id, e);
                routes.sort();
                assert_eq!(
                    (describe(fe, e).as_str(), got_found.as_str(), routes),
                    (entity, found, want.iter().map(|&s| s.to_owned()).collect()),
                    "{phrase} at level {compat}"
                );
            }
        });
    }
}

/// The lines of a written-reference dump for the name `name` in a
/// specialization `spec`: the entity each names.
fn dumped_entities(dump: &str, name: &str, spec: &str) -> Vec<String> {
    dump.lines()
        .filter(|l| l.contains(&format!("'{name}' -> ")) && l.contains(&format!(" spec={spec}@")))
        .map(|l| l.split(" -> ").nth(1).unwrap().split(' ').next().unwrap().to_owned())
        .collect()
}

/// The row a specialization adds names the declaration the using-declaration
/// named (line 4), as clang's, also for a dependent call, which uses the
/// default argument of the redeclaration (line 19; `MEMBER_USES` checks
/// that). Read off the program, `MEMBERS`' first line being empty.
#[test]
fn a_template_s_call_names_the_declaration_it_saw() {
    let dir = scratch("redeclared-after-using-members");
    std::fs::write(dir.join("m.cpp"), format!("{MEMBERS}{MEMBER_USES}")).unwrap();
    std::fs::write(dir.join("m.h"), MEMBERS).unwrap();
    std::fs::write(dir.join("u.cpp"), MEMBER_USES).unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let common = ["-std=c++20", compat, "-fkiln-written-ref-keys"];
        let pch = [&common[..], &["-x", "c++-header", "m.h", "-o", "m.pch"]].concat();
        let (code, err) = kiln(&dir, &pch);
        assert_eq!(code, 0, "{err}");
        for input in [&["m.cpp"][..], &["-include-pch", "m.pch", "u.cpp"]] {
            let args = [&common[..], &["-fsyntax-only", "-fkiln-dump-written-refs"], input];
            let (code, dump, err) = kiln_out(&dir, &args.concat());
            assert_eq!(code, 0, "{err}");
            for (spec, line) in [
                ("object<int>", None),
                ("argument<int>", Some("4:15")),
                ("X<int>::self", Some("4:15")),
                ("X<int>::bare", Some("4:15")),
                ("X<int>::given", Some("4:15")),
                ("U<B>::own", Some("4:15")),
            ] {
                let got = dumped_entities(&dump, "m", spec);
                let ok = match line {
                    // The definition's own row says it.
                    None => got.is_empty(),
                    Some(at) => got.len() == 1 && got[0].ends_with(at),
                };
                assert!(ok, "{spec} at {compat}, {input:?}: {got:?}\n{dump}");
            }
            let own =
                dump.lines().find(|l| l.contains(" 'm' -> ") && l.contains(" in=object@")).unwrap();
            assert!(own.contains("4:15 "), "{own}");
        }
    }
}

/// `target` of a using-shadow gives way to no friend declaration (which can
/// add no default argument), and a static data member's explicit
/// specialization, unlike a member function's, is a declaration to read.
/// The rows name what the using-declarations named. Of an `extern "C"`
/// function in two namespaces that is the declaration whose default
/// argument the call uses.
#[test]
fn a_row_names_the_declaration_its_shadow_named() {
    let src = "
namespace p { constexpr int h(int, int b) { return b; } constexpr int h(long) { return 2; } }
namespace q { using p::h; }
namespace p { constexpr int h(int, int = 5);
class C { friend constexpr int h(int, int); }; }
static_assert(q::h(0) == 5);
template <class T> struct G { static int a[]; };
struct D : G<int> { using G<int>::a; };
template <>
int G<int>::a[3];
static_assert(sizeof(D::a) == 3 * sizeof(int));
namespace c { extern \"C\" int one(int, int = 7); }
namespace d { extern \"C\" int one(int, int); }
namespace cd { using c::one; using d::one; }
int used = cd::one(0);
";
    let dir = scratch("redeclared-after-using-friend");
    let path = dir.join("friend.cpp");
    std::fs::write(&path, src).unwrap();
    for compat in [22, 19] {
        front_end(&path, compat, |fe| {
            for (phrase, name, entity, found) in [
                ("q::h(0)", "h", "line 2", "using at line 3 of line 2"),
                ("D::a)", "a", "line 7", "using at line 8 of line 7"),
                ("cd::one(0)", "one", "line 12", "using at line 14 of line 12"),
            ] {
                let r = fe.ast.written_refs.get(row(fe, src, phrase, name));
                let got = [r.entity.unwrap(), r.found.unwrap()].map(|d| describe(fe, d));
                assert_eq!(got, [entity, found], "{phrase} at level {compat}");
            }
        });
    }
}

/// Which declaration of a function found more than once a row names, and
/// the order of its routes: of a qualified name the selected one's first,
/// else in the order of lookup. Every use writes all its arguments.
const SEVERAL: &str = r#"
extern "C" int a(int);
namespace A { extern "C" int a(int); using ::a; }
namespace B { using ::a; extern "C" int a(int); }
namespace p { extern "C" int c(int); }
namespace r { extern "C" int c(int); }
namespace C { using r::c;
using p::c; }
namespace D { using p::c;
using r::c; }
namespace E { using namespace r; using namespace p; }
namespace Fr { using r::c; }
namespace Fp { using p::c; }
namespace F { using namespace Fr; using namespace Fp; }
namespace G { extern "C" int j(int); }
namespace s { extern "C" int j(int); }
namespace G { using s::j; }
namespace t { extern "C" int k(int); }
namespace H { using t::k;
extern "C" int k(int); }
namespace t { extern "C" int k(int); }
namespace u { int f(int); extern int w; struct X { int m(int); static int n; }; }
namespace o { using u::f; using u::w; }
struct Y : u::X { using u::X::m; using u::X::n; };
int u::f(int x) { return x; }
int u::w = 1;
int u::X::m(int x) { return x; }
int u::X::n = 1;
namespace R { int g();
using R::g;
inline namespace v { int h(); }
using v::h; }
int R::g() { return 14; }
int R::h() { return 15; }
namespace z { struct T {}; extern "C" int l(T); }
namespace y { using z::T; extern "C" int l(T); }
namespace J { struct V : z::T {}; using y::l;
using z::l; }
struct Friend { friend int A::a(int); };
int use = A::a(1) + B::a(1) + C::c(1) + D::c(1) + E::c(1) + F::c(1) + G::j(1) + H::k(1);
int named = o::f(1) + o::w + Y().m(1) + Y::n;
int own = R::g() + R::h() + l(J::V());
int block() { using r::c; using p::c; return c(2); }
namespace w { template <class T> int m2(T, int); }
using w::m2;
namespace w { struct S {}; template <class T> int m2(T, int); }
int tpl = m2(w::S(), 1);
"#;

/// Entity and shadow as clang 22 and 19 have them (their AST, on this
/// program), and the routes read off the program:
/// - a namespace's own declaration and a using-declaration (`A`, `B`, `G`,
///   `H`): the newer of the two declarations named, so the own one unless
///   the using-declaration names a later one (`G`). In `H` the later
///   declaration of `t::k` comes after the using-declaration;
/// - two using-declarations in one scope (`C`, `D`, the block): the later,
///   which alone has a route, but for the block, where each has one;
/// - two scopes, through using-directives (`E`, `F`): the newer declaration;
/// - one hit through a using-declaration (`o`, `Y`): what it named;
/// - argument-dependent lookup alone (`l`): as in `C`, and the direct route
///   after it; clang gives no shadow;
/// - `m2`: ordinary lookup's shadow stays.
///
/// `R` differs from clang, which names the redeclarations (lines 33, 34)
/// without a shadow: a using-declaration for a function of the same
/// namespace, or of its inline namespace, stays what lookup found.
const EXPECTED_SEVERAL: &[(&str, &str, &str, &str, &[&str])] = &[
    ("A::a(1)", "a", "line 3", "-", &["qualified line 3", "qualified using at line 3 of line 2"]),
    ("B::a(1)", "a", "line 4", "-", &["qualified line 4", "qualified using at line 4 of line 2"]),
    (
        "C::c(1)",
        "c",
        "line 5",
        "using at line 8 of line 5",
        &["qualified using at line 8 of line 5"],
    ),
    (
        "D::c(1)",
        "c",
        "line 6",
        "using at line 10 of line 6",
        &["qualified using at line 10 of line 6"],
    ),
    ("E::c(1)", "c", "line 6", "-", &["qualified line 6", "qualified line 5"]),
    (
        "F::c(1)",
        "c",
        "line 6",
        "using at line 12 of line 6",
        &["qualified using at line 12 of line 6", "qualified using at line 13 of line 5"],
    ),
    (
        "G::j(1)",
        "j",
        "line 16",
        "using at line 17 of line 16",
        &["qualified using at line 17 of line 16", "qualified line 15"],
    ),
    (
        "H::k(1)",
        "k",
        "line 20",
        "-",
        &["qualified line 20", "qualified using at line 19 of line 18"],
    ),
    (
        "o::f(1)",
        "f",
        "line 22",
        "using at line 23 of line 22",
        &["qualified using at line 23 of line 22"],
    ),
    (
        "o::w",
        "w",
        "line 22",
        "using at line 23 of line 22",
        &["qualified using at line 23 of line 22"],
    ),
    (
        "Y().m(1)",
        "m",
        "line 22",
        "using at line 24 of line 22",
        &["qualified using at line 24 of line 22"],
    ),
    (
        "Y::n;",
        "n",
        "line 22",
        "using at line 24 of line 22",
        &["qualified using at line 24 of line 22"],
    ),
    (
        "R::g() + ",
        "g",
        "line 29",
        "using at line 30 of line 29",
        &["qualified using at line 30 of line 29", "qualified line 33"],
    ),
    (
        "R::h() + ",
        "h",
        "line 31",
        "using at line 32 of line 31",
        &["qualified using at line 32 of line 31", "qualified line 34"],
    ),
    (
        "l(J::V())",
        "l",
        "line 35",
        "using at line 38 of line 35",
        &["adl using at line 38 of line 35", "adl line 35"],
    ),
    (
        "c(2)",
        "c",
        "line 5",
        "using at line 43 of line 5",
        &["ordinary using at line 43 of line 6", "ordinary using at line 43 of line 5"],
    ),
];

/// Checks `(phrase, name, entity, found, routes)` of each of `rows` in `src`
/// at both levels, then `more`.
fn check_rows(
    dir: &str,
    src: &str,
    rows: &[(&str, &str, &str, &str, &[&str])],
    more: impl Fn(&FrontEnd<'_, '_>) + Sync,
) {
    let path = scratch(dir).join("rows.cpp");
    std::fs::write(&path, src).unwrap();
    for compat in [22, 19] {
        front_end(&path, compat, |fe| {
            for &(phrase, name, entity, found, want) in rows {
                let id = row(fe, src, phrase, name);
                let r = fe.ast.written_refs.get(id);
                let e = r.entity.unwrap();
                let got_found = r.found.map_or_else(|| "-".to_owned(), |d| describe(fe, d));
                assert_eq!(
                    (describe(fe, e).as_str(), got_found.as_str(), routes_to(fe, id, e)),
                    (entity, found, want.iter().map(|&s| s.to_owned()).collect()),
                    "{phrase} at level {compat}"
                );
            }
            more(fe);
        });
    }
}

#[test]
fn a_function_found_twice_is_named_as_in_clang() {
    check_rows("redeclared-after-using-several", SEVERAL, EXPECTED_SEVERAL, |fe| {
        // The found declaration of a function template's specialization.
        let r = fe.ast.written_refs.get(row(fe, SEVERAL, "m2(w::S(), 1)", "m2"));
        assert_eq!(describe(fe, r.found.unwrap()), "using at line 45 of line 44");
    });
}

/// Two using-declarations of one function in one scope: a later one takes
/// the earlier one's place, so a row has one route to the scope, and the
/// first route is the selected one (WP-5941).
const REPLACED: &str = r#"
namespace p { extern "C" int c(int); struct T {}; extern "C" int l(T); }
namespace r { extern "C" int c(int); using p::T; extern "C" int l(T); }
namespace N { using r::c;
using p::c; int n = c(1); }
namespace M { using p::c;
using r::c; int m = c(2); }
namespace O { using p::c;
using r::c;
using p::c; int o = c(3); }
namespace J { struct V : p::T {}; using p::l;
using r::l; }
namespace K { struct V : p::T {}; using r::l;
using p::l; }
namespace d { extern "C" int e(int, int = 1); }
namespace e { extern "C" int e(int, int); }
namespace P { using d::e;
using e::e; }
int qualified = N::c(4) + M::c(5) + O::c(6);
int adl = l(J::V()) + l(K::V());
int directive() { using namespace N; return c(7); }
int twice() { using namespace M; using namespace M; return c(8); }
int block() { using r::c;
using p::c; return c(9); }
int reversed() { using p::c;
using r::c; return c(10); }
int kept = P::e(11, 12);
"#;

/// Entity and shadow as in clang 22 and 19, the routes read off the
/// program:
/// - unqualified at namespace scope, qualified, argument-dependent (then
///   the direct route of the argument's namespace) and through a
///   using-directive: the later using-declaration alone, in `O` the third,
///   which stands at the first one's place in the table; two directives give
///   it two routes;
/// - in a block each using-declaration has its route in the order written, so
///   the first is not the selected one, which `found` names;
/// - `P`: only the first using-declaration's function has a default argument,
///   so the row names it, clang the later one (WP-6149); both have a route.
const EXPECTED_REPLACED: &[(&str, &str, &str, &str, &[&str])] = &[
    ("c(1)", "c", "line 2", "using at line 5 of line 2", &["ordinary using at line 5 of line 2"]),
    ("c(2)", "c", "line 3", "using at line 7 of line 3", &["ordinary using at line 7 of line 3"]),
    ("c(3)", "c", "line 2", "using at line 10 of line 2", &["ordinary using at line 10 of line 2"]),
    (
        "N::c(4)",
        "c",
        "line 2",
        "using at line 5 of line 2",
        &["qualified using at line 5 of line 2"],
    ),
    (
        "M::c(5)",
        "c",
        "line 3",
        "using at line 7 of line 3",
        &["qualified using at line 7 of line 3"],
    ),
    (
        "O::c(6)",
        "c",
        "line 2",
        "using at line 10 of line 2",
        &["qualified using at line 10 of line 2"],
    ),
    (
        "l(J::V())",
        "l",
        "line 3",
        "using at line 12 of line 3",
        &["adl using at line 12 of line 3", "adl line 2"],
    ),
    (
        "l(K::V())",
        "l",
        "line 2",
        "using at line 14 of line 2",
        &["adl using at line 14 of line 2", "adl line 2"],
    ),
    ("c(7)", "c", "line 2", "using at line 5 of line 2", &["ordinary using at line 5 of line 2"]),
    (
        "c(8)",
        "c",
        "line 3",
        "using at line 7 of line 3",
        &["ordinary using at line 7 of line 3", "ordinary using at line 7 of line 3"],
    ),
    (
        "c(9)",
        "c",
        "line 2",
        "using at line 24 of line 2",
        &["ordinary using at line 23 of line 3", "ordinary using at line 24 of line 2"],
    ),
    (
        "c(10)",
        "c",
        "line 3",
        "using at line 26 of line 3",
        &["ordinary using at line 25 of line 2", "ordinary using at line 26 of line 3"],
    ),
    (
        "P::e(11",
        "e",
        "line 15",
        "using at line 17 of line 15",
        &["qualified using at line 17 of line 15", "qualified using at line 18 of line 16"],
    ),
];

#[test]
fn a_replaced_using_declaration_has_no_route() {
    check_rows("redeclared-after-using-replaced", REPLACED, EXPECTED_REPLACED, |_| ());
}

/// Namespace `A` replaces its using-declaration of the newest `c` by one of
/// the oldest; `B` names the one between. The replaced one must not decide
/// which of the two scopes a row names (WP-5941): in `G` and `H` as well,
/// by argument-dependent lookup.
const REPLACED_ELSEWHERE: &str = r#"
namespace o { extern "C" int c(int); struct T {}; extern "C" int l(T); }
namespace m { extern "C" int c(int); using o::T; extern "C" int l(T); }
namespace n { extern "C" int c(int); using o::T; extern "C" int l(T); }
namespace A { struct V {}; using n::c;
using o::c; }
namespace B { struct W {};
using m::c; }
namespace Q { using namespace A; using namespace B; }
namespace R { using namespace B; using namespace A; }
int q = Q::c(1) + R::c(2);
int d() { using namespace A; using namespace B; return c(3); }
int e() { using namespace B; using namespace A; return c(4); }
namespace G { struct V {}; using n::l;
using o::l; }
namespace H { struct W {};
using m::l; }
template <class X, class Y> struct Z : o::T {};
int g = l(Z<G::V, H::W>()) + l(Z<H::W, G::V>());
"#;

#[test]
fn a_replaced_using_declaration_does_not_select_its_scope() {
    let path = scratch("redeclared-after-using-replaced-elsewhere").join("rows.cpp");
    std::fs::write(&path, REPLACED_ELSEWHERE).unwrap();
    for compat in [22, 19] {
        front_end(&path, compat, |fe| {
            for (phrase, name, found) in [
                ("Q::c(1)", "c", "using at line 8 of line 3"),
                ("R::c(2)", "c", "using at line 8 of line 3"),
                ("c(3)", "c", "using at line 8 of line 3"),
                ("c(4)", "c", "using at line 8 of line 3"),
                ("l(Z<G::V, H::W>())", "l", "using at line 17 of line 3"),
                ("l(Z<H::W, G::V>())", "l", "using at line 17 of line 3"),
            ] {
                let r = fe.ast.written_refs.get(row(fe, REPLACED_ELSEWHERE, phrase, name));
                assert_eq!(
                    (describe(fe, r.entity.unwrap()), describe(fe, r.found.unwrap())),
                    ("line 3".to_owned(), found.to_owned()),
                    "{phrase} at level {compat}"
                );
            }
        });
    }
}

/// A namespace with its own declaration of an `extern "C"` function and a
/// using-declaration of it: the friend redeclares the own one
/// ([namespace.udecl]/16 bars only the target of a using-declaration).
#[test]
fn a_friend_redeclares_the_namespace_s_own_function() {
    let dir = scratch("redeclared-after-using-own-friend");
    for (name, body) in [
        ("after", "extern \"C\" int cf(int); using ::cf;"),
        ("before", "using ::cf; extern \"C\" int cf(int);"),
    ] {
        let src = format!(
            "extern \"C\" int cf(int);\nnamespace A {{ {body} }}\n\
             class S {{ friend int A::cf(int); static int s; }};\n\
             extern \"C\" int cf(int) {{ return S::s; }}\n"
        );
        let file = format!("{name}.cpp");
        std::fs::write(dir.join(&file), src).unwrap();
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let (code, err) = kiln(&dir, &["-std=c++20", compat, "-fsyntax-only", &file]);
            assert_eq!(code, 0, "{name} at {compat}: {err}");
        }
    }
}

/// A variable redeclared after its using-declaration, read in templates that
/// follow: the rows name the declaration before it, and each substitution
/// key has the rows and roots of the same program with the redeclaration
/// first, so no row is reported as missing.
#[test]
fn a_redeclared_variable_leaves_a_template_s_keys() {
    let class = "struct S { static const int s; };\n";
    let value = "constexpr int S::s = 5;\n";
    let user = "template <int N> struct I { static constexpr int v = N; };\n\
        template <class T> struct V : T {\n\
        using T::s;\n\
        template <class U> using W = I<sizeof(U) + V::s>;\n\
        template <class U> static constexpr bool big = sizeof(U) > V::s;\n\
        };\n\
        template <class T, class U> concept Big = sizeof(U) > V<T>::s;\n";
    let uses = "V<S>::W<int> w;\n\
        static_assert(decltype(w)::v == 9 && !V<S>::big<int> && !Big<S, int>);\n";
    let dir = scratch("redeclared-after-using-keys");
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let keys = |name: &str, src: String| {
            std::fs::write(dir.join(name), src).unwrap();
            let args = ["-std=c++20", compat, "-fsyntax-only", "-fkiln-written-ref-keys"];
            let dump = ["-fkiln-dump-written-refs", name];
            let (code, out, err) = kiln_out(&dir, &[&args[..], &dump].concat());
            assert_eq!(code, 0, "{name} at {compat}: {err}");
            let rows = out
                .lines()
                .filter(|l| l.contains("'s' -> ") && l.contains("found="))
                .map(|l| l.split(" -> ").nth(1).unwrap().split(' ').next().unwrap().to_owned())
                .collect::<Vec<_>>();
            // Without the positions, which the order of the lines moves.
            let facts = out
                .lines()
                .filter(|l| l.starts_with("keys "))
                .filter(|l| l.contains(" rows=") || l.contains(" root["))
                .map(|l| l.split(' ').map(|w| w.split('@').next().unwrap()).collect::<Vec<_>>())
                .map(|l| l.join(" "))
                .collect::<Vec<_>>();
            (rows, facts)
        };
        let (rows, late) = keys("late.cpp", format!("{class}{user}V<S> before;\n{value}{uses}"));
        let (_, early) = keys("early.cpp", format!("{class}{value}{user}V<S> before;\n{uses}"));
        assert!(!rows.is_empty() && rows.iter().all(|r| r == "S::s@1:29"), "{compat}: {rows:?}");
        assert!(late.iter().any(|l| l.contains("rows=2 unaccounted=0")), "{compat}: {late:#?}");
        assert_eq!(late, early, "{compat}");
    }
}

fn kiln(dir: &Path, args: &[&str]) -> (i32, String) {
    let (code, _, stderr) = kiln_out(dir, args);
    (code, stderr)
}

/// Exit code, standard output, standard error.
fn kiln_out(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let exe: PathBuf = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let o = Command::new(exe)
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), stderr)
}

/// The redeclarations are in the precompiled header, or in the file that
/// uses it: the restored shadows and redeclaration chains answer both.
#[test]
fn a_precompiled_header_answers_as_its_source() {
    let split = NAMES.find("namespace p {\nconstexpr int f(int, int = 5)").unwrap();
    let defs = MEMBERS.find("constexpr int B::m(").unwrap();
    for (case, header, rest, uses) in [
        ("in-header", NAMES, "", USES),
        ("in-user", &NAMES[..split], &NAMES[split..], USES),
        ("members-in-header", MEMBERS, "", MEMBER_USES),
        ("members-in-user", &MEMBERS[..defs], &MEMBERS[defs..], MEMBER_USES),
    ] {
        let dir = scratch(&format!("redeclared-after-using-pch-{case}"));
        std::fs::write(dir.join("p.h"), header).unwrap();
        std::fs::write(dir.join("m.cpp"), format!("{rest}{uses}")).unwrap();
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let common = ["-std=c++20", compat];
            let build = [&common[..], &["-x", "c++-header", "p.h", "-o", "p.pch"]].concat();
            let (code, err) = kiln(&dir, &build);
            assert_eq!(code, 0, "{case}: {err}");
            let with = ["-fsyntax-only", "-fkiln-pch-snapshot=check", "-include-pch", "p.pch"];
            let (code, err) = kiln(&dir, &[&common[..], &with, &["m.cpp"]].concat());
            assert_eq!(code, 0, "{case}: {err}");
            assert!(err.contains("snapshot-timing: restore"), "{case}: not restored:\n{err}");
        }
    }
}

/// An importer sees what an exported redeclaration in the interface adds,
/// from the declaration image and from the replayed source.
#[test]
fn an_importer_answers_as_the_interface() {
    let dir = scratch("redeclared-after-using-module");
    // The members' definitions are exported with their class, not written so.
    let (classes, defs) = MEMBERS.split_at(MEMBERS.find("constexpr int B::m(").unwrap());
    let unit =
        format!("export module names;\nexport {{\n{NAMES}{classes}}}\n{defs}{USES}{MEMBER_USES}");
    std::fs::write(dir.join("names.cppm"), unit).unwrap();
    std::fs::write(dir.join("use.cpp"), format!("import names;\n{USES}{MEMBER_USES}")).unwrap();
    for (image, pcm) in [(true, "image.pcm"), (false, "replay.pcm")] {
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let mut common = vec!["-v", "-std=c++20", compat];
            if image {
                common.push("-fkiln-bmi-image");
            }
            let build = ["--precompile", "-x", "c++-module", "names.cppm", "-o", pcm];
            let (code, err) = kiln(&dir, &[&common[..], &build].concat());
            assert_eq!(code, 0, "{err}");
            assert_eq!(err.contains("with a declaration image of "), image, "{err}");
            let file = format!("-fmodule-file=names={pcm}");
            let (code, err) =
                kiln(&dir, &[&common[..], &["-fsyntax-only", &file, "use.cpp"]].concat());
            assert_eq!(code, 0, "{err}");
            assert_eq!(err.contains("imported 'names' from its declaration image"), image, "{err}");
        }
    }
}

/// Templates of a module interface over a header's classes, whose members an
/// importer redeclares before it imports the module: the definition saw no
/// default argument, although the importer reads the redeclaration first.
#[test]
fn an_importer_s_redeclaration_is_not_the_definition_s() {
    let dir = scratch("redeclared-after-using-importer");
    let templates = MEMBERS.find("template <class T> constexpr int object").unwrap();
    let defs = MEMBERS.find("template <class T> struct U").unwrap();
    let redecls = MEMBERS.find("constexpr int B::m(").unwrap();
    std::fs::write(dir.join("b.h"), &MEMBERS[..templates]).unwrap();
    let unit = format!(
        "module;\n#include \"b.h\"\nexport module late;\nexport extern \"C++\" {{\n{}}}\n",
        &MEMBERS[templates..defs]
    );
    std::fs::write(dir.join("late.cppm"), unit).unwrap();
    let user = format!(
        "#include \"b.h\"\n{}import late;\n
static_assert(object(0) == 2);
static_assert(X<int>().self() == 2);
static_assert(X<int>().bare() == 2);
static_assert(D().m(0) == 5);\n",
        &MEMBERS[redecls..]
    );
    std::fs::write(dir.join("use.cpp"), user).unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let common = ["-std=c++20", compat];
        let build = ["--precompile", "-x", "c++-module", "late.cppm", "-o", "late.pcm"];
        let (code, err) = kiln(&dir, &[&common[..], &build].concat());
        assert_eq!(code, 0, "{err}");
        let import = ["-fsyntax-only", "-fmodule-file=late=late.pcm", "use.cpp"];
        let (code, err) = kiln(&dir, &[&common[..], &import].concat());
        assert_eq!(code, 0, "{err}");
    }
}
