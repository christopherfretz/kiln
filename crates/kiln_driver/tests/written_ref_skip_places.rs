//! Where the text stands that a failure left out (spec/ast.md §18.14.15,
//! WP-6132): in the expansion of a macro, beside the elements of a failed
//! pack expansion, or beside a template-id whose template only the arguments
//! of the key name. Each place that is not known for certain counts.

#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;

use scratch::scratch;

const COMMON: &str = "\
template <class T> struct Inj {};
struct B {}; struct R { using x = int; };
struct M { template <class T> using m = typename T::x; };
struct A { int a, b; };
template <class...> struct H {};
template <template <class> class> struct W {};
template <class T> using F = typename T::x;
template <class T, int> using F2 = typename T::x;
template <class T> concept Any = true;
int any(...);
template <class T> T &&dv(); template <int> int dv();
#define SZ(a) sizeof(a)
#define ID(...) __VA_ARGS__
#define TWO(a, b) sizeof(a) + sizeof(b)
#define SWAP(a, b) sizeof(b) + sizeof(a)
#define OPT(a, ...) a __VA_OPT__(+ sizeof(__VA_ARGS__))
#define NEST(a) ID(SZ(a))
#define INJ sizeof(Inj<T>)
#define BAD typename T::x
#define PLUS +
#define GT >
#define REQUIRES(...) requires { __VA_ARGS__; }
#define CONCEPT(name, ...) template <class T> concept name = requires { __VA_ARGS__; };
";

