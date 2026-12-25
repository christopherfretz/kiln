//! The classes an implicit conversion reads (spec/ast.md §18.14.11, WP-6409).
//!
//! Each program has one check twice: `0` and `1` differ in a constructor or a
//! conversion function of a class `P` that the checked expression does not
//! name, and that edit changes which of two overloads is chosen. The key of
//! the check must not be certified where no record leads to `P`. The associated
//! classes of a row lead to nothing.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;

use scratch::scratch;

/// An edit of `P`: a name, what both versions have, what only the version
/// before the edit has and what only the version after it has.
type Edit = (&'static str, &'static str, &'static str, &'static str);

/// The edits that make `P` convertible from `int`.
const FROM_INT: &[Edit] = &[
    ("no constructor", "P$(void *);", "", "P$(int);"),
    ("deleted", "P$(void *);", "P$(int) = delete;", "P$(int);"),
    ("explicit", "P$(void *);", "explicit P$(int);", "P$(int);"),
    ("ambiguous", "P$(void *); P$(long); P$(unsigned);", "", "P$(int);"),
    ("access", "P$(void *);", "private: P$(int);", "P$(int);"),
    (
        "constraint",
        "P$(void *);",
        "template <class T> P$(T) requires (sizeof(T) == 1);",
        "template <class T> P$(T) requires (sizeof(T) == 4);",
    ),
    (
        "deduction",
        "P$(void *);",
        "template <class T> P$(T *, int = 0);",
        "template <class T> P$(T, int = 0);",
    ),
];

/// The edits that make `P` convertible to `R`, `int` or `bool`.
const TO_R: &[Edit] = &[
    ("no conversion function", "", "", "operator R() const;"),
    ("deleted", "", "operator R() const = delete;", "operator R() const;"),
    ("explicit", "", "explicit operator R() const;", "operator R() const;"),
    ("access", "", "private: operator R() const;", "operator R() const;"),
];
const TO_BOOL: &[Edit] = &[
    ("no conversion function", "", "", "operator bool() const;"),
    ("deleted", "", "operator bool() const = delete;", "operator bool() const;"),
    ("access", "", "private: operator bool() const;", "operator bool() const;"),
];
const AMBIGUOUS_BOOL: Edit = (
    "ambiguous",
    "",
    "operator long() const; operator unsigned() const;",
    "operator bool() const;",
);
const AMBIGUOUS_INT: Edit =
    ("ambiguous", "operator long() const; operator unsigned() const;", "", "operator int() const;");
const TO_CONSTANT: &[Edit] = &[
    ("no conversion function", "", "", "constexpr operator int() const { return 1; }"),
    (
        "deleted",
        "",
        "operator int() const = delete;",
        "constexpr operator int() const { return 1; }",
    ),
    (
        "explicit",
        "",
        "constexpr explicit operator int() const { return 1; }",
        "constexpr operator int() const { return 1; }",
    ),
    (
        "access",
        "",
        "private: constexpr operator int() const { return 1; }",
        "constexpr operator int() const { return 1; }",
    ),
    (
        "ambiguous",
        "constexpr operator long() const { return 1; }
         constexpr operator unsigned() const { return 1; }",
        "",
        "constexpr operator int() const { return 1; }",
    ),
    (
        "narrowing",
        "",
        "constexpr operator double() const { return 1; }",
        "constexpr operator int() const { return 1; }",
    ),
    (
        "not constexpr",
        "",
        "operator int() const { return 1; }",
        "constexpr operator int() const { return 1; }",
    ),
];

