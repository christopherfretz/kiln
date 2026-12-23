//! The start-up summary of a unit (spec/ast.md §25.7, WP-5604): the two
//! bits, computed in every C++ parse, read through the front-end entry and
//! printed by `-fkiln-dump-startup-summary`. Each row is one program with
//! what every clause of a bit needs to be seen; the programs of
//! `late_definition_init/` check that no bit reads `false` where the IR
//! has the start-up code.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::Command;

use kiln_ast::static_init::StartupSummary;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

const TRIPLE: &str = "--target=x86_64-unknown-linux-gnu";
const DUMP: &str = "-fkiln-dump-startup-summary";
const LEVELS: [&str; 2] = ["-fclang-compat=22", "-fclang-compat=19"];

fn kiln(args: &[&str]) -> Command {
    let mut c = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"));
    c.env_remove("KILN_STARTUP_SUMMARY").args([TRIPLE, "-w"]).args(args);
    c
}

/// The standard output of a run that succeeds.
fn output(c: &mut Command) -> String {
    let o = c.output().unwrap();
    assert!(o.status.success(), "{c:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

/// The summary of file `src` through the library entry.
fn summary(src: &str, extra: &[&str]) -> Option<StartupSummary> {
    let mut cl = vec!["-fsyntax-only", TRIPLE, "-w"];
    cl.extend(extra);
    cl.push(src);
    let cl: Vec<String> = cl.into_iter().map(str::to_owned).collect();
    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| fe.startup_summary);
    r.unwrap().value.unwrap()
}

/// `(instantiated_startup, two_startup_actions)`.
fn bits(s: &StartupSummary) -> (bool, bool) {
    (s.instantiated_startup, s.two_startup_actions)
}

/// One program: a name, the source, the two bits, and the counts of
/// actions, instantiated actions, undecided and instantiated undecided
/// variables.
type Row = (&'static str, &'static str, (bool, bool), [u32; 4]);

const DYN: &str = "int dyn();\n";
const NO: bool = false;
const YES: bool = true;

/// Programs that compile, in C++20.
const PROGRAMS: &[Row] = &[
    ("nothing", "int a = 1; int b; const char *s = \"x\"; int *p = &a;", (NO, NO), [0; 4]),
    // The kinds of start-up action, each alone.
    ("dynamic", "int a = dyn();", (NO, NO), [1, 0, 0, 0]),
    (
        "registered destruction alone",
        "struct D { constexpr D() {} ~D(); }; D d;",
        (NO, NO),
        [1, 0, 0, 0],
    ),
    (
        "destructor constexpr but not constant",
        "int g; struct D { int a; constexpr D(int x) : a(x) {} constexpr ~D() { if (a) ++g; } };\n\
         D zero(0); D one(1);",
        (NO, NO),
        [1, 0, 0, 0],
    ),
    (
        "constant destruction",
        "struct D { constexpr D() {} constexpr ~D() {} }; D d; constinit D e;",
        (NO, NO),
        [0; 4],
    ),
    // One variable with both is one action.
    (
        "constructor and destructor of one variable",
        "struct D { D(); ~D(); }; D d;",
        (NO, NO),
        [1, 0, 0, 0],
    ),
    (
        "early static",
        "constexpr int f(); namespace n { static const int v = f(); constexpr int g() { return 1; } }\n\
         inline int w = f(); const int *p() { return &n::v; } constexpr int f() { return 1; }",
        (NO, YES),
        [2, 0, 0, 0],
    ),
    ("two dynamic", "int a = dyn(); int b = dyn();", (NO, YES), [2, 0, 0, 0]),
    ("thread storage", "thread_local int a = dyn(); int b = dyn();", (NO, YES), [2, 0, 0, 0]),
    ("reference", "const int &r = dyn(); int b = dyn();", (NO, YES), [2, 0, 0, 0]),
    ("trivial default construction", "struct T { int a; }; T t; T u[3];", (NO, NO), [0; 4]),
    // Not counted: static locals, declarations, template patterns.
    (
        "static locals",
        "int f() { static int a = dyn(); return a; }\n\
         template <class T> int g() { static int a = dyn(); return a; } int h() { return g<int>(); }",
        (NO, NO),
        [0; 4],
    ),
    (
        "declarations and patterns",
        "extern int e; template <class T> int v = dyn(); template <class T> struct X { static int m; };\n\
         template <class T> int X<T>::m = dyn(); X<int> x; int z = sizeof(v<int>);",
        (NO, NO),
        [0; 4],
    ),
    // Instantiated variables, each form.
    (
        "static data member",
        "template <class T> struct X { static int m; }; template <class T> int X<T>::m = dyn();\n\
         int *p = &X<int>::m;",
        (YES, NO),
        [1, 1, 0, 0],
    ),
    (
        "static data member, explicit instantiation",
        "template <class T> struct X { static int m; }; template <class T> int X<T>::m = dyn();\n\
         template struct X<int>;",
        (YES, NO),
        [1, 1, 0, 0],
    ),
    (
        "inline static data member",
        "template <class T> struct X { static inline int m = dyn(); }; int *p = &X<int>::m;",
        (YES, NO),
        [1, 1, 0, 0],
    ),
    (
        "variable template",
        "template <class T> int v = dyn(); int *p = &v<int>;",
        (YES, NO),
        [1, 1, 0, 0],
    ),
    (
        "partial specialization",
        "template <class T> int v = 0; template <class T> int v<T *> = dyn(); int *p = &v<int *>;",
        (YES, NO),
        [1, 1, 0, 0],
    ),
    (
        "member of a member class",
        "template <class T> struct X { struct Y { static int m; }; };\n\
         template <class T> int X<T>::Y::m = dyn(); int *p = &X<int>::Y::m;",
        (YES, NO),
        [1, 1, 0, 0],
    ),
    (
        "instantiated, destruction alone",
        "struct D { constexpr D() {} ~D(); }; template <class T> D v; D *p = &v<int>;",
        (YES, NO),
        [1, 1, 0, 0],
    ),
    (
        "instantiated and constant",
        "template <class T> int v = 3; template <class T> struct X { static const int m = 4; };\n\
         int a = dyn(); int b = X<int>::m; int *p = &v<int>;",
        (NO, NO),
        [1, 0, 0, 0],
    ),
    // Explicit specializations are not instantiated...
    (
        "explicit specializations",
        "template <class T> int v = 0; template <> int v<int> = dyn();\n\
         template <class T> struct X { static int m; }; template <> int X<int>::m = dyn();",
        (NO, YES),
        [2, 0, 0, 0],
    ),
    // ... but one that instantiating the class around it makes again is.
    (
        "class-scope explicit specialization",
        "template <class T> struct X { template <class U> static inline int m = 0;\n\
         template <> inline int m<int> = dyn(); }; int *p = &X<char>::m<int>;",
        (YES, NO),
        [1, 1, 0, 0],
    ),
    // One instantiated start-up and one that is not.
    (
        "both",
        "template <class T> int v = dyn(); int *p = &v<int>; int a = dyn();",
        (YES, YES),
        [2, 1, 0, 0],
    ),
    // A scalar literal is the one initializer without a verdict that is
    // constant by its form; a value the type cannot hold is not.
    (
        "literals",
        "int a = -1; bool b = !0; int c = 2147483647.9; unsigned d = -0.5; long long e = -1e18;\n\
         struct S; int S::*f = nullptr; float g = 1e39; char h = ~('a'); double i = +(1);",
        (NO, NO),
        [0; 4],
    ),
    ("literal out of range", "int a = 2147483648.0; int c;", (NO, NO), [0, 0, 1, 0]),
    ("literals out of range", "unsigned a = -1.0; int b = 1e300;", (NO, YES), [0, 0, 2, 0]),
    // Flexible array elements have no verdict.
    (
        "flexible array elements",
        "struct F { int n; int a[]; }; F f = {1, {1, 2}}; int d = dyn();",
        (NO, YES),
        [1, 0, 1, 0],
    ),
];

/// The two bits and the counts of every program, at both levels, and the
/// same with the facts of §25.2 recorded.
#[test]
fn programs() {
    let dir = scratch::scratch("startup_summary");
    let mut bad = Vec::new();
    for (i, (name, src, want, counts)) in PROGRAMS.iter().enumerate() {
        let p = dir.join(format!("{i}.cpp"));
        std::fs::write(&p, format!("{DYN}{src}\n")).unwrap();
        for level in LEVELS {
            for facts in [&[][..], &["-fkiln-static-init-facts"]] {
                let args = [&["-std=c++20", level], facts].concat();
                let s = summary(p.to_str().unwrap(), &args).unwrap();
                let n = s.counts;
                let mut got =
                    [n.actions, n.actions_instantiated, n.undecided, n.undecided_instantiated];
                let mut counts = *counts;
                // Recording the facts evaluates what had no verdict.
                if !facts.is_empty() {
                    for c in [&mut got, &mut counts] {
                        *c = [c[0] + c[2], c[1] + c[3], 0, 0];
                    }
                }
                if bits(&s) != *want || got != counts || s.forced_by_import {
                    bad.push(format!("{name} {args:?}: {s:?}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A move of `E` between two namespaces changes which of `X<long>::m` and
/// `X<int>::m` is initialized first and with it the program's exit code (5
/// or 55, clang 19, clang 22 and g++ 14). `X<int>::m` is early static in
/// kiln: were it left out, one action would remain and the order would seem
/// not to matter.
#[test]
fn early_static_order() {
    let program = |ns: &str| {
        format!(
            "constexpr int f(int); int f(long);\n\
             template <class T> struct X {{ static const int m; }};\n\
             template <class T> const int X<T>::m = f(T());\n\
             template <class T> auto af() {{ return X<T>::m; }}\n\
             struct B {{}}; template <class U, class V> int hit(const U &, const V &) {{ return 0; }}\n\
             namespace legacy {{}}\n\
             namespace acme {{ template <class T> int hit(const B &, T, char (*)[sizeof(af<T>())] = 0); }}\n\
             namespace {ns} {{ struct E : B {{}}; }}\n\
             int x = sizeof(hit({ns}::E{{}}, 0));\n\
             int z = sizeof(af<long>()) + sizeof(af<int>());\n\
             constexpr int f(int) {{ return 5; }}\n\
             int f(long) {{ return X<int>::m; }}\n\
             int main() {{ return X<long>::m * 10 + X<int>::m; }}\n"
        )
    };
    let only = "constexpr int f(int);\n\
                template <class T> struct X { static const int m; };\n\
                template <class T> const int X<T>::m = f(T());\n\
                int z = sizeof(X<int>::m); int use() { return X<int>::m; }\n\
                constexpr int f(int) { return 5; }\n\
                int main() { return use(); }\n";
    let dir = scratch::scratch("startup_order");
    let p = dir.join("m.cpp");
    for (src, want) in [
        (program("legacy"), (YES, YES)),
        (program("acme"), (YES, YES)),
        // The only instantiated start is early static.
        (only.to_owned(), (YES, NO)),
    ] {
        std::fs::write(&p, &src).unwrap();
        for level in LEVELS {
            let s = summary(p.to_str().unwrap(), &["-std=c++23", level]).unwrap();
            assert_eq!(bits(&s), want, "{level} {s:?}\n{src}");
        }
    }
}

/// The programs of `late_definition_init/`, whose table has clang's
/// number of dynamic initializers.
fn late_definitions() -> Vec<(PathBuf, u32)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/late_definition_init");
    let table = std::fs::read_to_string(dir.join("table.txt")).unwrap();
    let rows: Vec<_> = table
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.contains(" ! "))
        .map(|l| {
            let mut f = l.split(" | ");
            let (name, data) = (f.next().unwrap(), f.nth(1).unwrap());
            let init = data.split("; ").find_map(|x| x.strip_prefix("init ")).unwrap();
            (dir.join(format!("{name}.cpp")), init.parse().unwrap())
        })
        .collect();
    assert!(rows.len() > 200, "{}", rows.len());
    rows
}

/// No program has fewer actions than clang emits initializers, and the
/// summary is the one the recorded facts give: every variable without the
/// words `constant` and `trivial` or `constant` is an action.
#[test]
fn never_less_than_the_emitted_code() {
    let mut bad = Vec::new();
    for (p, init) in late_definitions() {
        let p = p.to_str().unwrap();
        for level in LEVELS {
            let s = summary(p, &["-std=c++20", level]).unwrap();
            let n = s.counts.actions + s.counts.undecided;
            if n < init || s.two_startup_actions != (n > 1) {
                bad.push(format!("{p} {level}: clang has {init}, {s:?}"));
            }
            let facts = summary(p, &["-std=c++20", level, "-fkiln-static-init-facts"]).unwrap();
            if bits(&s) != bits(&facts) {
                bad.push(format!("{p} {level}: {s:?}\n  with the facts {facts:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The variables of a precompiled header are the including unit's: the
/// summary is that of the header included as text, wherever a program is
/// split. The header itself has none.
#[test]
fn precompiled_header() {
    let dir = scratch::scratch("startup_pch");
    let file = |n: &str| dir.join(n).to_str().unwrap().to_owned();
    let (h, pch, main) = (file("p.h"), file("p.pch"), file("m.cpp"));
    let decls = [
        "int dyn(); constexpr int f();\n",
        "template <class T> struct X { static const int m; };\n",
        "template <class T> const int X<T>::m = f();\n",
        "int z = sizeof(X<int>::m);\n",
        "struct D { constexpr D() {} constexpr ~D(); }; D d;\n",
        "int use() { return X<int>::m; }\n",
        "constexpr D::~D() {} constexpr int f() { return 3; }\n",
        "int a = dyn();\n",
    ];
    let mut seen = Vec::new();
    for n in 1..=decls.len() {
        std::fs::write(&h, decls[..n].concat()).unwrap();
        std::fs::write(&main, decls[n..].concat()).unwrap();
        let made = output(&mut kiln(&["-std=c++20", DUMP, "-x", "c++-header", &h, "-o", &pch]));
        assert!(made.is_empty() || made == "startup-summary none\n", "{made}");
        let text = summary(&main, &["-std=c++20", "-include", &h]).unwrap();
        let restored = summary(&main, &["-std=c++20", "-include-pch", &pch]).unwrap();
        assert_eq!(text, restored, "{n} declarations precompiled");
        seen.push(bits(&text));
    }
    assert!(seen.iter().all(|&b| b == (YES, YES)), "{seen:?}");
}

/// A unit that imports reads `true` on both bits, with the import named as
/// the cause; a module unit that imports nothing is like any other.
#[test]
fn importing_units() {
    let dir = scratch::scratch("startup_modules");
    let file = |n: &str, text: &str| {
        let p = dir.join(n);
        std::fs::write(&p, text).unwrap();
        p.to_str().unwrap().to_owned()
    };
    let m = file("m.cppm", "export module m; export inline constexpr int c = 3;\n");
    let pcm = dir.join("m.pcm").to_str().unwrap().to_owned();
    output(&mut kiln(&["-std=c++20", "--precompile", &m, "-o", &pcm]));
    let alone = summary(&m, &["-std=c++20"]).unwrap();
    assert!(bits(&alone) == (NO, NO) && !alone.forced_by_import, "{alone:?}");
    let flag = format!("-fmodule-file=m={pcm}");
    for (name, text) in [
        ("import.cpp", "import m; int main() { return c; }\n"),
        ("implementation.cpp", "module m; int g() { return c; }\n"),
    ] {
        let s = summary(&file(name, text), &["-std=c++20", &flag]).unwrap();
        assert!(bits(&s) == (YES, YES) && s.forced_by_import, "{name}: {s:?}");
        assert_eq!((s.counts.actions, s.counts.undecided), (0, 0), "{name}: {s:?}");
    }
}

/// A unit with errors: what has no value is undecided, never empty.
#[test]
fn units_with_errors() {
    let dir = scratch::scratch("startup_errors");
    let p = dir.join("e.cpp");
    let p = p.to_str().unwrap();
    for (src, want) in [
        ("int a = nope;\n", (NO, NO)),
        ("int a = nope; int b = nope;\n", (NO, YES)),
        ("template <class T> int v = nope(T()); int *p = &v<int>;\n", (YES, NO)),
    ] {
        std::fs::write(p, src).unwrap();
        let s = summary(p, &["-std=c++20"]).unwrap();
        assert!(bits(&s) == want && s.counts.actions == 0, "{src}{s:?}");
    }
}

/// The limits of the evaluator leave a variable undecided.
#[test]
fn evaluation_limit() {
    let dir = scratch::scratch("startup_limit");
    let p = dir.join("l.cpp");
    let p = p.to_str().unwrap();
    std::fs::write(
        p,
        "constexpr int f(int n) { int s = 0; for (int i = 0; i < n; ++i) s ^= i; return s; }\n\
         template <class T> int v = f(5000); int *p = &v<int>;\n",
    )
    .unwrap();
    let s = summary(p, &["-std=c++20"]).unwrap();
    assert_eq!((bits(&s), s.counts.undecided), ((NO, NO), 0), "{s:?}");
    let s = summary(p, &["-std=c++20", "-fconstexpr-steps=100"]).unwrap();
    assert!(s.instantiated_startup && !s.two_startup_actions, "{s:?}");
}

/// The line, with `-fsyntax-only` and with code generation; none in C.
#[test]
fn dump_line() {
    let dir = scratch::scratch("startup_dump");
    let p = dir.join("m.cpp");
    let p = p.to_str().unwrap();
    std::fs::write(
        p,
        "int dyn(); template <class T> int v = dyn(); int *p = &v<int>; int a = 1;\n",
    )
    .unwrap();
    let line = "startup-summary instantiated_startup=1 two_startup_actions=0 forced_by=none \
                actions=1 actions_instantiated=1 undecided=0 undecided_instantiated=0 variables=3 \
                instantiated=1\n";
    assert_eq!(output(&mut kiln(&["-std=c++20", "-fsyntax-only", DUMP, p])), line);
    let ir = output(&mut kiln(&["-std=c++20", "-S", "-emit-llvm", "-o", "-", p]));
    let with = output(&mut kiln(&["-std=c++20", "-S", "-emit-llvm", "-o", "-", DUMP, p]));
    assert_eq!(with, format!("{line}{ir}"));
    let c = dir.join("m.c");
    std::fs::write(&c, "int a;\n").unwrap();
    let args = ["-x", "c", "-fsyntax-only", DUMP, c.to_str().unwrap()];
    assert_eq!(output(&mut kiln(&args)), "startup-summary none\n");
}

/// The summary, computed in every parse, changes no other output: the same
/// dumps and IR without it (`KILN_STARTUP_SUMMARY=0`), and a parse with
/// it leaves no evaluation record a parse without it does not have.
#[test]
fn nothing_else_changes() {
    let dir = scratch::scratch("startup_quiet");
    let p = dir.join("all.cpp");
    let all: Vec<_> = PROGRAMS
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.1.contains("struct F"))
        .map(|(i, r)| format!("namespace n{i} {{\n{DYN}{}\n}}\n", r.1))
        .collect();
    std::fs::write(&p, all.concat()).unwrap();
    let p = p.to_str().unwrap();
    for args in [
        &["-fsyntax-only", "-fdump-ast"][..],
        &["-fsyntax-only", "-fkiln-dump-written-refs"],
        &["-fsyntax-only", "-fkiln-dump-written-refs", "-fkiln-written-ref-keys"],
        &["-fsyntax-only", "-fkiln-dump-odr-uses"],
        &["-fsyntax-only", "-fkiln-dump-decl-extents"],
        &["-S", "-emit-llvm", "-o", "-"],
    ] {
        let run = |off: bool| {
            let mut c = kiln(&["-std=c++20"]);
            if off {
                c.env("KILN_STARTUP_SUMMARY", "0");
            }
            output(c.args(args).arg(p))
        };
        let on = run(false);
        assert!(!on.is_empty(), "{args:?}");
        assert!(on == run(true), "{args:?} differs");
    }
}