/// A program, in which `$` stands for the number of the form, the key to look
/// at, and the text at each skipped place with its word.
type Form = (String, &'static str, Vec<(&'static str, &'static str)>);

const OPEN: &str = "unknown";
const PACK: &str = "pack-element-after-failed";
const ONLY: &str = "parameter-only";
const NEEDS: &str = "needs-failed-operand";

/// How an operand becomes a constraint: a requirement of a concept, a nested
/// requirement, an atom, a trailing requires-clause and the constraint of a
/// partial specialization.
const CONSTRAINTS: [(&str, &str); 5] = [
    (
        "template <class T> concept C$ = requires { @; };
constexpr bool c$ = C$<B>;",
        "sat:C$@",
    ),
    (
        "template <class T> concept C$ = requires { requires (@) != 0; };
constexpr bool c$ = C$<B>;",
        "sat:C$@",
    ),
    (
        "template <class T> concept C$ = ((@) != 0);
constexpr bool c$ = C$<B>;",
        "sat:C$@",
    ),
    (
        "template <class T> int c$(T) requires requires { @; };
int c$(...); constexpr int z$ = sizeof(c$(B{}));",
        "sat:c$@",
    ),
    (
        "template <class T> struct P$ {};
template <class T> requires requires { @; } struct P$<T> {};
extern P$<B> p$; constexpr int z$ = sizeof(p$);",
        "sat:P$@",
    ),
];

/// Operands in which a macro takes part, and the text at the place that
/// counts. Without the macro each one counted already.
const MACROS: [(&str, &str); 17] = [
    ("sizeof(typename T::x) + SZ(Inj<T>)", "Inj"),
    ("sizeof(typename T::x) + INJ", "Inj"),
    ("sizeof(typename T::x) PLUS sizeof(Inj<T>)", "Inj"),
    ("sizeof(typename T::x) + sizeof(Inj<ID(T)>)", "Inj"),
    ("sizeof(typename T::x) + sizeof(Inj<T GT)", "Inj"),
    ("sizeof(typename T::x) + NEST(Inj<T>)", "Inj"),
    ("sizeof(typename T::x) + SZ(Inj<T>) + 1", "Inj"),
    ("sizeof(typename T::x) + sizeof(Inj<T>) + ID(1)", "Inj"),
    ("sizeof(typename T::x), INJ", "Inj"),
    ("OPT(sizeof(typename T::x), Inj<T>)", "T"),
    ("SZ(typename T::x) + sizeof(Inj<T>)", "Inj"),
    ("sizeof(BAD) + sizeof(Inj<T>)", "Inj"),
    ("SZ(typename T::x) + SZ(Inj<T>)", "T"),
    ("TWO(typename T::x, Inj<T>)", "T"),
    ("SWAP(Inj<T>, typename T::x)", "T"),
    ("ID(sizeof(typename T::x) + sizeof(Inj<T>))", "T"),
    ("ID(1) + sizeof(typename T::x) + SZ(Inj<T>)", "Inj"),
];

/// The macro is around a requirement, the requires-expression or the concept.
const REQUIREMENTS: [(&str, &str); 7] = [
    ("template <class T> concept C$ = requires { any(typename T::x(), SZ(Inj<T>)); };", "Inj"),
    ("template <class T> concept C$ = requires { { @ } -> Any; };", "Any"),
    ("template <class T> concept C$ = requires { ID({ @ } -> Any); };", "T"),
    ("template <class T> concept C$ = requires { typename T::x; SZ(Inj<T>); };", "requires"),
    (
        "template <class T> concept C$ = requires { ID(typename T::x); sizeof(Inj<T>); };",
        "requires",
    ),
    ("template <class T> concept C$ = REQUIRES(sizeof(typename T::x) + sizeof(Inj<T>));", "T"),
    ("CONCEPT(C$, sizeof(typename T::x) + sizeof(Inj<T>))", "T"),
];

/// In a signature: the parameter in front of the failure was substituted, and
/// stands in front of it also where a macro writes the failure.
const SIGNATURES: [(&str, &str); 4] = [
    ("SZ(typename T::x) + sizeof(Inj<T>)", "Inj"),
    ("sizeof(BAD) + sizeof(Inj<T>)", "Inj"),
    ("TWO(typename T::x, Inj<T>)", "T"),
    ("sizeof(typename T::x) + SZ(Inj<T>)", "Inj"),
];

fn macros() -> Vec<Form> {
    let mut out = Vec::new();
    for (operand, at) in SIGNATURES {
        let program = format!(
            "template <class T> auto c$(T) -> decltype({operand});
char c$(...); constexpr int z$ = sizeof(c$(B{{}}));"
        );
        out.push((program, "deduce:c$(", vec![(at, OPEN)]));
    }
    for (operand, at) in MACROS {
        for (program, key) in CONSTRAINTS {
            out.push((program.replace('@', operand), key, vec![(at, OPEN)]));
        }
    }
    for (concept, at) in REQUIREMENTS {
        let concept = concept.replace('@', "sizeof(typename T::x) + SZ(Inj<T>)");
        out.push((format!("{concept}\nconstexpr bool c$ = C$<B>;"), "sat:C$@", vec![(at, OPEN)]));
    }
    out
}

/// A pack expansion fails at an element with others behind it. `e` stands
/// for the pack, `T` for a type that is not in it.
const PACKS: [(&str, &[(&str, &str)]); 8] = [
    ("sizeof(H<typename E::x...>) + sizeof(Inj<T>)", &[("Inj", OPEN), ("x", PACK)]),
    ("sizeof(H<typename E::x...>) + SZ(Inj<T>)", &[("Inj", OPEN), ("x", PACK)]),
    ("H<typename E::x...>(), sizeof(Inj<T>)", &[(",", NEEDS), ("Inj", OPEN), ("x", PACK)]),
    ("sizeof(H<typename E::x..., Inj<T>>)", &[("Inj", OPEN), ("x", PACK)]),
    ("sizeof(H<typename E::x...>) + sizeof(H<Inj<E>...>)", &[("H", OPEN), ("x", PACK)]),
    // The rest of the pattern for the element that failed.
    ("sizeof(H<H<typename E::x, Inj<E>>...>)", &[("Inj", OPEN), ("x", PACK)]),
    // In front of the failure: substituted.
    ("sizeof(Inj<T>) + sizeof(H<typename E::x...>)", &[("x", PACK)]),
    // Nothing is left out but the elements.
    ("sizeof(H<typename E::x...>)", &[("x", PACK)]),
];

fn packs() -> Vec<Form> {
    let mut out = Vec::new();
    for (operand, at) in PACKS {
        for elements in ["R, B, R", "B, R"] {
            let program = format!(
                "template <class T, class... E> auto c$(T, H<E...>)
  -> decltype({operand});
char c$(...); constexpr int z$ = sizeof(c$(B{{}}, H<{elements}>{{}}));"
            );
            out.push((program, "deduce:c$(", at.to_vec()));
        }
    }
    out
}

/// The failed template is written nowhere: `TT` or `Q::template m` stands
/// for it, and a good use of it is behind the text left out.
fn sites() -> Vec<Form> {
    const ONE: &str = "template <class> class TT";
    const REST: &str = "(sizeof(Inj<T>) + sizeof(F<R>))";
    let ttp = |head: &str, params: &str, result: &str, call: &str| {
        format!(
            "template <{head}, class T> auto c$({params}T, int)
  -> decltype({result});
{} char c$(...); constexpr int z$ = sizeof(c${call});",
            if call.starts_with('<') { format!("template <{head}>") } else { String::new() }
        )
    };
    let mut out = vec![
        (
            ttp(ONE, "", &format!("sizeof(TT<T>) + {REST}"), "<F>(B{}, 1)"),
            "deduce:c$(",
            vec![("T", ONLY), ("TT", OPEN)],
        ),
        (
            ttp(
                "template <class> class... TT",
                "",
                &format!("sizeof(H<TT<T>...>) + {REST}"),
                "<F>(B{}, 1)",
            ),
            "deduce:c$(",
            vec![("H", OPEN), ("T", ONLY)],
        ),
        (
            ttp(ONE, "W<TT>, ", &format!("sizeof(TT<T>) + {REST}"), "(W<F>{}, B{}, 1)"),
            "deduce:c$(",
            vec![("T", ONLY), ("TT", OPEN), ("W", OPEN)],
        ),
        (
            ttp(
                "class Q",
                "Q, ",
                "sizeof(typename Q::template m<T>) + (sizeof(Inj<T>) + sizeof(M::m<R>))",
                "(M{}, B{}, 1)",
            ),
            "deduce:c$(",
            vec![("Inj", OPEN), ("Q", ONLY), ("T", ONLY)],
        ),
    ];
    // The parameter belongs to a class around the template.
    out.push((
        format!(
            "template <template <class> class TT> struct O$ {{
template <class T> static auto c$(T, int) -> decltype(sizeof(TT<T>) + {REST});
static char c$(...); }};
constexpr int z$ = sizeof(O$<F>::c$(B{{}}, 1));"
        ),
        "deduce:O$<F>::c$(",
        vec![("T", ONLY), ("T", OPEN)],
    ));
    // A macro writes a `>`, so the text shows a later end of the name.
    for (result, at) in [
        ("sizeof(H<F2<T, 1 GT, Inj<T>>)", &[("T", OPEN)][..]),
        ("sizeof(H<typename T::template q<1 GT, Inj<T>>)", &[("Inj", OPEN)][..]),
        ("A{F2<T, 1 GT{}, sizeof(Inj<T>) > 1}", &[("T", OPEN)][..]),
        ("A{typename T::template q<1 GT{}, sizeof(Inj<T>) > 1}", &[("Inj", OPEN)][..]),
        ("sizeof((F2<T, 1 GT{}, sizeof(Inj<T>) > 1))", &[(",", NEEDS), ("T", OPEN)][..]),
    ] {
        out.push((ttp("class S", "S, ", result, "(R{}, B{}, 1)"), "deduce:c$(", at.to_vec()));
    }
    // The operator does not hold the failure.
    out.push((
        ttp(ONE, "", "sizeof(TT<T>) * sizeof(T() + F<R>())", "<F>(B{}, 1)"),
        "deduce:c$(",
        vec![("+", OPEN), ("T", ONLY)],
    ));
    // In front of the failure, which is written.
    out.push((
        ttp("class S", "S, ", "sizeof(Inj<T>) + sizeof(F<T>)", "(R{}, B{}, 1)"),
        "deduce:c$(",
        vec![],
    ));
    // Function templates stand for no alias template: the place is known.
    out.push((
        ttp("class S", "S, ", "sizeof(dv<T>()) + sizeof(Inj<T>) + sizeof(F<T>)", "(R{}, B{}, 1)"),
        "deduce:c$(",
        vec![],
    ));
    out
}

