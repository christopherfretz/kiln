//! The word `later-requirement` (spec/ast.md §18.14.15, WP-6223): given to a
//! place in a requirement behind one at which every supported compiler
//! stops, and to nothing else. Not where g++ alone gets past the failure,
//! and not in the rest of the failed requirement, where g++ and clang go on.
//! And the lines `skipped-after=`, which say at which requirement the check
//! stopped, whatever the word is.

#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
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
/// the key has exactly one line for each stop that a place names.
fn places_and_stops(tag: &str, source: &str, level: u32, of: &str) -> Lines {
    let dump = dump(tag, &scratch(&format!("skips-later-{tag}-{level}")), source, level);
    let lines: Vec<&str> = source.lines().collect();
    let token = |at: &str| {
        let (row, column) = at.split_once(':').unwrap();
        let (row, column): (usize, usize) = (row.parse().unwrap(), column.parse().unwrap());
        let text = &lines[row - 1][column - 1..];
        let name = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let first = text.chars().next().unwrap();
        let token: String =
            text.chars().take_while(|&c| name(c) == name(first) && c != ' ' && c != '(').collect();
        let token = if token.is_empty() { first.to_string() } else { token };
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
    // One line for each stop, and a place at each.
    stops.sort();
    named.sort();
    named.dedup();
    assert_eq!(stops, named, "{tag}, level {level}: {dump}");
    found.sort();
    (
        found.into_iter().map(|(_, token, word, after)| (token, word, after)).collect(),
        stops.into_iter().map(|x| x.1).collect(),
    )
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
        ("negated", concept("!requires (T t) { T::nope; hit(t); }"), "sat:C@", &[("hit", LATER)]),
        (
            "function",
            "template <class T> requires (!requires (T t) { T::nope; hit(t); }) int f(T);\n\
             int f(...);\nint x = f(acme::E());"
                .to_owned(),
            "sat:f",
            &[("hit", LATER)],
        ),
        // Two stops of one key.
        (
            "two",
            concept("requires (T t) { T::nope; hit(t); } || requires (T t) { t.a; t.b; }"),
            "sat:C@",
            &[("hit", LATER), ("b", LATER)],
        ),
    ];
    check(&programs);
}

/// A nested requirement, a later requirement that begins with `T::`, and a
/// macro beside a name.
#[test]
fn a_place_has_the_word_of_its_own_stop() {
    let programs: Vec<Program<'_>> = vec![
        // The word is that of the inner stop: behind the outer one, a nested
        // requirement that is not satisfied, `t.b` has none.
        (
            "nested",
            concept("requires (T t) { requires requires { T::nope; hit(t); }; t.b; }"),
            "sat:C@",
            &[("hit", LATER), ("b", UNKNOWN)],
        ),
        (
            "nested_alone",
            concept("requires (T t) { requires requires { T::nope; hit(t); }; }"),
            "sat:C@",
            &[("hit", LATER)],
        ),
        // One place, one word.
        (
            "nested_plain",
            concept("requires { requires requires { T::nope; sizeof(Inj<T>); }; }"),
            "sat:C@",
            &[("Inj", LATER)],
        ),
        // The later requirement begins at its first token, `T`.
        (
            "qualified",
            concept("requires (T t) { T::nope; T::f().x; }"),
            "sat:C@",
            &[("f", LATER), ("x", LATER)],
        ),
        (
            "qualified_twice",
            concept("requires (T t) { T::nope; T::q::f().x; }"),
            "sat:C@",
            &[("q", LATER), ("f", LATER), ("x", LATER)],
        ),
        // A macro that writes no name on record and no brace.
        (
            "macro_beside",
            format!("#define ONE 1\n{}", concept("requires (T t) { T::nope + ONE; hit(t); }")),
            "sat:C@",
            &[("+", UNKNOWN), ("hit", LATER)],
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

/// The failures at which every supported compiler stops.
#[test]
fn every_failure_of_the_list_has_the_word() {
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
        ("builtin", beside("", ", __remove_cvref(T) t, U u", "t != u", "int")),
    ];
    let mut programs: Vec<Program<'_>> =
        programs.iter().map(|(n, p)| (*n, p.clone(), "sat:C@", LATER_HIT)).collect();
    // The lookup of `-` is of the failed requirement.
    programs.push((
        "argument",
        beside("", "", "hit(-T::nope)", "acme::E"),
        "sat:C@",
        &[("-", UNKNOWN), ("hit", LATER)],
    ));
    check(&programs);
}

const LATER_HIT: Places<'_> = &[("hit", LATER)];
const UNKNOWN_HIT: Places<'_> = &[("hit", UNKNOWN)];

/// Enumerations inside templates, and names behind two steps.
const ENUMS: &str = "\
template <class T> struct Te { enum class En { a }; enum Un { b }; enum class Op : int;
enum class Ty { c }; struct In { enum class En { a }; }; };
template <Z T> struct Te<T> { enum class En { nope }; enum Un { nope }; enum class Op : int { nope };
struct Ty { using nope = int; }; struct In { enum class En { nope }; }; };
template <class T> struct Te<T *> { enum class En { a }; };
template <Z T> struct Te<T *> { enum class En { nope }; };
template <> struct Te<int> { enum class En { a }; };
template <class T> auto local(T) { enum class En { a }; return En::a; }
auto generic = [](auto) { enum class En { a }; return En::a; };
struct Two { using U2 = Tr<acme::E>; };
struct Arrow { acme::E *operator->(); };
struct Base {};
struct Derived : Base {};
";

