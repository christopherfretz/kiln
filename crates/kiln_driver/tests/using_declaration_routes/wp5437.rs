//! WP-5437: the non-member operator lookups that builtin traits run from
//! the translation unit (`__is_trivially_equality_comparable`, the
//! `__builtin_*_synthesizes_from_spaceship` traits and `__is_invocable`)
//! in the using-directive witness query ([namespace.udir],
//! [over.match.oper]/3.2, [func.require]/1).

use std::path::Path;

use kiln_ast::DeclId;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::{MovedDeclarations, UsingDirectiveWitnessIndex};

use super::scratch;
use super::wp5436::{Moved, describe, directives, members, token_less_rows};

/// The answer for each main-file directive of `use.cpp` in `files`, and the
/// unit's token-less rows, with keys recorded or not. The answers under
/// compat 19 and 22 must agree.
fn run_with(
    name: &str,
    files: &[(&str, &str)],
    moved: &[Moved<'_>],
    keys: bool,
) -> (String, Vec<String>) {
    let dir = scratch(name);
    for (file, text) in files {
        std::fs::write(dir.join(file), text).unwrap();
    }
    let mut first: Option<(String, Vec<String>)> = None;
    for compat in [19, 22] {
        let mut answer = String::new();
        let mut rows = Vec::new();
        let path = dir.join("use.cpp");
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
            let mut index =
                UsingDirectiveWitnessIndex::new(fe.ast, fe.sm, MovedDeclarations::Decls(&moved));
            for d in directives(fe) {
                answer.push_str(&describe(fe, &index.query(d)));
            }
            rows = token_less_rows(fe);
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?} in {}", report.first_error, Path::new(&path).display());
        match &first {
            None => first = Some((answer, rows)),
            Some((a, _)) => assert_eq!(*a, answer, "compat {compat} differs"),
        }
    }
    first.unwrap()
}

fn run(name: &str, files: &[(&str, &str)], moved: &[Moved<'_>]) -> (String, Vec<String>) {
    run_with(name, files, moved, true)
}

fn has_row(rows: &[String], row: &str) {
    assert!(rows.iter().any(|r| r == row), "no {row} row in {rows:#?}");
}

fn no_type_query(rows: &[String]) {
    assert!(!rows.iter().any(|r| r.starts_with("type-query@")), "type-query rows in {rows:#?}");
}

/// Eight lines: `lib::P` compares only through `mason`'s operators, and
/// `mason::Ptr` is dereferenced by `mason::operator*`.
const HEAD: &str = "namespace lib { struct P { int v; }; struct Q { int v; bool operator==(const Q &) const = default; }; }
namespace mason {
  bool operator==(const lib::P &, const lib::P &);
  int operator<=>(const lib::P &, const lib::P &);
  struct Ptr { lib::P *p; };
  lib::P &operator*(Ptr);
  constexpr int count() { return 1; }
}
";

const OPERATORS: &[Moved<'_>] =
    &[(&["mason"], "operator=="), (&["mason"], "operator<=>"), (&["mason"], "operator*")];

/// `HEAD`, `before`, the directive, then `after`.
fn source(before: &str, after: &str) -> String {
    format!("{HEAD}{before}using namespace mason;\n{after}")
}

/// One trait of each kind, each looking up a moved operator.
const TRAITS: &str = "bool te = __is_trivially_equality_comparable(lib::P);
bool tl = __builtin_lt_synthesizes_from_spaceship(lib::P, lib::P);
bool ti = __is_invocable(int lib::P::*, mason::Ptr);
";

const TRAIT_GAPS: &str = "Unknown
  TokenLess(type-query @use.cpp:10:11) ImplicitLookup
  TokenLess(type-query @use.cpp:11:11) ImplicitLookup
  TokenLess(type-query @use.cpp:12:11) ImplicitLookup
";

// -- the repros ----------------------------------------------------------------

/// Repro 1: at namespace scope after the directive, `==`, `<` (with
/// `<=>`) and `*` are looked up from the translation unit, which sees
/// `mason`'s operators through the directive.
#[test]
fn gaps_traits_at_namespace_scope() {
    let (answer, rows) = run("wp5437-ns", &[("use.cpp", &source("", TRAITS))], OPERATORS);
    for row in ["type-query@use.cpp:10:11", "type-query@use.cpp:11:11", "type-query@use.cpp:12:11"]
    {
        has_row(&rows, row);
    }
    assert_eq!(answer, TRAIT_GAPS);
}

/// The rows do not depend on keys: a client that records written
/// references without keys gets the same answer.
#[test]
fn gaps_traits_without_keys() {
    let (answer, rows) =
        run_with("wp5437-ns-nokeys", &[("use.cpp", &source("", TRAITS))], OPERATORS, false);
    has_row(&rows, "type-query@use.cpp:10:11");
    assert_eq!(answer, TRAIT_GAPS);
}

/// Repro 2: function templates defined before the directive and
/// specialized after it evaluate their traits in the specializations.
#[test]
fn gaps_traits_in_templates() {
    let (answer, rows) = run(
        "wp5437-tmpl",
        &[(
            "use.cpp",
            &source(
                "template <class T> bool te() { return __is_trivially_equality_comparable(T); }
template <class T, class U> bool tl() { return __builtin_lt_synthesizes_from_spaceship(T, U); }
",
                "bool a = te<lib::P>();
bool b = tl<lib::P, lib::P>();
",
            ),
        )],
        OPERATORS,
    );
    has_row(&rows, "type-query@use.cpp:9:39");
    has_row(&rows, "type-query@use.cpp:10:48");
    assert_eq!(
        answer,
        "Unknown
  TokenLess(type-query @use.cpp:9:39) ImplicitLookup
  TokenLess(type-query @use.cpp:10:48) ImplicitLookup
"
    );
}

/// The shape of libc++ 19's `__libcpp_is_trivially_equality_comparable`
/// (`__type_traits/is_equality_comparable.h`), reduced by hand: the
/// trait is in a partial specialization's base clause, instantiated by an
/// `equal` over pointers after the directive.
const LIBCXX: &str = "namespace std { inline namespace __1 {
template <class _Tp, _Tp __v> struct integral_constant { static constexpr _Tp value = __v; };
using false_type = integral_constant<bool, false>;
using true_type = integral_constant<bool, true>;
template <class _Tp> _Tp &&declval() noexcept;
template <class...> using __void_t = void;
template <class _Tp, class _Up, class = void> struct __is_equality_comparable : false_type {};
template <class _Tp, class _Up> struct __is_equality_comparable<_Tp, _Up, __void_t<decltype(std::declval<_Tp>() == std::declval<_Up>())> > : true_type {};
template <class _Tp, class _Up, class = void> struct __libcpp_is_trivially_equality_comparable_impl : false_type {};
template <class _Tp> struct __libcpp_is_trivially_equality_comparable_impl<_Tp, _Tp>
    : integral_constant<bool, __is_trivially_equality_comparable(_Tp) && __is_equality_comparable<_Tp, _Tp>::value> {};
template <class _Tp, class _Up> using __libcpp_is_trivially_equality_comparable = __libcpp_is_trivially_equality_comparable_impl<_Tp, _Up>;
template <class _Tp, class _Up> bool equal(const _Tp *, const _Tp *, const _Up *) {
  return __libcpp_is_trivially_equality_comparable<_Tp, _Up>::value;
}
} }
";

