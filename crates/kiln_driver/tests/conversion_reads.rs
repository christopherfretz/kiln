//! The classes an implicit conversion reads (spec/ast.md §18.14.11, WP-6409).
//!
//! Each program has one check twice: `0` and `1` differ in a constructor or a
//! conversion function of a class `P` that the checked expression does not
//! name, and that edit changes which of two overloads is chosen. The key of
//! the check must not be certified where no record leads to `P`.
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

/// The places a conversion can stand in, each with the edits it is tried with.
/// A default argument has none: it is instantiated outside the immediate
/// context, so the failure is an error of the program and no overload changes.
fn places() -> Vec<(&'static str, Check, Vec<Edit>)> {
    let no_ctor = || vec![FROM_INT[0]];
    vec![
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
        // Only the definition of the argument `H` leads to `P`: no record says
        // that it was read.
        (
            "parameter, base of the argument",
            Signature("struct H$ : P$ { H$(); void pick(P$); };", "x.pick(1)"),
            no_ctor(),
        ),
        (
            "parameter, member of the argument",
            Signature("struct H$ { P$ p; H$(); void pick(P$); };", "x.pick(1)"),
            no_ctor(),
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
            Signature("struct H$ { P$ m; };", "x.m = 1"),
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
    ]
}

/// The class `P$` with `edit`, before (`0`) or after (`1`) it.
fn class(edit: Edit, after: bool) -> String {
    let (_, both, before, now) = edit;
    format!("struct P$ {{ {both} {} }};\n", if after { now } else { before })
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
        Concept(helper) => format!(
            "{class}{helper}\n\
             template <class Q> requires C$<Q> char t$(Q &, int);\n\
             template <class Q> int t$(Q &, long);\n"
        ),
        Between(helper) => format!(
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

/// The standard output and the standard error of `kiln++`.
fn run(dir: &Path, level: &str, args: &[&str]) -> (String, String) {
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20"])
        .arg(format!("-fclang-compat={level}"))
        .args(args)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{} {args:?}, level {level}:\n{stderr}", dir.display());
    (String::from_utf8(out.stdout).unwrap(), stderr)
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
        let uses = uses(check);
        std::fs::write(dir.join("h.h"), &declared).unwrap();
        std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {{\n{declared}}}\n"))
            .unwrap();
        std::fs::write(dir.join("pch.cpp"), &uses).unwrap();
        std::fs::write(dir.join("use.cpp"), format!("import m;\n{uses}")).unwrap();
        let on = "-fkiln-written-ref-keys";
        run(&dir, "22", &[on, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        run(&dir, "22", &[on, "--precompile", "m.cppm", "-o", "m.pcm"]);
        run(&dir, "22", &[on, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "image.pcm"]);
        let routes: [&[&str]; 3] = [
            &["-fkiln-pch-snapshot=load", "-include-pch", "h.pch", "pch.cpp"],
            &["-fmodule-file=m=m.pcm", "use.cpp"],
            &["-fmodule-file=m=image.pcm", "-fkiln-bmi-image", "use.cpp"],
        ];
        for args in routes {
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
