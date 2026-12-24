//! How often the initializer of a variable of static storage is evaluated
//! (spec/ast.md §25.1, WP-5584): once, at the declaration, when it is
//! constant; twice when it is not, the second time by the fold outside a
//! constant context (WP-5712), at the declaration too (WP-5804). Code
//! generation reads the first answer instead of evaluating again, except for
//! the storage of a variable that other object files can define too, which it
//! folds once more where it emits the variable (WP-5804).
//!
//! `-fconstexpr-stats` counts the steps of all evaluations: a call of `work`
//! dominates them.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;

const WORK: &str = "constexpr long work(long n) {\n  long s = 0;\n  \
                    for (long i = 0; i < n; ++i) s += i & 3;\n  return s;\n}\n\
                    extern int rt;\nconstexpr long N = 1000;\n";

/// What `-fconstexpr-stats` writes for a run in mode `mode`.
fn stats(dir: &Path, src: &str, mode: &[&str]) -> String {
    let file = dir.join("main.cpp");
    std::fs::write(&file, format!("{WORK}{src}\n")).unwrap();
    let kiln = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let o = Command::new(kiln)
        .args(["-std=c++20", "-w", "-fconstexpr-stats"])
        .args(mode)
        .arg(&file)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "{src}: {err}");
    err
}

/// The evaluation steps of a run in mode `mode`.
fn steps(dir: &Path, src: &str, mode: &[&str]) -> u64 {
    let err = stats(dir, src, mode);
    let count = |what: &str| -> u64 {
        let line = err.lines().find(|l| l.starts_with(what)).unwrap_or_else(|| panic!("{err}"));
        let n = line.split(' ').find_map(|w| {
            w.strip_prefix(if what.ends_with("trials") { "steps=" } else { "count=" })
        });
        n.unwrap().parse().unwrap()
    };
    count("constexpr: steps") + count("constexpr: trials")
}