/// What is checked, and what the program needs for it: `$` is `0` or `1`.
#[derive(Clone, Copy)]
enum Check {
    /// The expression, in the signature of a function template.
    Signature(&'static str, &'static str),
    /// The declarations of a concept `C$`, which a function template requires.
    Concept(&'static str),
    /// The same, for a concept that is satisfied both times: the overload is
    /// chosen by what the text says.
    Between(&'static str),
}
use Check::{Between, Concept, Signature};

const CHAR_OR_INT: &str = "struct H$ { static char take(P$); static int take(...); };
    template <class Q> concept C$ = sizeof(Q::take(1)) == 1;";

const TO_INT: &str = "operator int() const;";
const TO_POINTER: &str = "operator int *() const;";
const TO_REFERENCE: &str = "operator int &() const;";
const TO_FUNCTION: &str = "using F = int (*)(int); operator F() const;";

/// Operators and sizes whose operands all have the type `P`: a name, the
/// expression, a member of `P` in both versions and the conversion function
/// that the edit adds. At most the associated class of a row leads to `P`.
const OPERANDS: &[(&str, &str, &str, &str)] = &[
    ("call", "Q::mk()(1)", "", TO_FUNCTION),
    ("call, operator()", "Q::mk()(1)", "void operator()(int, int);", TO_FUNCTION),
    ("subscript of a class", "Q::mk()[0]", "", TO_POINTER),
    ("size of new", "new int[Q::mk()]", "", TO_INT),
    ("size of new, initialized", "new int[Q::mk()]{}", "", TO_INT),
    ("size of new, two bounds", "new int[Q::mk()][2]", "", TO_INT),
    ("unary *", "*Q::mk()", "", TO_POINTER),
    ("unary -", "-Q::mk()", "", TO_INT),
    ("unary +", "+Q::mk()", "", TO_INT),
    ("~", "~Q::mk()", "", TO_INT),
    ("++", "++Q::r()", "", TO_REFERENCE),
    ("--", "--Q::r()", "", TO_REFERENCE),
    ("postfix ++", "Q::r()++", "", TO_REFERENCE),
    ("<", "Q::mk() < Q::mk()", "", TO_INT),
    ("==", "Q::mk() == Q::mk()", "", TO_INT),
    ("<=>", "Q::mk() <=> Q::mk()", "", TO_INT),
    ("+", "Q::mk() + Q::mk()", "", TO_INT),
    ("-", "Q::mk() - Q::mk()", "", TO_POINTER),
    ("->*", "Q::mk()->*Q::pm()", "", "operator M$ *() const;"),
];

/// The class of the operands' functions, and what a built-in `<=>` returns.
const OPERAND_CLASS: &str = "
#ifndef ORDERING
#define ORDERING
namespace std {
struct strong_ordering { int n; static const strong_ordering less, equal, equivalent, greater; };
inline constexpr strong_ordering strong_ordering::less{-1}, strong_ordering::equal{0},
    strong_ordering::equivalent{0}, strong_ordering::greater{1};
}
#endif
struct H$ { static P$ mk(); static P$ &r(); static int M$::*pm(); };
";

/// The places a conversion can stand in, each with the edits it is tried with.
/// A default argument has none: it is instantiated outside the immediate
/// context, so the failure is an error of the program and no overload changes.
#[expect(clippy::too_many_lines, reason = "one flat table")]
fn places() -> Vec<(&'static str, Check, Vec<Edit>)> {
    let no_ctor = || vec![FROM_INT[0]];
    let mut places = vec![
        ("parameter", Signature("struct H$ { void pick(P$); };", "x.pick(1)"), FROM_INT.to_vec()),
        (
            "reference parameter",
            Signature("struct H$ { void pick(const P$ &); };", "x.pick(1)"),
            FROM_INT.to_vec(),
        ),
        (
            "parameter in a constraint",
            Concept(
                "struct H$ { void pick(P$); };
                 template <class Q> concept C$ = requires(Q &x) { x.pick(1); };",
            ),
            FROM_INT.to_vec(),
        ),
        ("overload in a constraint", Concept(CHAR_OR_INT), FROM_INT.to_vec()),
        (
            "overload in a constraint, from",
            Concept(
                "struct H$ { static P$ mk(); static char take(R); static int take(...); };
                 template <class Q> concept C$ = sizeof(Q::take(Q::mk())) == 1;",
            ),
            TO_R.to_vec(),
        ),
        (
            "overload that loses",
            Between(
                "struct S$ { S$(int); };
                 struct H$ { static char pick(S$); static int pick(P$); };
                 template <class Q> concept C$ = requires { Q::pick(1); };",
            ),
            no_ctor(),
        ),
        // Performed by the conversion function of `F`, which has a row; the
        // constructors of the target were candidates as well.
        (
            "target of a conversion function",
            Between(
                "struct F$ { operator P$() const; };
                 struct H$ { static F$ mk(); void pick(P$); };
                 template <class Q> concept C$ = requires(Q &x) { x.pick(Q::mk()); };",
            ),
            vec![("ambiguous", "", "", "P$(const struct F$ &);")],
        ),
        (
            "overload in a signature",
            Signature(
                "struct H$ { static char take(P$); static int take(...); };",
                "(sizeof(int[sizeof(x.take(1)) == 1 ? 1 : -1]))",
            ),
            no_ctor(),
        ),
        (
            "parameter, from",
            Signature("struct H$ { static P$ mk(); void pick(R); };", "x.pick(Q::mk())"),
            TO_R.to_vec(),
        ),
        (
            "parameter, from, built-in",
            Signature("struct H$ { static P$ mk(); void pick(int); };", "x.pick(Q::mk())"),
            vec![AMBIGUOUS_INT],
        ),
        (
            "reference parameter, from",
            Signature("struct H$ { static P$ mk(); void pick(R &&); };", "x.pick(Q::mk())"),
            TO_R.to_vec(),
        ),
        (
            "operator argument",
            Signature("struct H$ { void operator+(P$); };", "x + 1"),
            FROM_INT.to_vec(),
        ),
        (
            "operator argument, from",
            Signature("struct H$ { static P$ mk(); void operator+(R); };", "x + Q::mk()"),
            TO_R.to_vec(),
        ),
        (
            "built-in operator",
            Signature("struct H$ { static P$ mk(); };", "Q::mk() << 1"),
            vec![
                ("no conversion function", "", "", "operator int() const;"),
                (
                    "ambiguous",
                    "",
                    "operator long() const; operator unsigned() const;",
                    "operator int() const;",
                ),
            ],
        ),
        ("subscript", Signature("struct H$ { void operator[](P$); };", "x[1]"), FROM_INT.to_vec()),
        // A deleted or private constructor is found out after `P::operator=` is
        // chosen, which has a row.
        (
            "assignment",
            Signature("struct H$ { static P$ &mk(); };", "Q::mk() = 1"),
            FROM_INT.iter().filter(|e| !["deleted", "access"].contains(&e.0)).copied().collect(),
        ),
        (
            "braced list",
            Signature("struct H$ { void pick(P$); };", "x.pick({1})"),
            FROM_INT.to_vec(),
        ),
        (
            "braced list, long",
            Signature("struct H$ { void pick(P$); static long l(); };", "x.pick({Q::l()})"),
            vec![("narrowing", "", "P$(int);", "P$(long);")],
        ),
        (
            "braced list of two",
            Signature("struct H$ { void pick(P$); };", "x.pick({1, 2})"),
            vec![("aggregate", "int a;", "", "int b;")],
        ),
        (
            "element of a braced list",
            Signature("struct H$ { struct I { I(P$); }; void pick(I); };", "x.pick({1})"),
            FROM_INT.to_vec(),
        ),
        (
            "contextual bool",
            Signature("struct H$ { static P$ mk(); };", "Q::mk() ? 1 : 2"),
            [TO_BOOL, &[AMBIGUOUS_BOOL]].concat(),
        ),
        ("operand of !", Signature("struct H$ { static P$ mk(); };", "!Q::mk()"), TO_BOOL.to_vec()),
        (
            "operands of ?:",
            Signature("struct H$ { static P$ mk(); static R r(); };", "true ? Q::mk() : Q::r()"),
            vec![TO_R[0]],
        ),
        (
            "converted constant",
            Signature(
                "template <int N> struct Z$ {}; struct H$ { static constexpr P$ s{}; };",
                "Z$<Q::s>()",
            ),
            TO_CONSTANT.to_vec(),
        ),
        (
            "cast",
            Signature("struct H$ { static P$ mk(); };", "static_cast<decltype(Q::mk())>(1)"),
            no_ctor(),
        ),
        (
            "functional cast",
            Signature("struct H$ { static P$ mk(); };", "decltype(Q::mk())(1)"),
            no_ctor(),
        ),
        (
            "list cast",
            Signature("struct H$ { static P$ mk(); };", "decltype(Q::mk()){1}"),
            no_ctor(),
        ),
        (
            "member of an aggregate",
            Signature(
                "struct A$ { P$ p; }; struct H$ { static A$ mk(); };",
                "decltype(Q::mk()){1}",
            ),
            no_ctor(),
        ),
        ("new", Signature("struct H$ { static P$ mk(); };", "new decltype(Q::mk())(1)"), no_ctor()),
        (
            "alias template",
            Signature(
                "struct H$ { static void pick(P$); };
                 template <class Q> using A$ = decltype(Q::pick(1));",
                "(A$<Q> *)nullptr",
            ),
            no_ctor(),
        ),
        (
            "partial specialization",
            Concept(
                "struct H$ { static void pick(P$); };
                 template <class Q, class = void> struct S$ { static constexpr bool v = false; };
                 template <class Q> struct S$<Q, decltype(Q::pick(1))> {
                   static constexpr bool v = true;
                 };
                 template <class Q> concept C$ = S$<Q>::v;",
            ),
            no_ctor(),
        ),
        (
            "variable template",
            Concept(
                "struct H$ { static char pick(P$); static int pick(...); };
                 template <class Q> constexpr bool v$ = sizeof(Q::pick(1)) == 1;
                 template <class Q> concept C$ = v$<Q>;",
            ),
            no_ctor(),
        ),
        (
            "noexcept",
            Concept(
                "struct H$ { static void pick(P$) noexcept; static void pick(...); };
                 template <class Q> concept C$ = noexcept(Q::pick(1));",
            ),
            vec![("no constructor", "P$(void *);", "", "P$(int) noexcept;")],
        ),
    ];
    places.extend(OPERANDS.iter().map(|&(place, expr, both, after)| {
        let edit = ("no conversion function", both, "", after);
        (place, Signature(OPERAND_CLASS, expr), vec![edit])
    }));
    places
}

/// The class `P$` with `edit`, before (`0`) or after (`1`) it.
fn class(edit: Edit, after: bool) -> String {
    let (_, both, before, now) = edit;
    let own = if after { now } else { before };
    format!("struct M$ {{ int m; }};\nstruct P$ {{ {both} {own} }};\n")
}

/// The declarations of `check` with `edit`, the names numbered by `n`.
fn declarations(check: Check, edit: Edit, after: bool, n: &str) -> String {
    let class = class(edit, after);
    let text = match check {
        Signature(helper, expr) => format!(
            "{class}{helper}\n\
             template <class Q> char t$(Q &x, int, decltype({expr}) (*)() = nullptr);\n\
             template <class Q> int t$(Q &, long);\n"
        ),
        Concept(helper) | Between(helper) => format!(
            "{class}{helper}\n\
             template <class Q> requires C$<Q> char t$(Q &, int);\n\
             template <class Q> int t$(Q &, long);\n"
        ),
    };
    text.replace('$', n)
}

/// The calls that choose between the overloads, with what each must choose.
fn uses(check: Check) -> String {
    let before = if matches!(check, Between(_)) { 1 } else { 4 };
    let after = 5 - before;
    format!(
        "void use(H0 &h0, H1 &h1) {{\n\
         auto a = t0(h0, 0); static_assert(sizeof a == {before});\n\
         auto b = t1(h1, 0); static_assert(sizeof b == {after});\n}}\n"
    )
}

/// The arguments of a run that dumps the keys.
const DUMP: &[&str] = &["-fsyntax-only", "-fkiln-written-ref-keys", "-fkiln-dump-written-refs"];

/// What `kiln++` does with `args` in `dir`.
fn output(dir: &Path, level: &str, args: &[&str]) -> std::process::Output {
    Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20"])
        .arg(format!("-fclang-compat={level}"))
        .args(args)
        .output()
        .unwrap()
}

/// The standard output and the standard error of `kiln++`.
fn run(dir: &Path, level: &str, args: &[&str]) -> (String, String) {
    let out = output(dir, level, args);
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{} {args:?}, level {level}:\n{stderr}", dir.display());
    (String::from_utf8(out.stdout).unwrap(), stderr)
}

/// The standard error of `kiln++` for a program that is an error.
fn run_rejected(dir: &Path, level: &str, args: &[&str]) -> String {
    let out = output(dir, level, args);
    assert_eq!(out.status.code(), Some(1), "{} {args:?}, level {level}", dir.display());
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// `unaccounted=` and `cert=` of each key of `text` that starts with one of
/// `heads`.
fn accounts<'a>(text: &'a str, heads: &[&str]) -> Vec<(&'a str, &'a str)> {
    text.lines()
        .filter_map(|l| l.strip_prefix("keys  key="))
        .filter(|l| heads.iter().any(|h| l.starts_with(h)))
        .filter_map(|l| {
            let (_, count) = l.split_once(" unaccounted=")?;
            let (_, cert) = l.split_once(" cert=")?;
            Some((count.split(' ').next()?, cert.split(' ').next()?))
        })
        .collect()
}

/// The accounts of the check before the edit.
fn before(text: &str) -> Vec<(&str, &str)> {
    accounts(text, &["deduce:t0(", "sat:C0@"])
}

/// The arguments that read what [`carry`] wrote: through a PCH, a replayed
/// module and a declaration image.
const ROUTES: [&[&str]; 3] = [
    &["-fkiln-pch-snapshot=load", "-include-pch", "h.pch", "pch.cpp"],
    &["-fmodule-file=m=m.pcm", "use.cpp"],
    &["-fmodule-file=m=image.pcm", "-fkiln-bmi-image", "use.cpp"],
];

/// Puts `declared` in a PCH, a module interface and its declaration image, and
/// `uses` in the files that read them.
fn carry(dir: &Path, declared: &str, uses: &str) {
    std::fs::write(dir.join("h.h"), declared).unwrap();
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{declared}}}\n"))
        .unwrap();
    std::fs::write(dir.join("pch.cpp"), uses).unwrap();
    std::fs::write(dir.join("use.cpp"), format!("import m;\n{uses}")).unwrap();
    let on = "-fkiln-written-ref-keys";
    run(dir, "22", &[on, "-x", "c++-header", "h.h", "-o", "h.pch"]);
    run(dir, "22", &[on, "--precompile", "m.cppm", "-o", "m.pcm"]);
    run(dir, "22", &[on, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "image.pcm"]);
}

