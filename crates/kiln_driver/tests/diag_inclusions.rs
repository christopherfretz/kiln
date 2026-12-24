//! End-to-end tests for the `#include` chain of a diagnostic record and of
//! the JSON output (spec/diag.md §10.7, WP-6058): through which directives
//! the caret's file was entered, innermost first, and where that ends.
//!
//! Every case checks that the JSON says what the record says, and that
//! each entry is the `#` of an inclusion of the preprocessing record.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kiln_diag::{Level, SharedBuffer, escape_json};
use kiln_driver::front_end::{
    DiagRecord, FrontEndOptions, InclusionEnd, PhysicalLoc, run_front_end,
};
use kiln_driver::{Io, SharedWriter, run_as};
use kiln_source::{FileId, FileOrigin, Overlay};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str, files: &[(&str, &str)]) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kiln-wp6058-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            let p = dir.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        Self(dir)
    }

    /// Runs the compiler in this directory; the exit code and stderr.
    fn run(&self, args: &[&str]) -> (i32, String) {
        let err = SharedBuffer::new();
        let mut cl = vec!["-working-directory".to_owned(), self.0.to_str().unwrap().to_owned()];
        cl.extend(args.iter().map(|a| (*a).to_owned()));
        let code = run_as(
            "kiln++",
            &cl,
            Io {
                stdout: Box::new(std::io::sink()),
                stderr: SharedWriter::new(err.clone()),
                stdin: Box::new(std::io::empty()),
            },
        );
        (code, err.contents())
    }

    fn ok(&self, args: &[&str]) {
        let (code, err) = self.run(args);
        assert_eq!(code, 0, "{args:?}:\n{err}");
    }

    /// Replaces the text of `name` and keeps the file's time: a change that
    /// nothing but reading the file finds.
    fn edit_unseen(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        let time = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::fs::write(&path, text).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .and_then(|f| f.set_modified(time))
            .unwrap();
    }

    /// The diagnostics of `args`, checked against the JSON output and the
    /// preprocessing record.
    fn records(&self, args: &[&str]) -> Vec<DiagRecord> {
        let mut cl = vec!["-fsyntax-only".to_owned()];
        cl.extend(args.iter().map(|a| (*a).to_owned()));
        let mut o = FrontEndOptions::default();
        o.working_directory = Some(self.0.clone());
        o.own_thread = false;
        o.pp_record = true;
        let report = run_front_end("kiln++", &cl, o, |unit| {
            let of = |l| unit.sm.offset_of(l);
            let rec = unit.pp.record().unwrap();
            let hashes: HashSet<(FileId, u32)> =
                rec.incs().iter().filter_map(|i| of(i.hash)).collect();
            (hashes, rec.is_complete())
        })
        .unwrap();
        let Some((hashes, complete)) = report.value else {
            panic!("{args:?}: no unit: {:#?}", report.diagnostics);
        };
        for r in report.diagnostics.iter().flat_map(|d| std::iter::once(d).chain(&d.notes)) {
            for p in &r.inclusions {
                assert!(
                    !complete || hashes.contains(&(p.file, p.offset)),
                    "{args:?}: {p:?} is no `#include` in {hashes:?}"
                );
            }
            assert_eq!(r.location.is_none(), r.inclusion_end == InclusionEnd::NoLocation, "{r:#?}");
        }
        let mut json = vec!["-fsyntax-only", "-fdiagnostics-format=json"];
        json.extend(args);
        assert_json(&report.diagnostics, &self.run(&json).1);
        report.diagnostics
    }

    /// `path:line` of each directive of `r`, innermost first, then the end.
    fn chain(&self, r: &DiagRecord) -> String {
        let mut out = String::new();
        for p in &r.inclusions {
            let _ = write!(out, "{} < ", self.place(p));
        }
        match &r.inclusion_end {
            InclusionEnd::MainFile => out.push_str("main"),
            InclusionEnd::CommandLine { header } => {
                let _ = write!(out, "-include {header}");
            }
            InclusionEnd::Unknown => out.push_str("unknown"),
            InclusionEnd::NoLocation => out.push_str("none"),
            _ => unreachable!(),
        }
        out
    }

    fn place(&self, p: &PhysicalLoc) -> String {
        self.place_of(&p.path, p.offset)
    }

    fn place_of(&self, path: &str, offset: u32) -> String {
        let text = std::fs::read_to_string(self.0.join(path)).unwrap();
        let (before, at) = text.split_at(offset as usize);
        assert!(at.starts_with('#') || at.starts_with("%:"), "{path}@{offset}: {at:?}");
        let path = path.trim_start_matches("./");
        format!("{path}:{}", before.matches('\n').count() + 1)
    }

    /// The chains in the JSON output of `args`, a line each: those of the
    /// notes, then the diagnostic's. For a command line the front-end
    /// library entry does not take (`-include-pch`).
    fn json_chains(&self, args: &[&str]) -> Vec<Vec<String>> {
        let mut cl = vec!["-fsyntax-only", "-fdiagnostics-format=json"];
        cl.extend(args);
        let (_, err) = self.run(&cl);
        let chains = |line: &str| {
            line.split("\"inclusions\":[")
                .skip(1)
                .map(|o| {
                    let (list, end) = o.split_once("],\"inclusion_end\":\"").unwrap();
                    let mut out = String::new();
                    for e in list.split("{\"path\":\"").skip(1) {
                        let (path, offset) = e.split_once("\",\"offset\":").unwrap();
                        let offset = offset.trim_end_matches(['}', ',']).parse().unwrap();
                        let _ = write!(out, "{} < ", self.place_of(path, offset));
                    }
                    let (end, more) = end.split_once('"').unwrap();
                    out.push_str(end);
                    if let Some(h) = more.strip_prefix(",\"forced_include\":\"") {
                        let _ = write!(out, " {}", h.split_once('"').unwrap().0);
                    }
                    out
                })
                .collect()
        };
        err.lines().filter(|l| l.starts_with('{')).map(chains).collect()
    }

    /// The chain of the one error of `args`.
    fn error(&self, args: &[&str]) -> String {
        let v = self.errors(args);
        assert_eq!(v.len(), 1, "{args:?}: {v:?}");
        v.into_iter().next().unwrap()
    }

    fn errors(&self, args: &[&str]) -> Vec<String> {
        self.records(args)
            .iter()
            .filter(|d| d.level >= Level::Error)
            .map(|d| self.chain(d))
            .collect()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The JSON's keys of `r`, up to the end of its object.
fn json_keys(r: &DiagRecord) -> String {
    let list: Vec<String> = r
        .inclusions
        .iter()
        .map(|p| format!("{{\"path\":\"{}\",\"offset\":{}}}", escape_json(&p.path), p.offset))
        .collect();
    let end = match &r.inclusion_end {
        InclusionEnd::MainFile => "\"main_file\"".to_owned(),
        InclusionEnd::CommandLine { header } => {
            format!("\"command_line\",\"forced_include\":\"{}\"", escape_json(header))
        }
        InclusionEnd::Unknown => "\"unknown\"".to_owned(),
        InclusionEnd::NoLocation => "\"no_location\"".to_owned(),
        _ => unreachable!(),
    };
    format!("\"inclusions\":[{}],\"inclusion_end\":{end}}}", list.join(","))
}

/// Every object of `json` (a head's notes come before its own keys) says
/// what its record says.
fn assert_json(records: &[DiagRecord], json: &str) {
    let lines: Vec<&str> = json.lines().filter(|l| l.starts_with('{')).collect();
    assert_eq!(lines.len(), records.len(), "{json}");
    for (line, d) in lines.iter().zip(records) {
        let mut rest = *line;
        for r in d.notes.iter().chain([d]) {
            let at = rest.find("\"inclusions\":").unwrap_or_else(|| panic!("{line}"));
            rest = &rest[at..];
            let want = json_keys(r);
            assert!(rest.starts_with(&want), "want {want}\n got {rest}\n for {r:#?}");
            rest = &rest[want.len()..];
        }
        assert_eq!(rest, "", "{line}");
    }
}

const LEVELS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

/// Two programs that differ only in which of two `#include`s of one header
/// is in error: the record and the JSON name the directive.
#[test]
fn the_two_programs_differ() {
    let a = "namespace a {\n#include \"t.h\"\n}\n";
    let b = "namespace b {\n#include \"t.h\"\n}\n";
    let decl = "namespace a { struct T; }\n";
    let first = format!("{decl}{b}{a}");
    let second = format!("{decl}{a}{b}");
    let s = Scratch::new(
        "two",
        &[("t.h", "T *p();\n"), ("first.cpp", &first), ("second.cpp", &second)],
    );
    for level in LEVELS {
        for std in ["-std=c++17", "-std=c++23"] {
            assert_eq!(s.error(&[level, std, "first.cpp"]), "first.cpp:3 < main");
            assert_eq!(s.error(&[level, std, "second.cpp"]), "second.cpp:6 < main");
        }
    }
}

/// A file entered five times by one header, the error in the third entry:
/// both directives, innermost first, whatever the limits and `#line`s say.
#[test]
fn the_third_of_five_entries() {
    let mut five = String::from("#line 900 \"elsewhere.h\"\n");
    for i in 1..=5 {
        let init = if i == 3 { " = missing" } else { "" };
        let _ = write!(five, "#undef X\n#define X int v{i}{init};\n#include \"tab.def\"\n");
    }
    let s = Scratch::new(
        "five",
        &[
            ("tab.def", "#line 7 \"tab.y\"\n#pragma GCC system_header\nX\n"),
            ("five.h", &five),
            ("main.cpp", "#line 40 \"gen.y\"\n\n#include \"five.h\"\n"),
        ],
    );
    let limits = ["-fmacro-backtrace-limit=1", "-ftemplate-backtrace-limit=1", "-ferror-limit=1"];
    for level in LEVELS {
        assert_eq!(s.error(&[level, "main.cpp"]), "five.h:10 < main.cpp:3 < main");
        let mut args = vec![level];
        args.extend(limits);
        args.push("main.cpp");
        assert_eq!(s.error(&args), "five.h:10 < main.cpp:3 < main");
    }
}

/// A header reached through two parents, a header that includes itself
/// through two directives or the same one, line markers, a header named by
/// a macro, `#include_next` and `#import`: always the entry that holds the
/// caret.
#[test]
fn ways_to_enter_a_file() {
    let s = Scratch::new(
        "ways",
        &[
            ("leaf.h", "BAD;\n"),
            ("p1.h", "#define BAD int one\n#include \"leaf.h\"\n#undef BAD\n"),
            ("p2.h", "#define BAD int two = missing\n#include \"leaf.h\"\n#undef BAD\n"),
            ("parents.cpp", "#include \"p1.h\"\n#include \"p2.h\"\n"),
            (
                "self.h",
                "#if N == 0\n#undef N\n#define N 1\n#include \"self.h\"\n#elif N == 1\n#undef N\n\
                 #define N 2\n#include \"self.h\"\n#else\nint r = missing;\n#endif\n",
            ),
            ("self.cpp", "#define N 0\n#include \"self.h\"\n"),
            // The same directive twice.
            (
                "loop.h",
                "#ifndef A1\n#define A1\n#elif !defined A2\n#define A2\n#else\n\
                 #define LAST int l = missing;\nLAST\n#endif\n#ifndef LAST\n\
                 #include \"loop.h\"\n#endif\n",
            ),
            ("loop.cpp", "#include \"loop.h\"\n"),
            // Line markers claim an entry that is none.
            ("marked.cpp", "# 1 \"gen.c\"\n# 1 \"t.h\" 1\nint m = missing;\n# 2 \"gen.c\" 2\n"),
            ("named.cpp", "#define H \"p2.h\"\n#define G(x) x\n#include H\n"),
            ("called.cpp", "#define G(x) x\n#include G(\"p2.h\")\n"),
            ("spliced.cpp", "/* a\n */ # /* b */ include \\\n \"p2.h\"\n"),
            ("digraph.cpp", "%:include \"p2.h\"\n"),
            ("d1/n.h", "#include_next <n.h>\n"),
            ("d2/n.h", "int n = missing;"),
            ("next.cpp", "#include <n.h>\n"),
            ("import.cpp", "#import \"p2.h\"\n"),
            ("cond.cpp", "#if __has_include(\"p2.h\")\nint c = missing;\n#endif\n"),
        ],
    );
    for level in LEVELS {
        for (args, want) in [
            (&["parents.cpp"][..], "p2.h:2 < parents.cpp:2 < main"),
            (&["self.cpp"], "self.h:8 < self.h:4 < self.cpp:2 < main"),
            (&["loop.cpp"], "loop.h:10 < loop.h:10 < loop.cpp:1 < main"),
            (&["marked.cpp"], "main"),
            (&["named.cpp"], "p2.h:2 < named.cpp:3 < main"),
            (&["called.cpp"], "p2.h:2 < called.cpp:2 < main"),
            (&["spliced.cpp"], "p2.h:2 < spliced.cpp:2 < main"),
            (&["digraph.cpp"], "p2.h:2 < digraph.cpp:1 < main"),
            (&["-Id1", "-Id2", "next.cpp"], "d1/n.h:1 < next.cpp:1 < main"),
            (&["import.cpp"], "p2.h:2 < import.cpp:1 < main"),
            (&["cond.cpp"], "main"),
        ] {
            let mut a = vec![level];
            a.extend(args);
            assert_eq!(s.error(&a), want, "{a:?}");
        }
    }
}

/// The chain is that of the caret: of the invocation, not of the macro's
/// definition, also for a pasted token and an argument.
#[test]
fn a_caret_in_a_macro_expansion() {
    let s = Scratch::new(
        "macro",
        &[
            (
                "defs.h",
                "#define BODY int b = missing;\n#define PASTE(x) int c = mis##x;\n\
                 #define ARG(x) int d = x;\n",
            ),
            ("use.h", "\nBODY\nPASTE(sing)\nARG(missing)\n"),
            ("main.cpp", "#include \"defs.h\"\n\n#include \"use.h\"\n"),
            ("here.cpp", "#include \"defs.h\"\nBODY\n"),
            // A function-like macro's name ends the header, `(` follows in
            // the includer.
            ("open.h", "#define F(x) int e = x;\nF"),
            ("open.cpp", "#include \"open.h\"\n(missing)\n"),
        ],
    );
    for level in LEVELS {
        assert_eq!(s.errors(&[level, "main.cpp"]), ["main.cpp:3 < main"; 3]);
        assert_eq!(s.error(&[level, "here.cpp"]), "main");
        let records = s.records(&[level, "main.cpp"]);
        // "expanded from macro" notes are in the file of the definition.
        let note = &records[0].notes[0];
        assert!(note.message.contains("expanded from macro"), "{note:#?}");
        assert_eq!(s.chain(note), "main.cpp:1 < main");
        // `F` is no invocation (its header ends first): each caret is in the
        // file of its own token.
        for d in s.records(&[level, "open.cpp"]) {
            let in_main = d.physical.loc().unwrap().path.ends_with("open.cpp");
            let want = if in_main { "main" } else { "open.cpp:1 < main" };
            assert_eq!(s.chain(&d), want, "{d:#?}");
        }
    }
}

/// Each note has a chain of its own: the first of two entries of a file
/// for the previous declaration, another file for the point of
/// instantiation.
#[test]
fn a_note_has_its_own_chain() {
    let s = Scratch::new(
        "note",
        &[
            ("s.h", "struct S { int m; };\n"),
            ("in.h", "\n#include \"s.h\"\n"),
            ("twice.cpp", "#include \"s.h\"\n#include \"in.h\"\n"),
            ("t.h", "template<class T> struct A { typename T::x m; };\n"),
            ("poi.h", "A<int> a;\n"),
            ("inst.cpp", "#include \"t.h\"\n\n#include \"poi.h\"\n"),
        ],
    );
    for level in LEVELS {
        let r = s.records(&[level, "twice.cpp"]);
        assert_eq!(s.chain(&r[0]), "in.h:2 < twice.cpp:2 < main");
        let prev = r[0].notes.iter().find(|n| n.message.contains("previous")).unwrap();
        assert_eq!(s.chain(prev), "twice.cpp:1 < main");
        let r = s.records(&[level, "inst.cpp"]);
        assert_eq!(s.chain(&r[0]), "inst.cpp:1 < main");
        let poi = r[0].notes.iter().find(|n| n.message.contains("instantiation")).unwrap();
        assert_eq!(s.chain(poi), "inst.cpp:3 < main");
    }
}

/// The first byte and the end of an included file belong to it.
#[test]
fn the_edges_of_a_file() {
    let s = Scratch::new(
        "edges",
        &[
            ("first.h", "missing m;\n"),
            ("cut.h", "int f( {"),
            ("end.h", "struct E { int e; }"),
            ("unterminated.h", "#if 1\nint u;"),
            ("late.h", "static int late();"),
            ("empty.h", ""),
            ("first.cpp", "#include \"first.h\"\n"),
            ("end.cpp", "#include \"end.h\"\n"),
            ("unterminated.cpp", "#include \"empty.h\"\n#include \"unterminated.h\"\n"),
            (
                "late.cpp",
                "namespace a {\n#include \"late.h\"\n}\nnamespace b {\n#include \"late.h\"\n}\n\
                 int z = b::late();\n",
            ),
        ],
    );
    for level in LEVELS {
        assert_eq!(s.error(&[level, "first.cpp"]), "first.cpp:1 < main");
        assert_eq!(s.error(&[level, "unterminated.cpp"]), "unterminated.cpp:2 < main");
        // "expected ';' after struct" is after the last token, in the file.
        assert_eq!(s.error(&[level, "end.cpp"]), "end.cpp:1 < main");
        // Reported at the end of the unit, for the second entry.
        let r = s.records(&[level, "-Wundefined-internal", "late.cpp"]);
        let w = r.iter().find(|d| d.message.contains("has internal linkage")).unwrap();
        assert_eq!(s.chain(w), "late.cpp:5 < main");
    }
}

/// `-include` and `-imacros` are the end of a chain, with their name; the
/// chain up to them is whole. Two entries of a table in a forced header's
/// header differ.
#[test]
fn a_forced_include_is_a_known_end() {
    let s = Scratch::new(
        "forced",
        &[
            ("tab.def", "extern X x;\n"),
            (
                "in.h",
                "#define X int\n#include \"tab.def\"\n#undef X\n#define X missing\n\
                 #include \"tab.def\"\n",
            ),
            (
                "in2.h",
                "#define X missing\n#include \"tab.def\"\n#undef X\n#define X int\n\
                 #include \"tab.def\"\n",
            ),
            ("pre.h", "\n#include \"in.h\"\n"),
            ("pre2.h", "\n#include \"in2.h\"\n"),
            ("direct.h", "int q = missing;\n"),
            ("mac.h", "#error in macros\n"),
            ("ok.h", "int ok;\n"),
            ("empty.cpp", "\n"),
            ("bad.cpp", "int m = missing;\n"),
            ("again.cpp", "#include \"direct.h\"\n"),
        ],
    );
    for level in LEVELS {
        for (args, want) in [
            (&["-include", "pre.h", "empty.cpp"][..], "in.h:5 < pre.h:2 < -include pre.h"),
            (&["-include", "pre2.h", "empty.cpp"], "in2.h:2 < pre2.h:2 < -include pre2.h"),
            (&["-include", "ok.h", "-include", "direct.h", "empty.cpp"], "-include direct.h"),
            (&["-imacros", "mac.h", "empty.cpp"], "-include mac.h"),
            (&["-include", "ok.h", "bad.cpp"], "main"),
            (&["-include", "ok.h", "again.cpp"], "again.cpp:1 < main"),
        ] {
            let mut a = vec![level];
            a.extend(args);
            assert_eq!(s.error(&a), want, "{a:?}");
        }
    }
}

/// A file's name, its text in the run, and whether the overlay gives it.
type File<'a> = (&'a str, &'a str, bool);

/// Edited files given as an overlay: the chain is that of the text that was
/// loaded, never compared with the disk. The overlay is on the includer, on
/// the file with the error, on the main file, on all three, and on an
/// includer that is not on disk at all.
#[test]
fn an_overlay_is_the_text() {
    const H: &str = "#define X(C) using T##C = C*;\n#include \"table.def\"\n";
    const MAIN: &str = "int before;\n#include \"h.h\"\n";
    const TABLE: &str = "X(Node)\n";
    let edited_h = H.replace("#include", "int one;\nint two;\nint three;\n#include");
    let edited_main = MAIN.replace("#include", "// a line\n#include");
    let edited_table = format!("// first\n{TABLE}");
    let at = |text: &str| u32::try_from(text.find("#include").unwrap()).unwrap();
    let cases: [([File<'_>; 3], bool); 6] = [
        ([("h.h", &edited_h, true), ("table.def", TABLE, false), ("main.cpp", MAIN, false)], true),
        ([("h.h", H, false), ("table.def", &edited_table, true), ("main.cpp", MAIN, false)], true),
        ([("h.h", H, false), ("table.def", TABLE, false), ("main.cpp", &edited_main, true)], true),
        (
            [
                ("h.h", &edited_h, true),
                ("table.def", &edited_table, true),
                ("main.cpp", &edited_main, true),
            ],
            true,
        ),
        // `h.h` only in the overlay.
        ([("h.h", &edited_h, true), ("table.def", TABLE, false), ("main.cpp", MAIN, false)], false),
        // The overlay's bytes are the disk's.
        ([("h.h", H, true), ("table.def", TABLE, true), ("main.cpp", MAIN, true)], true),
    ];
    for level in LEVELS {
        for (files, on_disk) in &cases {
            let mut disk = vec![("table.def", TABLE), ("main.cpp", MAIN)];
            if *on_disk {
                disk.push(("h.h", H));
            }
            let s = Scratch::new("overlay", &disk);
            let mut overlay = Overlay::new();
            for (name, text, over) in files {
                if *over {
                    overlay.write(&s.0.join(name), text.as_bytes().into()).unwrap();
                }
            }
            let mut o = FrontEndOptions::default();
            o.working_directory = Some(s.0.clone());
            o.own_thread = false;
            o.overlay = Some(Arc::new(overlay));
            let cl = [level, "-fsyntax-only", "main.cpp"].map(str::to_owned);
            let report = run_front_end("kiln++", &cl, o, |unit| {
                unit.sm.file_ids().map(|f| unit.sm.file_origin(f)).collect::<Vec<_>>()
            })
            .unwrap();
            let overlaid = files.iter().filter(|f| f.2).count();
            let origins = report.value.unwrap();
            assert_eq!(origins.iter().filter(|o| **o == FileOrigin::Overlay).count(), overlaid);
            let errors: Vec<_> =
                report.diagnostics.iter().filter(|d| d.level >= Level::Error).collect();
            assert_eq!(errors.len(), 1, "{errors:#?}");
            let d = errors[0];
            let chain: Vec<(&str, u32)> =
                d.inclusions.iter().map(|p| (p.path.trim_start_matches("./"), p.offset)).collect();
            assert_eq!(chain, [("h.h", at(files[0].1)), ("main.cpp", at(files[2].1))], "{files:?}");
            assert_eq!(d.inclusion_end, InclusionEnd::MainFile, "{files:?}");
            assert!(d.physical.loc().unwrap().path.ends_with("table.def"));
        }
    }
}

/// Without a location there is no chain, and a mark of its own; a caret in
/// a buffer of the compiler is not one in the main file.
#[test]
fn no_location_and_no_file() {
    let s = Scratch::new("none", &[("ok.cpp", "int ok;\n"), ("d.cpp", "D\n")]);
    for level in LEVELS {
        let r = s.records(&[level, "-Wbogus-option", "ok.cpp"]);
        assert_eq!(s.chain(&r[0]), "none", "{r:#?}");
        // A redefined command-line macro: the caret is in the predefines.
        let r = s.records(&[level, "-DM=1", "-DM=2", "ok.cpp"]);
        assert_eq!(s.chain(&r[0]), "unknown", "{r:#?}");
        assert!(r[0].notes.iter().all(|n| s.chain(n) == "unknown"), "{r:#?}");
        // A macro of the command line used in the main file: the caret is
        // the use.
        assert_eq!(s.error(&[level, "-DD=int d = missing;", "d.cpp"]), "main");
    }
}

/// A declaration of a precompiled header has the chain up to that header,
/// then the command line: the same whether the snapshot is restored or the
/// header is read as text (by option, or because the snapshot is refused).
/// The consumer's own files are as without one.
#[test]
fn through_a_precompiled_header() {
    let s = Scratch::new(
        "pch",
        &[
            ("leaf.h", "NAME { int m; };\n"),
            (
                "pch.h",
                "#define NAME struct A\n#include \"leaf.h\"\n#undef NAME\n#define NAME struct B\n\
                 #include \"leaf.h\"\n#undef NAME\nstruct C { int m; };\n",
            ),
            // `-imacros` with a PCH: its snapshot is not used.
            ("no.h", "\n"),
            ("own.h", "struct D { int m; };\n"),
            ("late.h", "missing late;\n"),
            ("user.h", "\nstruct A { int n; };\n"),
            (
                "use.cpp",
                "#include \"user.h\"\nstruct B { int n; };\nstruct C { int n; };\n\
                 struct D { int n; };\n",
            ),
            ("top.h", "struct E { int m; };\n"),
            ("top.cpp", "struct A { int n; };\nstruct D { int n; };\nstruct E { int n; };\n"),
        ],
    );
    let pch = "command_line pch.h";
    // The note on the previous declaration, the note on the macro its name
    // is from (`A` and `B`), then the error.
    let want: [&[&str]; 5] = [
        // Entered after the PCH, before the main file.
        &["command_line late.h"],
        &["pch.h:2 < command_line pch.h", pch, "use.cpp:1 < main_file"],
        &["pch.h:5 < command_line pch.h", pch, "main_file"],
        &[pch, "main_file"],
        &["command_line own.h", "main_file"],
    ];
    let chained: [&[&str]; 3] = [
        &["pch.h:2 < command_line pch.h", pch, "main_file"],
        &["command_line own.h", "main_file"],
        &["command_line top.h", "main_file"],
    ];
    let restores = "snapshot matches; restoring it";
    for level in LEVELS {
        s.ok(&[level, "-include", "own.h", "-x", "c++-header", "pch.h", "-o", "p.pch"]);
        s.ok(&[level, "-include-pch", "p.pch", "-x", "c++-header", "top.h", "-o", "top.pch"]);
        for (road, restored) in [
            ("-fkiln-pch-snapshot", true),
            ("-fno-kiln-pch-snapshot", false),
            ("-imacrosno.h", false),
        ] {
            let a = [level, road, "-include-pch", "p.pch", "-include", "late.h", "use.cpp"];
            let mut v = vec!["-v", "-fsyntax-only"];
            v.extend(a);
            assert_eq!(s.run(&v).1.contains(restores), restored, "{a:?}");
            assert_eq!(s.json_chains(&a), want, "{a:?}");
            let a = [level, road, "-include-pch", "top.pch", "top.cpp"];
            assert_eq!(s.json_chains(&a), chained, "{a:?}");
        }
    }
}

/// The header of a PCH entered again, by an `#include` of the consumer and
/// as the consumer's main file: each location has the end of its own entry.
#[test]
fn the_header_of_a_pch_entered_again() {
    let s = Scratch::new(
        "again",
        &[("pch.h", "struct A { int m; };\n"), ("use.cpp", "\n#include \"pch.h\"\n")],
    );
    for level in LEVELS {
        s.ok(&[level, "-x", "c++-header", "pch.h", "-o", "p.pch"]);
        for road in ["-fkiln-pch-snapshot", "-fno-kiln-pch-snapshot"] {
            let a = [level, road, "-include-pch", "p.pch", "use.cpp"];
            let want = [["command_line pch.h", "use.cpp:2 < main_file"]];
            assert_eq!(s.json_chains(&a), want, "{a:?}");
            let a = [level, road, "-include-pch", "p.pch", "-x", "c++", "pch.h"];
            assert_eq!(s.json_chains(&a), [["command_line pch.h", "main_file"]], "{a:?}");
        }
    }
}

/// A `#` that the text does not show for certain cuts the chain of a
/// restored file: neither the command line nor the main file.
#[test]
fn an_uncertain_directive_cuts_the_chain() {
    let s = Scratch::new(
        "uncertain",
        &[
            ("a.h", "export struct A { int m; };\n"),
            ("b.h", "export struct B { int m; };\n"),
            ("in.h", "# /* c */ include \"a.h\"\n#include \\\n  \"b.h\"\n"),
            ("pch.h", "#define export\n#include \"in.h\"\n#undef export\n"),
            ("use.cpp", "struct A { int n; };\nstruct B { int n; };\n"),
            ("m.cppm", "export module m;\n#include \"in.h\"\n"),
            ("im.cpp", "import m;\nA a = 1;\nB b = 1;\n"),
            ("direct.cpp", "#define export\n#include \"in.h\"\nstruct B { int n; };\n"),
        ],
    );
    for level in LEVELS {
        s.ok(&[level, "-x", "c++-header", "pch.h", "-o", "p.pch"]);
        let a = [level, "-include-pch", "p.pch", "use.cpp"];
        assert_eq!(s.json_chains(&a), [["unknown", "main_file"], ["unknown", "main_file"]]);
        s.ok(&[level, "-std=c++20", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
        let a = [level, "-std=c++20", "-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "im.cpp"];
        for r in s.records(&a) {
            assert_eq!(s.chain(&r), "main");
            assert!(!r.notes.is_empty());
            for n in &r.notes {
                assert_eq!(s.chain(n), "unknown", "{n:#?}");
            }
        }
        // Read in the same run, the `#` is known.
        let r = s.records(&[level, "direct.cpp"]);
        assert_eq!(s.chain(&r[0].notes[0]), "in.h:2 < direct.cpp:2 < main");
    }
}

/// A declaration of an imported module or header unit: directives inside
/// the unit, then unknown.
#[test]
fn through_a_module() {
    let s = Scratch::new(
        "module",
        &[
            ("part.inc", "export void take(int x);\n"),
            ("m.cppm", "export module m;\n#include \"part.inc\"\nexport void own(int x);\n"),
            ("use.cpp", "import m;\nvoid f() {\n  take(\"\");\n  own(\"\");\n}\n"),
            ("sub.h", "void take(int x);\n"),
            ("hu.h", "#include \"sub.h\"\nvoid own(int x);\n"),
            ("usehu.cpp", "import \"hu.h\";\nvoid f() {\n  take(\"\");\n  own(\"\");\n}\n"),
        ],
    );
    let notes = |args: &[&str], what: &str| {
        let r = s.records(args);
        let heads: Vec<_> = r.iter().map(|d| s.chain(d)).collect();
        assert_eq!(heads, ["main", "main"], "{what}");
        let notes: Vec<_> = r
            .iter()
            .map(|d| d.notes.iter().find(|n| n.message.contains("candidate")).unwrap())
            .map(|n| s.chain(n))
            .collect();
        assert_eq!(notes, [format!("{what} < unknown"), "unknown".to_owned()], "{args:?}");
    };
    for level in LEVELS {
        for kind in ["-fkiln-bmi-kind=1", "-fkiln-bmi-kind=2"] {
            for image in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
                let own = [level, "-std=c++20", image];
                let mut a = own.to_vec();
                a.extend([kind, "--precompile", "m.cppm", "-o", "m.pcm"]);
                s.ok(&a);
                let mut a = own.to_vec();
                a.extend(["-fmodule-file=m=m.pcm", "use.cpp"]);
                notes(&a, "m.cppm:2");
                let mut a = own.to_vec();
                a.extend([kind, "-fmodule-header=user", "-xc++-header", "hu.h", "-o", "hu.pcm"]);
                s.ok(&a);
                let mut a = own.to_vec();
                a.extend(["-fmodule-file=hu.pcm", "usehu.cpp"]);
                notes(&a, "hu.h:1");
            }
        }
    }
}

/// An includer that a PCH or a module file recorded and that is gone or
/// changed cuts the chain there. Nothing else: the exit status, the
/// diagnostics and the text output are those of a run that does not ask.
#[test]
fn a_lost_includer_cuts_the_chain() {
    let unit = "export module m;\n#include \"part.inc\"\n";
    let files = [
        ("part.inc", "export void take(int x);\n"),
        ("m.cppm", unit),
        ("use.cpp", "import m;\nvoid f() { take(\"\"); }\n"),
        ("leaf.h", "struct A { int m; };\n"),
        ("mid.h", "#include \"leaf.h\"\n"),
        ("pch.h", "#include \"mid.h\"\n"),
        ("a.cpp", "struct A { int n; };\n"),
    ];
    for level in LEVELS {
        for kind in ["-fkiln-bmi-kind=1", "-fkiln-bmi-kind=2"] {
            for image in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
                let s = Scratch::new("lost", &files);
                let own = [level, "-std=c++20", image];
                let mut a = own.to_vec();
                a.extend([kind, "--precompile", "m.cppm", "-o", "m.pcm"]);
                s.ok(&a);
                let mut a = own.to_vec();
                a.extend(["-v", "-fmodule-file=m=m.pcm", "use.cpp"]);
                let note = || {
                    let got = s.json_chains(&a);
                    assert_eq!(got.len(), 1, "{got:?}");
                    got[0][0].clone()
                };
                assert_eq!(note(), "m.cppm:2 < unknown", "{a:?}");
                let path = s.0.join("m.cppm");
                std::fs::write(&path, unit.replace("export module", "export  module")).unwrap();
                assert_eq!(note(), "unknown", "{a:?}");
                std::fs::remove_file(&path).unwrap();
                assert_eq!(note(), "unknown", "{a:?}");
                assert_eq!(s.chain(&s.records(&a)[0].notes[0]), "unknown", "{a:?}");
            }
        }
        // A PCH.
        let s = Scratch::new("lostpch", &files);
        s.ok(&[level, "-x", "c++-header", "pch.h", "-o", "p.pch"]);
        let a = [level, "-fno-validate-pch", "-include-pch", "p.pch", "a.cpp"];
        assert_eq!(s.json_chains(&a), [["mid.h:1 < pch.h:1 < command_line pch.h", "main_file"]]);
        s.edit_unseen("mid.h", "#include \"leaf.H\"\n");
        assert_eq!(s.json_chains(&a), [["unknown", "main_file"]]);
    }
}

/// A file of a PCH that itself changed has no position any more, so its note
/// has no chain either, although its includer is as it was.
#[test]
fn a_changed_file_has_no_chain() {
    let files = [
        ("leaf.h", "struct A { int m; };\n"),
        ("pch.h", "#include \"leaf.h\"\n"),
        ("a.cpp", "struct A { int n; };\n"),
    ];
    for level in LEVELS {
        let s = Scratch::new("changed", &files);
        s.ok(&[level, "-x", "c++-header", "pch.h", "-o", "p.pch"]);
        let a = [level, "-fno-validate-pch", "-include-pch", "p.pch", "a.cpp"];
        assert_eq!(s.json_chains(&a), [["pch.h:1 < command_line pch.h", "main_file"]]);
        s.edit_unseen("leaf.h", "struct A { int M; };\n");
        // The second diagnostic says that the file was modified.
        let want: [&[&str]; 2] = [&["no_location", "main_file"], &["no_location"]];
        assert_eq!(s.json_chains(&a), want);
        let mut json = vec!["-fsyntax-only", "-fdiagnostics-format=json"];
        json.extend(a);
        let (_, err) = s.run(&json);
        let note = "\"severity\":\"note\",\"file\":null,\"line\":null,\"col\":null,";
        assert!(err.contains(note), "{err}");
    }
}
