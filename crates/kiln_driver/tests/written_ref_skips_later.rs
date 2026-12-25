//! The word `later-requirement` (spec/ast.md §18.14.15, WP-6223): given to a
//! place in a requirement behind one at which every supported compiler
//! stops, and to nothing else. Not where g++ alone gets past the failure,
//! and not in the rest of the failed requirement, where g++ and clang go on.

#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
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
/// checks that no such key is certified and that the counts of the words add
/// up.
fn places(tag: &str, source: &str, level: u32, of: &str) -> Vec<(String, String)> {
    let dump = dump(tag, &scratch(&format!("skips-later-{tag}-{level}")), source, level);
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
                .map(|l| l.rsplit_once(" reason=").unwrap().1)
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