/// The failures that are not on the list. In those of the first part g++ 13,
/// 14 and 16.1 get past the failure to `hit`: `sizeof(T[0])` is valid there,
/// so `Z` is satisfied and `Tr<T>` is the partial specialization.
#[test]
fn a_failure_that_is_not_on_the_list_has_no_word() {
    let candidates = "\
struct P1 { int nope; };
enum class E0 { yes };
enum class E1 { nope };
template <class T> auto g(T) -> decltype(sizeof(T[0]), 0);
template <class T> auto operator==(T, T) -> decltype(sizeof(T[0]), true);
template <class T> void del(T) = delete; template <Z T> void del(T);
template <class T> void amb(T, long); template <class T> void amb(T, char); template <Z T> int amb(T, int);
struct B : Tr<acme::E> {};
template <class T> struct Pick { using t = acme::E; using e = E0; };
template <Z T> struct Pick<T> { using t = P1; using e = E1; };
struct Named : Pick<acme::E>::t {};
struct UsingEnum { using enum Pick<acme::E>::e; };
template <class T> struct Ou { template <class U> using A = T; };
template <class T, class = int> using Two = T;
template <class T> using Drop = int;
class P { int nope; };
struct Inc;
enum En {};
";
    let fake = format!("namespace mine {TRAIT}");
    let programs: Vec<(&str, String)> = vec![
        ("viable", beside(candidates, "", "g(x)", "int")),
        ("operator", beside(candidates, "", "x == x", "int")),
        ("deleted", beside(candidates, "", "del(x)", "int")),
        ("ambiguous", beside(candidates, "", "amb(x, 1)", "int")),
        ("return", beside("", "", "{ X() } -> Z", "int")),
        ("formed_param", beside("", ", typename Tr<X>::t t, U u", "t == u", "int")),
        ("formed_operand", beside("", ", U u", "typename Tr<X>::t() == u", "int")),
        ("null_constant", beside("", ", U u", "T() == u", "int")),
        ("specialization", beside("", ", T t", "t.nope", "Tr<acme::E>")),
        ("specialized_base", beside(candidates, ", T t", "t.nope", "B")),
        ("named_base", beside(candidates, ", T t", "t.nope", "Named")),
        ("using_enum", beside(candidates, ", T t", "t.nope", "UsingEnum")),
        ("in_specialization", beside(candidates, ", T t", "t.nope", "Tr<acme::E>::In")),
        ("enum_in_specialization", beside(ENUMS, "", "T::nope", "Te<acme::E>::En")),
        ("unscoped_enum", beside(ENUMS, "", "T::nope", "Te<acme::E>::Un")),
        ("enum_in_member_class", beside(ENUMS, "", "T::nope", "Te<acme::E>::In::En")),
        ("opaque_in_specialization", beside(ENUMS, "", "T::nope", "Te<acme::E>::Op")),
        ("enum_in_partial", beside(ENUMS, "", "T::nope", "Te<acme::E *>::En")),
        ("enum_type", beside(ENUMS, "", "typename T::nope", "Te<acme::E>::Ty")),
        ("two_levels", beside(ENUMS, "", "T::U2::nope", "Two")),
        ("alignof", beside("", "", "alignof(typename Id<int(X)>::t)", "int")),
        // No program passes these; they are not of the allowed form.
        ("literal", beside("", ", U u", "1 == u", "int")),
        ("enumeration", beside(candidates, ", T t, U u", "t == u", "En")),
        ("other_trait", beside(&fake, ", mine::remove_reference_t<T> t, U u", "t == u", "int")),
        ("two_parameters", beside(candidates, ", Two<T> t, U u", "t == u", "int")),
        ("outer", beside(candidates, ", typename Ou<T>::template A<X> t, U u", "t == u", "int")),
        ("dropped", beside(candidates, ", Drop<T> t, U u", "t == u", "int")),
        ("private", beside(candidates, ", T t", "t.nope", "P")),
        ("incomplete", beside(candidates, ", T &t", "t.nope", "Inc")),
        ("enum_in_explicit", beside(ENUMS, "", "T::nope", "Te<int>::En")),
        ("enum_in_function", beside(ENUMS, "", "T::nope", "decltype(local(1))")),
        ("enum_in_lambda", beside(ENUMS, "", "T::nope", "decltype(generic(1))")),
        ("arrow", beside(ENUMS, ", T t", "t->nope", "Arrow")),
        ("arrow_pointer", beside("", ", T t", "t->nope", "acme::E *")),
        ("qualified_base", beside(ENUMS, ", T t", "t.Base::nope", "Derived")),
        ("two_ordinary", beside(ENUMS, "", "T::Base::nope", "Derived")),
        ("closure", beside("auto l = [] {};\n", ", T t", "t.nope", "decltype(l)")),
    ];
    let mut programs: Vec<Program<'_>> =
        programs.iter().map(|(n, p)| (*n, p.clone(), "sat:C@", UNKNOWN_HIT)).collect();
    // The `T` in `sizeof(T[0])` has no lookup of its own.
    programs.push((
        "nested_false",
        beside("", "", "requires requires { sizeof(X[0]); }", "int"),
        "sat:C@",
        &[("X", UNKNOWN), ("hit", UNKNOWN)],
    ));
    // Evaluated in full: nothing of the failed requirement is left out.
    programs.push((
        "value_false",
        beside("", "", "requires sizeof(X) == 77", "int"),
        "sat:C@",
        UNKNOWN_HIT,
    ));
    programs.push(("cast", beside("", "", "static_cast<int *>(x)", "int"), "sat:C@", UNKNOWN_HIT));
    check(&programs);
}