/// A program of the grid that is no pair, or whose key is certified.
fn fault(dir: &Path, name: &str, level: &str, args: &[&str]) -> Option<String> {
    let (text, _) = run(dir, level, args);
    let found = before(&text);
    let open = !found.is_empty() && found.iter().all(|&(_, cert)| cert == "0");
    (!open).then(|| format!("{name}, level {level}: {found:?}"))
}

/// Every place with every edit: the overload chosen changes, so the key of
/// the check before the edit is not certified.
#[test]
fn an_unrecorded_class_of_a_conversion_is_counted() {
    let dir = scratch("conversion-reads-grid");
    let mut faults = Vec::new();
    let mut programs = 0;
    for (place, check, edits) in places() {
        for edit in edits {
            let source = [
                "struct R {};\n",
                &declarations(check, edit, false, "0"),
                &declarations(check, edit, true, "1"),
                &uses(check),
            ]
            .concat();
            std::fs::write(dir.join("a.cpp"), source).unwrap();
            for level in ["22", "19"] {
                programs += 1;
                let args = [DUMP, &["a.cpp"]].concat();
                faults.extend(fault(&dir, &format!("{place}, {}", edit.0), level, &args));
            }
        }
    }
    assert!(faults.is_empty(), "{} of {programs}:\n{}", faults.len(), faults.join("\n"));
}

