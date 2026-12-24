//! The word `later-requirement` (spec/ast.md §18.14.15, WP-6223): given to a
//! place in a requirement behind the one a requires-expression stopped at,
//! and to nothing else. Above all not to the rest of the failed requirement,
//! where g++ and clang go on. And the lines `skipped-after=`, which say at
//! which requirement the check stopped.

#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::fs;
use std::process::Command;

use scratch::scratch;

const LATER: &str = "later-requirement";
const UNKNOWN: &str = "unknown";
/// A program of which every requirement is satisfied.
const ALL: &str = "stop_flip_all";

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
/// the token that stands there and its word, in the order of the text.
fn places(tag: &str, source: &str, level: u32, of: &str) -> Vec<(String, String)> {
    let (places, _) = places_and_stops(tag, source, level, of);
    places.into_iter().map(|(token, word, _)| (token, word)).collect()
}

/// A skipped place: its token, its word and the stop it stands behind; and
/// a stop: its token and its number, as `token#number`.
type Lines = (Vec<(String, String, Option<String>)>, Vec<String>);

/// [`places`] with their stops, and the stops of the keys. Also checks that
/// no such key is certified, that the counts of the words add up, and that
/// the places name just the stops of the key.
fn places_and_stops(tag: &str, source: &str, level: u32, of: &str) -> Lines {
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
    let token = |at: &str| {
        let (row, column) = at.split_once(':').unwrap();
        let (row, column): (usize, usize) = (row.parse().unwrap(), column.parse().unwrap());
        let text = &lines[row - 1][column - 1..];
        let name = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let first = text.chars().next().unwrap();
        let token: String =
            text.chars().take_while(|&c| name(c) == name(first) && c != ' ' && c != '(').collect();
        ((row, column), token)
    };
    let stop_of = |text: &str| {
        let (at, number) = text.split_once('#').unwrap();
        let (at, token) = token(at);
        (at, format!("{token}#{number}"))
    };
    let mut found = Vec::new();
    let (mut stops, mut named) = (Vec::new(), Vec::new());
    let mut counted = 0;
    for line in dump.lines().filter_map(|l| l.strip_prefix("keys  key=")) {
        if !line.starts_with(of) {
            continue;
        }
        assert!(
            !line.contains(" rows=") || line.ends_with(" cert=0") || tag == ALL,
            "{tag}: {line}"
        );
        if let Some((_, r)) = line.split_once(" skipped-reason=") {
            counted += r.rsplit_once(':').unwrap().1.parse::<usize>().unwrap();
        }
        if let Some((_, stop)) = line.split_once(" skipped-after=") {
            stops.push(stop_of(stop));
        }
        let Some((_, at)) = line.split_once(" skipped-at=") else { continue };
        let (at, word) = at.split_once(" reason=").unwrap();
        let (word, after) = word.split_once(" after=").map_or((word, None), |x| (x.0, Some(x.1)));
        let after = after.map(stop_of);
        named.extend(after.clone());
        let (at, token) = token(at);
        found.push((at, token, word.to_owned(), after.map(|x| x.1)));
    }
    assert_eq!(counted, found.len(), "{tag}, level {level}: {dump}");
    for v in [&mut stops, &mut named] {
        v.sort();
        v.dedup();
    }
    assert_eq!(stops, named, "{tag}, level {level}: {dump}");
    found.sort();
    (
        found.into_iter().map(|(_, token, word, after)| (token, word, after)).collect(),
        stops.into_iter().map(|x| x.1).collect(),
    )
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

/// A program: its name, its text, the keys looked at, the stops wanted and
/// the stop of each place.
type Stopped<'a> = (&'a str, String, &'a str, &'a [&'a str], &'a [(&'a str, Option<&'a str>)]);

/// The key names the requirement at which the check stopped by the place of
/// its first token and its number, and each place says behind which one it
/// stands.
#[test]
fn a_key_says_where_the_check_stopped() {
    let programs: Vec<Stopped<'_>> = vec![
        (
            "stop_eq",
            "template <class A, class B> concept eq = requires (const A &a, const B &b) \
             { a == b; b != a; };\nbool x = eq<unsigned long, const char *>;"
                .to_owned(),
            "sat:eq",
            &["a#1"],
            &[("!=", Some("a#1"))],
        ),
        // The rest of the failed requirement stands behind the stop too,
        // also when it is the last one.
        (
            "stop_rest",
            concept("requires (T t) { sizeof(T); T::nope + hit(t); }"),
            "sat:C@",
            &["T#2"],
            &[("+", Some("T#2")), ("hit", Some("T#2"))],
        ),
        // Behind `{` and `requires`, and at `typename`.
        (
            "stop_kinds",
            concept(
                "requires (T t) { { t.a } noexcept; t.b; } || requires { sizeof(T); \
                 typename T::c; T::d; } || requires { requires T::e; T::f; }",
            ),
            "sat:C@",
            &["t#1", "typename#2", "T#1"],
            &[("b", Some("t#1")), ("d", Some("typename#2")), ("f", Some("T#1"))],
        ),
        // A requirement that is a requires-expression failed where that one
        // stopped, with or without something behind it in there.
        (
            "stop_nested",
            concept("requires (T t) { sizeof(T); requires (requires { sizeof(t); T::n; }); t.b; }"),
            "sat:C@",
            &["T#2"],
            &[("b", Some("T#2"))],
        ),
        (
            "stop_nested_more",
            concept("requires (T t) { requires requires { T::n; hit(t); }; t.b; }"),
            "sat:C@",
            &["T#1"],
            &[("hit", Some("T#1")), ("b", Some("T#1"))],
        ),
        // One inside a longer requirement is a stop of its own.
        (
            "stop_nested_beside",
            concept(
                "requires (T t) { sizeof(T); requires !!requires { T::n; hit(t); } && \
                 (sizeof(Inj<T>) > 0); t.b; }",
            ),
            "sat:C@",
            &["!!#2", "T#1"],
            &[("hit", Some("T#1")), ("Inj", Some("!!#2")), ("b", Some("!!#2"))],
        ),
        // A parameter failed: the start, and no requirement's number.
        (
            "stop_parameter",
            concept("requires (T t, typename T::nope u) { hit(t); }"),
            "sat:C@",
            &["requires#0"],
            &[("hit", Some("requires#0"))],
        ),
        // The body of a lambda is checked by itself, not under this key.
        (
            "stop_lambda",
            concept("!([]<class U>(U) { return requires { typename U::nope; hit(T{}); }; }(1))"),
            "sat:C@",
            &[],
            &[("hit", None)],
        ),
        // A place outside the requires-expression is behind that operand.
        (
            "stop_outside",
            concept("requires (T t) { T::nope; hit(t); } && Yes<Inj<T>>"),
            "sat:C@",
            &["requires#1", "T#1"],
            &[("hit", Some("T#1")), ("Yes", Some("requires#1"))],
        ),
    ];
    stops_are(&programs);
}