/// Text from more than one file: positions do not say what stands behind
/// what. A whole constraint in an included file is no such case.
#[test]
fn text_from_two_files_has_no_word() {
    let concept = |text: &str| {
        format!("{COMMON}template <class T> concept C = {text}\nbool x = C<acme::E>;\n")
    };
    let whole = "template <class T> concept C = requires (T t) { T::nope; hit(t); };\n";
    let programs = [
        (
            "rest",
            concept(
                "requires (T t) { T::nope\n#include \"a.inc\"\n; hit(t);\n#include \"b.inc\"\n",
            ),
            [("a.inc", " + hit(t)\n"), ("b.inc", " sizeof(int); };\n")],
            [UNKNOWN; 3].as_slice(),
        ),
        (
            "failed",
            concept("requires (T t) {\n#include \"a.inc\"\nhit(t); };\n#include \"b.inc\"\n"),
            [("a.inc", "T::nope;\n"), ("b.inc", "\n")],
            &[UNKNOWN],
        ),
        (
            "one_file",
            format!("{COMMON}#include \"a.inc\"\nbool x = C<acme::E>;\n#include \"b.inc\"\n"),
            [("a.inc", whole), ("b.inc", "\n")],
            &[LATER],
        ),
    ];
    for (tag, source, files, want) in programs {
        for level in [19, 22] {
            let dir = scratch(&format!("skips-later-files-{tag}-{level}"));
            for (name, text) in files {
                fs::write(dir.join(name), text).unwrap();
            }
            let dump = dump(tag, &dir, &source, level);
            let words: Vec<&str> = dump
                .lines()
                .filter(|l| l.starts_with("keys  key=sat:C@") && l.contains(" skipped-at="))
                .map(|l| l.split_once(" reason=").unwrap().1.split(' ').next().unwrap())
                .collect();
            assert_eq!(words, want, "{tag}, level {level}: {dump}");
        }
    }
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
            &[("hit", LATER), ("b", UNKNOWN)],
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
            "fold_of_one",
            "template <class X, class... T> concept C = \
             (requires (T t) { X::nope; hit(t); } || ...);\nbool x = C<acme::E, acme::E>;"
                .to_owned(),
            "sat:C@",
            &[("hit", UNKNOWN)],
        ),
        (
            "lambda_plain",
            concept("[] { return !requires (T t) { T::nope; hit(t); }; }()"),
            "sat:C@",
            &[("hit", UNKNOWN)],
        ),
        // Not the key of a constraint.
        (
            "alias",
            "template <int> struct NI {};\ntemplate <class T> using A = \
             NI<requires (T t) { typename T::nope; hit(t); } ? 1 : 2>;\nA<acme::E> a;"
                .to_owned(),
            "alias:A@",
            &[("hit", UNKNOWN)],
        ),
        (
            "braces",
            format!(
                "#define LB {{\n#define RB }}\n{}",
                concept("requires (T t) LB T::nope; hit(t); RB")
            ),
            "sat:C@",
            &[("requires", UNKNOWN), ("hit", UNKNOWN)],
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
        // A requirement that is a requires-expression: what stands behind
        // the outer requirement has the number in the outer list, and what is
        // left in the inner one that in the inner list. Each stop with a
        // place has one line.
        (
            "stop_nested",
            concept("requires (T t) { requires (requires { sizeof(t); T::n; }); t.b; }"),
            "sat:C@",
            &["(#1"],
            &[("b", Some("(#1"))],
        ),
        (
            "stop_nested_more",
            concept("requires (T t) { requires requires { T::n; hit(t); }; t.b; }"),
            "sat:C@",
            &["requires#1", "T#1"],
            &[("hit", Some("T#1")), ("b", Some("requires#1"))],
        ),
        (
            "stop_nested_twice",
            concept(
                "requires (T t) { sizeof(T); requires requires { requires requires { T::n; \
                 hit(t); }; t.a; }; t.b; t.c; }",
            ),
            "sat:C@",
            &["requires#2", "requires#1", "T#1"],
            &[
                ("hit", Some("T#1")),
                ("a", Some("requires#1")),
                ("b", Some("requires#2")),
                ("c", Some("requires#2")),
            ],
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
            &[("hit", Some("T#1")), ("b", Some("!!#2"))],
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
        // A place outside the requires-expression is behind no stop.
        (
            "stop_outside",
            concept("requires (T t) { T::nope; hit(t); } && Yes<Inj<T>>"),
            "sat:C@",
            &["T#1"],
            &[("hit", Some("T#1")), ("Yes", None)],
        ),
    ];
    let mut wrong = String::new();
    for (tag, text, of, want_stops, want) in &programs {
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
        // The place stands behind the outer requirement.
        ("sat:Nest@", &[2]),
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

/// `later-requirement` is for the failures of the closed list, `after=` for
/// every place behind a stop: behind an unsatisfied nested requirement a
/// place is `unknown` and names the requirement, and so it is where a part
/// behind the failure depends on no parameter. The requirement itself is no
/// place when one behind it is.
#[test]
fn a_place_behind_a_failed_concept_is_unknown_and_has_its_stop() {
    let concepts = "struct E {};\ntemplate <class T> int hit(T);\n\
        template <class T> struct Inj { int x; };\n\
        template <class T> concept No = false;\n\
        template <class T> concept Full = requires { typename T::nope; };\n\
        template <class T> concept Cut = requires (T t) { typename T::nope; hit(t); };\n\
        template <class T> concept Over = Cut<T>;\n";
    // The requirements of `C`, its places and their stops.
    let cases = [
        ("requires Full<T>; t.b;", "b", "Full#1"),
        ("requires (Full<T>); t.b;", "b", "(#1"),
        ("requires Cut<T>; t.b;", "b", "Cut#1"),
        ("requires Over<T>; t.b;", "b", "Over#1"),
        ("requires No<T>; t.b;", "b", "No#1"),
        ("requires Full<Inj<T>>; t.b;", "b", "Full#1"),
        ("requires Full<T> && Full<T>; t.b;", "b", "Full#1"),
        ("sizeof(T); requires Full<T>; t.b;", "b", "Full#2"),
        ("requires Full<T>;", "Full", "Full#1"),
        ("requires Cut<T>;", "Cut", "Cut#1"),
        // A failure of the list with a part behind it that depends on no
        // parameter.
        ("T::nope; t.b; sizeof(Inj<int>);", "b", "T#1"),
        ("sizeof(T); T::nope; sizeof(int);", "requires", "T#2"),
    ];
    let mut wrong = String::new();
    for (i, (body, place, after)) in cases.iter().enumerate() {
        // Also behind a concept that failed before it.
        for (front, level) in [("", 19), ("", 22), ("Cut<T> || ", 19), ("Cut<T> || ", 22)] {
            let source = format!(
                "{concepts}template <class T> concept C = {front}requires (T t) {{ {body} }};\n\
                 bool x = C<E>;\n"
            );
            let (found, stops) =
                places_and_stops(&format!("concept-{i}"), &source, level, "sat:C@");
            let want = (place.to_string(), UNKNOWN.to_owned(), Some(after.to_string()));
            if found != [want] || stops != [*after] {
                let _ = writeln!(wrong, "{front}{body}, level {level}: {found:?}");
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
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

/// Two requirements of a list change places and the check stops at another
/// one: the number of what stands behind both changes, also when they are
/// requires-expressions.
#[test]
fn a_swap_of_two_requirements_changes_the_number() {
    let pairs = [
        ("T::n;", "sizeof(T);"),
        ("requires requires { t.b; };", "requires requires { t.a; };"),
        ("requires requires { t.b; };", "sizeof(T);"),
        ("requires (requires { sizeof(T); t.b; t.c; });", "sizeof(T);"),
        ("requires requires { requires requires { t.b; }; };", "{ t.a } noexcept;"),
    ];
    let text = |first: &str, second: &str| {
        format!(
            "struct A {{ int a; }};\ntemplate <class T> int hit(T);\ntemplate <class T> \
             concept C = requires (T t) {{ {first} {second} hit(t); }};\nbool x = C<A>;\n"
        )
    };
    for (i, (fails, holds)) in pairs.iter().enumerate() {
        for level in [19, 22] {
            for (source, number) in [(text(fails, holds), "#1"), (text(holds, fails), "#2")] {
                let tag = format!("swap-{i}{number}").replace('#', "-");
                let (found, _) = places_and_stops(&tag, &source, level, "sat:C@");
                let (_, _, after) = found.iter().find(|x| x.0 == "hit").unwrap();
                let after = after.as_deref().unwrap();
                assert!(after.ends_with(number), "{source}, level {level}: {after}");
            }
        }
    }
}

/// A place in a requires-expression inside another one belongs to the inner
/// one, also when the outer one ended for one element of a pack and the inner
/// one for another, in whatever order the elements stand. A place in front of
/// the inner stop was left out only where the outer one ended.
#[test]
fn a_place_belongs_to_the_inner_expression_in_every_order_of_a_pack() {
    let text = "struct E {};\nstruct B { int b, c; };\nstruct D { int a, b, c, m; };\n\
        template <class T> int hit(T);\n\
        template <class... T> concept C = (requires (T t) { sizeof(T); t.b; \
        requires requires { sizeof(T); t.c; t.a; T::m; hit(t); T::l; }; hit(t); } || ...);\n";
    // `E` stops at `t.b`, `B` at `t.a` and `D` at `T::l`.
    for order in ["E, B", "B, E", "D, E, B", "B, D, E", "E, B, D"] {
        for level in [19, 22] {
            let tag = format!("order-{}", order.replace(", ", ""));
            let source = format!("{text}bool x = C<{order}>;\n");
            let (found, stops) = places_and_stops(&tag, &source, level, "sat:C@");
            let found: Vec<(&str, &str)> =
                found.iter().map(|(t, _, a)| (&t[..], a.as_deref().unwrap_or(""))).collect();
            let (outer, inner) = ("t#2", "t#3");
            let want = [
                ("c", outer),
                ("a", inner),
                ("m", inner),
                ("hit", inner),
                ("l", inner),
                ("hit", outer),
            ];
            assert_eq!(found, want, "{order}, level {level}");
            assert_eq!(stops, [outer, inner], "{order}, level {level}");
        }
    }
}

/// With several evaluations the number is the lowest, wherever the element
/// stands that ended there.
#[test]
fn the_lowest_number_counts() {
    let text = "struct A { int a; };\nstruct G { using n = int; int a, b; };\n\
        template <class T> int hit(T);\ntemplate <class... T> concept C = (requires { \
        sizeof(T); T().a; typename T::n; T().b; hit(T()); T::m; hit(T()); } || ...);\n";
    for order in ["A, G, G", "G, A, G", "G, G, A"] {
        for level in [19, 22] {
            let tag = format!("lowest-{}", order.replace(", ", ""));
            let source = format!("{text}bool x = C<{order}>;\n");
            let (_, stops) = places_and_stops(&tag, &source, level, "sat:C@");
            assert_eq!(stops, ["typename#3"], "{order}, level {level}");
        }
    }
}

const DUMP: [&str; 2] = ["-fsyntax-only", "-fkiln-dump-written-refs"];

/// The sorted lines about skipped places that kiln prints for `args`, and
/// its messages.
fn run(dir: &Path, level: &str, args: &[&[&str]]) -> (Vec<String>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
        .current_dir(dir)
        .args(["--driver-mode=g++", "--target=aarch64-unknown-linux-gnu", "-std=c++20", "-w"])
        .args(["-fkiln-written-ref-keys", &format!("-fclang-compat={level}")])
        .args(args.concat())
        .output()
        .unwrap();
    let messages = String::from_utf8(out.stderr).unwrap();
    assert!(out.status.success(), "{messages}");
    let mut lines: Vec<String> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter(|l| l.starts_with("keys  ") && l.contains(" skipped"))
        .map(str::to_owned)
        .collect();
    lines.sort();
    (lines, messages)
}

fn skip_lines(dir: &Path, level: &str, args: &[&[&str]]) -> Vec<String> {
    run(dir, level, args).0
}

/// A precompiled header and a module file keep the stops, position and
/// number. This text has no module image: that is [`an_image_has_the_stops`].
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
        let _ = kiln(&[&["--precompile", "m.cppm", "-o", "m.pcm"]]);
        let carried = kiln(&[&DUMP, &["-fmodule-file=m=m.pcm", "t.cpp"]]);
        assert_eq!(included, carried, "module, level {level}");
    }
}

/// A module of which kiln makes an image. The keys of `Def` are in it with
/// their stops, two of them for one key. The reader makes that of `f` from a
/// constraint that macros write, one place by an argument of an argument.
const IMAGED: &str = "\
#define MEM(T, m) T().m
#define RR(...) requires { __VA_ARGS__ }
struct A { int a; };
struct G { using n = int; int a, b; };
template <class T> int hit(T);
template <class T, bool Q = requires { T().a; T::n; hit(T()); T::m; }
                         || requires { T().b; hit(T()); T::m; }>
struct Def { static constexpr int v = 3; };
inline int c1() { return Def<A>::v + Def<G>::v; }
template <class T> requires RR(MEM(T, a); hit(T());) constexpr int f(T) { return 1; }
constexpr int f(...) { return 2; }
inline int h() { return f(A()); }
";

/// The reader of a module image has the lines of the text.
#[test]
fn an_image_has_the_stops() {
    let unit = "struct E {};\nint u() { return f(E()); }\n\
                int v = Def<A>::v + Def<G>::v + Def<E>::v;\n";
    for level in ["19", "22"] {
        let dir = scratch(&format!("skips-stops-image-{level}"));
        let file = |name: &str, text: &str| fs::write(dir.join(name), text).unwrap();
        file("m.cppm", &format!("\n\n{IMAGED}"));
        file("t.cpp", &format!("#include \"m.cppm\"\n{unit}"));
        let (text, _) = run(&dir, level, &[&DUMP, &["t.cpp"]]);
        let number = |key: &str| -> Vec<&str> {
            let of = |l: &&String| l.contains(key) && l.contains(" skipped-after=");
            text.iter().filter(of).map(|l| l.rsplit_once('#').unwrap().1).collect()
        };
        // `A`, `E` and `G`.
        assert_eq!(number("default:Def@"), ["2", "1", "1", "1", "2"], "{text:#?}");
        assert_eq!(number("sat:f@"), ["1"], "{text:#?}");
        file("m.cppm", &format!("export module m;\nexport {{\n{IMAGED}}}\n"));
        file("t.cpp", &format!("import m;\n{unit}"));
        for (image, made, read) in [
            (
                "-fkiln-bmi-image",
                "with a declaration image of",
                "imported 'm' from its declaration image",
            ),
            ("-fno-kiln-bmi-image", "", ""),
        ] {
            let module = ["-v", image, "--precompile", "m.cppm", "-o", "m.pcm"];
            let (_, messages) = run(&dir, level, &[&module]);
            assert!(messages.contains(made), "{messages}");
            let args = ["-v", image, "-fmodule-file=m=m.pcm", "t.cpp"];
            let (lines, messages) = run(&dir, level, &[&DUMP, &args]);
            assert!(messages.contains(read), "{messages}");
            assert_eq!(text, lines, "{image}, level {level}");
        }
    }
}

/// Whatever stands in the requirement that failed, in front of the failure
/// or behind it, never has the word, and each place left out in it names it.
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
            let (found, _) = places_and_stops(&tag, &format!("{head}{text}\n"), level, "sat:C@");
            let (last, inside) = found.split_last().unwrap();
            let named = |x: &Option<String>| x.as_deref().is_some_and(|x| x.ends_with("#1"));
            if last.0 != "last"
                || !named(&last.2)
                || inside.is_empty()
                || inside.iter().any(|(_, w, after)| w == LATER || !named(after))
            {
                let _ = writeln!(wrong, "{tag}, level {level}: {found:?}");
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// A part behind the failed requirement that depends on no parameter is
/// instantiated at the definition, by every compiler for most of these: then
/// nothing behind the failure has the word. The aliases here drop their
/// parameter.
#[test]
fn a_part_that_depends_on_nothing_takes_the_word() {
    let before = "\
template <class T> struct Ij { friend constexpr int flag(Tag) { return 1; } using type = T; };
template <bool N, class U> using LB = typename Ij<U>::type;
template <class T, class U = acme::G> using LD = typename Ij<U>::type;
template <class T> using Drop = Inj<int>;
template <class...> using Void = void;
template <class T> struct St : Inj<T> { template <class U> static int f(U); };
template <class A, class B> struct Pair { using t = int; };
Inj<int> operator\"\"_x(unsigned long long);
";
    let whole: Places<'_> = &[("requires", UNKNOWN)];
    let with_type: Places<'_> = &[("hit", UNKNOWN), ("t", UNKNOWN)];
    let inner: Places<'_> = &[("in", UNKNOWN)];
    let programs: Vec<(&str, &str, Places<'_>)> = vec![
        ("specialization", "sizeof(Inj<int>)", whole),
        ("builtin", "sizeof(int)", whole),
        ("call", "hit(acme::E())", whole),
        // One such part is enough, wherever it stands.
        ("behind", "hit(t); sizeof(Inj<int>)", UNKNOWN_HIT),
        ("before", "sizeof(Inj<int>); hit(t)", UNKNOWN_HIT),
        ("operand", "hit(sizeof(Inj<int>), t)", UNKNOWN_HIT),
        ("argument", "hit(hit(acme::E()), T())", UNKNOWN_HIT),
        ("return", "{ hit(t) } -> Is<Inj<int>>", UNKNOWN_HIT),
        ("checked_return", "{ hit(acme::E()) } -> Yes; hit(t)", UNKNOWN_HIT),
        ("concept", "requires Is<T, Inj<int>>; hit(t)", UNKNOWN_HIT),
        ("nested", "requires requires { t.in; sizeof(Inj<int>); }", inner),
        ("static", "hit(t); St<int>::f(t)", &[("hit", UNKNOWN), ("f", UNKNOWN)]),
        ("in_type", "hit(t); typename Pair<T, decltype(hit(acme::E()))>::t", with_type),
        ("literal_operator", "hit(t, sizeof(1_x))", UNKNOWN_HIT),
        ("lambda", "hit(t); [](auto) { return hit(acme::E()); }", UNKNOWN_HIT),
        ("alias", "hit(t); sizeof(Drop<T>)", UNKNOWN_HIT),
        ("alias_less", "hit(t); typename LB<(sizeof(T) < 2), int>", UNKNOWN_HIT),
        ("alias_greater", "hit(t); typename LB<(sizeof(T) > 2), int>", UNKNOWN_HIT),
        ("alias_default", "hit(t); typename LD<T>", UNKNOWN_HIT),
        ("alias_void", "hit(t); typename Pair<Void<Inj<int>>, T>::t", with_type),
        ("nested_alias", "requires Yes<Drop<T>>; hit(t)", UNKNOWN_HIT),
    ];
    let programs: Vec<Program<'_>> = programs
        .iter()
        .map(|&(name, text, want)| {
            let text = concept(&format!("requires (T t) {{ T::nope; {text}; }}"));
            (name, format!("{before}{text}"), "sat:C@", want)
        })
        .collect();
    check(&programs);
}

/// What depends on a parameter keeps the word: a pack expansion, for an
/// empty pack too, a template with a default argument, and a nested
/// requirement.
#[test]
fn a_part_that_depends_on_a_parameter_keeps_the_word() {
    let pack = |text: &str, args: &str| {
        format!(
            "template <class T, class... U> concept C = requires (T t, U... u) \
             {{ T::nope; {text}; }};\nbool x = C<{args}>;"
        )
    };
    let programs: Vec<Program<'_>> = vec![
        ("pack", pack("hit(t, u...)", "acme::E, int"), "sat:C@", LATER_HIT),
        ("pack_empty", pack("hit(t, u...)", "acme::E"), "sat:C@", LATER_HIT),
        ("pack_of_types", pack("hit(Id<U>()...)", "acme::E"), "sat:C@", LATER_HIT),
        ("pack_size", pack("hit(t, sizeof...(U))", "acme::E"), "sat:C@", LATER_HIT),
        ("pack_beside", pack("hit(Inj<int>(), u...)", "acme::E"), "sat:C@", UNKNOWN_HIT),
        (
            "default",
            format!(
                "template <class T, class U = int> struct D {{ using t = T; }};\n{}",
                concept("requires (T t) { T::nope; hit(t); typename D<T>::t; }")
            ),
            "sat:C@",
            &[("hit", LATER), ("t", LATER)],
        ),
        (
            "nested",
            concept("requires (T t) { T::nope; requires requires { t.in; hit(t); }; }"),
            "sat:C@",
            &[("in", LATER), ("hit", LATER)],
        ),
        (
            "return",
            concept("requires (T t) { T::nope; { hit(t) } -> Is<int>; }"),
            "sat:C@",
            LATER_HIT,
        ),
    ];
    check(&programs);
}
