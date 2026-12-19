//! The front-end library entry's error limit and cut-short record
//! (`FrontEndOptions::error_limit`, `FrontEndReport::unit_end`,
//! spec/driver.md "Front-end library entry", WP-5444): a unit that a fatal
//! error, the error limit or an overlay loader failure cut short says so,
//! with the cause and where it stopped, and its value is withheld (the
//! closure is not called, the fatal error is the job's last record); a
//! unit processed to its end says `Complete`.
#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kiln_diag::{DiagId, Level};
use kiln_driver::front_end::{
    CutCause, CutPoint, CutShort, FrontEnd, FrontEndOptions, FrontEndReport, UnitEnd, Withheld,
    run_front_end,
};
use kiln_source::Overlay;

/// A fresh temporary directory, removed when dropped.
struct Scratch(scratch::ScratchDir);

impl Scratch {
    fn new(name: &str) -> Scratch {
        Scratch(scratch::scratch(name))
    }

    fn write(&self, name: &str, bytes: &[u8]) -> String {
        let p = self.0.join(name);
        std::fs::write(&p, bytes).unwrap();
        p.to_str().unwrap().to_owned()
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

/// One written-reference row: the file (as the source manager names it),
/// the byte offset of the name's start, and the name as written.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    file: String,
    offset: u32,
    text: String,
}

/// The rows of the unit's written-reference table whose name starts in a
/// file (no macro expansion), in table order.
fn rows(fe: &FrontEnd<'_, '_>) -> Vec<Row> {
    let mut out = Vec::new();
    for (_, r) in fe.ast.written_refs.iter() {
        let Some((file, offset)) = fe.sm.offset_of(r.range.lo) else { continue };
        let text = fe.sm.span_text(r.range).map(str::to_owned).unwrap_or_default();
        out.push(Row { file: fe.sm.file_name(file).to_owned(), offset, text });
    }
    out
}

/// A report and how many times the closure was called.
struct Ran {
    r: FrontEndReport<Vec<Row>>,
    calls: usize,
}

/// Runs `cl` (after `-std=c++26 -fsyntax-only`) with the written-reference
/// table on and `limit` as the option's error limit; the value is the
/// table's rows.
fn run(cl: &[&str], limit: Option<u32>) -> Ran {
    run_with(cl, limit, None)
}

fn run_with(cl: &[&str], limit: Option<u32>, overlay: Option<Arc<Overlay>>) -> Ran {
    let mut words = vec!["-std=c++26".to_owned(), "-fsyntax-only".to_owned()];
    words.extend(cl.iter().map(|&w| w.to_owned()));
    let mut o = FrontEndOptions::default();
    o.written_refs = true;
    o.error_limit = limit;
    o.overlay = overlay;
    let calls = AtomicUsize::new(0);
    let r = run_front_end("kiln++", &words, o, |fe| {
        calls.fetch_add(1, Ordering::Relaxed);
        rows(fe)
    })
    .unwrap();
    Ran { r, calls: calls.into_inner() }
}

/// The cut-short record of `ran`, which must have one, with its value
/// withheld: no value, the closure never called, `into_value` saying why,
/// and the job's last record the one fatal error of the cause (the error
/// limit's `diag_too_many_errors`). An overlay loader failure needs no
/// fatal error.
fn cut(ran: &Ran) -> &CutShort {
    let r = &ran.r;
    let c = r.unit_end.cut_short().unwrap_or_else(|| panic!("not cut short: {:?}", r.unit_end));
    assert!(r.value.is_none(), "a value on a unit cut short");
    assert_eq!(ran.calls, 0, "the closure was called on a unit cut short");
    let fatal = match c.cause {
        CutCause::ErrorLimit { .. } => Some(DiagId::diag_too_many_errors),
        CutCause::Fatal(id) => Some(id),
        _ => None,
    };
    if let Some(id) = fatal {
        let last = r.diagnostics.last().unwrap_or_else(|| panic!("no record: {c:?}"));
        assert_eq!((last.id, last.level), (Some(id), Level::Fatal), "the last record");
        let fatals = r.diagnostics.iter().filter(|d| d.level == Level::Fatal).count();
        assert_eq!(fatals, 1, "one fatal record");
    }
    assert_eq!(r.clone().into_value(), Err(Withheld::CutShort(c.clone())));
    c
}

/// The value of a complete unit, called once.
fn complete(ran: Ran) -> Vec<Row> {
    assert_eq!(ran.r.unit_end, UnitEnd::Complete);
    assert_eq!(ran.calls, 1);
    ran.r.into_value().unwrap()
}

/// The position of a `CutPoint::At`, else a panic.
fn at(c: &CutShort) -> (&str, u32) {
    match &c.at {
        CutPoint::At(p) => (p.path.as_str(), p.offset),
        other => panic!("no position: {other:?}"),
    }
}

/// The offset of the first occurrence of `needle` in `text`.
fn offset_of(text: &str, needle: &str) -> u32 {
    u32::try_from(text.find(needle).unwrap_or_else(|| panic!("{needle} not in the text"))).unwrap()
}

/// Whether a row spells `name` in `file`.
fn has_row(rows: &[Row], file: &str, name: &str) -> bool {
    rows.iter().any(|r| r.file == file && r.text == name)
}

/// 25 lines with one undeclared name each, every line after a line that
/// names a declared variable: `ok_i` names `base_i`, `bad_i` names the
/// undeclared `gone_i`.
fn many_errors() -> String {
    let mut t = String::new();
    for i in 1..=25 {
        writeln!(t, "int base_{i} = {i};").unwrap();
    }
    for i in 1..=25 {
        writeln!(t, "int ok_{i} = base_{i};\nint bad_{i} = gone_{i};").unwrap();
    }
    t
}

/// The default limit (19, the option unset): the 20th error stops the unit.
/// The record says error limit, the error it replaced, and the position of
/// that 20th error; nothing per site is handed out.
#[test]
fn default_limit_cuts_at_the_twentieth_error() {
    let s = Scratch::new("cut-default-limit");
    let text = many_errors();
    let main = s.write("main.cpp", text.as_bytes());
    let ran = run(&[&main], None);
    assert!(ran.r.fatal);
    assert_eq!(ran.r.errors, 20, "19 errors and the fatal");
    let c = cut(&ran);
    assert_eq!(c.cause, CutCause::ErrorLimit { error: DiagId::sema_undeclared_var_use });
    assert_eq!(at(c), (main.as_str(), offset_of(&text, "gone_20")));
    assert!(c.instantiation_cut, "every cut in the parse, queued or not");
}

/// Twin: the same input with `Some(0)` (no limit) is processed to its end,
/// every row present, every error reported.
#[test]
fn unlimited_is_complete_with_every_row() {
    let s = Scratch::new("cut-unlimited");
    let main = s.write("main.cpp", many_errors().as_bytes());
    let ran = run(&[&main], Some(0));
    assert!(!ran.r.fatal);
    assert_eq!(ran.r.errors, 25);
    assert!(ran.r.unit_end.is_complete());
    let rows = complete(ran);
    for i in 1..=25 {
        assert!(has_row(&rows, &main, &format!("base_{i}")), "base_{i}: {rows:?}");
    }
}

/// The option wins over the command line's `-ferror-limit=` (which keeps
/// working when the option is unset).
#[test]
fn option_wins_over_the_command_line_limit() {
    let s = Scratch::new("cut-option-wins");
    let text = many_errors();
    let main = s.write("main.cpp", text.as_bytes());
    // The command line's limit alone.
    let ran = run(&["-ferror-limit=5", &main], None);
    assert_eq!(ran.r.errors, 6);
    assert_eq!(at(cut(&ran)), (main.as_str(), offset_of(&text, "gone_6")));
    // The command line says no limit, the option says 3.
    let ran = run(&["-ferror-limit=0", &main], Some(3));
    assert_eq!(ran.r.errors, 4);
    let c = cut(&ran);
    assert_eq!(c.cause, CutCause::ErrorLimit { error: DiagId::sema_undeclared_var_use });
    assert_eq!(at(c), (main.as_str(), offset_of(&text, "gone_4")));
    // The command line says 3, the option says no limit.
    let ran = run(&["-ferror-limit=3", &main], Some(0));
    assert_eq!(ran.r.errors, 25);
    complete(ran);
}

/// A missing `#include` in the middle of the main file: the fatal
/// `pp_file_not_found` at that directive.
#[test]
fn missing_include_mid_file_is_a_fatal_at_the_directive() {
    let s = Scratch::new("cut-missing-include");
    let text = "int a = 0;\nint r1 = a;\n#include \"nope.h\"\nint r2 = a;\nint r3 = r1;\n";
    let main = s.write("main.cpp", text.as_bytes());
    let ran = run(&[&main], None);
    let c = cut(&ran);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::pp_file_not_found));
    let (file, offset) = at(c);
    assert_eq!(file, main);
    let line = offset_of(text, "#include");
    assert!((line..offset_of(text, "int r2")).contains(&offset), "{offset} not on the directive");
    assert!(c.instantiation_cut, "every cut in the parse, queued or not");
}

