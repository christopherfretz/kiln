//! The front-end library entry withholds a unit that was not processed to
//! its end (spec/driver.md "Front-end library entry", WP-5444):
//!
//! - A1: `report.value` is `Some` exactly when `unit_end` is `Complete`.
//! - A2: on any other unit the closure is not called.
//! - A3: such a report carries only the unit end, the diagnostics, the
//!   first error, the counts and the overlay failures.
//! - A4: the records before the fatal record are those the same unit
//!   without the fatal reports before that moment, in sink order, and the
//!   fatal record is the job's last.
//! - A5: cut short exactly when a fatal record of the job is reported or an
//!   overlay loader failed.
//!
//! `FrontEndOptions::call_on_cut_short` opts back in to the closure.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use kiln_diag::{DiagId, DiagRecord, Level};
use kiln_driver::exact_path::{
    ExactPathConfig, ExactPathEdit, ExactPathError, FileEdit, TextReplacement, run_exact_path,
};
use kiln_driver::front_end::{
    CutCause, CutPoint, FrontEndOptions, FrontEndReport, UnitEnd, Withheld, run_front_end,
};
use kiln_source::Overlay;

/// A report and how many times the closure was called.
struct Ran {
    r: FrontEndReport<usize>,
    calls: usize,
}

/// Runs `main.cpp` in `dir` (after `-std=c++26 -fsyntax-only` and
/// `extra`), with `set` adjusting the options; the value is the number of
/// declarations.
fn run_in(dir: &Path, extra: &[&str], set: impl FnOnce(&mut FrontEndOptions)) -> Ran {
    let mut words = vec!["-std=c++26".to_owned(), "-fsyntax-only".to_owned()];
    words.extend(extra.iter().map(|&w| w.to_owned()));
    words.push("main.cpp".to_owned());
    let mut o = FrontEndOptions::default();
    o.working_directory = Some(dir.to_path_buf());
    o.written_refs = true;
    set(&mut o);
    let calls = AtomicUsize::new(0);
    let r = run_front_end("kiln++", &words, o, |fe| {
        calls.fetch_add(1, Ordering::Relaxed);
        fe.ast.decls.len()
    })
    .unwrap();
    Ran { r, calls: calls.into_inner() }
}

/// Writes `main.cpp` (and `files`) into a fresh directory and runs it.
fn run(
    name: &str,
    text: &str,
    files: &[(&str, &str)],
    extra: &[&str],
    set: impl FnOnce(&mut FrontEndOptions),
) -> Ran {
    let dir = scratch::scratch(name);
    std::fs::write(dir.join("main.cpp"), text).unwrap();
    for (n, t) in files {
        std::fs::write(dir.join(n), t).unwrap();
    }
    run_in(&dir, extra, set)
}

/// A1, A2, A3 on any report of the default options.
#[track_caller]
fn withheld_rule(ran: &Ran, ctx: &str) {
    let r = &ran.r;
    assert_eq!(r.value.is_some(), r.unit_end.is_complete(), "{ctx}: A1 {:?}", r.unit_end);
    assert_eq!(ran.calls, usize::from(r.unit_end.is_complete()), "{ctx}: A2");
    let fatal = r.diagnostics.iter().any(|d| d.level == Level::Fatal);
    let cut = fatal || !r.overlay_failures.is_empty();
    assert_eq!(r.unit_end.cut_short().is_some(), cut, "{ctx}: A5 {:?}", r.unit_end);
    if fatal {
        let last = r.diagnostics.last().unwrap();
        assert_eq!(last.level, Level::Fatal, "{ctx}: the fatal record is the last");
        let n = r.diagnostics.iter().filter(|d| d.level == Level::Fatal).count();
        assert_eq!(n, 1, "{ctx}: one fatal record");
    }
}

/// The cut cause of `ran`, after [`withheld_rule`].
#[track_caller]
fn cause(ran: &Ran, ctx: &str) -> CutCause {
    withheld_rule(ran, ctx);
    ran.r.unit_end.cut_short().unwrap_or_else(|| panic!("{ctx}: not cut short")).cause
}