/// Asserts how often each program's initializer is evaluated by a syntax-only
/// run and by one that emits code.
fn check(name: &str, programs: &[(&str, u64, u64)]) {
    let dir = scratch::scratch(name);
    let one = steps(&dir, "constexpr long a = work(N);", &["-fsyntax-only"]);
    assert!(one > 1000, "{one} steps");
    let mut bad = Vec::new();
    for &(src, syntax, emit) in programs {
        for (mode, want) in [
            (["-fsyntax-only"].as_slice(), syntax),
            (&["-S", "-emit-llvm", "-o", "-"], emit),
            (&["-S", "-emit-llvm", "-o", "-", "-O2"], emit),
            (&["-S", "-emit-llvm", "-o", "-", "-fkiln-static-init-facts"], emit),
        ] {
            let n = steps(&dir, src, mode);
            // The steps outside `work` are few.
            if n.abs_diff(want * one) > 50 + 10 * want {
                bad.push(format!("{src} {mode:?}: {n} steps, {one} each, want {want}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn constant_once() {
    check(
        "static_init_evaluations_constant",
        &[
            ("long a = work(N);", 1, 1),
            ("long f() { static long a = work(N); return a; }", 1, 1),
            ("struct B { long x; constexpr B(long v) : x(v) {} ~B() {} }; B b(work(N));", 1, 1),
            ("thread_local long a = work(N);", 1, 1),
            ("struct S { static inline long a = work(N); };", 1, 1),
        ],
    );
}

#[test]
fn not_constant_twice() {
    check(
        "static_init_evaluations_dynamic",
        &[
            ("long a = work(N) + rt;", 2, 2),
            ("long a = (work(N), throw 1, 0L);", 2, 2),
            ("long f() { static long a = work(N) + rt; return a; }", 2, 2),
            ("namespace n { long a = work(N) + rt; }", 2, 2),
        ],
    );
}

/// An element of an initializer list is evaluated once more, where the list
/// is checked.
#[test]
fn aggregate_element_once_more() {
    check(
        "static_init_evaluations_aggregate",
        &[
            ("struct A { long x, y; }; A a = {work(N), 1};", 2, 2),
            ("struct A { long x, y; }; A a = {work(N), rt};", 3, 3),
        ],
    );
}

/// The instantiations of a template share a non-dependent initializer, but
/// each gets its own answer, since a definition between two points of
/// instantiation can change it (`late_definition_init/btw_*.cpp`). So the
/// evaluations grow with the instantiations, constant or not. WP-5712 is to
/// lower these numbers where nothing can have changed. The template's own
/// variable is not evaluated. The static local's storage is folded a third
/// time where code generation emits the function; the other two are emitted at
/// their instantiation.
#[test]
fn once_per_instantiation() {
    let forms = [
        ("template <class T, int N> long f() { static long a = @; return a; }", "f<int, #>()", 3),
        (
            "template <class T, int N> struct X { static long m; };\n\
             template <class T, int N> long X<T, N>::m = @;",
            "X<int, #>::m",
            2,
        ),
        ("template <class T, int N> long v = @;", "v<int, #>", 2),
    ];
    let mut programs = Vec::new();
    for (template, use_, dynamic_emit) in forms {
        for n in [1, 5, 20] {
            let uses: Vec<_> = (0..n).map(|i| use_.replace('#', &i.to_string())).collect();
            for (init, syntax, emit) in [("work(N0)", 1, 1), ("work(N0) + rt", 2, dynamic_emit)] {
                programs.push((
                    format!(
                        "constexpr long N0 = N;\n{}\nlong u() {{ return {}; }}",
                        template.replace('@', init),
                        uses.join(" + ")
                    ),
                    syntax * n,
                    emit * n,
                ));
            }
        }
    }
    let programs: Vec<_> = programs.iter().map(|(s, a, b)| (s.as_str(), *a, *b)).collect();
    check("static_init_evaluations_template", &programs);
}

/// A trivial default constructor is not evaluated at the declaration unless
/// the object needs destruction; each form next to it is.
#[test]
fn trivial_construction_not_evaluated() {
    let dir = scratch::scratch("static_init_evaluations_trivial");
    let trials = |src: &str| -> u64 {
        let err = stats(&dir, src, &["-fsyntax-only"]);
        let line = err.lines().find(|l| l.starts_with("constexpr: trials")).unwrap();
        line.split(' ').find_map(|w| w.strip_prefix("count=")).unwrap().parse().unwrap()
    };
    let none = trials("");
    let class = "struct P { int a, b; }; struct E {}; union U { int i; float f; };\n\
                 struct B : P, E { P m[2]; U u; }; struct M { mutable int m; };\n";
    for src in [
        "P p;",
        "static P p; P *q() { return &p; }",
        "thread_local P p;",
        "inline P p;",
        "P a[1000];",
        "P a[3][4];",
        "extern P a[]; P a[3];",
        "E e;",
        "U u;",
        "B b;",
        "M m;",
        "P p = P();",
        "struct S { static P m; static inline B i; }; P S::m;",
        "P &f() { static P l; return l; }",
        "template <class T> T v; P *q = nullptr; int f() { return v<P>.a; }",
    ] {
        assert_eq!(trials(&format!("{class}{src}")), none, "{src}");
    }
    for src in [
        "struct D { ~D(); int v; }; D d;",
        "struct D { ~D(); int v; }; D d[2];",
        "struct D { ~D(); }; struct H { D d; int v; }; H h;",
        "struct I { int v = 1; }; I i;",
        "struct I { mutable int v = 1; }; I i;",
        "struct I { int v; I() : v(rt) {} }; I i;",
        "struct I { int &r = rt; }; I i;",
        "struct V { virtual void f(); int v; }; V v;",
        "P p{};",
    ] {
        assert!(trials(&format!("{class}{src}")) > none, "{src}");
    }
}