/// A fatal error inside an included header: the position is in that
/// header.
#[test]
fn fatal_inside_a_header_is_located_in_the_header() {
    let s = Scratch::new("cut-header-fatal");
    let h_text = "int h1 = 0;\nint h2 = h1;\n#include \"nope.h\"\nint h3 = h1;\n";
    let h = s.write("h.h", h_text.as_bytes());
    let main = s.write("main.cpp", b"int m0 = 0;\n#include \"h.h\"\nint m1 = m0;\n");
    let ran = run(&[&main], None);
    let c = cut(&ran);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::pp_file_not_found));
    let (file, offset) = at(c);
    assert_eq!(file, h);
    assert!((offset_of(h_text, "#include")..offset_of(h_text, "int h3")).contains(&offset));
}

/// A clean unit, with an end-of-unit instantiation: `Complete`.
#[test]
fn clean_unit_is_complete() {
    let s = Scratch::new("cut-clean");
    let main = s.write(
        "main.cpp",
        b"template <class T> T id(T x) { return x; }\nint u = id(1);\nint v = u;\n",
    );
    let ran = run(&[&main], None);
    assert_eq!(ran.r.errors, 0);
    assert!(has_row(&complete(ran), &main, "u"));
}

/// A fatal error with instantiation still queued: the record says
/// instantiation was cut, as on every cut in the parse (also with nothing
/// queued: `missing_include_mid_file_is_a_fatal_at_the_directive`). Twin
/// of `clean_unit_is_complete`.
#[test]
fn fatal_with_queued_instantiation_cuts_instantiation() {
    let s = Scratch::new("cut-queued");
    let main = s.write(
        "main.cpp",
        b"template <class T> T id(T x) { return x; }\nint u = id(1);\n#include \"nope.h\"\n",
    );
    let ran = run(&[&main], None);
    let c = cut(&ran);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::pp_file_not_found));
    assert!(c.instantiation_cut, "id<int> was queued");
    assert!(matches!(c.at, CutPoint::At(_)));
}