/// The records of a report before its fatal record.
fn before_fatal(r: &FrontEndReport<usize>) -> &[DiagRecord] {
    let n = r.diagnostics.iter().position(|d| d.level == Level::Fatal).unwrap();
    &r.diagnostics[..n]
}

/// A1 for a complete unit, each cause, and a unit not parsed; `into_value`
/// says which.
#[test]
fn value_exactly_when_complete() {
    let ok = run("wh-a1-ok", "int a = 0;\n", &[], &[], |_| {});
    withheld_rule(&ok, "complete");
    assert_eq!(ok.r.unit_end, UnitEnd::Complete);
    let decls = ok.r.value.unwrap();
    assert_eq!(ok.r.clone().into_value(), Ok(decls));

    let errs = "int a = gone1;\nint b = gone2;\n";
    let limit = run("wh-a1-limit", errs, &[], &[], |o| o.error_limit = Some(1));
    let c = cause(&limit, "limit");
    assert_eq!(c, CutCause::ErrorLimit { error: DiagId::sema_undeclared_var_use });
    let fatal = run("wh-a1-fatal", "int a = 0;\n#include \"nope.h\"\n", &[], &[], |_| {});
    assert_eq!(cause(&fatal, "fatal"), CutCause::Fatal(DiagId::pp_file_not_found));
    let dir = scratch::scratch("wh-a1-overlay");
    std::fs::write(dir.join("main.cpp"), "#include \"h.h\"\nint a = h;\n").unwrap();
    std::fs::write(dir.join("h.h"), "int h;\n").unwrap();
    let mut ov = Overlay::new();
    let fail: kiln_source::Loader = Box::new(|| Err(std::io::Error::other("no bytes")));
    ov.replace_with(&dir.join("h.h"), fail).unwrap();
    let ov = Arc::new(ov);
    let overlay = run_in(&dir, &[], |o| o.overlay = Some(Arc::clone(&ov)));
    assert_eq!(cause(&overlay, "overlay"), CutCause::OverlayLoad);
    for (ran, ctx) in [(limit, "limit"), (fatal, "fatal"), (overlay, "overlay")] {
        let c = ran.r.unit_end.cut_short().unwrap().clone();
        assert_eq!(ran.r.into_value(), Err(Withheld::CutShort(c)), "{ctx}");
    }

    // No `main.cpp`: the input cannot be read.
    let none = run_in(&scratch::scratch("wh-a1-none"), &[], |_| {});
    withheld_rule(&none, "not parsed");
    assert_eq!(none.r.unit_end, UnitEnd::NotParsed);
    assert!(none.r.errors > 0);
    assert_eq!(none.r.into_value(), Err(Withheld::NotParsed));
}

/// A loader that fails where only `__has_include` reads it: no diagnostic,
/// the parse runs to its end, yet the closure is not called.
#[test]
fn loader_failing_under_has_include_calls_nothing() {
    let dir = scratch::scratch("wh-has-include");
    let text = "#if __has_include(\"h.h\")\nint seen = 0;\n#endif\nint x = 0;\n";
    std::fs::write(dir.join("main.cpp"), text).unwrap();
    std::fs::write(dir.join("h.h"), "int h;\n").unwrap();
    let mut ov = Overlay::new();
    let fail: kiln_source::Loader = Box::new(|| Err(std::io::Error::other("no bytes")));
    ov.replace_with(&dir.join("h.h"), fail).unwrap();
    let ran = run_in(&dir, &[], |o| o.overlay = Some(Arc::new(ov)));
    assert_eq!((ran.r.errors, ran.r.warnings, ran.r.diagnostics.len()), (0, 0, 0));
    assert_eq!(ran.r.overlay_failures.len(), 1);
    assert_eq!(cause(&ran, "has_include"), CutCause::OverlayLoad);
    assert_eq!(ran.calls, 0);
    // The same unit without the overlay is complete.
    let ok = run_in(&dir, &[], |_| {});
    withheld_rule(&ok, "no overlay");
    assert!(ok.r.unit_end.is_complete());
}