/// Repro 3: libc++'s `std::equal` path.
#[test]
fn gaps_a_libcxx_shaped_equality_trait() {
    let (answer, rows) = run(
        "wp5437-libcxx",
        &[(
            "use.cpp",
            &source(
                LIBCXX,
                "bool eq(const lib::P *a, const lib::P *b) { return std::equal(a, a + 1, b); }\n",
            ),
        )],
        OPERATORS,
    );
    has_row(&rows, "type-query@use.cpp:19:31");
    assert_eq!(answer, "Unknown\n  TokenLess(type-query @use.cpp:19:31) ImplicitLookup\n");
}

/// A trait in the template arguments of a partial specialization is
/// evaluated while the specialization is matched, where no specialization
/// key applies: its row is keyed by the instantiation and has no
/// position.
#[test]
fn gaps_a_trait_in_partial_specialization_matching() {
    let (answer, rows) = run(
        "wp5437-partial",
        &[(
            "use.cpp",
            &source(
                "template <bool> struct enable_if {};
template <> struct enable_if<true> { using type = void; };
template <class T, class = void> struct Pick { static constexpr bool value = false; };
template <class T> struct Pick<T, typename enable_if<!__is_trivially_equality_comparable(T)>::type> { static constexpr bool value = true; };
",
                "static_assert(Pick<lib::P>::value);\n",
            ),
        )],
        OPERATORS,
    );
    has_row(&rows, "type-query@use.cpp:12:55");
    assert_eq!(answer, "Unknown\n  TokenLess(type-query @use.cpp:12:55) ImplicitLookup\n");
}

/// A trait in a header included after the directive.
#[test]
fn gaps_a_trait_in_a_later_header() {
    let src = format!("{HEAD}using namespace mason;\n#include \"trait.h\"\n");
    let (answer, rows) = run(
        "wp5437-header",
        &[
            ("trait.h", "bool te = __is_trivially_equality_comparable(lib::P);\n"),
            ("use.cpp", &src),
        ],
        OPERATORS,
    );
    has_row(&rows, "type-query@trait.h:1:11");
    assert_eq!(answer, "Unknown\n  TokenLess(type-query @trait.h:1:11) ImplicitLookup\n");
}