/// The template depth limit reached while parsing: a fatal at the point
/// of instantiation; the rest of the input is not parsed.
#[test]
fn depth_limit_in_the_parse_is_a_fatal_there() {
    let s = Scratch::new("cut-depth-parse");
    let text = "template <int N> struct R { static constexpr int v = R<N + 1>::v; };\n\
                int x = R<0>::v;\nint after = 0;\nint y = after;\n";
    let main = s.write("main.cpp", text.as_bytes());
    let ran = run(&["-ftemplate-depth=16", &main], Some(0));
    let c = cut(&ran);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::sema_template_recursion_depth));
    let (file, offset) = at(c);
    assert_eq!(file, main);
    assert!(offset < offset_of(text, "int after"), "{offset}");
}

/// The template depth limit reached in the end-of-unit instantiations:
/// the whole input was parsed (`EndOfUnit`), instantiation cut.
#[test]
fn depth_limit_in_the_drain_is_end_of_unit() {
    let s = Scratch::new("cut-depth-drain");
    let main = s.write(
        "main.cpp",
        b"template <int N> void f() { f<N + 1>(); }\nvoid g() { f<0>(); }\n\
          int after = 0;\nint y = after;\n",
    );
    let ran = run(&["-ftemplate-depth=16", &main], Some(0));
    let c = cut(&ran);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::sema_template_recursion_depth));
    assert_eq!(c.at, CutPoint::EndOfUnit);
    assert!(c.instantiation_cut);
}