/// The same with the check's templates and classes in a PCH, a replayed module
/// and a declaration image: the first edit of each place.
#[test]
fn an_unrecorded_class_is_counted_through_a_pch_and_a_module() {
    let dir = scratch("conversion-reads-carried");
    let mut faults = Vec::new();
    for (place, check, edits) in places() {
        let declared = [
            "struct R {};\n",
            &declarations(check, edits[0], false, "0"),
            &declarations(check, edits[0], true, "1"),
        ]
        .concat();
        carry(&dir, &declared, &uses(check));
        for args in ROUTES {
            let name = format!("{place}, {}", args[0]);
            faults.extend(fault(&dir, &name, "22", &[DUMP, args].concat()));
        }
    }
    assert!(faults.is_empty(), "{}:\n{}", faults.len(), faults.join("\n"));
}

/// What a record names is not counted: a performed conversion (its
/// constructor or conversion function has a row), a class in the arguments of
/// the key or around its template, and a class a row names.
#[test]
fn a_recorded_class_of_a_conversion_is_not_counted() {
    let programs = [
        ("performed", "struct P { P(int); }; struct H { void pick(P); };", "x.pick(1)", "H"),
        (
            "performed, from",
            "struct P { operator int(); }; struct H { P &mk(); void pick(int); };",
            "x.pick(x.mk())",
            "H",
        ),
        ("argument", "struct P { P(void *); void pick(P); };", "x.pick(1)", "P"),
        (
            "argument of an argument",
            "struct P { P(void *); }; template <class T> struct G { void pick(T); };
             using H = G<P>;",
            "x.pick(1)",
            "H",
        ),
        (
            "class of a row",
            "struct P { P(void *); static void pick(P); }; struct H { P &p(); };",
            "x.p().pick(1)",
            "H",
        ),
        (
            "enclosing class",
            "struct P { P(void *); struct H { void pick(P); }; }; using H = P::H;",
            "x.pick(1)",
            "H",
        ),
    ];
    let dir = scratch("conversion-reads-named");
    for (name, classes, expr, arg) in programs {
        let source = format!(
            "{classes}\ntemplate <class Q> concept C0 = requires(Q &x) {{ {expr}; }};\n\
             constexpr bool b = C0<{arg}>;\n"
        );
        std::fs::write(dir.join("a.cpp"), source).unwrap();
        for level in ["22", "19"] {
            let (text, _) = run(&dir, level, &[DUMP, &["a.cpp"]].concat());
            assert_eq!(before(&text), [("0", "1")], "{name}, level {level}\n{text}");
        }
    }
}

/// A check whose key reads a class that only a definition leads to.
struct Edge {
    name: &'static str,
    /// The classes: `@` is where the edit goes, `H` is the key's argument.
    classes: &'static str,
    edit: &'static str,
    /// The expression that is checked for `Q &x`, or, with `C0` in it, the
    /// declarations of the concept.
    expr: &'static str,
    /// Whether the check is satisfied before and after the edit.
    answers: (bool, bool),
    /// Whether the class is named, so that the key keeps its certificate.
    cert: &'static str,
}

const fn edge(
    name: &'static str,
    classes: &'static str,
    expr: &'static str,
    cert: &'static str,
) -> Edge {
    Edge { name, classes, edit: "P(int);", expr, answers: (false, true), cert }
}

