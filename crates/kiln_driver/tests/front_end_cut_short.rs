//! The front-end library entry's error limit and cut-short record
//! (`FrontEndOptions::error_limit`, `FrontEndReport::unit_end`,
//! spec/driver.md "Front-end library entry", WP-5444): a unit that a fatal
//! error, the error limit or an overlay loader failure cut short says so,
//! with the cause and the position from which no site has a verdict; a
//! unit processed to its end says `Complete`.
#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use kiln_diag::DiagId;
use kiln_driver::front_end::{
    CutCause, CutPoint, CutShort, FrontEnd, FrontEndOptions, FrontEndReport, UnitEnd, run_front_end,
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

/// Runs `cl` (after `-std=c++26 -fsyntax-only`) with the written-reference
/// table on and `limit` as the option's error limit; the value is the
/// table's rows.
fn run(cl: &[&str], limit: Option<u32>) -> FrontEndReport<Vec<Row>> {
    run_with(cl, limit, None)
}

fn run_with(
    cl: &[&str],
    limit: Option<u32>,
    overlay: Option<Arc<Overlay>>,
) -> FrontEndReport<Vec<Row>> {
    let mut words = vec!["-std=c++26".to_owned(), "-fsyntax-only".to_owned()];
    words.extend(cl.iter().map(|&w| w.to_owned()));
    let mut o = FrontEndOptions::default();
    o.written_refs = true;
    o.error_limit = limit;
    o.overlay = overlay;
    run_front_end("kiln++", &words, o, rows).unwrap()
}

/// The cut-short record of `r`, which must have one.
fn cut<R>(r: &FrontEndReport<R>) -> &CutShort {
    r.unit_end.cut_short().unwrap_or_else(|| panic!("not cut short: {:?}", r.unit_end))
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
/// that 20th error; the rows before it are there, none after it.
#[test]
fn default_limit_cuts_at_the_twentieth_error() {
    let s = Scratch::new("cut-default-limit");
    let text = many_errors();
    let main = s.write("main.cpp", text.as_bytes());
    let r = run(&[&main], None);
    assert!(r.fatal);
    assert_eq!(r.errors, 20, "19 errors and the fatal");
    let c = cut(&r);
    assert_eq!(c.cause, CutCause::ErrorLimit { error: DiagId::sema_undeclared_var_use });
    assert_eq!(at(c), (main.as_str(), offset_of(&text, "gone_20")));
    assert!(c.instantiation_cut, "every cut in the parse, queued or not");
    let rows = r.value.unwrap();
    for i in 1..=20 {
        assert!(has_row(&rows, &main, &format!("base_{i}")), "base_{i}: {rows:?}");
    }
    for i in 21..=25 {
        assert!(!has_row(&rows, &main, &format!("base_{i}")), "base_{i}: {rows:?}");
    }
    let cut_at = offset_of(&text, "gone_20");
    let after: Vec<_> = rows.iter().filter(|r| r.file == main && r.offset > cut_at).collect();
    assert_eq!(after, Vec::<&Row>::new(), "no row after the cut");
}

/// Twin: the same input with `Some(0)` (no limit) is processed to its end,
/// every row present, every error reported.
#[test]
fn unlimited_is_complete_with_every_row() {
    let s = Scratch::new("cut-unlimited");
    let main = s.write("main.cpp", many_errors().as_bytes());
    let r = run(&[&main], Some(0));
    assert!(!r.fatal);
    assert_eq!(r.errors, 25);
    assert_eq!(r.unit_end, UnitEnd::Complete);
    assert!(r.unit_end.is_complete());
    let rows = r.value.unwrap();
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
    let r = run(&["-ferror-limit=5", &main], None);
    assert_eq!(r.errors, 6);
    assert_eq!(at(cut(&r)), (main.as_str(), offset_of(&text, "gone_6")));
    // The command line says no limit, the option says 3.
    let r = run(&["-ferror-limit=0", &main], Some(3));
    assert_eq!(r.errors, 4);
    let c = cut(&r);
    assert_eq!(c.cause, CutCause::ErrorLimit { error: DiagId::sema_undeclared_var_use });
    assert_eq!(at(c), (main.as_str(), offset_of(&text, "gone_4")));
    // The command line says 3, the option says no limit.
    let r = run(&["-ferror-limit=3", &main], Some(0));
    assert_eq!((r.errors, &r.unit_end), (25, &UnitEnd::Complete));
}

/// A missing `#include` in the middle of the main file: the fatal
/// `pp_file_not_found` at that directive; the text after it has no rows.
#[test]
fn missing_include_mid_file_is_a_fatal_at_the_directive() {
    let s = Scratch::new("cut-missing-include");
    let text = "int a = 0;\nint r1 = a;\n#include \"nope.h\"\nint r2 = a;\nint r3 = r1;\n";
    let main = s.write("main.cpp", text.as_bytes());
    let r = run(&[&main], None);
    let c = cut(&r);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::pp_file_not_found));
    let (file, offset) = at(c);
    assert_eq!(file, main);
    let line = offset_of(text, "#include");
    assert!((line..offset_of(text, "int r2")).contains(&offset), "{offset} not on the directive");
    assert!(c.instantiation_cut, "every cut in the parse, queued or not");
    let rows = r.value.unwrap();
    assert!(has_row(&rows, &main, "a"));
    assert!(!rows.iter().any(|r| r.offset >= offset), "{rows:?}");
    assert!(!has_row(&rows, &main, "r1"), "{rows:?}");
}