/// A fatal error after the end-of-unit instantiations (clang's
/// `ActOnEndOfTranslationUnit` check of delegating constructor cycles, an
/// error made fatal by `-Wfatal-errors`): `EndOfUnit`, and instantiation
/// was not cut, as it finished before it.
#[test]
fn fatal_after_the_drain_does_not_cut_instantiation() {
    let s = Scratch::new("cut-after-drain");
    let main = s.write(
        "main.cpp",
        b"template <class T> T id(T x) { return x; }\nint u = id(1);\n\
          struct C { C(int) : C('c') {} C(char) : C(1) {} };\n",
    );
    let ran = run(&["-Wfatal-errors", &main], None);
    let c = cut(&ran);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::sema_delegating_ctor_cycle));
    assert_eq!(c.at, CutPoint::EndOfUnit);
    assert!(!c.instantiation_cut, "the drain finished before the fatal error");
}

/// `-Wfatal-errors`: the first error is fatal, by its own id.
#[test]
fn fatal_errors_flag_is_a_fatal_of_the_error() {
    let s = Scratch::new("cut-wfatal");
    let text = "int a = gone;\nint b = 0;\nint c = b;\n";
    let main = s.write("main.cpp", text.as_bytes());
    let ran = run(&["-Wfatal-errors", &main], Some(0));
    let c = cut(&ran);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::sema_undeclared_var_use));
    assert_eq!(at(c), (main.as_str(), offset_of(text, "gone")));
}

/// An error that reaches the limit inside a macro expansion: the position
/// is the outermost expansion's site (the macro's name), not the
/// argument's spelling.
#[test]
fn cut_inside_a_macro_is_at_the_expansion() {
    let s = Scratch::new("cut-macro");
    let text = "#define USE(x) int x##_v = x;\nUSE(gone1)\nUSE(gone2)\nint after = 0;\n";
    let main = s.write("main.cpp", text.as_bytes());
    let ran = run(&[&main], Some(1));
    let c = cut(&ran);
    assert!(matches!(c.cause, CutCause::ErrorLimit { .. }), "{c:?}");
    assert_eq!(at(c), (main.as_str(), offset_of(text, "USE(gone2)")));
}

/// A fatal error before any token, without a source position (a
/// `-include` that is not found): `Unlocated`.
#[test]
fn locationless_fatal_is_unlocated() {
    let s = Scratch::new("cut-unlocated");
    let main = s.write("main.cpp", b"int a = 0;\nint b = a;\n");
    let ran = run(&["-include", &s.path("nope.h"), &main], None);
    let c = cut(&ran);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::pp_file_not_found));
    assert_eq!(c.at, CutPoint::Unlocated);
}

/// No parse at all (an input that does not exist): `NotParsed`.
#[test]
fn no_parse_is_not_parsed() {
    let s = Scratch::new("cut-no-parse");
    let ran = run(&[&s.path("absent.cpp")], None);
    assert!(ran.r.value.is_none());
    assert_eq!((&ran.r.unit_end, ran.calls), (&UnitEnd::NotParsed, 0));
    assert!(ran.r.errors > 0, "a unit not parsed says why");
    assert_eq!(ran.r.into_value(), Err(Withheld::NotParsed));
}

