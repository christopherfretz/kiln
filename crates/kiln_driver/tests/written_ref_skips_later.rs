//! The word `later-requirement` (spec/ast.md §18.14.15, WP-6223): given to a
//! place in a requirement behind the one a requires-expression stopped at,
//! and to nothing else. Above all not to the rest of the failed requirement,
//! where g++ and clang go on.

#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::fs;
use std::process::Command;

use scratch::scratch;

const LATER: &str = "later-requirement";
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
";

/// The skipped places of the keys of `source` whose text starts with `of`:
/// the token that stands there and its word, in the order of the text. Also
/// checks that no such key is certified and that the counts of the words add
/// up.
fn places(tag: &str, source: &str, level: u32, of: &str) -> Vec<(String, String)> {
    let dir = scratch(&format!("skips-later-{tag}-{level}"));
    fs::write(dir.join("t.cpp"), source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
        .current_dir(&dir)
        .args(["--driver-mode=g++", "--target=aarch64-unknown-linux-gnu", "-std=c++20", "-w"])
        .args(["-fsyntax-only", "-fkiln-written-ref-keys", "-fkiln-dump-written-refs"])
        .arg(format!("-fclang-compat={level}"))
        .arg("t.cpp")
        .output()
        .unwrap();
    assert!(out.status.success(), "{tag}: {}", String::from_utf8_lossy(&out.stderr));
    let dump = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = source.lines().collect();
    let mut found = Vec::new();
    let mut counted = 0;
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
type Program<'a> = (&'a str, String, &'a str, &'a [(&'a str, &'a str)]);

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

/// Every kind of requirement behind the failed one, and every way in which
/// one can stand there.
#[test]
fn a_later_requirement_has_the_word() {
    // Reduced from <concepts> of libstdc++ 13: `__weakly_eq_cmp_with` and
    // `__partially_ordered_with` for an integer and a pointer.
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
            &[("!=", LATER)],
        ),
        (
            "weakly",
            compared(&["t == u", "t != u", "u == t", "u != t"]),
            "sat:C@",
            &[("!=", LATER), ("==", LATER), ("!=", LATER)],
        ),
        (
            "ordered",
            compared(&["t < u", "t > u", "t <= u", "t >= u", "u < t", "u > t", "u <= t", "u >= t"]),
            "sat:C@",
            &[
                (">", LATER),
                ("<=", LATER),
                (">=", LATER),
                ("<", LATER),
                (">", LATER),
                ("<=", LATER),
                (">=", LATER),
            ],
        ),
        (
            "kinds",
            concept(
                "requires (T t) { T::nope; hit(t); typename T::ty; { t.m } noexcept -> \
                 Is<decltype(hit(t))>; requires T::ok; requires requires { t.in; }; }",
            ),
            "sat:C@",
            &[
                ("hit", LATER),
                ("ty", LATER),
                ("m", LATER),
                ("hit", LATER),
                ("ok", LATER),
                ("in", LATER),
            ],
        ),
        // Without a dependent name of its own.
        ("plain", concept("requires { T::nope; sizeof(Inj<T>); }"), "sat:C@", &[("Inj", LATER)]),
        // Without any parameter.
        ("bare", concept("requires { T::nope; sizeof(int); }"), "sat:C@", &[("sizeof", LATER)]),
        ("negated", concept("!requires (T t) { T::nope; hit(t); }"), "sat:C@", &[("hit", LATER)]),
        (
            "function",
            "template <class T> requires (!requires (T t) { T::nope; hit(t); }) int f(T);\n\
             int f(...);\nint x = f(acme::E());"
                .to_owned(),
            "sat:f",
            &[("hit", LATER)],
        ),
        // What the other compilers accept there is no matter: kiln stops.
        (
            "accepted",
            concept("requires (T t) { alignof(typename Id<int(T)>::t); hit(t); }"),
            "sat:C@",
            &[("hit", LATER)],
        ),
        // Two stops of one key, and one inside the other.
        (
            "two",
            concept("requires (T t) { T::nope; hit(t); } || requires (T t) { t.a; t.b; }"),
            "sat:C@",
            &[("hit", LATER), ("b", LATER)],
        ),
        (
            "nested",
            concept("requires (T t) { requires requires { T::nope; hit(t); }; t.b; }"),
            "sat:C@",
            &[("hit", LATER), ("b", LATER)],
        ),
    ];
    check(&programs);
}