/// A concept that is satisfied by the value of a variable, which the key of the
/// alias `A0` reads.
const IN_INITIALIZER: &str = "template <bool> struct Z { static constexpr bool r = false; };
    template <> struct Z<true> { static constexpr bool r = true; };
    template <class Q> constexpr bool v = __is_constructible(Q, int);
    template <class Q> using A0 = Z<v<Q>>;
    template <class Q> concept C0 = A0<Q>::r;";

/// A concept that is satisfied by the overload a deduction chooses. (The key of
/// a concept counts every class with a pointer to member as a member.)
const IN_DEDUCTION: &str = "template <class Q> char f0(int, decltype(Q::pick(1)) (*)() = nullptr);
    template <class> int f0(...);
    template <class Q> concept C0 = sizeof(f0<Q>(0)) == 1;";

/// The closure of a named class's definition: its bases and the types of its
/// non-static data members, and so on through them. `P` is edited.
const EDGES: &[Edge] = &[
    edge(
        "base",
        "struct P { P(void *); @ }; struct H : P { H(); void pick(P); };",
        "x.pick(1)",
        "1",
    ),
    edge(
        "base of a base",
        "struct P { P(void *); @ }; struct B : P { B(); };
         struct H : B { void pick(P); };",
        "x.pick(1)",
        "1",
    ),
    edge(
        "member",
        "struct P { P(void *); @ }; struct H { P m; H(); void pick(P); };",
        "x.pick(1)",
        "1",
    ),
    edge(
        "base of a member",
        "struct P { P(void *); @ }; struct M : P { M(); };
         struct H { M m; void pick(P); };",
        "x.pick(1)",
        "1",
    ),
    edge(
        "member of an anonymous union",
        "struct P { P(void *); @ }; struct H { union { P m; int i; }; H(); void pick(P); };",
        "x.pick(1)",
        "1",
    ),
    edge(
        "array",
        "struct P { P(void *); @ }; struct H { P m[2]; H(); void pick(P); };",
        "x.pick(1)",
        "1",
    ),
    edge(
        "array of arrays",
        "struct P { P(void *); @ }; struct H { P m[2][3]; H(); void pick(P); };",
        "x.pick(1)",
        "1",
    ),
    edge(
        "member of an explicit specialization",
        "struct P { P(void *); @ }; template <class T> struct Y;
         template <> struct Y<int> { P m; Y(); void pick(P); }; using H = Y<int>;",
        "x.pick(1)",
        "1",
    ),
    edge(
        "assignment to a member",
        "struct P { P(void *); @ }; struct H { P m; H(); };",
        "x.m = 1",
        "1",
    ),
    // The initializer of `v<H>` has an account of its own.
    edge(
        "array, in a variable's initializer",
        "struct P { P(void *); @ }; struct H { P m[2]; H(P); };",
        IN_INITIALIZER,
        "1",
    ),
    edge(
        "class of a pointer member, in a variable's initializer",
        "struct P { P(void *); @ }; struct H { P *m; H(P); };",
        IN_INITIALIZER,
        "0",
    ),
    // The text names an instantiated class by its name only: what its
    // definition is made of is the result of a substitution.
    edge(
        "member of an instantiated class",
        "struct P { P(void *); @ };
         template <class T> struct Y { P m; Y(); void pick(P); }; using H = Y<int>;",
        "x.pick(1)",
        "0",
    ),
    edge(
        "dependent base",
        "struct P { P(void *); @ }; struct R { using type = P; };
         template <class T> struct Y : T::type { Y(); void pick(typename T::type); };
         using H = Y<R>;",
        "x.pick(1)",
        "0",
    ),
    edge(
        "member of a class in an instantiated class",
        "struct P { P(void *); @ };
         template <class T> struct Y { struct I { P m; I(); void pick(P); }; };
         using H = Y<int>::I;",
        "x.pick(1)",
        "0",
    ),
    // No part of the closure.
    edge(
        "static member",
        "struct P { P(void *); @ }; struct H { static P m; void pick(P); };",
        "x.pick(1)",
        "0",
    ),
    edge(
        "class of a pointer member",
        "struct P { P(void *); @ }; struct H { P *m; void pick(P); };",
        "x.pick(1)",
        "0",
    ),
    edge(
        "class of a reference member",
        "struct P { P(void *); @ }; struct H { P &m; void pick(P); };",
        "x.pick(1)",
        "0",
    ),
    edge(
        "class of a pointer to member",
        "struct P { P(void *); @ }; struct H { int P::*m; void pick(P); };",
        "x.pick(1)",
        "0",
    ),
    // Whether the result is derived from the parameter's class is read.
    Edge {
        name: "result of a conversion function",
        classes: "struct B {}; struct P @ {};
                  struct H { B m; operator P() const; static H mk(); void pick(B); };",
        edit: ": B",
        expr: "x.pick(Q::mk())",
        answers: (false, true),
        cert: "0",
    },
    Edge {
        name: "result of a conversion function, reference",
        classes: "struct B {}; struct P @ {};
                  struct H { B m; operator P() const; static H mk(); void pick(const B &); };",
        edit: ": B",
        expr: "x.pick(Q::mk())",
        answers: (false, true),
        cert: "0",
    },
    // A member of these types reads the class's declaration only: a
    // conversion of the class that has it does not depend on `P`.
    Edge {
        name: "pointer",
        classes: "struct P { @ }; struct H { P *m; H(void *); void pick(H); };",
        edit: "P(int); operator int();",
        expr: "x.pick(1)",
        answers: (false, false),
        cert: "1",
    },
    Edge {
        name: "reference",
        classes: "struct P { @ }; struct H { P &m; H(void *); void pick(H); };",
        edit: "P(int); operator int();",
        expr: "x.pick(1)",
        answers: (false, false),
        cert: "1",
    },
    Edge {
        name: "pointer to member",
        classes: "struct P { @ }; struct H { int P::*m; H(void *); static void pick(H); };",
        edit: "P(int); operator int();",
        expr: IN_DEDUCTION,
        answers: (false, false),
        cert: "1",
    },
    Edge {
        name: "pointer, in an aggregate",
        classes: "struct P { @ }; struct A { P *p; }; struct H { P *m; A a; void pick(A); };",
        edit: "P(int); operator int();",
        expr: "x.pick({x.m})",
        answers: (true, true),
        cert: "1",
    },
];