/// A loader that fails when the closure reads its file, after the parse:
/// the unit end is final only after the closure, so the value it returned
/// is dropped and the unit is cut short by the overlay.
#[test]
fn loader_failing_while_the_closure_reads_voids_the_value() {
    let dir = scratch::scratch("wh-late-load");
    std::fs::write(dir.join("main.cpp"), "int x = 0;\n").unwrap();
    std::fs::write(dir.join("late.h"), "int late;\n").unwrap();
    let mut ov = Overlay::new();
    let fail: kiln_source::Loader = Box::new(|| Err(std::io::Error::other("no bytes")));
    let late = dir.join("late.h");
    ov.replace_with(&late, fail).unwrap();
    let words: Vec<String> = ["-std=c++26", "-fsyntax-only", "main.cpp"].map(str::to_owned).into();
    let mut o = FrontEndOptions::default();
    o.working_directory = Some(dir.to_path_buf());
    o.overlay = Some(Arc::new(ov));
    let calls = AtomicUsize::new(0);
    let r = run_front_end("kiln++", &words, o, |fe| {
        calls.fetch_add(1, Ordering::Relaxed);
        assert_eq!(fe.unit_end, &UnitEnd::Complete, "complete when the closure starts");
        fe.sm.load_file(&late).is_err()
    })
    .unwrap();
    assert_eq!(calls.into_inner(), 1);
    assert_eq!(r.overlay_failures.len(), 1);
    assert_eq!(r.value, None, "the value of a unit voided by the overlay");
    assert_eq!(r.unit_end.cut_short().map(|c| c.cause), Some(CutCause::OverlayLoad));
    assert!(matches!(r.into_value(), Err(Withheld::CutShort(_))));
}

/// Units that a fatal error stops inside an open declaration: a parameter
/// list (the declaration is abandoned mid-declarator, in a namespace), and
/// a nested class complete while its enclosing class is still open. No
/// value; nothing about their tables is handed out.
#[test]
fn fatal_inside_an_open_declaration_gives_no_value() {
    let srcs = [
        "namespace n {\nint f(int a,\n#include \"nope.h\"\nint b);\n}\nint after;\n",
        "struct Outer {\n  struct Inner { int x; };\n  int y;\n#include \"nope.h\"\n};\n",
        "namespace n { struct S {\nvoid m(int\n#include \"nope.h\"\n); }; }\n",
    ];
    for (i, src) in srcs.iter().enumerate() {
        let ran = run(&format!("wh-open-{i}"), src, &[], &[], |_| {});
        assert_eq!(cause(&ran, src), CutCause::Fatal(DiagId::pp_file_not_found), "{src}");
        assert_eq!((ran.r.value, ran.calls), (None, 0), "{src}");
    }
}

/// With `call_on_cut_short` the closure is called on a unit cut short, sees
/// it as such, and the value is kept; `into_value` still says withheld.
#[test]
fn option_calls_the_closure_on_a_unit_cut_short() {
    let dir = scratch::scratch("wh-option");
    std::fs::write(dir.join("main.cpp"), "int a = 0;\n#include \"nope.h\"\nint b;\n").unwrap();
    let words: Vec<String> = ["-std=c++26", "-fsyntax-only", "main.cpp"].map(str::to_owned).into();
    let mut o = FrontEndOptions::default();
    o.working_directory = Some(dir.to_path_buf());
    o.call_on_cut_short = true;
    let r = run_front_end("kiln++", &words, o.clone(), |fe| fe.unit_end.clone()).unwrap();
    let seen = r.value.clone().unwrap();
    assert_eq!(seen, r.unit_end);
    assert!(matches!(
        seen.cut_short().map(|c| c.cause),
        Some(CutCause::Fatal(DiagId::pp_file_not_found))
    ));
    assert!(matches!(r.into_value(), Err(Withheld::CutShort(_))));
    // On a complete unit the option changes nothing.
    std::fs::write(dir.join("main.cpp"), "int a = 0;\n").unwrap();
    let r = run_front_end("kiln++", &words, o, |fe| fe.unit_end.clone()).unwrap();
    assert_eq!(r.value, Some(UnitEnd::Complete));
}