/// A failing overlay loader read by `__has_include` (no diagnostic, the
/// parse runs to its end) or by `#include` (a fatal): the run is void,
/// `OverlayLoad` with no position, either way.
#[test]
fn overlay_loader_failure_voids_the_unit() {
    let s = Scratch::new("cut-overlay");
    s.write("there.h", b"int there = 0;\n");
    let probe = s
        .write("probe.cpp", b"#if __has_include(\"there.h\")\nint seen = 0;\n#endif\nint x = 0;\n");
    let include = s.write("include.cpp", b"int a = 0;\n#include \"there.h\"\nint b = a;\n");
    let mut o = Overlay::new();
    let fail: kiln_source::Loader = Box::new(|| Err(std::io::Error::other("no bytes")));
    o.replace_with(Path::new(&s.path("there.h")), fail).unwrap();
    let o = Arc::new(o);
    let ran = run_with(&[&probe], None, Some(Arc::clone(&o)));
    assert_eq!(ran.r.errors, 0);
    assert_eq!(ran.r.overlay_failures.len(), 1);
    let c = cut(&ran);
    assert_eq!((c.cause, &c.at), (CutCause::OverlayLoad, &CutPoint::Unlocated));
    let ran = run_with(&[&include], None, Some(o));
    let c = cut(&ran);
    assert_eq!((c.cause, &c.at), (CutCause::OverlayLoad, &CutPoint::Unlocated));
    // Twin: the same input without the overlay is complete.
    complete(run_with(&[&probe], None, None));
}

/// The parser's stack guard (nesting deeper than the stack): the fatal
/// `sema_stack_exhausted`, at the nesting's outermost macro expansion,
/// the value withheld. With `call_on_cut_short`, the closure shows the
/// rest of the input never parsed, and the preprocessing record says it
/// stopped early, as after any other fatal error (WP-5422).
#[test]
fn parser_stack_guard_is_a_fatal_there() {
    let s = Scratch::new("cut-stack-guard");
    let mut text = String::new();
    text.push_str("#define O10 ((((((((((\n#define C10 ))))))))))\n");
    for (n, m) in [("100", "10"), ("1000", "100"), ("10000", "1000")] {
        let o = format!("O{m} ").repeat(10);
        let c = format!("C{m} ").repeat(10);
        writeln!(text, "#define O{n} {o}\n#define C{n} {c}").unwrap();
    }
    text.push_str("#define O50000 O10000 O10000 O10000 O10000 O10000\n");
    text.push_str("#define C50000 C10000 C10000 C10000 C10000 C10000\n");
    text.push_str("int before = 1;\nint y = before;\nint x = O50000 0 C50000;\n");
    text.push_str("int after = 2;\nint z = after;\n");
    let main = s.write("main.cpp", text.as_bytes());
    let words: Vec<String> =
        ["-std=c++26", "-fsyntax-only", "-fkiln-stack-size=8M", &main].map(str::to_owned).into();
    let ran = run(&["-fkiln-stack-size=8M", &main], None);
    let c = cut(&ran);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::sema_stack_exhausted));
    assert_eq!(at(c), (main.as_str(), offset_of(&text, "O50000 0")));
    let mut o = FrontEndOptions::default();
    o.written_refs = true;
    o.pp_record = true;
    o.call_on_cut_short = true;
    let r = run_front_end("kiln++", &words, o, |fe| {
        assert_eq!(fe.unit_end, &ran.r.unit_end);
        let stopped = fe.pp.record().is_some_and(kiln_pp::PpRecord::stopped_early);
        (rows(fe), stopped)
    })
    .unwrap();
    assert_eq!(r.unit_end, ran.r.unit_end);
    let (rows, stopped) = r.value.clone().unwrap();
    assert!(has_row(&rows, &main, "before"), "{rows:?}");
    assert!(!has_row(&rows, &main, "after"), "{rows:?}");
    assert!(stopped, "the record stopped early");
    assert_eq!(r.into_value().map(|_| ()), Err(Withheld::CutShort(c.clone())));
}