fn kiln(dir: &Path, level: u32, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
        .args(["--driver-mode=g++", "--target=aarch64-unknown-linux-gnu", "-w", "-std=c++20"])
        .args(["-fkiln-written-ref-keys", &format!("-fclang-compat={level}")])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

const DUMP: [&str; 2] = ["-fsyntax-only", "-fkiln-dump-written-refs"];

/// The certificate and the skipped places of the key that starts with `name`,
/// as `line:column` and word.
fn said(dump: &str, name: &str) -> (bool, Vec<(String, String)>) {
    let of = format!("keys  key={name}");
    let lines: Vec<&str> = dump.lines().filter(|l| l.starts_with(&of)).collect();
    let word =
        |l: &str, w: &str| l.rsplit_once(w).map(|(_, v)| v.split(' ').next().unwrap().to_owned());
    let account: Vec<&&str> = lines.iter().filter(|l| l.contains(" cert=")).collect();
    assert_eq!(account.len(), 1, "{name}: {lines:?}");
    let unaccounted = word(account[0], " unaccounted=").unwrap();
    let cert = word(account[0], " cert=").unwrap() == "1";
    assert_eq!(unaccounted == "0", cert, "{name}: {lines:?}");
    let place = |at: String| {
        let mut p = at.rsplitn(3, ':');
        let column = p.next().unwrap();
        format!("{}:{column}", p.next().unwrap())
    };
    let at = lines
        .iter()
        .filter_map(|l| Some((place(word(l, " skipped-at=")?), word(l, " reason=")?)))
        .collect();
    (cert, at)
}

/// The name, or the one character, at `line:column` of `source`.
fn text_at(source: &str, at: &str) -> String {
    let (line, column) = at.split_once(':').unwrap();
    let line = source.lines().nth(line.parse::<usize>().unwrap() - 1).unwrap();
    let rest = &line[column.parse::<usize>().unwrap() - 1..];
    let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len());
    rest[..end.max(1)].to_owned()
}