/// `run_exact_path` judges its second run only when it is complete,
/// whatever the caller's `call_on_cut_short`: an edit that makes that run
/// fatal is refused, and the exact-path closure is never called on it.
#[test]
fn exact_path_never_reads_a_second_run_cut_short() {
    let dir = scratch::scratch("wh-exact");
    let main = dir.join("m.cpp");
    let code = "namespace A { int x; }\nnamespace B {}\n";
    std::fs::write(&main, code).unwrap();
    let cl: Vec<String> =
        ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()].map(str::to_owned).into();
    let mut o = FrontEndOptions::default();
    o.decl_extents = true;
    o.record_lookups = true;
    o.call_on_cut_short = true;
    let calls = AtomicUsize::new(0);
    let r = run_front_end("kiln++", &cl, o.clone(), |fe| {
        let cfg = ExactPathConfig::from_front_end(fe);
        let at = u32::try_from(code.find("namespace B").unwrap()).unwrap();
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![TextReplacement::insert(at, "#include \"nope.h\"\n")],
            }],
            moves: vec![],
            paste_floor: None,
        };
        run_exact_path(fe.ast, fe.sm, &cfg, "kiln++", &cl, o, &edit, |_| {
            calls.fetch_add(1, Ordering::Relaxed);
        })
        .map(|_| ())
    })
    .unwrap();
    assert_eq!(r.errors, 0);
    let err = r.value.unwrap().expect_err("an edit that cuts the second run short is refused");
    assert!(matches!(err, ExactPathError::InvalidMove { .. }), "{err:?}");
    assert_eq!(calls.into_inner(), 0, "the closure was called on a second run cut short");
}

/// The same with a second run cut short exactly as the first (the error
/// limit, an edit that changes nothing the checks see): `run_exact_path`
/// reports it with no value and never calls its closure, though the
/// caller set `call_on_cut_short`.
#[test]
fn exact_path_withholds_a_second_run_cut_short() {
    let dir = scratch::scratch("wh-exact-limit");
    let main = dir.join("m.cpp");
    let code = "int a = gone1;\nint b = gone2;\nnamespace B {}\n";
    std::fs::write(&main, code).unwrap();
    let cl: Vec<String> =
        ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()].map(str::to_owned).into();
    let mut o = FrontEndOptions::default();
    o.decl_extents = true;
    o.record_lookups = true;
    o.error_limit = Some(1);
    o.call_on_cut_short = true;
    let calls = AtomicUsize::new(0);
    let r = run_front_end("kiln++", &cl, o.clone(), |fe| {
        assert!(matches!(
            fe.unit_end.cut_short().map(|c| &c.cause),
            Some(CutCause::ErrorLimit { .. })
        ));
        let cfg = ExactPathConfig::from_front_end(fe);
        let at = u32::try_from(code.find("namespace B").unwrap()).unwrap();
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![TextReplacement::insert(at, "\n")],
            }],
            moves: vec![],
            paste_floor: None,
        };
        run_exact_path(fe.ast, fe.sm, &cfg, "kiln++", &cl, o, &edit, |_| {
            calls.fetch_add(1, Ordering::Relaxed);
        })
        .map(|p| (p.report.value.is_some(), p.report.unit_end))
    })
    .unwrap();
    let (value, end) = r.value.unwrap().expect("the second run is reported");
    assert!(!value, "a value on a second run cut short");
    assert!(
        matches!(end.cut_short().map(|c| &c.cause), Some(CutCause::ErrorLimit { .. })),
        "{end:?}"
    );
    assert_eq!(calls.into_inner(), 0, "the closure was called on a second run cut short");
}

/// A4 on the error limit: the records before the fatal are exactly the
/// unlimited twin's before the error that reached the limit, which the
/// fatal replaces.
#[test]
fn a4_error_limit() {
    let text = "#warning w0\nint a = gone1;\n#warning w1\nint b = gone2;\nint c = gone3;\n";
    let twin = run("wh-a4-limit-twin", text, &[], &[], |o| o.error_limit = Some(0));
    let cut = run("wh-a4-limit", text, &[], &[], |o| o.error_limit = Some(2));
    assert!(matches!(cause(&cut, "limit"), CutCause::ErrorLimit { .. }));
    let third = twin.r.diagnostics.iter().filter(|d| d.level == Level::Error).nth(2).unwrap();
    let k = twin.r.diagnostics.iter().position(|d| std::ptr::eq(d, third)).unwrap();
    assert_eq!(before_fatal(&cut.r), &twin.r.diagnostics[..k]);
    assert_eq!(cut.r.diagnostics.last().unwrap().id, Some(DiagId::diag_too_many_errors));
}