// -- the twins -------------------------------------------------------------------

/// The same traits before the directive ran their lookups there.
#[test]
fn clears_traits_before_the_directive() {
    let (answer, rows) = run("wp5437-before", &[("use.cpp", &source(TRAITS, ""))], OPERATORS);
    has_row(&rows, "type-query@use.cpp:9:11");
    has_row(&rows, "type-query@use.cpp:11:11");
    assert_eq!(answer, "Exact\n");
}

/// The directive brings no moved declaration of the operators' names.
#[test]
fn clears_traits_whose_operators_do_not_move() {
    let (answer, rows) =
        run("wp5437-other-moved", &[("use.cpp", &source("", TRAITS))], &[(&["mason"], "count")]);
    has_row(&rows, "type-query@use.cpp:10:11");
    assert_eq!(answer, "Exact\n");
}

/// A member `operator==` that moves is found in its class, never through
/// a directive.
#[test]
fn clears_a_member_operator() {
    let src = format!(
        "{HEAD}using namespace lib;\nbool tq = __is_trivially_equality_comparable(lib::Q);\n"
    );
    let (answer, rows) =
        run("wp5437-member", &[("use.cpp", &src)], &[(&["lib", "Q"], "operator==")]);
    has_row(&rows, "type-query@use.cpp:10:11");
    assert_eq!(answer, "Exact\n");
}

/// The operator of `lib2::R` is found by argument-dependent lookup and
/// does not move; the directive reaches `lib2`, whose moved declaration
/// has another name.
#[test]
fn clears_an_operator_that_does_not_move() {
    let src = format!(
        "{HEAD}namespace lib2 {{ struct R {{ int v; }}; bool operator==(const R &, const R &); int other(); }}
using namespace lib2;
bool tr = __is_trivially_equality_comparable(lib2::R);
"
    );
    let (answer, rows) = run("wp5437-adl", &[("use.cpp", &src)], &[(&["lib2"], "other")]);
    has_row(&rows, "type-query@use.cpp:11:11");
    assert_eq!(answer, "Exact\n");
}

/// A directive that does not reach `mason`.
#[test]
fn clears_a_directive_that_does_not_reach_the_operator() {
    let src = format!("{HEAD}namespace other {{ int k(); }}\nusing namespace other;\n{TRAITS}");
    let (answer, rows) = run("wp5437-unreached", &[("use.cpp", &src)], OPERATORS);
    has_row(&rows, "type-query@use.cpp:11:11");
    assert_eq!(answer, "Exact\n");
}

/// A trait looks its operators up from the scope it is evaluated in, so
/// a directive in a block reaches a trait later in the block (the
/// `static_assert` shows `mason::operator<=>` was found).
#[test]
fn gaps_a_trait_after_a_block_scope_directive() {
    let src = format!(
        "{HEAD}bool f() {{ using namespace mason; static_assert(__builtin_lt_synthesizes_from_spaceship(lib::P, lib::P)); return true; }}\n"
    );
    let (answer, rows) = run("wp5437-block", &[("use.cpp", &src)], OPERATORS);
    assert_eq!(answer, "Unknown\n  TokenLess(type-query @use.cpp:9:49) ImplicitLookup\n");
    has_row(&rows, "type-query@use.cpp:9:49");
}

/// The row records no scope, so a trait after the directive that its
/// scope does not see is read as a lookup that may have used it, as for
/// the comparison anchors of WP-5436 (the `static_assert` shows the
/// lookup found nothing through `inner`'s directive).
#[test]
fn over_gaps_a_trait_outside_the_directive_scope() {
    let src = format!(
        "{HEAD}namespace inner {{ using namespace mason; }}
static_assert(!__builtin_lt_synthesizes_from_spaceship(lib::P, lib::P));
"
    );
    let (answer, rows) = run("wp5437-unseen", &[("use.cpp", &src)], OPERATORS);
    assert_eq!(answer, "Unknown\n  TokenLess(type-query @use.cpp:10:16) ImplicitLookup\n");
    has_row(&rows, "type-query@use.cpp:10:16");
}

/// A trait that looks nothing up records no row: built-in comparisons of
/// scalars, and `__is_invocable` on an object of the member's class or a
/// pointer to one (whose `*` is built in).
#[test]
fn records_no_row_for_a_trait_without_operator_lookups() {
    let (answer, rows) = run(
        "wp5437-scalar",
        &[(
            "use.cpp",
            &source(
                "",
                "bool te = __is_trivially_equality_comparable(int);
bool tl = __builtin_lt_synthesizes_from_spaceship(int, long);
bool ti = __is_invocable(int lib::P::*, lib::P &);
bool tp = __is_invocable(int lib::P::*, lib::P *);
",
            ),
        )],
        OPERATORS,
    );
    no_type_query(&rows);
    assert_eq!(answer, "Exact\n");
}