/// The program of `e`, before or after the edit: its declarations and its use.
fn edge_program(e: &Edge, after: bool) -> (String, String) {
    let concept = if e.expr.contains("C0") {
        e.expr.to_owned()
    } else {
        format!("template <class Q> concept C0 = requires(Q &x) {{ {}; }};", e.expr)
    };
    let declared =
        format!("{}\n{concept}\n", e.classes.replace('@', if after { e.edit } else { "" }));
    let answer = if after { e.answers.1 } else { e.answers.0 };
    (declared, format!("static_assert(C0<H> == {answer});\n"))
}

/// Whether the key of `e` has the certificate it must have: before the edit,
/// and after one that does not change the answer.
fn edge_fault(dir: &Path, e: &Edge, level: &str, args: &[&str]) -> Option<String> {
    let (text, _) = run(dir, level, args);
    let head = match e.expr {
        IN_INITIALIZER => "alias:A0@",
        IN_DEDUCTION => "deduce:f0(int",
        _ => "sat:C0@",
    };
    let found = accounts(&text, &[head]);
    let ok = matches!(found[..], [(n, c)] if c == e.cert && (n == "0") == (c == "1"));
    (!ok).then(|| format!("{}, level {level}, {}: {found:?}", e.name, args.join(" ")))
}

#[test]
fn the_closure_of_a_named_class_is_named() {
    let dir = scratch("conversion-reads-edges");
    let mut faults = Vec::new();
    for e in EDGES {
        for level in ["22", "19"] {
            for after in [true, false] {
                let (declared, uses) = edge_program(e, after);
                std::fs::write(dir.join("a.cpp"), format!("{declared}{uses}")).unwrap();
                let args = [DUMP, &["a.cpp"]].concat();
                if after && e.answers.0 != e.answers.1 {
                    // Its answer is asserted by the program.
                    run(&dir, level, &args);
                } else {
                    faults.extend(edge_fault(&dir, e, level, &args));
                }
            }
        }
        let (declared, uses) = edge_program(e, false);
        carry(&dir, &declared, &uses);
        for args in ROUTES {
            faults.extend(edge_fault(&dir, e, "22", &[DUMP, args].concat()));
        }
    }
    assert!(faults.is_empty(), "{}:\n{}", faults.len(), faults.join("\n"));
}

/// A call of an object of a closure type, or of a class made from one.
struct ClosureCall {
    name: &'static str,
    /// The declaration of `get`: `@` is where `lambda` and the edits go.
    declared: &'static str,
    lambda: &'static str,
    /// The size of the result after each edit, or `0` if the call is an error;
    /// before them it is 4.
    edits: &'static [(&'static str, usize)],
    /// `unaccounted=` and `cert=` of the key, before and after the edits.
    account: (&'static str, &'static str),
}

const BY_VALUE: &str = "using L = decltype(@); L get();";
const THROUGH_CONST: &str = "using L = decltype(@); const L &get();";

const CLOSURE_CALLS: &[ClosureCall] = &[
    // The conversion to a pointer to function is chosen, or may be.
    ClosureCall {
        name: "mutable, through const",
        declared: THROUGH_CONST,
        lambda: "[](int) mutable -> int { return 1; }",
        edits: &[
            ("[k = 1](int) mutable -> int { return 1; }", 0),
            ("[](int) mutable -> char { return 1; }", 1),
        ],
        account: ("2", "0"),
    },
    ClosureCall {
        name: "enable_if",
        declared: BY_VALUE,
        lambda: "[](int) __attribute__((enable_if(false, \"\"))) -> int { return 1; }",
        edits: &[
            ("[k = 1](int) __attribute__((enable_if(false, \"\"))) -> int { return 1; }", 0),
            ("[](int) __attribute__((enable_if(false, \"\"))) -> char { return 1; }", 1),
        ],
        account: ("2", "0"),
    },
    ClosureCall {
        name: "explicit object parameter",
        declared: BY_VALUE,
        lambda: "[](this auto, int) -> int { return 1; }",
        edits: &[
            ("[k = 1](this auto, int) -> int { return 1; }", 4),
            ("[](this auto, int) -> char { return 1; }", 1),
        ],
        account: ("2", "0"),
    },
    ClosureCall {
        name: "derived from a closure",
        declared: "using L = decltype([](int) mutable -> int { return 1; });
            struct D : L { using F = char (*)(unsigned long); @ };
            const D &get();",
        lambda: "",
        edits: &[("operator F() const;", 1)],
        account: ("2", "0"),
    },
    ClosureCall {
        name: "converted to a closure",
        declared: "using L = decltype([](int) -> int { return 1; });
            struct D {
              using E = int (*)(int); using F = char (*)(unsigned long);
              operator L() const; operator E() const; @
            };
            const D &get();",
        lambda: "",
        edits: &[("operator F() const;", 1)],
        account: ("2", "0"),
    },
    // It cannot win.
    ClosureCall {
        name: "plain",
        declared: BY_VALUE,
        lambda: "[](int) -> int { return 1; }",
        edits: &[("[k = 1](int) -> int { return 1; }", 4), ("[](int) -> char { return 1; }", 1)],
        account: ("0", "1"),
    },
    ClosureCall {
        name: "plain, through const",
        declared: THROUGH_CONST,
        lambda: "[](int) -> int { return 1; }",
        edits: &[("[k = 1](int) -> int { return 1; }", 4), ("[](int) -> char { return 1; }", 1)],
        account: ("0", "1"),
    },
    ClosureCall {
        name: "mutable",
        declared: BY_VALUE,
        lambda: "[](int) mutable -> int { return 1; }",
        edits: &[
            ("[k = 1](int) mutable -> int { return 1; }", 4),
            ("[](int) mutable -> char { return 1; }", 1),
        ],
        account: ("0", "1"),
    },
    ClosureCall {
        name: "generic",
        declared: BY_VALUE,
        lambda: "[](auto) -> int { return 1; }",
        edits: &[("[k = 1](auto) -> int { return 1; }", 4), ("[](auto) -> char { return 1; }", 1)],
        account: ("0", "1"),
    },
    // The one miss is that of the constraint, which has a key of its own.
    ClosureCall {
        name: "requires-clause",
        declared: BY_VALUE,
        lambda: "[](auto x) -> int requires (sizeof(x) == 8) { return 1; }",
        edits: &[
            ("[k = 1](auto x) -> int requires (sizeof(x) == 8) { return 1; }", 4),
            ("[](auto x) -> char requires (sizeof(x) == 8) { return 1; }", 1),
        ],
        account: ("1", "0"),
    },
    ClosureCall {
        name: "static",
        declared: BY_VALUE,
        lambda: "[](int) static -> int { return 1; }",
        edits: &[("[](int) -> int { return 1; }", 4), ("[](int) static -> char { return 1; }", 1)],
        account: ("0", "1"),
    },
];

