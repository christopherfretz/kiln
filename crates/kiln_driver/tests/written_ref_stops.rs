//! Each place behind a failed requirement, and in it, says at which
//! requirement the check stopped (` after=`), and the key has one line
//! `skipped-after=` for each such stop (spec/ast.md §18.14.15, WP-6249).

#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;

use scratch::scratch;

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

/// A skipped place: its token, its word and the stop it stands behind; and
/// a stop: its token and its number, as `token#number`.
type Lines = (Vec<(String, String, Option<String>)>, Vec<String>);

/// The skipped places of the keys of `source` whose text starts with `of`,
/// in the order of the text, and the stops of the keys. Also checks that no
/// such key is certified, that the counts of the words add up, and that
/// the key has exactly one line for each stop that a place names.
fn places_and_stops(tag: &str, source: &str, level: u32, of: &str) -> Lines {
    let dump = dump(tag, &scratch(&format!("skip-stops-{tag}-{level}")), source, level);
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

/// `bool x = C<args>` with a concept `C<class T>` of that text.
fn concept(text: &str) -> String {
    format!("template <class T> concept C = {text};\nbool x = C<acme::E>;")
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
            &[("hit", Some("T#1")), ("(", Some("!!#2")), ("b", Some("!!#2"))],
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

/// Macros write requirements in another order than their arguments, an
/// argument of an argument, one parameter twice, the object of a member
/// access, and the stop itself: what stands behind the stop in the text
/// after expansion has its ` after=`, at the token the requirement begins
/// with.
#[test]
fn the_order_of_macro_text() {
    const HEAD: &str = "struct A { int a; };\nstruct E { using q = int; };\n\
                        template <class T> int hit(T);\n";
    // A name, a program from line 4 on, and `position=stop` of each place.
    let programs: [(&str, &str, &[&str]); 7] = [
        // A parameter used in another order.
        (
            "swap",
            "\
             #define SW(a, b) requires { b; a; }\n\
             template <class T> requires (SW(hit(T()), T().b)) constexpr int f(T) { return 1; }\n\
             constexpr int f(...) { return 2; }\n\
             int u = f(A());\n\
             ",
            &["4:18=5:43#1", "5:33=5:43#1"],
        ),
        // An argument of an argument.
        (
            "inarg",
            "\
             #define ID(...) __VA_ARGS__\n\
             #define SB(a, b) b a\n\
             template <class T> concept C = ID(requires { SB(hit(T());, T::zz;) typename T::q; hit(T()); });\n\
             bool u = C<E>;\n\
             ",
            &["6:35=6:60#1", "6:49=6:60#1", "6:80=6:60#1", "6:83=6:60#1"],
        ),
        // A macro in the text of another one.
        (
            "twice",
            "\
             #define I1(a) a; T().b\n\
             #define I2(a, b) b; I1(a)\n\
             template <class T> concept C = requires { I2(hit(T()), T().a); hit(T()); };\n\
             bool u = C<A>;\n\
             ",
            &["6:64=4:18#3"],
        ),
        // The stop itself.
        (
            "isstop",
            "\
             #define ID(...) __VA_ARGS__\n\
             template <class T> concept Full = requires { typename T::nope; };\n\
             template <class T> concept C = ID(requires { requires Full<T>; });\n\
             bool u = C<E>;\n\
             ",
            &["6:55=6:55#1"],
        ),
        // The object of a member access.
        (
            "object",
            "\
             #define TT T()\n\
             template <class T> concept C = requires { TT.a; TT.b; hit(TT); };\n\
             bool u = C<A>;\n\
             ",
            &["5:55=4:12#2"],
        ),
        // An operand without a place.
        (
            "default",
            "\
             struct Q { Q(int = 7); int x; };\n\
             template <class T> concept C = requires { Q().x + T().b; hit(T()); };\n\
             bool u = C<A>;\n\
             ",
            &["5:49=5:43#1", "5:58=5:43#1"],
        ),
        // A macro of a file between the braces.
        (
            "file",
            "\
             template <class T> concept C = requires {\n\
             #include \"r.inc\"\n\
               hit(T()); BB;\n\
             };\n\
             bool u = C<A>;\n\
             ",
            &["6:1=r.inc:1:12#1", "r.inc:1:16=r.inc:1:12#1", "r.inc:2:7=r.inc:1:12#1"],
        ),
    ];
    let mut wrong = String::new();
    for (name, text, want) in programs {
        for level in ["19", "22"] {
            let dir = scratch(&format!("skip-stops-macro-{name}-{level}"));
            fs::write(dir.join("r.inc"), "#define BB T().b\n  BB; hit(T());\n").unwrap();
            fs::write(dir.join("t.cpp"), format!("{HEAD}{text}")).unwrap();
            let lines = skip_lines(&dir, level, &[&DUMP, &["t.cpp"]]);
            let of = |l: &String| {
                let (_, at) = l.split_once(" skipped-at=")?;
                let (at, rest) = at.split_once(" reason=").unwrap();
                let stop = rest.split_once(" after=").map_or("none", |x| x.1);
                Some(format!("{at}={stop}"))
            };
            let found: Vec<String> = lines.iter().filter_map(of).collect();
            if found != want {
                let _ = writeln!(wrong, "{name}, level {level}: {found:?}");
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// A requires-expression written by the argument of a macro, inside another
/// one and beside a second operand: each place names the expression it is in,
/// and the lines of the stops are in the order of their text.
#[test]
fn the_stops_of_an_expression_in_a_macro_argument() {
    let source = "\
        #define ID(...) __VA_ARGS__\n\
        template <class T> int hit(T);\n\
        struct E {};\n\
        template <class T> concept C = requires { \
        requires ID(requires { T().x; hit(T()); }) || requires { T().y; hit(T()); }; hit(T()); };\n\
        bool u = C<E>;\n";
    let want = [
        "skipped-after=4:100#1",
        "skipped-after=4:55#1",
        "skipped-after=4:66#1",
        "skipped-at=4:107 after=4:100#1",
        "skipped-at=4:120 after=4:55#1",
        "skipped-at=4:55 after=4:66#1",
        "skipped-at=4:73 after=4:66#1",
    ];
    let dir = scratch("skip-stops-macro-argument");
    fs::write(dir.join("t.cpp"), source).unwrap();
    for level in ["19", "22"] {
        let lines = skip_lines(&dir, level, &[&DUMP, &["t.cpp"]]);
        let words = |l: &String| {
            let words = l.split(' ');
            let of = |w: &&str| w.starts_with("skipped-a") || w.starts_with("after=");
            words.filter(of).collect::<Vec<_>>().join(" ")
        };
        let found: Vec<String> = lines.iter().map(words).filter(|w| !w.is_empty()).collect();
        assert_eq!(found, want, "level {level}: {lines:#?}");
    }
}

/// Behind an unsatisfied nested requirement a place is `unknown` and names
/// the requirement, and so it is where a part behind the failure depends on
/// no parameter. The requirement itself is no place when one behind it is.
#[test]
fn a_place_behind_a_failed_concept_is_unknown_and_has_its_stop() {
    let concepts = "struct E {};\ntemplate <class T> int hit(T);\n\
        template <class T> struct Inj { int x; };\n\
        template <class T> concept No = false;\n\
        template <class T> concept Full = requires { typename T::nope; };\n\
        template <class T> concept Cut = requires (T t) { typename T::nope; hit(t); };\n\
        template <class T> concept Over = Cut<T>;\n";
    // The requirements of `C`, its places and their stops.
    let cases: &[(&str, &[&str], &str)] = &[
        ("requires Full<T>; t.b;", &["b"], "Full#1"),
        ("requires (Full<T>); t.b;", &["b"], "(#1"),
        ("requires Cut<T>; t.b;", &["b"], "Cut#1"),
        ("requires Over<T>; t.b;", &["b"], "Over#1"),
        ("requires No<T>; t.b;", &["b"], "No#1"),
        ("requires Full<Inj<T>>; t.b;", &["b"], "Full#1"),
        ("requires Full<T> && Full<T>; t.b;", &["Full", "b"], "Full#1"),
        ("sizeof(T); requires Full<T>; t.b;", &["b"], "Full#2"),
        ("requires Full<T>;", &["Full"], "Full#1"),
        ("requires Cut<T>;", &["Cut"], "Cut#1"),
        // With a part behind the failure that depends on no parameter.
        ("T::nope; t.b; sizeof(Inj<int>);", &["b"], "T#1"),
        ("sizeof(T); T::nope; sizeof(int);", &["requires"], "T#2"),
    ];
    let mut wrong = String::new();
    for (i, (body, places, after)) in cases.iter().enumerate() {
        // Also behind a concept that failed before it.
        for (front, level) in [("", 19), ("", 22), ("Cut<T> || ", 19), ("Cut<T> || ", 22)] {
            let source = format!(
                "{concepts}template <class T> concept C = {front}requires (T t) {{ {body} }};\n\
                 bool x = C<E>;\n"
            );
            let (found, stops) =
                places_and_stops(&format!("concept-{i}"), &source, level, "sat:C@");
            let want: Vec<_> = places
                .iter()
                .map(|place| (place.to_string(), UNKNOWN.to_owned(), Some(after.to_string())))
                .collect();
            if found != want || stops != [*after] {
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

/// The lines about skipped places that kiln prints for `args`, in order, and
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
    let lines: Vec<String> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter(|l| l.starts_with("keys  ") && l.contains(" skipped"))
        .map(str::to_owned)
        .collect();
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
/// The two stops of `g` stand in macro text, those of `k` in two files: the
/// image has its locations in another order.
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
#define BR(...) { __VA_ARGS__ }
template <class T> requires (RR(T().x; hit(T());) || requires BR(T().y; hit(T());))
constexpr int g(T) { return 1; }
constexpr int g(...) { return 2; }
struct Y { int y; };
inline int i() { return g(Y()); }
";
/// The same from two included files.
const IMAGED_FILES: &str = "template <class T> int hit(T);
struct Y { int y; };
template <class T> requires (
#include \"body1.inc\"
  ||
#include \"body2.inc\"
) constexpr int k(T) { return 1; }
constexpr int k(...) { return 2; }
inline int l() { return k(Y()); }
";
const BODIES: [(&str, &str); 2] = [
    ("body1.inc", "requires { T().x; hit(T()); }\n"),
    ("body2.inc", "requires { T().y; hit(T()); }\n"),
];

/// The reader of a module image has the lines of the text, in one order.
#[test]
fn an_image_has_the_stops() {
    // `Y` once more: a satisfaction of the module itself is not in its image.
    let macros = "struct E {};\nint u() { return f(E()) + g(E()) + g(Y()); }\n\
                  int v = Def<A>::v + Def<G>::v + Def<E>::v;\n";
    // `A`, `E` and `G`; `E` twice, then `Y`.
    let numbers: &[(&str, &[&str])] = &[
        ("default:Def@", &["2", "1", "1", "1", "2"]),
        ("sat:f@", &["1"]),
        ("sat:g@", &["1", "1", "1"]),
    ];
    same_from_an_image("macros", IMAGED, macros, numbers);
    let files = "struct E {};\nint u() { return k(E()) + k(Y()); }\n";
    same_from_an_image("files", IMAGED_FILES, files, &[("sat:k@", &["1", "1", "1"])]);
}

fn same_from_an_image(tag: &str, module: &str, unit: &str, numbers: &[(&str, &[&str])]) {
    for level in ["19", "22"] {
        let dir = scratch(&format!("skips-stops-image-{tag}-{level}"));
        let file = |name: &str, text: &str| fs::write(dir.join(name), text).unwrap();
        file("m.cppm", &format!("\n\n{module}"));
        file("t.cpp", &format!("#include \"m.cppm\"\n{unit}"));
        for (name, body) in BODIES {
            file(name, body);
        }
        let (text, _) = run(&dir, level, &[&DUMP, &["t.cpp"]]);
        for (key, want) in numbers {
            let of = |l: &&String| l.contains(key) && l.contains(" skipped-after=");
            let found: Vec<&str> =
                text.iter().filter(of).map(|l| l.rsplit_once('#').unwrap().1).collect();
            assert_eq!(found, *want, "{key}, level {level}: {text:#?}");
        }
        file("m.cppm", &format!("export module m;\nexport {{\n{module}}}\n"));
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
/// or behind it, is `unknown`, and each place left out in it names it.
#[test]
fn every_place_in_the_failed_requirement_names_it() {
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
                || inside.iter().any(|(_, w, after)| w != UNKNOWN || !named(after))
            {
                let _ = writeln!(wrong, "{tag}, level {level}: {found:?}");
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}