/// The rest of the failed requirement is `unknown`, with or without a later
/// one: g++ goes on in `gcc`, clang in `clang`, and the value of a program
/// depends on it.
#[test]
fn the_rest_of_the_failed_requirement_has_no_word() {
    let programs: Vec<Program<'_>> = vec![
        (
            "gcc",
            concept("requires (T t) { T::nope + hit(t); }"),
            "sat:C@",
            &[("+", UNKNOWN), ("hit", UNKNOWN)],
        ),
        (
            "clang",
            concept("requires (T t) { { T::nope } -> Is<decltype(hit(t))>; }"),
            "sat:C@",
            &[("hit", UNKNOWN)],
        ),
        (
            "gcc_before",
            concept("requires (T t) { T::nope + hit(t); hit(t); }"),
            "sat:C@",
            &[("+", UNKNOWN), ("hit", UNKNOWN), ("hit", LATER)],
        ),
        (
            "clang_before",
            concept("requires (T t) { { T::nope } -> Is<decltype(hit(t))>; hit(t); }"),
            "sat:C@",
            &[("hit", UNKNOWN), ("hit", LATER)],
        ),
        // Without a dependent name of its own (`Is<Inj<T>>`) it is a place by
        // itself: the later requirement alone would hide it.
        (
            "plain_before",
            concept("requires (T t) { { T::nope } -> Is<Inj<T>>; hit(t); }"),
            "sat:C@",
            &[("Is", UNKNOWN), ("hit", LATER)],
        ),
        (
            "plain_both",
            concept("requires { { T::nope } -> Is<Inj<T>>; sizeof(Inj<T>); }"),
            "sat:C@",
            &[("Is", UNKNOWN), ("Inj", LATER)],
        ),
        (
            "nested_beside",
            concept(
                "requires (T t) { requires requires { T::nope; hit(t); } && \
                 (sizeof(Inj<T>) > 0); t.b; }",
            ),
            "sat:C@",
            &[("hit", LATER), ("Inj", UNKNOWN), ("b", LATER)],
        ),
    ];
    check(&programs);
}

/// Where the word is not given although the place stands in a later
/// requirement.
#[test]
fn a_place_that_is_not_proved_has_no_word() {
    let programs: Vec<Program<'_>> = vec![
        (
            "parameter",
            concept("requires (T t, typename T::nope u) { hit(t); }"),
            "sat:C@",
            &[("hit", UNKNOWN)],
        ),
        // Another element of the pack can go further.
        (
            "fold",
            "template <class... T> concept C = (requires (T t) { typename T::nope; hit(t); t.b; } \
             || ...);\nbool x = C<acme::E, acme::G>;"
                .to_owned(),
            "sat:C@",
            &[("hit", UNKNOWN), ("b", UNKNOWN)],
        ),
        (
            "lambda",
            concept("!([]<class U>(U) { return requires { typename U::nope; hit(T{}); }; }(1))"),
            "sat:C@",
            &[("hit", UNKNOWN)],
        ),
        (
            "friend",
            "template <class T> struct S { template <class U> requires (!requires \
             { typename U::nope; hit(T{}); }) friend int fr(S, U) { return 0; } };\n\
             int x = fr(S<acme::E>{}, 1);"
                .to_owned(),
            "sat:S<acme::E>::fr",
            &[("hit", UNKNOWN)],
        ),
        (
            "member",
            "template <class T> struct S { template <class U> requires (!requires \
             { typename U::nope; hit(T{}); }) int f(U) { return 0; } };\n\
             int x = S<acme::E>{}.f(1);"
                .to_owned(),
            "sat:S<acme::E>::f",
            &[("hit", UNKNOWN)],
        ),
        // The macro text beside the failure is in no line (§18.14.15, "Known
        // false certificates", point 1), so nothing may read as complete.
        (
            "macro",
            format!(
                "#define SZ(a) sizeof(a)\n{}",
                concept("requires (T t) { T::nope + SZ(Inj<T>); hit(t); }")
            ),
            "sat:C@",
            &[("+", UNKNOWN), ("hit", UNKNOWN)],
        ),
    ];
    check(&programs);
}