/// A fatal error inside an included header: the position is in that
/// header, and neither the header's later text nor the includer's has
/// rows.
#[test]
fn fatal_inside_a_header_is_located_in_the_header() {
    let s = Scratch::new("cut-header-fatal");
    let h_text = "int h1 = 0;\nint h2 = h1;\n#include \"nope.h\"\nint h3 = h1;\n";
    let h = s.write("h.h", h_text.as_bytes());
    let main = s.write("main.cpp", b"int m0 = 0;\n#include \"h.h\"\nint m1 = m0;\n");
    let r = run(&[&main], None);
    let c = cut(&r);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::pp_file_not_found));
    let (file, offset) = at(c);
    assert_eq!(file, h);
    assert!((offset_of(h_text, "#include")..offset_of(h_text, "int h3")).contains(&offset));
    let rows = r.value.unwrap();
    assert!(has_row(&rows, &h, "h1"), "h2's initializer: {rows:?}");
    assert_eq!(rows.iter().filter(|r| r.file == h).count(), 1, "{rows:?}");
    assert!(!has_row(&rows, &main, "m0"), "{rows:?}");
}

/// A clean unit, with an end-of-unit instantiation: `Complete`.
#[test]
fn clean_unit_is_complete() {
    let s = Scratch::new("cut-clean");
    let main = s.write(
        "main.cpp",
        b"template <class T> T id(T x) { return x; }\nint u = id(1);\nint v = u;\n",
    );
    let r = run(&[&main], None);
    assert_eq!((r.errors, &r.unit_end), (0, &UnitEnd::Complete));
    assert!(has_row(&r.value.unwrap(), &main, "u"));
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
    let r = run(&[&main], None);
    let c = cut(&r);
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
    let r = run(&["-ftemplate-depth=16", &main], Some(0));
    let c = cut(&r);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::sema_template_recursion_depth));
    let (file, offset) = at(c);
    assert_eq!(file, main);
    assert!(offset < offset_of(text, "int after"), "{offset}");
    assert!(!has_row(&r.value.unwrap(), &main, "after"));
}

/// The template depth limit reached in the end-of-unit instantiations:
/// the whole input was parsed (`EndOfUnit`, every row of the main file
/// there), instantiation cut.
#[test]
fn depth_limit_in_the_drain_is_end_of_unit() {
    let s = Scratch::new("cut-depth-drain");
    let main = s.write(
        "main.cpp",
        b"template <int N> void f() { f<N + 1>(); }\nvoid g() { f<0>(); }\n\
          int after = 0;\nint y = after;\n",
    );
    let r = run(&["-ftemplate-depth=16", &main], Some(0));
    let c = cut(&r);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::sema_template_recursion_depth));
    assert_eq!(c.at, CutPoint::EndOfUnit);
    assert!(c.instantiation_cut);
    assert!(has_row(&r.value.unwrap(), &main, "after"));
}