/// Checks the places of each program with their stops, and the stops.
fn stops_are(programs: &[Stopped<'_>]) {
    let mut wrong = String::new();
    for (tag, text, of, want_stops, want) in programs {
        for level in [19, 22] {
            let (found, stops) = places_and_stops(tag, &format!("{COMMON}{text}\n"), level, of);
            let found: Vec<(&str, Option<&str>)> =
                found.iter().map(|(t, _, a)| (&t[..], a.as_deref())).collect();
            if found != *want || stops != *want_stops {
                let _ = writeln!(wrong, "{tag}, level {level}: {stops:?} {found:?}");
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// A place behind a false `&&` names the operand that made the conjunction
/// false, with its number among the operands of the constraint as written.
#[test]
fn a_key_names_the_operand_that_failed() {
    let head = "template <class T> concept No = sizeof(T) == 99;\n\
                template <class T> concept No2 = sizeof(T) == 98;\n\
                template <class T> concept Both = No2<T> && Yes<T>;\n\
                #define FAILS(T) No<T>\n";
    let of = |text: &str| format!("{head}{}", concept(text));
    let f = |text: &str| format!("{head}{text}\nint f(...);\nint x = f(1);");
    let programs: Vec<Stopped<'_>> = vec![
        (
            "operand_first",
            of("No<T> && Yes<T> && sizeof(T) == 4"),
            "sat:C@",
            &["No#1"],
            &[("Yes", Some("No#1")), ("sizeof", Some("No#1"))],
        ),
        (
            "operand_second",
            of("Yes<T> && No<T> && sizeof(T) == 4"),
            "sat:C@",
            &["No#2"],
            &[("sizeof", Some("No#2"))],
        ),
        // Through parentheses; a negation is one operand.
        (
            "operand_not",
            of("(Yes<T> && (!Yes<T>)) && sizeof(T) == 4"),
            "sat:C@",
            &["!#2"],
            &[("sizeof", Some("!#2"))],
        ),
        // The last operand of a disjunction that does not hold.
        (
            "operand_or",
            of("(No<T> || No2<T>) && Yes<T>"),
            "sat:C@",
            &["No2#2"],
            &[("Yes", Some("No2#2"))],
        ),
        // Two operands that failed, each with a place behind it.
        (
            "operand_two",
            of("((No<T> && Yes<T>) || No2<T>) && sizeof(T) == 4"),
            "sat:C@",
            &["No#1", "No2#3"],
            &[("Yes", Some("No#1")), ("sizeof", Some("No2#3"))],
        ),
        // A concept-id is one operand, and the key of its concept has a
        // number of its own.
        (
            "operand_concept",
            of("Yes<T> && Both<T> && sizeof(T) == 4"),
            "sat:C@",
            &["Both#2"],
            &[("sizeof", Some("Both#2"))],
        ),
        (
            "operand_in_concept",
            of("Yes<T> && Both<T> && sizeof(T) == 4"),
            "sat:Both@",
            &["No2#1"],
            &[("Yes", Some("No2#1"))],
        ),
        // A place behind a true `||` is behind no failure.
        (
            "operand_true_or",
            of("(Yes<T> || sizeof(T) == 4) && No<T> && sizeof(T) == 1"),
            "sat:C@",
            &["No#3"],
            &[("sizeof", None), ("sizeof", Some("No#3"))],
        ),
        // A requirement, and an operand behind its expression.
        (
            "operand_requires",
            of("Yes<T> && requires (T t) { T::nope; hit(t); } && sizeof(T) == 4"),
            "sat:C@",
            &["requires#2", "T#1"],
            &[("hit", Some("T#1")), ("sizeof", Some("requires#2"))],
        ),
        // A fold is one operand; its first token is the parenthesis.
        (
            "operand_fold",
            format!(
                "{head}template <class... T> concept C = (No<T> && ...) && (sizeof...(T) == 2);\n\
                  bool x = C<int, int>;"
            ),
            "sat:C@",
            &["#1"],
            &[("sizeof", Some("#1"))],
        ),
        // The operand that failed is written by a macro: its place is there.
        (
            "operand_macro",
            of("FAILS(T) && sizeof(T) == 4"),
            "sat:C@",
            &["No#1"],
            &[("sizeof", Some("No#1"))],
        ),
        // The constraint of a parameter, the clause behind the head and the
        // trailing one, in this order.
        (
            "operand_parameter",
            f("template <No T> requires Yes<T> int f(T) requires (sizeof(T) == 4);"),
            "sat:f@",
            &["No#1"],
            &[("Yes", Some("No#1")), ("sizeof", Some("No#1"))],
        ),
        (
            "operand_clause",
            f("template <Yes T> requires Yes<T> && No<T> int f(T) requires (sizeof(T) == 4);"),
            "sat:f@",
            &["No#3"],
            &[("sizeof", Some("No#3"))],
        ),
        (
            "operand_trailing",
            f("template <Yes T> requires Yes<T> int f(T) requires No<T> && (sizeof(T) == 4);"),
            "sat:f@",
            &["No#3"],
            &[("sizeof", Some("No#3"))],
        ),
    ];
    stops_are(&programs);
}

/// The concepts of the cases below, in which `G` has what `E` lacks.
const CASES: &str = "\
struct E {};
struct G { using n = int; int a, b; };
struct A { int a; };
template <class T> struct Inj { int x; };
template <class T> concept Yes = true;
#define SZ(a) sizeof(a)
#define ALL(T, t) { SZ(T); T::n; t.b; }
template <class T> concept Named = requires (T t) { sizeof(T); T::n; t.b; };
template <class T> concept Over = Yes<T> && Named<T>;
template <class T> concept Conj = Yes<T> && requires (T t) { sizeof(T); T::n; t.b; };
template <class T> concept Nest = requires (T t) { sizeof(T); requires requires { t.a; }; t.b; };
template <class... T> concept Fold = (requires (T t) { typename T::n; t.b; } && ...);
template <class... T> concept Pack = requires (T... t) { sizeof...(T); (t.a + ...); (t.b + ...); };
template <class T> concept Mac = requires (T t) { SZ(int); T::n; t.b; };
template <class T> concept MacName = requires (T t) { SZ(T); T::n; t.b; };
template <class T> concept MacAll = requires (T t) ALL(T, t);
template <class... T> concept Apart = (requires (T t) { t.a; T::n; t.b; } || ...);
template <class T> concept Param = requires (T t, typename T::n u) { t.a; t.b; };
template <class T> struct Mem {
  template <class U> requires requires (T t, U u) { sizeof(U); t.a; u.b; } static int mem(U);
};
template <class T> concept CallMem = requires (T t) { Mem<T>::mem(t); };
template <bool> struct Bool {};
template <class T> using Al = Bool<requires (T t) { sizeof(T); T::n; t.b; }>;
template <class T, bool B = requires (T t) { sizeof(T); T::n; t.b; }> struct Def {};
";
const CASES_USE: &str = "\
bool a = Over<E>, b = Conj<E>, c = Nest<E>, d = Fold<E, E>, e = Fold<G, E>;
bool f = Pack<E, E>, g = Mac<E>, h = MacName<E>, i = MacAll<E>, j = Apart<A, E>, k = Param<E>;
bool l = CallMem<E>;
Al<E> m;
Def<E> n;
";

/// The number of the stop in each kind of place a requires-expression can
/// have. It counts the requirements as they are written: a pack expansion in
/// one of them is one requirement, and so is one that a macro writes. An
/// edit that leaves the list alone leaves the number.
#[test]
fn the_number_counts_the_requirements_as_written() {
    // The key and the number in the `after=` of each place.
    let cases: [(&str, &[u32]); 15] = [
        // The key of the concept that names the other one skips nothing.
        ("sat:Over@", &[]),
        ("sat:Named@", &[2]),
        ("sat:Conj@", &[2]),
        // The inner requires-expression, whose one requirement failed.
        ("sat:Nest@", &[1]),
        // Two keys, for `E, E` and `G, E`: in each an element stopped at 1.
        ("sat:Fold@", &[1, 1]),
        // One element stopped at 2 and one at 1: the first requirement at
        // which any did.
        ("sat:Apart@", &[1, 1]),
        ("sat:Pack@", &[2, 2, 2, 2]),
        ("sat:Mac@", &[2]),
        ("sat:MacName@", &[2]),
        ("sat:MacAll@", &[2, 2]),
        // A parameter failed, so no requirement was checked.
        ("sat:Param@", &[0, 0]),
        ("sat:Mem", &[2]),
        ("alias:Al@", &[2]),
        ("default:Def@", &[2]),
        ("sat:Yes@", &[]),
    ];
    let edits = [
        (CASES.to_owned(), "as written"),
        (format!("struct Other {{}};\n\n\n{CASES}"), "moved"),
        (
            CASES.replace("concept Conj = Yes<T>", "concept Conj = Yes<T> && Yes<Inj<T>>"),
            "conjunct",
        ),
        (CASES.replace("sizeof(T); ", "sizeof(  Inj<T> ) >= sizeof(T); "), "another expression"),
    ];
    let dir = scratch("skips-later-numbers");
    for (text, what) in &edits {
        for level in ["19", "22"] {
            fs::write(dir.join("t.cpp"), format!("{text}{CASES_USE}")).unwrap();
            let lines = skip_lines(&dir, level, &[&DUMP, &["t.cpp"]]);
            for (key, want) in cases {
                let key = format!("keys  key={key}");
                let places: Vec<&String> = lines
                    .iter()
                    .filter(|l| l.starts_with(&key) && l.contains(" skipped-at="))
                    .collect();
                let numbers: Vec<u32> = places
                    .iter()
                    .filter_map(|l| l.split_once(" after=")?.1.split_once('#')?.1.parse().ok())
                    .collect();
                assert_eq!(numbers, want, "{what}, {key}, level {level}: {places:#?}");
                assert_eq!(places.len(), want.len(), "{what}, {key}: {places:#?}");
            }
        }
    }
}

/// A failed requirement that is a concept-id has no place of its own when
/// the concept was checked in full, and one when that check was cut short or
/// more than plain parameters is written.
#[test]
fn a_failed_concept_is_counted_when_its_check_was_cut_short() {
    let concepts = "struct E {};\ntemplate <class T> struct Inj { int x; };\n\
        template <class T> concept Full = requires { typename T::nope; };\n\
        template <class T> concept Cut = requires (T t) { typename T::nope; hit(t); };\n\
        template <class T> concept Over = Cut<T>;\n";
    // The requirements of `C` and the reasons of its places.
    let cases: [(&str, &[&str]); 8] = [
        ("requires Full<T>; t.b;", &[LATER]),
        ("requires (Full<T>); typename Inj<T>;", &[LATER]),
        ("requires Cut<T>; t.b;", &[UNKNOWN, LATER]),
        ("requires Over<T>; t.b;", &[UNKNOWN, LATER]),
        ("requires Full<Inj<T>>; t.b;", &[UNKNOWN, LATER]),
        ("requires Full<T> && Full<T>; t.b;", &[UNKNOWN, LATER]),
        // Nothing behind it counts, so the key would be a certificate.
        ("requires Full<T>;", &[UNKNOWN]),
        ("requires Cut<T>;", &[UNKNOWN]),
    ];
    let dir = scratch("skips-later-concept");
    for (body, want) in cases {
        for level in ["19", "22"] {
            let text = format!(
                "{concepts}template <class T> concept C = requires (T t) {{ {body} }};\n\
                 bool x = C<E>;\n"
            );
            fs::write(dir.join("t.cpp"), text).unwrap();
            let lines = skip_lines(&dir, level, &[&DUMP, &["t.cpp"]]);
            let found: Vec<&str> = lines
                .iter()
                .filter(|l| l.starts_with("keys  key=sat:C@") && l.contains(" skipped-at="))
                .map(|l| l.split_once(" reason=").unwrap().1.split(' ').next().unwrap())
                .collect();
            assert_eq!(found, want, "{body}, level {level}: {lines:#?}");
        }
    }
}

/// Nothing is said when nothing stands behind the failure, and the line
/// follows the failure when another requirement is the one that fails.
#[test]
fn the_stop_follows_the_failure() {
    let source = |members: &str| {
        format!(
            "struct A {{ {members} }};\ntemplate <class T> concept C = requires (T t) \
             {{ t.a; t.b; t.c; }};\nbool x = C<A>;\n"
        )
    };
    for level in [19, 22] {
        for (members, want) in [("", "t#1"), ("int a;", "t#2"), ("int b;", "t#1")] {
            let tag = format!("stop_flip_{want}{}", members.len());
            let (_, stops) = places_and_stops(&tag, &source(members), level, "sat:C@");
            assert_eq!(stops, [want], "{members}, level {level}");
        }
        let (_, stops) = places_and_stops(ALL, &source("int a, b, c;"), level, "sat:");
        assert!(stops.is_empty(), "{stops:?}");
    }
}

const DUMP: [&str; 2] = ["-fsyntax-only", "-fkiln-dump-written-refs"];

/// The sorted lines about skipped places that kiln prints for `args`.
fn skip_lines(dir: &std::path::Path, level: &str, args: &[&[&str]]) -> Vec<String> {
    let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
        .current_dir(dir)
        .args(["--driver-mode=g++", "--target=aarch64-unknown-linux-gnu", "-std=c++20", "-w"])
        .args(["-fkiln-written-ref-keys", &format!("-fclang-compat={level}")])
        .args(args.concat())
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let mut lines: Vec<String> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter(|l| l.starts_with("keys  ") && l.contains(" skipped"))
        .map(str::to_owned)
        .collect();
    lines.sort();
    lines
}

/// A precompiled header, a module file and a module image keep the stops,
/// position and number.
#[test]
fn stops_are_carried() {
    let text = format!(
        "{CASES}\
template <class T, class U> concept Is = true;
template <class T> concept C = requires (T t) {{ sizeof(T); {{ t.a }} -> Is<Inj<T>>; t.b; }}
  || requires {{ typename T::c; sizeof(Inj<T>); }};
template <class T> requires (!requires (T t) {{ t.a; t.b; }}) constexpr int f(T) {{ return 1; }}
inline bool own = C<E>;
inline int called() {{ return f(E()); }}
namespace in_header {{
{}}}
",
        CASES_USE
            .replace("bool ", "inline bool ")
            .replace("Al<E> m", "inline Al<E> m")
            .replace("Def<E> n", "inline Def<E> n")
    );
    let with_f = CASES_USE.replace("<E", "<F").replace(", E>", ", F>");
    let unit = format!(
        "struct F {{}};\nbool x = C<E>;\nbool y = C<F>;\nint z = f(F()) + f(E());\n\
         namespace with_e {{\n{CASES_USE}}}\nnamespace with_f {{\n{with_f}}}\n",
    );
    for level in ["19", "22"] {
        let dir = scratch(&format!("skips-stops-carried-{level}"));
        let file = |name: &str, text: &str| fs::write(dir.join(name), text).unwrap();
        let kiln = |args: &[&[&str]]| skip_lines(&dir, level, args);
        let count =
            |lines: &[String], what: &str| lines.iter().filter(|l| l.contains(what)).count();
        file("h.h", &text);
        file("u.cpp", &unit);
        let included = kiln(&[&DUMP, &["-include", "h.h", "u.cpp"]]);
        // For each of the two classes: two stops of `C`, one of `f`, and
        // one for each of the fifteen keys above that have one.
        assert_eq!(count(&included, " skipped-after="), 36, "{included:#?}");
        let _ = kiln(&[&["-x", "c++-header", "h.h", "-o", "h.pch"]]);
        let carried = kiln(&[&DUMP, &["-include-pch", "h.pch", "u.cpp"]]);
        assert_eq!(included, carried, "precompiled header, level {level}");

        // The same lines in both forms, so that the positions agree.
        file("m.cppm", &format!("\n\n{text}"));
        file("t.cpp", &format!("#include \"m.cppm\"\n{unit}"));
        let included = kiln(&[&DUMP, &["t.cpp"]]);
        assert_eq!(count(&included, " skipped-after="), 36, "{included:#?}");
        file("m.cppm", &format!("export module m;\nexport {{\n{text}}}\n"));
        file("t.cpp", &format!("import m;\n{unit}"));
        for image in [&[][..], &["-fkiln-bmi-image"]] {
            let _ = kiln(&[image, &["--precompile", "m.cppm", "-o", "m.pcm"]]);
            let carried = kiln(&[&DUMP, image, &["-fmodule-file=m=m.pcm", "t.cpp"]]);
            assert_eq!(included, carried, "module, {image:?}, level {level}");
        }
    }
}

/// Whatever stands in the requirement that failed, in front of the failure
/// or behind it, never has the word; the requirement after it does.
#[test]
fn nothing_in_the_failed_requirement_has_the_word() {
    let requirements = [
        ("operand", "T::nope + hit(t);"),
        ("operand_before", "hit(t) + T::nope;"),
        ("argument", "two(T::nope, hit(t));"),
        ("argument_of_the_failed", "T::nope(hit(t));"),
        ("member_call", "t.nope(hit(t));"),
        ("cast", "static_cast<typename T::nope>(hit(t));"),
        ("functional_cast", "typename T::nope(hit(t));"),
        ("c_cast", "(typename T::nope)hit(t);"),
        ("braces", "typename T::nope{hit(t)};"),
        ("new", "new typename T::nope(hit(t));"),
        ("subscript", "T::nope[hit(t)];"),
        ("conditional", "T::nope ? hit(t) : 0;"),
        ("comma", "T::nope, hit(t);"),
        ("logical", "T::nope && hit(t);"),
        ("parentheses", "((T::nope) + (hit(t)));"),
        ("lambda", "T::nope + sizeof([](auto u) { return hit(u); });"),
        ("template_argument", "St<typename T::nope, decltype(hit(t))>();"),
        ("return_type", "{ T::nope } -> Is<decltype(hit(t))>;"),
        ("return_type_noexcept", "{ T::nope } noexcept -> Is<decltype(hit(t))>;"),
        ("conjunct", "requires T::nope && (sizeof(hit(t)) > 0);"),
    ];
    let head = format!(
        "{COMMON}int two(int, int);\ntemplate <class T, class U = int> struct St {{ int x; }};\n"
    );
    let mut wrong = String::new();
    for (tag, requirement) in requirements {
        let text = concept(&format!("requires (T t) {{ {requirement} T::last; }}"));
        for level in [19, 22] {
            let tag = format!("same-{tag}");
            let found = places(&tag, &format!("{head}{text}\n"), level, "sat:C@");
            let later: Vec<&str> =
                found.iter().filter(|(_, w)| w == LATER).map(|(t, _)| &t[..]).collect();
            if later != ["last"] || found.len() < 2 {
                let _ = writeln!(wrong, "{tag}, level {level}: {found:?}");
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}
