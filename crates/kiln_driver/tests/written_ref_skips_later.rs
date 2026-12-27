//! A place in a requirement behind one that failed reads `unknown`, whatever
//! the failure is and whatever the place is (spec/ast.md §18.14.15, WP-6223).
//! No place has the reserved word `later-requirement`: the last test has
//! programs in which a supported compiler instantiates a later requirement.

#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;

use scratch::scratch;

const UNKNOWN: &str = "unknown";

/// `hit` and `Inj` are what a compiler that goes on instantiates.
const COMMON: &str = "\
struct Tag {};
constexpr int flag(Tag);
template <class T> struct K { friend constexpr int flag(Tag) { return 1; } };
namespace acme { int hit(const K<int> &); struct E {}; struct G { using nope = int; }; }
int hit(...);
template <class T> struct Inj { friend constexpr int flag(Tag) { return 1; } };
template <class T, class U> concept Is = true;
template <class T> concept Yes = true;
template <class T> using cref = const T &;
template <class T> struct Id { using t = T; };
template <class T> concept Z = requires { sizeof(T[0]); };
template <class T> struct Tr { using t = int; struct In {}; };
template <Z T> struct Tr<T> { using t = const char *; int nope; struct In { int nope; }; };
";

/// `remove_reference` as a standard library writes it, for a namespace.
const TRAIT: &str = "\
{ inline namespace v { template <class T> struct remove_reference { using type = T; };
template <class T> struct remove_reference<T &> { using type = T; }; }
template <class T> using remove_reference_t = typename remove_reference<T>::type; }
";

