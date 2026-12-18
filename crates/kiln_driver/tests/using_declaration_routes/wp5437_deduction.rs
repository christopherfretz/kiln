//! WP-5437: a trait's non-member operator lookups that ran in a deduction
//! that failed. A directive that brings a second candidate can make the
//! trait false, so that SFINAE removes the template and overload
//! resolution picks another function ([temp.deduct]/8, [over.match.oper]/3.2).
//! The deduction's own rows are dropped with it; the trait's lookups keep
//! a `type-query` row at the call whose deduction ran them.

use std::path::Path;

use kiln_ast::DeclId;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::{MovedDeclarations, UsingDirectiveWitnessIndex};

use super::scratch;
use super::wp5436::{Moved, describe, directives, members, token_less_rows};

/// What one run of `use.cpp` gives: the answer for each main-file
/// directive, the token-less rows (`role@file:line:col`) and the written
/// references dump.
struct Run {
    answer: String,
    rows: Vec<String>,
    dump: String,
}

/// Runs `src` as `use.cpp` under each clang compat version in `compats`,
/// with keys recorded and not. Every run must give the same answer and
/// the same `type-query` rows; the run with keys is returned.
fn run(name: &str, src: &str, moved: &[Moved<'_>], compats: &[u32]) -> Run {
    let dir = scratch(name);
    std::fs::write(dir.join("use.cpp"), src).unwrap();
    let path = dir.join("use.cpp");
    let mut first: Option<Run> = None;
    for &compat in compats {
        for keys in [true, false] {
            let mut out = Run { answer: String::new(), rows: Vec::new(), dump: String::new() };
            let args = [
                "-std=c++20".to_owned(),
                "-fsyntax-only".to_owned(),
                format!("-fclang-compat={compat}"),
                path.to_str().unwrap().to_owned(),
            ];
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            opts.written_ref_keys = keys;
            let report = run_front_end("kiln++", &args, opts, |fe| {
                let moved: Vec<DeclId> =
                    moved.iter().flat_map(|(path, name)| members(fe, path, name)).collect();
                assert!(!moved.is_empty());
                let mut index = UsingDirectiveWitnessIndex::new(
                    fe.ast,
                    fe.sm,
                    MovedDeclarations::Decls(&moved),
                );
                for d in directives(fe) {
                    out.answer.push_str(&describe(fe, &index.query(d)));
                }
                out.rows = token_less_rows(fe);
                out.dump = fe.ast.written_refs.dump(fe.ast, fe.sm, None);
            })
            .unwrap();
            assert_eq!(
                report.errors,
                0,
                "{:?} in {} (compat {compat}, keys {keys})",
                report.first_error,
                Path::new(&path).display()
            );
            match &first {
                None => first = Some(out),
                Some(f) => {
                    assert_eq!(f.answer, out.answer, "compat {compat}, keys {keys}: answer");
                    assert_eq!(
                        type_queries(f),
                        type_queries(&out),
                        "compat {compat}, keys {keys}: rows"
                    );
                }
            }
        }
    }
    first.unwrap()
}

const BOTH: &[u32] = &[19, 22];
const NEW: &[u32] = &[22];

const EQ: &[Moved<'_>] = &[(&["mason"], "operator==")];
const STAR: &[Moved<'_>] = &[(&["mason"], "operator*")];
const SPACESHIP: &[Moved<'_>] = &[(&["mason"], "operator<=>")];

/// Four lines: `lib::P` compares through its defaulted member `==`, and
/// `mason` declares a second `==` that makes `x == x` ambiguous; `en`
/// is `enable_if`.
const EQ_HEAD: &str =
    "namespace lib { struct P { int v; bool operator==(const P &) const = default; }; }
namespace mason { bool operator==(const lib::P &, const lib::P &); }
template <bool B, class T = void> struct en {};
template <class T> struct en<true, T> { using type = T; };
";

/// Three lines: `a::Ptr` is dereferenced by `a::operator*`, and `mason`
/// declares a second one that makes `*p` ambiguous.
const STAR_HEAD: &str = "namespace a { struct Ptr {}; struct S { int m() noexcept { return 1; } }; S &operator*(Ptr) noexcept; } namespace mason { a::S &operator*(a::Ptr) noexcept; }
template <bool B, class T = void> struct en {};
template <class T> struct en<true, T> { using type = T; };
";

/// The answer of a single gap at `at`.
fn gap(at: &str) -> String {
    format!("Unknown\n  TokenLess(type-query @use.cpp:{at}) ImplicitLookup\n")
}

fn type_queries(r: &Run) -> Vec<&str> {
    r.rows.iter().filter(|x| x.starts_with("type-query@")).map(String::as_str).collect()
}

// -- the reviewer's repros ------------------------------------------------------

/// The repro: without the directive the template is picked; with it,
/// `==` is ambiguous, the trait is false and `f(...)` is picked. The
/// deduction's row is at the call.
#[test]
fn gaps_an_equality_trait_of_a_failed_deduction() {
    let src = format!(
        "{EQ_HEAD}template <class T> typename en<__is_trivially_equality_comparable(T), char>::type f(T);
long f(...);
using namespace mason;
static_assert(sizeof(f(lib::P{{}})) == sizeof(long));
"
    );
    let r = run("wp5437-fd-eq", &src, EQ, BOTH);
    assert_eq!(r.answer, gap("8:22"), "{:#?}", r.rows);
    assert_eq!(type_queries(&r), ["type-query@use.cpp:8:22"]);
}

/// `__is_invocable` and `__is_nothrow_invocable` on a member function
/// pointer whose object is dereferenced by `*`.
#[test]
fn gaps_invocable_traits_of_a_failed_deduction() {
    for (i, t) in ["__is_invocable", "__is_nothrow_invocable"].into_iter().enumerate() {
        let src = format!(
            "{STAR_HEAD}template <class F, class O> typename en<{t}(F, O), char>::type h(F, O);
long h(...);
using namespace mason;
static_assert(sizeof(h(&a::S::m, a::Ptr{{}})) == sizeof(long));
"
        );
        let r = run(&format!("wp5437-fd-inv{i}"), &src, STAR, BOTH);
        assert_eq!(r.answer, gap("7:22"), "{t}: {:#?}", r.rows);
        assert_eq!(type_queries(&r), ["type-query@use.cpp:7:22"], "{t}");
    }
}

/// `__builtin_invoke` in a trailing return type (compat 22 declares it).
#[test]
fn gaps_builtin_invoke_of_a_failed_deduction() {
    let src = "namespace a { struct Ptr {}; struct S { int m() { return 1; } }; S &operator*(Ptr); } namespace mason { a::S &operator*(a::Ptr); }
template <class F, class O> auto inv2(F f, O o) -> decltype(__builtin_invoke(f, o), char());
long inv2(...);
using namespace mason;
static_assert(sizeof(inv2(&a::S::m, a::Ptr{})) == sizeof(long));
";
    let r = run("wp5437-fd-binv", src, STAR, NEW);
    assert_eq!(r.answer, gap("5:22"), "{:#?}", r.rows);
    assert_eq!(type_queries(&r), ["type-query@use.cpp:5:22"]);
}

/// `__builtin_lt_synthesizes_from_spaceship` (compat 22 declares it):
/// `mason::operator<=>` makes `<=>` ambiguous with the hidden friend.
#[test]
fn gaps_a_spaceship_trait_of_a_failed_deduction() {
    let src = "namespace std { struct strong_ordering { int v; static const strong_ordering less, equal, greater; constexpr bool operator==(const strong_ordering &) const = default; friend constexpr bool operator<(strong_ordering x, decltype(nullptr)) { return x.v < 0; } }; }
namespace lib { struct P { int v; friend std::strong_ordering operator<=>(const P &, const P &); }; }
namespace mason { std::strong_ordering operator<=>(const lib::P &, const lib::P &); }
template <bool B, class T = void> struct en {};
template <class T> struct en<true, T> { using type = T; };
template <class T> typename en<__builtin_lt_synthesizes_from_spaceship(T, T), char>::type f(T);
long f(...);
using namespace mason;
static_assert(sizeof(f(lib::P{})) == sizeof(long));
";
    let r = run("wp5437-fd-ss", src, SPACESHIP, NEW);
    assert_eq!(r.answer, gap("9:22"), "{:#?}", r.rows);
    assert_eq!(type_queries(&r), ["type-query@use.cpp:9:22"]);
}

// -- the other rollbacks -----------------------------------------------------------

/// The trait decides a partial specialization's match inside the
/// deduction, and the primary template has no `type`: the deduction
/// fails. The match's row is kept with `Pick<lib::P>`, which is formed.
#[test]
fn gaps_a_partial_specialization_match_in_a_failed_deduction() {
    let src = format!(
        "{EQ_HEAD}template <class T, class = void> struct Pick {{}};
template <class T> struct Pick<T, typename en<__is_trivially_equality_comparable(T)>::type> {{ using type = char; }};
template <class T> typename Pick<T>::type f(T);
long f(...);
using namespace mason;
static_assert(sizeof(f(lib::P{{}})) == sizeof(long));
"
    );
    let r = run("wp5437-fd-pick", &src, EQ, BOTH);
    assert_eq!(r.answer, gap("6:47"), "{:#?}", r.rows);
    assert_eq!(type_queries(&r), ["type-query@use.cpp:6:47"]);
}

/// A requires-clause and a concept: the unsatisfied constraint removes
/// the candidate. Satisfaction keeps the trait's row, keyed (so without
/// a position) as in a template.
#[test]
fn gaps_an_equality_trait_of_a_failed_constraint() {
    let forms = [
        (
            "template <class T> requires (__is_trivially_equality_comparable(T)) char f(T);\n",
            "5:30",
        ),
        (
            "template <class T> concept Eq = __is_trivially_equality_comparable(T);\ntemplate <Eq T> char f(T);\n",
            "5:33",
        ),
    ];
    for (i, (form, at)) in forms.into_iter().enumerate() {
        let src = format!(
            "{EQ_HEAD}{form}long f(...);
using namespace mason;
static_assert(sizeof(f(lib::P{{}})) == sizeof(long));
"
        );
        let r = run(&format!("wp5437-fd-req{i}"), &src, EQ, BOTH);
        assert_eq!(r.answer, gap(at), "{form}: {:#?}", r.rows);
        assert_eq!(type_queries(&r), [format!("type-query@use.cpp:{at}")], "{form}");
    }
}

/// A deduction nested in another's signature fails, and makes the outer
/// one fail: the row kept at the inner call is the outer
/// specialization's, which is dropped, and the outer call keeps one.
#[test]
fn gaps_an_equality_trait_of_a_nested_failed_deduction() {
    let src = format!(
        "{EQ_HEAD}template <class T> typename en<__is_trivially_equality_comparable(T), char>::type f(T);
template <class T> auto g(T t) -> decltype(f(t), char());
long g(...);
using namespace mason;
static_assert(sizeof(g(lib::P{{}})) == sizeof(long));
"
    );
    let r = run("wp5437-fd-nested", &src, EQ, BOTH);
    assert_eq!(r.answer, gap("9:22"), "{:#?}", r.rows);
    assert_eq!(type_queries(&r), ["type-query@use.cpp:9:22"]);
}

/// A default template argument.
#[test]
fn gaps_an_equality_trait_of_a_failed_default_argument() {
    let src = format!(
        "{EQ_HEAD}template <class T, class = typename en<__is_trivially_equality_comparable(T)>::type> char f(T);
long f(...);
using namespace mason;
static_assert(sizeof(f(lib::P{{}})) == sizeof(long));
"
    );
    let r = run("wp5437-fd-dflt", &src, EQ, BOTH);
    assert_eq!(r.answer, gap("8:22"), "{:#?}", r.rows);
    assert_eq!(type_queries(&r), ["type-query@use.cpp:8:22"]);
}

/// The deleted defaulted `==` of `Bx<W>`, reached from a deduction that
/// fails: the comparison's `decl-init` row is kept, and the trait's
/// lookup of `==` (which finds the deleted member) has its row at the call.
#[test]
fn gaps_a_deleted_comparison_reached_from_a_failed_deduction() {
    let src = "struct W { friend bool operator==(const W &, const W &) { return true; } };
namespace mason { bool operator==(const W &, const W &); }
using namespace mason;
template <class T> struct Bx { T w; bool operator==(const Bx &) const = default; };
template <bool B, class T = void> struct en {};
template <class T> struct en<true, T> { using type = T; };
template <class T> typename en<__is_trivially_equality_comparable(T), char>::type f(T);
long f(...);
static_assert(sizeof(f(Bx<W>{})) == sizeof(long));
";
    let r = run("wp5437-fd-bx", src, EQ, BOTH);
    assert_eq!(
        r.answer,
        "Unknown\n  TokenLess(decl-init @use.cpp:4:42) ImplicitLookup\n  TokenLess(type-query @use.cpp:9:22) ImplicitLookup\n"
    );
}

// -- twins ------------------------------------------------------------------------

/// A deduction that failed wholly before the directive clears: its row
/// is at the call, before the directive. A file-scope `==` (or `*`)
/// already makes the operation ambiguous there.
#[test]
fn clears_a_failed_deduction_before_the_directive() {
    let eq = format!(
        "{EQ_HEAD}bool operator==(const lib::P &, const lib::P &);
template <class T> typename en<__is_trivially_equality_comparable(T), char>::type f(T);
long f(...);
static_assert(sizeof(f(lib::P{{}})) == sizeof(long));
using namespace mason;
"
    );
    let r = run("wp5437-fd-early-eq", &eq, EQ, BOTH);
    assert_eq!(r.answer, "Exact\n", "{:#?}", r.rows);
    assert_eq!(type_queries(&r), ["type-query@use.cpp:8:22"]);
    let star = format!(
        "{STAR_HEAD}a::S &operator*(a::Ptr) noexcept;
template <class F, class O> typename en<__is_invocable(F, O), char>::type h(F, O);
long h(...);
static_assert(sizeof(h(&a::S::m, a::Ptr{{}})) == sizeof(long));
using namespace mason;
"
    );
    let r = run("wp5437-fd-early-star", &star, STAR, BOTH);
    assert_eq!(r.answer, "Exact\n", "{:#?}", r.rows);
    assert_eq!(type_queries(&r), ["type-query@use.cpp:7:22"]);
}

/// The deduction fails because of `lib2`'s `==`, which the directive
/// brings; the moved `mason::operator==` is not reached.
#[test]
fn clears_a_failed_deduction_whose_directive_misses_the_moved_operator() {
    let src = format!(
        "{EQ_HEAD}namespace lib2 {{ bool operator==(const lib::P &, const lib::P &); }}
template <class T> typename en<__is_trivially_equality_comparable(T), char>::type f(T);
long f(...);
using namespace lib2;
static_assert(sizeof(f(lib::P{{}})) == sizeof(long));
"
    );
    let r = run("wp5437-fd-other", &src, EQ, BOTH);
    assert_eq!(r.answer, "Exact\n", "{:#?}", r.rows);
    assert_eq!(type_queries(&r), ["type-query@use.cpp:9:22"]);
}

/// Deductions that fail without a non-member operator lookup make no
/// row: a missing member type, and a trait of a scalar.
#[test]
fn records_no_row_for_a_failed_deduction_without_lookups() {
    let src = format!(
        "{EQ_HEAD}template <class T> typename T::type f(T);
long f(...);
template <class T> typename en<__is_trivially_equality_comparable(T) && sizeof(T) == 0, char>::type g(T);
long g(...);
using namespace mason;
static_assert(sizeof(f(lib::P{{}})) == sizeof(long));
static_assert(sizeof(g(1)) == sizeof(long));
"
    );
    let r = run("wp5437-fd-none", &src, EQ, BOTH);
    assert_eq!(r.answer, "Exact\n", "{:#?}", r.rows);
    assert!(type_queries(&r).is_empty(), "{:#?}", r.rows);
}

/// Only the trait's lookups survive the failed deduction: its
/// specialization's rows (the written `Tag<T>` of its signature, keyed
/// by `f<lib::P>`) are dropped. The same template, deduced for `int`,
/// keeps them.
#[test]
fn drops_the_other_rows_of_a_failed_deduction() {
    let src = format!(
        "{EQ_HEAD}template <class T> struct Tag {{}};
template <class T> typename en<__is_trivially_equality_comparable(T), Tag<T>>::type f(T);
long f(...);
using namespace mason;
static_assert(sizeof(f(lib::P{{}})) == sizeof(long));
static_assert(sizeof(f(1)) == sizeof(Tag<int>));
"
    );
    let r = run("wp5437-fd-rows", &src, EQ, BOTH);
    assert_eq!(r.answer, gap("9:22"), "{:#?}", r.rows);
    assert_eq!(type_queries(&r), ["type-query@use.cpp:9:22"]);
    let spec = |arg: &str| r.dump.lines().filter(|l| l.contains(&format!("spec=f<{arg}>"))).count();
    assert_eq!(spec("lib::P"), 0, "{}", r.dump);
    assert!(r.dump.contains("type-query(__is_trivially_equality_comparable) -> "), "{}", r.dump);
    assert!(spec("int") > 0, "{}", r.dump);
}