/// `-Wfatal-errors`: the first error is fatal, by its own id.
#[test]
fn fatal_errors_flag_is_a_fatal_of_the_error() {
    let s = Scratch::new("cut-wfatal");
    let text = "int a = gone;\nint b = 0;\nint c = b;\n";
    let main = s.write("main.cpp", text.as_bytes());
    let r = run(&["-Wfatal-errors", &main], Some(0));
    let c = cut(&r);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::sema_undeclared_var_use));
    assert_eq!(at(c), (main.as_str(), offset_of(text, "gone")));
    assert!(!has_row(&r.value.unwrap(), &main, "b"));
}

/// An error that reaches the limit inside a macro expansion: the position
/// is the outermost expansion's site (the macro's name), not the
/// argument's spelling.
#[test]
fn cut_inside_a_macro_is_at_the_expansion() {
    let s = Scratch::new("cut-macro");
    let text = "#define USE(x) int x##_v = x;\nUSE(gone1)\nUSE(gone2)\nint after = 0;\n";
    let main = s.write("main.cpp", text.as_bytes());
    let r = run(&[&main], Some(1));
    let c = cut(&r);
    assert!(matches!(c.cause, CutCause::ErrorLimit { .. }), "{c:?}");
    assert_eq!(at(c), (main.as_str(), offset_of(text, "USE(gone2)")));
}

/// A fatal error before any token, without a source position (a
/// `-include` that is not found): `Unlocated`.
#[test]
fn locationless_fatal_is_unlocated() {
    let s = Scratch::new("cut-unlocated");
    let main = s.write("main.cpp", b"int a = 0;\nint b = a;\n");
    let r = run(&["-include", &s.path("nope.h"), &main], None);
    let c = cut(&r);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::pp_file_not_found));
    assert_eq!(c.at, CutPoint::Unlocated);
    assert!(!has_row(&r.value.unwrap(), &main, "a"));
}

/// No parse at all (an input that does not exist): `NotParsed`.
#[test]
fn no_parse_is_not_parsed() {
    let s = Scratch::new("cut-no-parse");
    let r = run(&[&s.path("absent.cpp")], None);
    assert!(r.value.is_none());
    assert_eq!(r.unit_end, UnitEnd::NotParsed);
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
    let r = run_with(&[&probe], None, Some(Arc::clone(&o)));
    assert_eq!(r.errors, 0);
    assert_eq!(r.overlay_failures.len(), 1);
    let c = cut(&r);
    assert_eq!((c.cause, &c.at), (CutCause::OverlayLoad, &CutPoint::Unlocated));
    let r = run_with(&[&include], None, Some(o));
    let c = cut(&r);
    assert_eq!((c.cause, &c.at), (CutCause::OverlayLoad, &CutPoint::Unlocated));
    // Twin: the same input without the overlay is complete.
    let r = run_with(&[&probe], None, None);
    assert_eq!(r.unit_end, UnitEnd::Complete);
}

/// The parser's stack guard (nesting deeper than the stack): the fatal
/// `sema_stack_exhausted`, at the nesting's outermost macro expansion; the
/// rest of the input is never parsed, and the preprocessing record says it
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
    let mut o = FrontEndOptions::default();
    o.written_refs = true;
    o.pp_record = true;
    let r = run_front_end("kiln++", &words, o, |fe| {
        let stopped = fe.pp.record().is_some_and(kiln_pp::PpRecord::stopped_early);
        (rows(fe), stopped)
    })
    .unwrap();
    let c = cut(&r);
    assert_eq!(c.cause, CutCause::Fatal(DiagId::sema_stack_exhausted));
    assert_eq!(at(c), (main.as_str(), offset_of(&text, "O50000 0")));
    let (rows, stopped) = r.value.unwrap();
    assert!(has_row(&rows, &main, "before"), "{rows:?}");
    assert!(!has_row(&rows, &main, "after"), "{rows:?}");
    assert!(stopped, "the record stopped early");
}