/// A4 on a missing `#include`: the records before the fatal are the twin's
/// (the header present, with a `#warning` marking the moment) before the
/// marker.
#[test]
fn a4_missing_include() {
    let text = "#warning w0\nint a = gone1;\nint f(int x) { return x; }\n\
                #include \"h.h\"\nint b = gone2;\n";
    let twin = run("wh-a4-inc-twin", text, &[("h.h", "#warning marker\n")], &[], |_| {});
    let cut = run("wh-a4-inc", text, &[], &[], |_| {});
    assert_eq!(cause(&cut, "include"), CutCause::Fatal(DiagId::pp_file_not_found));
    let k = twin.r.diagnostics.iter().position(|d| d.message == "marker").unwrap();
    assert_eq!(before_fatal(&cut.r), &twin.r.diagnostics[..k]);
    assert_eq!(k, 2);
}

/// A4 on `-Wfatal-errors`: the records before the fatal are the twin's
/// (no flag) before its first error, which the fatal is.
#[test]
fn a4_fatal_errors() {
    let text = "#warning w0\nint a = 1.5;\nint b = gone1;\nint c = gone2;\n";
    let twin = run("wh-a4-wfe-twin", text, &[], &[], |_| {});
    let cut = run("wh-a4-wfe", text, &[], &["-Wfatal-errors"], |_| {});
    assert_eq!(cause(&cut, "-Wfatal-errors"), CutCause::Fatal(DiagId::sema_undeclared_var_use));
    let k = twin.r.diagnostics.iter().position(|d| d.level == Level::Error).unwrap();
    assert_eq!(before_fatal(&cut.r), &twin.r.diagnostics[..k]);
    assert_eq!(k, 2, "the #warning and the conversion warning");
    let last = cut.r.diagnostics.last().unwrap();
    assert_eq!(
        (&last.message, &last.location),
        (&twin.r.diagnostics[k].message, &twin.r.diagnostics[k].location)
    );
}

/// The bounded recursion of the depth tests: `R<N>` instantiates `R<N - 1>`
/// down to 0, 12 deep.
const DEEP: &str = "template <int N> struct R { static constexpr int v = R<N - 1>::v + 1; };\n\
                    template <> struct R<0> { static constexpr int v = 0; };\n";

/// A4 on the depth limit in the parse: the records before the fatal are
/// those reported before the deep instantiation, as in the twin (a depth
/// that suffices); nothing after it.
#[test]
fn a4_depth_in_the_parse() {
    let text = format!("#warning w0\nint a = gone1;\n{DEEP}int x = R<12>::v;\nint b = gone2;\n");
    let twin = run("wh-a4-dp-twin", &text, &[], &["-ftemplate-depth=64"], |_| {});
    withheld_rule(&twin, "twin");
    assert!(twin.r.unit_end.is_complete());
    let cut = run("wh-a4-dp", &text, &[], &["-ftemplate-depth=6"], |_| {});
    assert_eq!(cause(&cut, "depth"), CutCause::Fatal(DiagId::sema_template_recursion_depth));
    assert!(matches!(cut.r.unit_end.cut_short().unwrap().at, CutPoint::At(_)));
    assert_eq!(before_fatal(&cut.r), &twin.r.diagnostics[..2]);
}