/// A call of a closure counts its class only where the conversion to a pointer
/// to function may be chosen instead of the `operator()`. Elsewhere a row names
/// the `operator()`, and nothing but the text of the lambda decides the call.
#[test]
fn a_closure_is_counted_where_its_conversion_may_win_a_call() {
    let dir = scratch("conversion-reads-closures");
    let source = |call: &ClosureCall, text: &str, size: usize| {
        format!(
            "{}\ntemplate <int> struct Z {{}};\n\
             template <class T> using K = Z<sizeof(get()(sizeof(T)))>;\n\
             static_assert(__is_same(K<int>, Z<{size}>));\n",
            call.declared.replace('@', text)
        )
    };
    for call in CLOSURE_CALLS {
        for level in ["22", "19"] {
            let args = [DUMP, &["-std=c++23", "a.cpp"]].concat();
            for &(text, size) in [(call.lambda, 4)].iter().chain(call.edits) {
                let name = format!("{}, level {level}: {text}", call.name);
                std::fs::write(dir.join("a.cpp"), source(call, text, size)).unwrap();
                if size == 0 {
                    let stderr = run_rejected(&dir, level, &args);
                    assert!(stderr.contains("no matching function"), "{name}\n{stderr}");
                    continue;
                }
                let (dump, _) = run(&dir, level, &args);
                assert_eq!(accounts(&dump, &["alias:K@"]), [call.account], "{name}\n{dump}");
                let row = dump.lines().any(|l| {
                    l.contains("operator  '(' -> (lambda)::operator()") && l.contains(" in=K@")
                });
                assert!(row || call.account.1 == "0", "{name}\n{dump}");
            }
        }
    }
}

/// A closure that is the argument of the key is named by it.
#[test]
fn a_closure_that_is_an_argument_is_not_counted() {
    let dir = scratch("conversion-reads-closure-argument");
    for (text, size) in [("int", 4), ("char", 1)] {
        let source = format!(
            "using L = decltype([](int) mutable -> {text} {{ return 1; }});\n\
             template <int> struct Z {{}}; template <class F> const F &get();\n\
             template <class F> using K = Z<sizeof(get<F>()(1))>;\n\
             static_assert(__is_same(K<L>, Z<{size}>));\n"
        );
        std::fs::write(dir.join("a.cpp"), source).unwrap();
        for level in ["22", "19"] {
            let (dump, _) = run(&dir, level, &[DUMP, &["-std=c++23", "a.cpp"]].concat());
            assert_eq!(accounts(&dump, &["alias:K@"]), [("0", "1")], "{level}\n{dump}");
        }
    }
}

/// A class that is only the result of a conversion function, in a deduction:
/// `A : B` changes the overload that is chosen.
#[test]
fn a_conversion_functions_result_is_counted_in_a_deduction() {
    let dir = scratch("conversion-reads-result");
    for (base, size) in [("", 8), (": B", 1)] {
        let source = format!(
            "struct B {{}}; struct A {base} {{}}; struct S {{ operator A() const; }};\n\
             void take(B);\n\
             template <class F, class = decltype(take(static_cast<F (*)()>(nullptr)()))>\n\
             char p(int);\n\
             template <class> long p(...);\n\
             static_assert(sizeof(p<S>(0)) == {size});\n"
        );
        std::fs::write(dir.join("a.cpp"), source).unwrap();
        for level in ["22", "19"] {
            let (text, _) = run(&dir, level, &[DUMP, &["a.cpp"]].concat());
            if base.is_empty() {
                assert_eq!(accounts(&text, &["deduce:p(int)"]), [("2", "0")], "{level}\n{text}");
            }
        }
    }
}

/// A construction without arguments converts nothing, so its class is not
/// counted; one with an argument reads the class.
#[test]
fn a_construction_without_arguments_is_not_counted() {
    let dir = scratch("conversion-reads-no-arguments");
    for (construction, account) in
        [("P()", ("0", "1")), ("P{}", ("0", "1")), ("L{}", ("0", "1")), ("P(1)", ("1", "0"))]
    {
        let source = format!(
            "namespace std {{ using size_t = decltype(sizeof 0);\n\
             template <class E> class initializer_list {{\n\
             const E *b; size_t n;\n\
             public: constexpr size_t size() const {{ return n; }} }}; }}\n\
             struct P {{ int v; constexpr P() : v(0) {{}} constexpr P(int i) : v(i) {{}} }};\n\
             struct L {{ int v; constexpr L(std::initializer_list<int>) : v(0) {{}} }};\n\
             template <int> struct I {{}};\n\
             template <class T> using K = I<{construction}.v + sizeof(T)>;\n\
             K<int> k;\n"
        );
        std::fs::write(dir.join("a.cpp"), source).unwrap();
        for level in ["22", "19"] {
            let (text, _) = run(&dir, level, &[DUMP, &["a.cpp"]].concat());
            assert_eq!(accounts(&text, &["alias:K@"]), [account], "{construction} {level}\n{text}");
        }
    }
}