/// The dump with keys of `source`, written to `dir`.
fn dump(tag: &str, dir: &Path, source: &str, level: u32) -> String {
    fs::write(dir.join("t.cpp"), source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
        .current_dir(dir)
        .args(["--driver-mode=g++", "--target=aarch64-unknown-linux-gnu", "-std=c++20", "-w"])
        .args(["-fsyntax-only", "-fkiln-written-ref-keys", "-fkiln-dump-written-refs"])
        .arg(format!("-fclang-compat={level}"))
        .arg("t.cpp")
        .output()
        .unwrap();
    assert!(out.status.success(), "{tag}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

/// The skipped places of the keys of `source` whose text starts with `of`:
/// the token that stands there and its word, in the order of the text. Also
/// checks that no such key is certified, that the counts of the words add up
/// and that `later-requirement` stands nowhere in the dump.
fn places(tag: &str, source: &str, level: u32, of: &str) -> Vec<(String, String)> {
    let dump = dump(tag, &scratch(&format!("skips-later-{tag}-{level}")), source, level);
    let lines: Vec<&str> = source.lines().collect();
    let mut found = Vec::new();
    let mut counted = 0;
    assert!(!dump.contains("later-requirement"), "{tag}, level {level}: {dump}");
    for line in dump.lines().filter_map(|l| l.strip_prefix("keys  key=")) {
        if !line.starts_with(of) {
            continue;
        }
        assert!(!line.contains(" rows=") || line.ends_with(" cert=0"), "{tag}: {line}");
        if let Some((_, r)) = line.split_once(" skipped-reason=") {
            counted += r.rsplit_once(':').unwrap().1.parse::<usize>().unwrap();
        }
        let Some((_, at)) = line.split_once(" skipped-at=") else { continue };
        let (at, word) = at.split_once(" reason=").unwrap();
        // Where the check stopped is `written_ref_stops.rs`'s.
        let word = word.split_once(" after=").map_or(word, |x| x.0);
        let (row, column) = at.split_once(':').unwrap();
        let (row, column): (usize, usize) = (row.parse().unwrap(), column.parse().unwrap());
        let text = &lines[row - 1][column - 1..];
        let name = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let first = text.chars().next().unwrap();
        let token: String =
            text.chars().take_while(|&c| name(c) == name(first) && c != ' ' && c != '(').collect();
        found.push(((row, column), token, word.to_owned()));
    }
    assert_eq!(counted, found.len(), "{tag}, level {level}: {dump}");
    found.sort();
    found.into_iter().map(|(_, token, word)| (token, word)).collect()
}

/// A program: its name, its text, the keys looked at and the places wanted.
type Program<'a> = (&'a str, String, &'a str, Places<'a>);

/// Tokens and their words.
type Places<'a> = &'a [(&'a str, &'a str)];

fn check(programs: &[Program<'_>]) {
    let mut wrong = String::new();
    for (tag, text, of, want) in programs {
        for level in [19, 22] {
            let found = places(tag, &format!("{COMMON}{text}\n"), level, of);
            let found: Vec<(&str, &str)> = found.iter().map(|(t, w)| (&t[..], &w[..])).collect();
            if found != *want {
                let _ = writeln!(wrong, "{tag}, level {level}: {found:?}, wanted {want:?}");
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// `bool x = C<args>` with a concept `C<class T>` of that text.
fn concept(text: &str) -> String {
    format!("template <class T> concept C = {text};\nbool x = C<acme::E>;")
}

/// Every kind of requirement behind a failed one, and the comparisons of
/// `<concepts>` of libstdc++ 13 for an integer and a pointer.
#[test]
fn a_later_requirement_reads_unknown() {
    let compared = |ops: &[&str]| {
        let mut text = String::from(
            "template <class T, class U> concept C = requires (cref<T> t, cref<U> u) {",
        );
        for op in ops {
            let _ = write!(text, " {{ {op} }} -> Yes;");
        }
        text + " };\nbool x = C<unsigned long, const char *>;"
    };
    let programs: Vec<Program<'_>> = vec![
        (
            "eq",
            "template <class A, class B> concept eq = requires (const A &a, const B &b) \
             { a == b; b != a; };\nbool x = eq<unsigned long, const char *>;"
                .to_owned(),
            "sat:eq",
            &[("!=", UNKNOWN)],
        ),
        (
            "weakly",
            compared(&["t == u", "t != u", "u == t", "u != t"]),
            "sat:C@",
            &[("!=", UNKNOWN), ("==", UNKNOWN), ("!=", UNKNOWN)],
        ),
        (
            "kinds",
            concept(
                "requires (T t) { T::nope; hit(t); typename T::ty; { t.m } noexcept -> \
                 Is<decltype(hit(t))>; requires T::ok; requires requires { t.in; }; }",
            ),
            "sat:C@",
            &[
                ("hit", UNKNOWN),
                ("ty", UNKNOWN),
                ("m", UNKNOWN),
                ("hit", UNKNOWN),
                ("ok", UNKNOWN),
                ("in", UNKNOWN),
            ],
        ),
        // Behind the inner stop and behind the outer one.
        (
            "nested",
            concept("requires (T t) { requires requires { T::nope; hit(t); }; t.b; }"),
            "sat:C@",
            &[("hit", UNKNOWN), ("b", UNKNOWN)],
        ),
        // The rest of the failed requirement: g++ goes on to `hit`, and in the
        // second program clang does.
        (
            "rest_gcc",
            concept("requires (T t) { T::nope + hit(t); t.b; }"),
            "sat:C@",
            &[("+", UNKNOWN), ("hit", UNKNOWN), ("b", UNKNOWN)],
        ),
        (
            "rest_clang",
            concept("requires (T t) { { T::nope } -> Is<decltype(hit(t))>; t.b; }"),
            "sat:C@",
            &[("hit", UNKNOWN), ("b", UNKNOWN)],
        ),
    ];
    check(&programs);
}

/// `x = C<acme::E, arg>` with the requirements `text; hit(x);` for a
/// parameter `X x` and those of `params`, of which `T` is `arg` and `U` a
/// pointer.
fn beside(before: &str, params: &str, text: &str, arg: &str) -> String {
    format!(
        "{before}template <class X, class T, class U> concept C = requires (X x{params}) \
         {{ {text}; hit(x); }};\nbool x = C<acme::E, {arg}, const char *>;"
    )
}

/// One program for each failure at which g++ 13, 14 and 16.1 and clang 19 and
/// 22 all stop: a name that is not found and a comparison of a number with a
/// pointer. And one for each of these: no viable function or operator, a
/// deleted function, an ambiguous call, an unsatisfied return constraint,
/// `noexcept` or nested requirement, and a cast, a `new`, a `sizeof` and a
/// subscript that are not valid.
#[test]
fn behind_every_kind_of_failure_reads_unknown() {
    let others = "\
template <class T> auto g(T) -> decltype(sizeof(T[0]), 0);
template <class T> auto operator==(T, T) -> decltype(sizeof(T[0]), true);
template <class T> void del(T) = delete;
template <class T> void amb(T, long); template <class T> void amb(T, char);
";
    let trait_of = |ns: &str| format!("namespace {ns} {TRAIT}");
    let std = "const std::remove_reference_t<T> &t, const std::remove_reference_t<U> &u";
    let type_of = "const typename std::remove_reference<T>::type &t, U u";
    let programs: Vec<(&str, String)> = vec![
        ("name", beside("", "", "T::nope", "acme::E")),
        ("type", beside("", "", "typename T::nope", "acme::E")),
        ("member", beside("", ", T t", "t.nope", "acme::E")),
        ("callee", beside("", ", T &t", "t.nope()", "acme::E")),
        ("base", beside("typedef acme::E En; struct B : En {};\n", ", T t", "t.nope", "B")),
        ("name_int", beside("", "", "T::nope", "int")),
        ("type_int", beside("", "", "typename T::nope", "int")),
        ("member_int", beside("", ", T t", "t.nope", "int")),
        ("name_enum", beside("enum En {};\n", "", "T::nope", "En")),
        ("opaque_enum", beside("enum class En : int;\n", "", "T::nope", "En")),
        ("enum_in_class", beside("struct S { enum class En { a }; };\n", "", "T::nope", "S::En")),
        ("compared", beside("", ", const T &t, U u", "t == u", "unsigned long")),
        ("ordered", beside("", ", T t, U u", "(u >= t)", "bool")),
        ("three_way", beside("", ", T t, U u", "t <=> u", "double")),
        ("std_alias", beside(&trait_of("std"), &format!(", {std}"), "t == u", "unsigned long")),
        ("std_type", beside(&trait_of("std"), &format!(", {type_of}"), "t < u", "int")),
        ("viable", beside(others, "", "g(x)", "int")),
        ("operator", beside(others, "", "x == x", "int")),
        ("deleted", beside(others, "", "del(x)", "int")),
        ("ambiguous", beside(others, "", "amb(x, 1)", "int")),
        ("return", beside("", "", "{ X() } -> Z", "int")),
        ("noexcept", beside("", ", T t", "{ hit(t) } noexcept", "acme::E")),
        ("nested_value", beside("", "", "requires sizeof(X) == 77", "int")),
        ("cast", beside("", "", "static_cast<int *>(x)", "int")),
        ("new", beside("", "", "new T(1, 2, 3)", "acme::E")),
        ("sizeof", beside("", "", "sizeof(T[0])", "acme::E")),
        ("subscript", beside("", ", T t", "t[0]", "acme::E")),
        ("builtin", beside("", ", __remove_cvref(T) t, U u", "t != u", "int")),
    ];
    let mut programs: Vec<Program<'_>> =
        programs.iter().map(|(n, p)| (*n, p.clone(), "sat:C@", UNKNOWN_HIT)).collect();
    // The lookup of `-` is of the failed requirement.
    programs.push((
        "argument",
        beside("", "", "hit(-T::nope)", "acme::E"),
        "sat:C@",
        &[("-", UNKNOWN), ("hit", UNKNOWN)],
    ));
    check(&programs);
}

const UNKNOWN_HIT: Places<'_> = &[("hit", UNKNOWN)];

/// Programs in which g++ or clang instantiates a class (`Iv` or `Inj`) that
/// a later requirement asks for, although the first requirement failed: at the
/// definition of the concept, or because `nope` exists for g++. Each showed
/// that a rule for `later-requirement` was wrong
/// (docs/design/wp-6223-later-requirement.md).
#[test]
fn a_later_requirement_that_a_compiler_reaches_reads_unknown() {
    let before = "\
template <class T> struct Iv { friend constexpr int flag(Tag) { return 1; } static constexpr int v = 1; };
template <class T, class U = int, int N = Iv<U>::v> struct Default {};
struct Lit { int i; template <class U> constexpr Lit(U) : i(Iv<U>::v) {} };
template <class T, Lit L> struct Value {};
template <class T> constexpr auto vt = [] { enum class En { a }; return En::a; }();
template <Z T> constexpr auto vt<T> = [] { enum class En { nope }; return En::nope; }();
template <class U> auto make(U &&) { return Iv<U>(); }
";
    let whole: Places<'_> = &[("requires", UNKNOWN)];
    let programs: Vec<Program<'_>> = vec![
        ("default_argument", concept("requires { T::nope; sizeof(Default<T>); }"), "sat:C@", whole),
        (
            "class_type_literal",
            concept("requires { T::nope; sizeof(Value<T, 5>); }"),
            "sat:C@",
            whole,
        ),
        (
            "not_dependent_for_gcc",
            concept("requires { T::nope; sizeof(Inj<decltype(Yes<T>)>); }"),
            "sat:C@",
            whole,
        ),
        (
            "enum_in_closure",
            "template <class X, class T> concept C = requires { T::nope; sizeof(Inj<X>); };\n\
             bool x = C<acme::E, __remove_cv(decltype(vt<acme::E>))>;"
                .to_owned(),
            "sat:C@",
            whole,
        ),
        ("own_parameter", concept("requires (T t, int i) { T::nope; make(i); }"), "sat:C@", whole),
    ];
    let programs: Vec<Program<'_>> =
        programs.into_iter().map(|(n, p, k, w)| (n, format!("{before}{p}"), k, w)).collect();
    check(&programs);
}