/// A4 on the depth limit in the end-of-unit instantiations: the whole
/// input was parsed, so every record of the parse comes before the fatal.
#[test]
fn a4_depth_in_the_drain() {
    let text = "#warning w0\nint a = gone1;\n\
                template <int N> void f() { if constexpr (N > 0) f<N - 1>(); }\n\
                void g() { f<12>(); }\nint b = gone2;\n";
    let twin = run("wh-a4-dd-twin", text, &[], &["-ftemplate-depth=64"], |_| {});
    withheld_rule(&twin, "twin");
    assert!(twin.r.unit_end.is_complete());
    assert_eq!(twin.r.diagnostics.len(), 3);
    let cut = run("wh-a4-dd", text, &[], &["-ftemplate-depth=6"], |_| {});
    assert_eq!(cause(&cut, "depth"), CutCause::Fatal(DiagId::sema_template_recursion_depth));
    assert_eq!(cut.r.unit_end.cut_short().unwrap().at, CutPoint::EndOfUnit);
    assert_eq!(before_fatal(&cut.r), &twin.r.diagnostics[..]);
}

/// Small units for the cut-everywhere property: no system header, no
/// comment, no string literal or macro argument with a space, no line
/// splice. Directive lines are left alone.
const UNITS: &[&str] = &[
    "int a = 1;\nint b = a + 2;\nint c = b * a;\n",
    "int f(int x) { return x + 1; }\nint y = f(2);\nint z = g(3);\n",
    "struct S { int m; int n; };\nS s{1, 2};\nint t = s.m + s.o;\n",
    "namespace n { int v = 0; namespace m { int w = v; } }\nint u = n::m::w + n::q;\n",
    "template <class T> T id(T x) { return x; }\nint i = id(1);\ndouble d = id(2.0);\n",
    "template <class T> struct Box { T v; T get() const { return v; } };\nBox<int> b{3};\n\
     int g = b.get();\nint h = b.nope();\n",
    "enum class E { A, B, C };\nE e = E::B;\nint k = static_cast<int>(e);\nE bad = 1;\n",
    "auto l = [](int x) { return x * 2; };\nint r = l(4);\nint q = l();\n",
    "template <int N> struct F { static constexpr int v = N * F<N - 1>::v; };\n\
     template <> struct F<0> { static constexpr int v = 1; };\nint x = F<6>::v;\n",
    "template <int N> constexpr int fib() { if constexpr (N < 2) return N; \
     else return fib<N - 1>() + fib<N - 2>(); }\nint f9 = fib<7>();\n",
    "template <class T> concept Small = sizeof(T) <= 4;\n\
     template <Small T> T twice(T x) { return x + x; }\nint t1 = twice(3);\n\
     long long t2 = twice(3LL);\n",
    "template <class T> using Ptr = T *;\nPtr<int> p = nullptr;\nPtr<Ptr<int>> pp = &p;\n\
     Ptr<void> pv = p;\nPtr<int> pi = pv;\n",
    "struct B { virtual int f() const { return 1; } virtual ~B() = default; };\n\
     struct D : B { int f() const override { return 2; } };\nD dd;\nint w = dd.f();\n",
    "int arr[3] = {1, 2, 3};\nint s1 = arr[0] + arr[2];\nint s2 = arr;\n",
    "constexpr int sq(int x) { return x * x; }\nstatic_assert(sq(3) == 9);\n\
     static_assert(sq(2) == 5);\n",
    "#define TWICE(x) ((x) + (x))\nint m1 = TWICE(3);\nint m2 = TWICE(nope);\n",
    "template <class... Ts> int count(Ts... ts) { return sizeof...(ts); }\nint c0 = count();\n\
     int c3 = count(1, 2.0, 'c');\n",
    "struct P { int x; int y; };\nauto [px, py] = P{1, 2};\nint sum = px + py + pz;\n",
    "template <class T> struct V { static T make() { return T{}; } };\nstruct U { int u; };\n\
     U made = V<U>::make();\nint um = made.u;\n",
    "int g1;\nvoid h1() { g1 = 1; int local = g1; (void)local; return 1; }\n",
    "template <class T> struct R { using type = typename T::inner; };\n\
     struct HasInner { using inner = int; };\nR<HasInner>::type ri = 0;\nR<int>::type rbad = 0;\n",
    "class C { int priv = 0; public: int pub() const { return priv; } };\nC cc;\n\
     int cp = cc.pub();\nint cq = cc.priv;\n",
    "template <class T, class U> struct Pair { T first; U second; };\n\
     template <class T, class U> Pair(T, U) -> Pair<T, U>;\nPair pr{1, 2.5};\nint pf = pr.first;\n",
    "template <class T> constexpr T zero = T(0);\nint z1 = zero<int>;\ndouble z2 = zero<double>;\n\
     int z3 = zero<Q>;\n",
    "namespace a { struct T {}; void f(T) {} }\nvoid caller() { a::T t; f(t); g(t); }\n",
    "int over(int) { return 1; }\nint over(double) { return 2; }\nint o1 = over(1);\n\
     int o2 = over(1.0);\nint o3 = over(\"x\");\n",
    "template <class T> struct Wrap { T t; template <class U> U as() const \
     { return static_cast<U>(t); } };\nWrap<int> wi{7};\ndouble wd = wi.as<double>();\n",
    "struct Agg { int a; int b = 5; };\nAgg ag{.a = 1};\nint ab = ag.b;\nAgg bad{.c = 2};\n",
    "template <int N> struct Deep { using type = typename Deep<N - 1>::type; };\n\
     template <> struct Deep<0> { using type = int; };\nDeep<5>::type dv = 0;\n",
    "int i30 = 1.5;\nint j30 = i30 / 0;\nunsigned k30 = -1;\n",
    "template <class T> void bad_t() { T::nonexistent(); }\nvoid run31() { bad_t<int>(); }\n",
    "struct Node { Node *next; int val; };\nint len(const Node *n) { return n ? 1 + len(n->next) : 0; }\n\
     Node n2{nullptr, 2};\nint l2 = len(&n2) + n2.vall;\n",
    "template <class T> requires (sizeof(T) > 1) struct Big { T v; };\nBig<int> bi{};\n\
     Big<char> bc{};\n",
    "using I = int;\ntypedef I J;\nJ jj = 3;\nK kk = 4;\n",
    "template <int N> void rec() { if constexpr (N < 6) rec<N + 1>(); }\nvoid start() { rec<0>(); }\n\
     int after35 = nope35;\n",
    "int e1 = u1;\nint e2 = u2;\nint e3 = u3;\nint ok = 0;\nint e4 = u4 + ok;\n",
    "struct M { int a; };\nM mm;\nint b1 = mm.x1;\nint b2 = mm.x2;\n\
     void fm() { mm.y1(); mm.y2(); undeclared3(); }\n",
    "template <class T> struct W { T t; };\nW<int> w1;\nint c1 = w1.t + q1;\nint c2 = w1.u;\n\
     W<void> w2;\nint c3 = q3;\n",
];