/// Five places where a key is not certified for another reason than the class
/// `A` a conversion reads: something it reads has an account that is not
/// proved, and the census names it by its letter. A change that proves the
/// account moves this test, and then the class has to be counted there (or be
/// recorded), because `A(int)` changes the answer.
#[test]
fn an_unproved_account_hides_an_unrecorded_class() {
    const PLACES: &[(&str, &str, &str)] = &[
        (
            "the initializer of a variable template",
            "template <class T> constexpr int V = sizeof(H::pick(T{}, 0));
             template <class T> using K = I<V<T>>;",
            "b=1",
        ),
        (
            "the initializer of a static data member",
            "template <class T> struct B { static constexpr int v = sizeof(H::pick(T{}, 0)); };
             template <class T> using K = I<B<T>::v>;",
            "b=1",
        ),
        (
            "a deduced return type",
            "template <class T> auto f(T t) {
               if constexpr (sizeof(H::pick(t, 0)) == 1) return I<1>(); else return I<4>(); }
             template <class T> using K = decltype(f(T{}));",
            "e=1",
        ),
        (
            "an exception specification",
            "template <class T> void f(T) noexcept(sizeof(H::pick(T{}, 0)) == 1);
             template <class T> using K = I<noexcept(f(T{})) ? 1 : 4>;",
            "d=1",
        ),
        (
            "the arguments of a partial specialization",
            "template <class T, int = 1> struct Z { static constexpr int v = 4; };
             template <class T> struct Z<T, sizeof(H::pick(T{}, 0))> { static constexpr int v = 1; };
             template <class T> using K = I<Z<T>::v>;",
            "g=1",
        ),
    ];
    let dir = scratch("conversion-reads-unproved");
    for &(place, templates, letter) in PLACES {
        for (ctor, answer) in [("", "I<4>"), ("A(int);", "I<1>")] {
            let source = format!(
                "struct No {{}}; struct A {{ A(No); {ctor} }};\n\
                 struct H {{ static char pick(A, int); static int pick(...); }};\n\
                 template <int> struct I {{}};\n{templates}\n\
                 static_assert(__is_same(K<int>, {answer}));\n"
            );
            std::fs::write(dir.join("a.cpp"), source).unwrap();
            for level in ["22", "19"] {
                let (text, _) = run(&dir, level, &[DUMP, &["a.cpp"]].concat());
                if !ctor.is_empty() {
                    continue;
                }
                assert_eq!(accounts(&text, &["alias:K@"]), [("1", "0")], "{place} {level}\n{text}");
                let census = ["-fsyntax-only", "-fkiln-written-ref-keys"];
                let census = [&census[..], &["-fkiln-dump-written-ref-census", "a.cpp"]].concat();
                let (text, _) = run(&dir, level, &census);
                let charges = text.lines().find(|l| l.starts_with("census-extent-charges "));
                let reasons: Vec<&str> = charges
                    .unwrap_or_default()
                    .split(' ')
                    .filter(|t| t.contains('=') && !t.ends_with("=0") && !t.starts_with("i="))
                    .collect();
                assert_eq!(reasons, [letter], "{place} {level}: {charges:?}");
            }
        }
    }
}

/// The default argument of a template parameter, in a deduction that succeeds,
/// and the default argument of a constructor whose `noexcept` a trait asks
/// for: the edit of `A` changes the answer, so the key is not certified.
#[test]
fn a_class_read_by_a_default_argument_is_counted() {
    let templated = |ctor: &str, answer: &str| {
        format!(
            "struct No {{}}; struct A {{ A(No); {ctor} }};\n\
             struct H {{ static char pick(A, int); static int pick(...); }};\n\
             template <int> struct I {{}};\n\
             template <class T, int N = sizeof(H::pick(T{{}}, 0))> I<N> f(T);\n\
             template <class T> using K = decltype(f(T{{}}));\n\
             static_assert(__is_same(K<int>, {answer}));\n"
        )
    };
    let constructor = |ctor: &str, answer: &str| {
        format!(
            "struct A {{ A(void *) noexcept; {ctor} }};\n\
             struct Src {{}}; struct Log {{ Log(Src, A = nullptr) noexcept; }};\n\
             template <class T, T V> struct IC {{ static constexpr T value = V; }};\n\
             template <class T> using K = IC<bool, __is_nothrow_constructible(T, Src)>;\n\
             static_assert(K<Log>::value == {answer});\n"
        )
    };
    let programs = [
        [templated("", "I<4>"), templated("A(int);", "I<1>")],
        [constructor("", "true"), constructor("A(decltype(nullptr)) noexcept(false);", "false")],
    ];
    let dir = scratch("conversion-reads-default-argument");
    for [source, edited] in programs {
        for level in ["22", "19"] {
            std::fs::write(dir.join("a.cpp"), &edited).unwrap();
            run(&dir, level, &["-fsyntax-only", "a.cpp"]);
            std::fs::write(dir.join("a.cpp"), &source).unwrap();
            let (text, _) = run(&dir, level, &[DUMP, &["a.cpp"]].concat());
            let found = accounts(&text, &["alias:K@"]);
            assert!(matches!(found[..], [(_, "0")]), "{level} {found:?}\n{source}{text}");
        }
    }
}