fn check(dump: &str, source: &str, forms: &[Form], tag: &str) {
    let mut wrong = String::new();
    for (i, (program, key, at)) in forms.iter().enumerate() {
        let (cert, places) = said(dump, &key.replace('$', &i.to_string()));
        let mut found: Vec<(String, &str)> =
            places.iter().map(|(at, w)| (text_at(source, at), w.as_str())).collect();
        found.sort();
        // A nested requirement and the one that holds it both name the place.
        found.dedup();
        let mut want: Vec<(String, &str)> = at.iter().map(|&(t, w)| (t.to_owned(), w)).collect();
        want.sort();
        let open = at.iter().any(|&(_, w)| w == OPEN);
        if found != want || cert == open {
            writeln!(wrong, "{program}\n  cert={cert} {found:?}, not {want:?}").unwrap();
        }
    }
    assert!(wrong.is_empty(), "{tag}:\n{wrong}");
}

/// All forms in one unit, in a precompiled header and in a module.
fn everywhere(name: &str, forms: &[Form]) {
    let mut source = COMMON.to_owned();
    for (i, (program, ..)) in forms.iter().enumerate() {
        writeln!(source, "{}", program.replace('$', &i.to_string())).unwrap();
    }
    for level in [19, 22] {
        let dir = scratch(&format!("places-{name}-{level}"));
        let file = |name: &str, text: &str| fs::write(dir.join(name), text).unwrap();
        file("h.h", &source);
        file("u.cpp", "int u;\n");
        let dump = |args: &[&str]| kiln(&dir, level, &[&DUMP[..], args].concat());
        let tag = format!("{name}, level {level}");
        check(&dump(&["-include", "h.h", "u.cpp"]), &source, forms, &tag);
        let _ = kiln(&dir, level, &["-x", "c++-header", "h.h", "-o", "h.pch"]);
        let carried = dump(&["-include-pch", "h.pch", "u.cpp"]);
        check(&carried, &source, forms, &format!("{tag}, header"));
        let module = format!("export module m; export {{ {source}}}\n");
        file("m.cppm", &module);
        file("t.cpp", "import m;\nint t;\n");
        for image in [&[][..], &["-fkiln-bmi-image"]] {
            let _ =
                kiln(&dir, level, &[image, &["--precompile", "m.cppm", "-o", "m.pcm"]].concat());
            let carried = dump(&[image, &["-fmodule-file=m=m.pcm", "t.cpp"]].concat());
            check(&carried, &module, forms, &format!("{tag}, module {image:?}"));
        }
    }
}

#[test]
fn text_that_a_macro_writes_counts() {
    everywhere("macro", &macros());
}

#[test]
fn the_elements_of_a_pack_silence_nothing_else() {
    everywhere("pack", &packs());
}

#[test]
fn a_template_named_through_a_parameter_has_no_known_place() {
    everywhere("site", &sites());
}

/// Text of a second file stands where that file is included, also when it is
/// opened long before or after the text around it.
#[test]
fn text_of_an_included_file_counts() {
    let source = format!(
        "{COMMON}template <class T> concept C0 = requires {{ sizeof(typename T::x) +
#include \"part.h\"
; }};
template <class T> concept C1 = requires {{
#include \"fails.h\"
+ sizeof(Inj<T>); }};
constexpr bool c = C0<B> || C1<B>;\n"
    );
    for level in [19, 22] {
        let dir = scratch(&format!("places-include-{level}"));
        fs::write(dir.join("part.h"), "sizeof(Inj<T>)\n").unwrap();
        fs::write(dir.join("fails.h"), "sizeof(typename T::x)\n").unwrap();
        fs::write(dir.join("u.cpp"), &source).unwrap();
        let dump = kiln(&dir, level, &[&DUMP[..], &["u.cpp"]].concat());
        let line = source.lines().position(|l| l.starts_with("+ sizeof")).unwrap() + 1;
        for (key, at) in [("sat:C0@", "1:8".to_owned()), ("sat:C1@", format!("{line}:10"))] {
            assert_eq!(said(&dump, key), (false, vec![(at, OPEN.to_owned())]), "{key} {level}");
        }
    }
}
