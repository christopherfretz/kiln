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
//! - A5: (i) a complete unit has no fatal record of the job and no overlay
//!   loader failure; (ii) a parsed unit is cut short exactly when it has
//!   either. A unit not parsed (no parse started) may carry a job fatal:
//!   the four job routes that stop before the parse.
//!
//! `FrontEndOptions::call_on_cut_short` opts back in to the closure.
#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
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
    std_config,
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
    let mut words = extra.to_vec();
    words.push("main.cpp");
    run_words(dir, &words, set)
}

/// Runs `-std=c++26 -fsyntax-only` and `words` in `dir`, as [`run_in`].
fn run_words(dir: &Path, words: &[&str], set: impl FnOnce(&mut FrontEndOptions)) -> Ran {
    let mut cl = vec!["-std=c++26".to_owned(), "-fsyntax-only".to_owned()];
    cl.extend(words.iter().map(|&w| w.to_owned()));
    let mut o = FrontEndOptions::default();
    o.working_directory = Some(dir.to_path_buf());
    o.written_refs = true;
    set(&mut o);
    let calls = AtomicUsize::new(0);
    let r = run_front_end("kiln++", &cl, o, |fe| {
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

/// A1, A2, A5 and the fatal record last, on any report of the default
/// options.
#[track_caller]
fn withheld_rule(ran: &Ran, ctx: &str) {
    let r = &ran.r;
    assert_eq!(r.value.is_some(), r.unit_end.is_complete(), "{ctx}: A1 {:?}", r.unit_end);
    assert_eq!(ran.calls, usize::from(r.unit_end.is_complete()), "{ctx}: A2");
    let fatal = r.diagnostics.iter().any(|d| d.level == Level::Fatal);
    let cut = fatal || !r.overlay_failures.is_empty();
    match &r.unit_end {
        // (i) No unit stops early and reads complete.
        UnitEnd::Complete => assert!(!cut, "{ctx}: A5 (i), complete with a fatal or a failure"),
        // (ii) A parsed unit is cut short exactly when it has either.
        UnitEnd::CutShort(_) => assert!(cut, "{ctx}: A5 (ii), cut short with neither"),
        // No parse started: a job fatal may come before it.
        UnitEnd::NotParsed => {}
        other => panic!("{ctx}: an unknown unit end {other:?}"),
    }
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

/// A job that stops before the parse ([`not_parsed_routes`]): not parsed,
/// no value, no call, its one fatal record `id`, `overlay` overlay
/// failures; the withhold rule holds (A5 says nothing about a job fatal
/// of a unit not parsed).
#[track_caller]
fn not_parsed(ran: &Ran, id: DiagId, overlay: usize, ctx: &str) {
    withheld_rule(ran, ctx);
    assert_eq!(ran.r.unit_end, UnitEnd::NotParsed, "{ctx}");
    assert_eq!((ran.r.value, ran.calls), (None, 0), "{ctx}");
    let fatal: Vec<_> =
        ran.r.diagnostics.iter().filter(|d| d.level == Level::Fatal).map(|d| d.id).collect();
    assert_eq!(fatal, [Some(id)], "{ctx}: {:#?}", ran.r.diagnostics);
    assert!(ran.r.fatal, "{ctx}");
    assert_eq!(ran.r.overlay_failures.len(), overlay, "{ctx}: {:?}", ran.r.overlay_failures);
    assert_eq!(ran.r.clone().into_value(), Err(Withheld::NotParsed), "{ctx}");
}

/// The job's routes that stop before the parse with a fatal record on the
/// job's engine: the unit is not parsed (spec/driver.md "Front-end
/// library entry", A5).
#[test]
fn not_parsed_source_text_given_as_a_module_file() {
    let dir = scratch::scratch("wh-np-pcm");
    std::fs::write(dir.join("m.pcm"), "int a;\n").unwrap();
    let ran = run_words(&dir, &["m.pcm"], |_| {});
    not_parsed(&ran, DiagId::pp_not_module_file, 0, "source text as a .pcm");
}

/// The main file is a directory.
#[test]
fn not_parsed_main_file_is_a_directory() {
    let dir = scratch::scratch("wh-np-dir");
    std::fs::create_dir(dir.join("main.cpp")).unwrap();
    let ran = run_in(&dir, &[], |_| {});
    not_parsed(&ran, DiagId::drv_cannot_read_input, 0, "main file is a directory");
}

/// A header unit that is not found.
#[test]
fn not_parsed_header_unit_not_found() {
    let dir = scratch::scratch("wh-np-header-unit");
    let ran = run_words(&dir, &["-fmodule-header=user", "-xc++-header", "nope.h"], |_| {});
    not_parsed(&ran, DiagId::drv_module_header_not_found, 0, "header unit not found");
}

/// The main file's overlay loader fails: its failure is listed, and the
/// unit stays not parsed (`OverlayLoad` is a cause of a parsed unit cut
/// short only).
#[test]
fn not_parsed_main_file_overlay_loader_fails() {
    let dir = scratch::scratch("wh-np-overlay");
    std::fs::write(dir.join("main.cpp"), "int a = 0;\n").unwrap();
    let mut ov = Overlay::new();
    let fail: kiln_source::Loader = Box::new(|| Err(std::io::Error::other("no bytes")));
    ov.replace_with(&dir.join("main.cpp"), fail).unwrap();
    let ran = run_in(&dir, &[], |o| o.overlay = Some(Arc::new(ov)));
    not_parsed(&ran, DiagId::drv_cannot_read_input, 1, "main file's loader fails");
    // The same main file without the overlay is complete.
    let ok = run_in(&dir, &[], |_| {});
    withheld_rule(&ok, "no overlay");
    assert!(ok.r.unit_end.is_complete());
}

/// `std_config`'s report is the one exception to A1: no unit is parsed,
/// and its value is the configuration; `into_value` says not parsed, so
/// a caller reads `value`.
#[test]
fn std_config_is_the_one_exception() {
    let r = std_config("c++26", &FrontEndOptions::default()).unwrap();
    assert_eq!(r.unit_end, UnitEnd::NotParsed);
    assert!(r.value.is_some());
    assert!(matches!(r.into_value(), Err(Withheld::NotParsed)));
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

/// The round-3 repro shapes of a fatal error inside an open declaration
/// (a parameter list, an initializer, a template head), on the
/// default-limit route: each follows 19 errors, so its own first error is
/// the 20th, which the default limit (19) replaces by its fatal record.
const R3_LIMIT_SHAPES: &[&str] = &[
    "struct C { int m(int, int); };\nint C::m(int a, gone_t b) { return a; }\nint z;\n",
    "struct S {};\nS make(int a, gone_t b) { return S{}; }\n",
    "template <class T> T twice(T t, gone_t k) { return t; }\nint z;\n",
    "template <class T> struct V {};\nV<int> make(int, gone_t);\n",
    "namespace N { struct R {}; }\nN::R make(int, gone_t);\n",
    "namespace A { namespace B { int f(int a, gone_t b); } }\nint z;\n",
    "struct S { int v; } s{gone};\nint z;\n",
    "enum E { a, b } e = E(gone);\nint z;\n",
    "namespace N { struct V { int t; } v{gone}; }\nint z;\n",
];

/// A unit cut short, withheld: no value, no call.
#[track_caller]
fn withheld_cut(ran: &Ran, ctx: &str) -> CutCause {
    let c = cause(ran, ctx);
    assert_eq!((ran.r.value, ran.calls), (None, 0), "{ctx}");
    assert!(matches!(ran.r.clone().into_value(), Err(Withheld::CutShort(_))), "{ctx}");
    c
}

/// Round-3 findings F5 and F6 on the default-limit route (no
/// `error_limit`, the driver's 19): the cut is inside the open
/// declaration, the unit is withheld, and the records before the fatal
/// are the unlimited twin's before its 20th error, whose id the cause
/// carries.
#[test]
fn r3_open_declaration_default_limit_route_is_withheld() {
    let mut prefix = String::new();
    for i in 1..=19 {
        writeln!(prefix, "int e{i} = gone{i};").unwrap();
    }
    for (i, shape) in R3_LIMIT_SHAPES.iter().enumerate() {
        let text = format!("{prefix}{shape}");
        let cut = run(&format!("wh-r3-limit-{i}"), &text, &[], &[], |_| {});
        let c = withheld_cut(&cut, shape);
        let twin = run(&format!("wh-r3-limit-twin-{i}"), &text, &[], &[], |o| {
            o.error_limit = Some(0);
        });
        withheld_rule(&twin, shape);
        assert!(twin.r.unit_end.is_complete(), "{shape}");
        let twentieth = twin
            .r
            .diagnostics
            .iter()
            .enumerate()
            .filter(|(_, d)| d.level == Level::Error)
            .nth(19)
            .map_or_else(|| panic!("{shape}: no 20th error"), |(k, _)| k);
        let reached = twin.r.diagnostics[twentieth].id.unwrap();
        assert_eq!(c, CutCause::ErrorLimit { error: reached }, "{shape}");
        assert!(
            twin.r.diagnostics[twentieth].location.as_ref().is_some_and(|l| l.line > 19),
            "{shape}: the 20th error is the shape's"
        );
        assert_eq!(before_fatal(&cut.r), &twin.r.diagnostics[..twentieth], "{shape}: A4");
    }
}

/// Round-3 findings F5 and F6 on the `-Wfatal-errors` route (error limit
/// off): the first error of the open declaration is the fatal record.
#[test]
fn r3_open_declaration_fatal_errors_route_is_withheld() {
    let dep = &["-Werror=deprecated-declarations"][..];
    let cases: [(&str, &[&str]); 4] = [
        ("struct S {};\nS make(int a, gone_t b) { return S{}; }\n", &[]),
        ("struct C { int m(int, int); };\nint C::m(int a, gone_t b) { return a; }\nint z;\n", &[]),
        ("[[deprecated]] int dep = 0;\nstruct S { int v; } s{dep};\nint z;\n", dep),
        ("[[deprecated]] int dep = 0;\nenum E { a, b } e = E(dep);\nint z;\n", dep),
    ];
    for (i, (text, flags)) in cases.into_iter().enumerate() {
        let mut fatal_flags = flags.to_vec();
        fatal_flags.push("-Wfatal-errors");
        let unlimited = |o: &mut FrontEndOptions| o.error_limit = Some(0);
        let cut = run(&format!("wh-r3-wfe-{i}"), text, &[], &fatal_flags, unlimited);
        let c = withheld_cut(&cut, text);
        let twin = run(&format!("wh-r3-wfe-twin-{i}"), text, &[], flags, unlimited);
        withheld_rule(&twin, text);
        let k = twin.r.diagnostics.iter().position(|d| d.level == Level::Error).unwrap();
        assert_eq!(c, CutCause::Fatal(twin.r.diagnostics[k].id.unwrap()), "{text}");
        assert_eq!(before_fatal(&cut.r), &twin.r.diagnostics[..k], "{text}: A4");
    }
}

/// Round-3 findings F5 and F6 on the preprocessor route: a missing
/// `#include` inside the open declaration (a parameter list, a template's
/// parameter list under a concept and a macro, a declarator before its
/// initializer, a class template head in a namespace). The twin has the
/// header, empty.
#[test]
fn r3_open_declaration_pp_route_is_withheld() {
    let srcs = [
        "template <class T> T twice(T\n#include \"nope.h\"\n t) { return t; }\nint z;\n",
        "#define M(a) a\ntemplate <class T> concept C = true;\n\
         template <C T> T twice(T t, M(int)\n#include \"nope.h\"\n k) { return t; }\nint z;\n",
        "template <class T> struct V {};\nV<int> make(int a,\n#include \"nope.h\"\n int b);\n",
        "namespace N { struct R {}; }\nN::R make(int a,\n#include \"nope.h\"\n int b);\n",
        "namespace A { namespace B { int f(int a,\n#include \"nope.h\"\n int b); } }\nint z;\n",
        "struct C { int m(int, int); };\nint C::m(int a,\n#include \"nope.h\"\n int b) { return a; }\n\
         int z;\n",
        "struct S { int v; } s\n#include \"nope.h\"\n;\nint z;\n",
        "struct S { int v; } s{\n#include \"nope.h\"\n1};\nint z;\n",
        "namespace N { template <class T> struct V { T t; }\n#include \"nope.h\"\n; }\nint z;\n",
    ];
    for (i, src) in srcs.iter().enumerate() {
        let cut = run(&format!("wh-r3-pp-{i}"), src, &[], &[], |_| {});
        assert_eq!(withheld_cut(&cut, src), CutCause::Fatal(DiagId::pp_file_not_found), "{src}");
        let twin = run(&format!("wh-r3-pp-twin-{i}"), src, &[("nope.h", "")], &[], |_| {});
        withheld_rule(&twin, src);
        assert!(twin.r.unit_end.is_complete(), "{src}");
        let pre = before_fatal(&cut.r);
        assert_eq!(pre, &twin.r.diagnostics[..pre.len()], "{src}: A4");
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

/// A unit of the property with headers or flags: `main.cpp`, the headers
/// it includes (written beside it) and the flags added to every run.
struct Unit {
    main: &'static str,
    files: &'static [(&'static str, &'static str)],
    args: &'static [&'static str],
}

/// `-Werror=deprecated-declarations`: a use of `dep` is an error, so the
/// error limit cuts there.
const DEP: &[&str] = &["-Werror=deprecated-declarations"];

/// The sources of the round-3 row tests (the open class with late-parsed
/// members, a construct open at the cut, the cut inside a header, a header
/// entered twice, the two read-ahead statements, a preprocessor item,
/// callee resolution, mem-initializers) and of the round-3 findings F5
/// (a parameter list), F5 in templates, and F6 (an initializer), each
/// with what stopped it removed.
const R3_UNITS: &[Unit] = &[
    // The open class: its member function bodies, default arguments,
    // noexcept specifiers, default member initializers and
    // ctor-initializer are parsed once the class is complete.
    Unit {
        main: "int g_v = 1;\nint odr_body_v = 2;\ntemplate <class T> struct A { T t; };\n\
               struct Other { int a, b; };\n#pragma weak g_v\nstruct Late : Other {\n  \
               int nsdmi_m = sizeof(Other) + g_v;\n  void body_fn() {\n    if (g_v) {}\n    \
               A<A<int>> split_x;\n    int local_in_body = odr_body_v + __LINE__;\n    \
               const char *fn = __func__;\n    static_assert(__builtin_LINE() > 0);\n    \
               static_assert(sizeof(Other) == 8);\n  }\n  void defarg_fn(int p = g_v);\n  \
               void noexcept_fn() noexcept(noexcept(g_v));\n  Late() : Other{}, nsdmi_m(g_v) {}\n  \
               int after_m = g_v;\n};\n",
        files: &[],
        args: &[],
    },
    // The same with two errors inside the class, after its late parts.
    Unit {
        main: "int g_v = 1;\nstruct Other { int a, b; };\nstruct Late : Other {\n  \
               int nsdmi_m = sizeof(Other) + g_v;\n  void body_fn() { if (g_v) {} }\n  \
               void defarg_fn(int p = g_v);\n  Late() : Other{}, nsdmi_m(g_v) {}\n  \
               gone_t1 bad1;\n  gone_t2 bad2;\n  int after_m = g_v;\n};\n",
        files: &[],
        args: &[],
    },
    // A function open at the cut.
    Unit {
        main: "int g_v = 1;\nint f() {\n  int kept_l = g_v;\n  gone_1;\n  gone_2;\n  return g_v;\n}\n",
        files: &[],
        args: &[],
    },
    // The cut inside an included header (its errors, and the loop's
    // `#include` at the header's own insertion points).
    Unit {
        main: "int g_v = 1;\nint before_v = g_v;\n#include \"h.h\"\nint after_v = g_v;\n",
        files: &[("h.h", "int h_v = g_v;\ngone_1 h_e1;\ngone_2 h_e2;\nint h_after = g_v;\n")],
        args: &[],
    },
    // A header entered twice, inside a function body.
    Unit {
        main: "int g_v = 1;\nvoid f() {\n#include \"h.h\"\n  int mid_l = g_v;\n#include \"h.h\"\n  \
               int late_l = g_v;\n  gone_1;\n  gone_2;\n  int after_l = g_v;\n}\n",
        files: &[("h.h", "  g_v++;\n")],
        args: &[],
    },
    // Statements read ahead of the cut: a function-style cast or a
    // declaration (a class), an expression (a typedef).
    Unit {
        main: "struct T { T(int); };\nint x_v = 1;\nvoid f() {\n  T(x_v);\n  T(x_v)\n  ;\n}\n",
        files: &[],
        args: &[],
    },
    Unit {
        main: "typedef int T;\nint x_v = 1;\nvoid f() {\n  T(x_v) + 1;\n  T(x_v)\n  + 1;\n}\n",
        files: &[],
        args: &[],
    },
    // Preprocessor items around the cut.
    Unit {
        main: "int w_a = 1;\nint w_b = 2;\n#pragma weak w_a\nint keep_v = w_a;\n\
               #pragma weak w_b\nint after_v = w_b;\n",
        files: &[],
        args: &[],
    },
    // Callee resolution: a callee awaiting overload resolution at `dep`.
    Unit {
        main: "template <class T> void f(T) {}\nvoid f(long) {}\n[[deprecated]] int dep = 0;\n\
               void g() { f(dep); }\n",
        files: &[],
        args: DEP,
    },
    // A callee never resolved (the error in its argument).
    Unit {
        main: "int e1 = gone1;\ntemplate <class T> void f(T) {}\nvoid f(long) {}\n\
               void g() { f(gone20); }\n",
        files: &[],
        args: &[],
    },
    // A dependent callee, and one of a call open at the error.
    Unit {
        main: "template <class T> void f(T) {}\nvoid f(long) {}\n[[deprecated]] int dep = 0;\n\
               template <class T> void h(T t) { f(t); }\ntemplate <class T> void g(T) { f(dep); }\n\
               int z;\n",
        files: &[],
        args: DEP,
    },
    // Mem-initializers: out of the class, and in it (replayed).
    Unit {
        main: "struct S { int m; S(); };\n[[deprecated]] int dep = 0;\nS::S() : m(dep) {}\n",
        files: &[],
        args: DEP,
    },
    Unit {
        main: "[[deprecated]] int dep = 0;\nstruct S { int m; S() : m(dep) {} };\n",
        files: &[],
        args: DEP,
    },
    // F5: an unknown type in a parameter list.
    Unit {
        main: "struct C { int m(int, int); };\nint C::m(int a, gone_t b) { return a; }\nint z;\n\
               struct S {};\nS make(int a, gone_t b) { return S{}; }\n",
        files: &[],
        args: &[],
    },
    // F5 in templates, a template-id return type, a qualified one, nested
    // namespaces.
    Unit {
        main: "#define M(a) a\ntemplate <class T> concept C = true;\n\
               template <C T> T twice(T t, M(int) k) { return t; }\nint tw = twice(1, 2);\n\
               template <class T> struct V {};\nV<int> make(int, gone_t);\n\
               namespace N { struct R {}; }\nN::R make2(int, gone_t);\n\
               namespace A { namespace B { int f(int a, gone_t b); } }\n",
        files: &[],
        args: &[],
    },
    // F6: an error in an initializer of a declarator after a class or
    // enumeration definition; a class template head in a namespace.
    Unit {
        main: "struct S { int v; } s{gone};\nint z;\n[[deprecated]] int dep = 0;\n\
               struct S2 { int v; } s2{dep};\nenum E { a, b } e = E(dep);\n\
               namespace N { template <class T> struct V { T t; }; }\nN::V<int> nv{dep};\n",
        files: &[],
        args: DEP,
    },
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
    header_cuts: usize,
    limit_cuts: usize,
    depth_cuts: usize,
}

/// One unit of the property: a missing `#include` at every `stride`-th
/// insertion point of `main.cpp` and of each header (against the twin with
/// the header present and empty), the error limit at every count below
/// and at the unit's, and the template depth from 1 to 8.
fn cut_everywhere_unit(u: usize, unit: &Unit, stride: usize, n: &mut Counts) {
    const DIRECTIVE: &str = "\n#include \"gone.h\"\n";
    let dir = scratch::scratch(&format!("wh-prop-{u}"));
    let gone = dir.join("gone.h");
    let unlimited = |o: &mut FrontEndOptions| o.error_limit = Some(0);
    let files: Vec<(&str, &str)> =
        std::iter::once(("main.cpp", unit.main)).chain(unit.files.iter().copied()).collect();
    for (name, text) in &files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let args = unit.args;
    let base = run_in(&dir, args, unlimited);
    n.runs += 1;
    let ctx = format!("unit {u}");
    withheld_rule(&base, &ctx);
    assert!(base.r.unit_end.is_complete(), "{ctx}: the unit itself is complete");

    // Loop 1: the missing `#include` everywhere, in every file.
    for (name, text) in &files {
        let path = dir.join(name);
        for i in positions(text).into_iter().step_by(stride) {
            let ctx = format!("unit {u} include in {name} at {i}");
            let edited = format!("{}{DIRECTIVE}{}", &text[..i], &text[i..]);
            std::fs::write(&path, &edited).unwrap();
            let _ = std::fs::remove_file(&gone);
            let cut = run_in(&dir, args, unlimited);
            std::fs::write(&gone, "").unwrap();
            let twin = run_in(&dir, args, unlimited);
            std::fs::remove_file(&gone).unwrap();
            n.runs += 2;
            n.include_cuts += 1;
            if *name != "main.cpp" {
                n.header_cuts += 1;
            }
            withheld_rule(&twin, &ctx);
            assert!(twin.r.unit_end.is_complete(), "{ctx}: twin");
            assert_eq!(cause(&cut, &ctx), CutCause::Fatal(DiagId::pp_file_not_found), "{ctx}");
            assert_eq!((cut.r.value, cut.calls), (None, 0), "{ctx}");
            let c = cut.r.unit_end.cut_short().unwrap();
            let quote = u32::try_from(i + DIRECTIVE.find('"').unwrap()).unwrap();
            assert!(
                matches!(&c.at, CutPoint::At(p) if p.offset == quote && p.path.ends_with(name)),
                "{ctx}: {:?}",
                c.at
            );
            let pre = before_fatal(&cut.r);
            assert_eq!(pre, &twin.r.diagnostics[..pre.len()], "{ctx}: A4");
        }
        std::fs::write(&path, text).unwrap();
    }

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
        let ran = run_in(&dir, args, |o| o.error_limit = Some(u32::try_from(limit).unwrap()));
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
        let mut flags = args.to_vec();
        flags.push(&depth);
        let ran = run_in(&dir, &flags, unlimited);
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

/// The property over every unit, loop 1 at every `stride`-th insertion
/// point.
fn cut_everywhere_at(stride: usize) {
    let start = Instant::now();
    let mut n = Counts::default();
    let small = UNITS.iter().map(|&main| Unit { main, files: &[], args: &[] });
    let units: Vec<Unit> = small.collect();
    for (u, unit) in units.iter().chain(R3_UNITS).enumerate() {
        cut_everywhere_unit(u, unit, stride, &mut n);
    }
    eprintln!(
        "cut everywhere (stride {stride}): {} units, {} runs in {:?}; cuts: {} missing #include \
         ({} in a header), {} error limit, {} depth",
        units.len() + R3_UNITS.len(),
        n.runs,
        start.elapsed(),
        n.include_cuts,
        n.header_cuts,
        n.limit_cuts,
        n.depth_cuts
    );
    assert!(
        n.limit_cuts >= 10 && n.depth_cuts >= 10 && n.header_cuts >= 5,
        "the loops cut: {} {} {}",
        n.limit_cuts,
        n.depth_cuts,
        n.header_cuts
    );
}

/// CUT-EVERYWHERE: the withhold rule (A1, A2, A5) and A4 on every cause, at
/// every place, over small units and the round-3 sources (one with a
/// header, one with a header entered twice: the missing `#include` goes in
/// the headers too). Every insertion point is tested: the whole property
/// takes seconds (a run of a small unit is a few milliseconds in a debug
/// build).
#[test]
fn cut_everywhere() {
    cut_everywhere_at(1);
}