/// The insertion points of `text`: each whitespace byte not on a directive
/// line.
fn positions(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut line_start = 0;
    for (i, b) in text.bytes().enumerate() {
        let directive = text[line_start..].trim_start().starts_with('#');
        if (b == b' ' || b == b'\n') && !directive {
            out.push(i);
        }
        if b == b'\n' {
            line_start = i + 1;
        }
    }
    out
}

/// Runs and cuts of the property, per loop.
#[derive(Default)]
struct Counts {
    runs: usize,
    include_cuts: usize,
    limit_cuts: usize,
    depth_cuts: usize,
}

/// One unit of the property: a missing `#include` at every insertion point
/// (against the twin with the header present and empty), the error limit
/// at every count below and at the unit's, and the template depth from 1
/// to 8.
fn cut_everywhere_unit(u: usize, text: &str, n: &mut Counts) {
    const DIRECTIVE: &str = "\n#include \"gone.h\"\n";
    let dir = scratch::scratch(&format!("wh-prop-{u}"));
    let main = dir.join("main.cpp");
    let gone = dir.join("gone.h");
    let unlimited = |o: &mut FrontEndOptions| o.error_limit = Some(0);
    std::fs::write(&main, text).unwrap();
    let base = run_in(&dir, &[], unlimited);
    n.runs += 1;
    let ctx = format!("unit {u}");
    withheld_rule(&base, &ctx);
    assert!(base.r.unit_end.is_complete(), "{ctx}: the unit itself is complete");

    // Loop 1: the missing `#include` everywhere.
    for i in positions(text) {
        let ctx = format!("unit {u} include at {i}");
        let edited = format!("{}{DIRECTIVE}{}", &text[..i], &text[i..]);
        std::fs::write(&main, &edited).unwrap();
        let _ = std::fs::remove_file(&gone);
        let cut = run_in(&dir, &[], unlimited);
        std::fs::write(&gone, "").unwrap();
        let twin = run_in(&dir, &[], unlimited);
        std::fs::remove_file(&gone).unwrap();
        n.runs += 2;
        n.include_cuts += 1;
        withheld_rule(&twin, &ctx);
        assert!(twin.r.unit_end.is_complete(), "{ctx}: twin");
        assert_eq!(cause(&cut, &ctx), CutCause::Fatal(DiagId::pp_file_not_found), "{ctx}");
        let c = cut.r.unit_end.cut_short().unwrap();
        let quote = u32::try_from(i + DIRECTIVE.find('"').unwrap()).unwrap();
        assert!(matches!(&c.at, CutPoint::At(p) if p.offset == quote), "{ctx}: {:?}", c.at);
        let pre = before_fatal(&cut.r);
        assert_eq!(pre, &twin.r.diagnostics[..pre.len()], "{ctx}: A4");
    }
    std::fs::write(&main, text).unwrap();

    // Loop 2: the error limit at every count up to the unit's errors.
    let errors: Vec<usize> = base
        .r
        .diagnostics
        .iter()
        .enumerate()
        .filter(|(_, d)| d.level == Level::Error)
        .map(|(k, _)| k)
        .collect();
    assert_eq!(errors.len(), base.r.errors as usize, "{ctx}");
    for limit in 1..=errors.len() {
        let ctx = format!("unit {u} limit {limit}");
        let ran = run_in(&dir, &[], |o| o.error_limit = Some(u32::try_from(limit).unwrap()));
        n.runs += 1;
        withheld_rule(&ran, &ctx);
        if limit == errors.len() {
            assert!(ran.r.unit_end.is_complete(), "{ctx}");
            assert_eq!(ran.r.diagnostics, base.r.diagnostics, "{ctx}");
            continue;
        }
        let reached = &base.r.diagnostics[errors[limit]];
        assert_eq!(cause(&ran, &ctx), CutCause::ErrorLimit { error: reached.id.unwrap() }, "{ctx}");
        assert_eq!(before_fatal(&ran.r), &base.r.diagnostics[..errors[limit]], "{ctx}: A4");
        n.limit_cuts += 1;
    }

    // Loop 3: the template depth.
    for k in 1..=8 {
        let ctx = format!("unit {u} depth {k}");
        let depth = format!("-ftemplate-depth={k}");
        let ran = run_in(&dir, &[&depth], unlimited);
        n.runs += 1;
        withheld_rule(&ran, &ctx);
        if ran.r.unit_end.is_complete() {
            assert_eq!(ran.r.diagnostics, base.r.diagnostics, "{ctx}");
            continue;
        }
        assert_eq!(
            cause(&ran, &ctx),
            CutCause::Fatal(DiagId::sema_template_recursion_depth),
            "{ctx}"
        );
        let pre = before_fatal(&ran.r);
        assert_eq!(pre, &base.r.diagnostics[..pre.len()], "{ctx}: A4");
        n.depth_cuts += 1;
    }
}

/// CUT-EVERYWHERE: the withhold rule (A1, A2, A5) and A4 on every cause, at
/// every place, over small units. Every insertion point is tested: the
/// whole property takes seconds (a run of a small unit is a few
/// milliseconds in a debug build).
#[test]
fn cut_everywhere() {
    let start = Instant::now();
    let mut n = Counts::default();
    for (u, text) in UNITS.iter().enumerate() {
        cut_everywhere_unit(u, text, &mut n);
    }
    eprintln!(
        "cut everywhere: {} runs in {:?}; cuts: {} missing #include, {} error limit, {} depth",
        n.runs,
        start.elapsed(),
        n.include_cuts,
        n.limit_cuts,
        n.depth_cuts
    );
    assert!(
        n.limit_cuts >= 10 && n.depth_cuts >= 10,
        "the loops cut: {} {}",
        n.limit_cuts,
        n.depth_cuts
    );
}
