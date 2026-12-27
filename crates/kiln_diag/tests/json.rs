//! The JSON renderer (`spec/diag.md` section 10).

mod common;

use common::{at, json, mac, source, sp, sub};
use kiln_diag::{
    Diag, DiagEngine, DiagId, DiagOptions, FixIt, InclusionEnd, MemorySink, diag_records,
    escape_json,
};
use kiln_source::hash::content_hash;
use kiln_source::{LazyFile, Span};

// spec: diag.md §10.2 (string escaping)
#[test]
fn escaping() {
    assert_eq!(escape_json("plain"), "plain");
    assert_eq!(escape_json("a\"b\\c"), "a\\\"b\\\\c");
    assert_eq!(escape_json("\n\r\t\u{8}\u{c}"), "\\n\\r\\t\\b\\f");
    assert_eq!(escape_json("\0\u{1}\u{1f}\u{7f}"), "\\u0000\\u0001\\u001f\\u007f");
    assert_eq!(escape_json("é\u{fffd}€ \u{80}"), "é\u{fffd}€ \u{80}");
    assert_eq!(escape_json("/<>'"), "/<>'");
    // Every char below U+0080 round-trips through the escape.
    for c in (0u8..0x80).map(char::from) {
        let e = escape_json(&c.to_string());
        let back = match e.as_str() {
            "\\\"" => '"',
            "\\\\" => '\\',
            "\\n" => '\n',
            "\\r" => '\r',
            "\\t" => '\t',
            "\\b" => '\u{8}',
            "\\f" => '\u{c}',
            s if s.starts_with("\\u") => {
                char::from_u32(u32::from_str_radix(&s[2..], 16).unwrap()).unwrap()
            }
            s => {
                assert_eq!(s.len(), 1, "{c:?} escaped as {s}");
                s.chars().next().unwrap()
            }
        };
        assert_eq!(back, c);
    }
}

// spec: diag.md §10.1 (object structure, nulls, notes, spans, fixits)
#[test]
fn structure() {
    let src = "#define A x\n#define A \"y\\\"\tz\"\n";
    let (sm, f) = source("dir/j.c", src);
    let s = &sm;
    s.set_main_file(f);
    let lines = json(s, &["-ferror-limit=0", "-Wbogus"], |e| {
        Diag::new(DiagId::pp_macro_redefined, sp(s, f, 2, 9, 1))
            .arg("A")
            .span(sp(s, f, 2, 11, 7), "new \"body\"")
            .range(sp(s, f, 2, 1, 7))
            .note(DiagId::note_previous_definition, sp(s, f, 1, 9, 1))
            // Removes the whole line, newline included: the end is 3:1.
            .fixit(FixIt::remove(sp(s, f, 2, 1, 18)))
            .fixit(FixIt::insert(at(s, f, 1, 12), "\n"))
            .emit(e);
        Diag::new(DiagId::pp_endif_without_if, Span::INVALID).emit(e);
    });
    assert_eq!(lines.len(), 3, "{lines:#?}");
    assert_eq!(
        lines[0],
        r#"{"id":"diag_unknown_warning_option","severity":"warning","file":null,"line":null,"col":null,"message":"unknown warning option '-Wbogus'","group":"unknown-warning-option","option":"-Wunknown-warning-option","notes":[],"spans":[],"fixits":[],"inclusions":[],"inclusion_end":"no_location"}"#
    );
    assert_eq!(
        lines[1],
        concat!(
            r#"{"id":"pp_macro_redefined","severity":"warning","file":"dir/j.c","line":2,"col":9,"#,
            r#""message":"'A' macro redefined","group":"macro-redefined","option":"-Wmacro-redefined","#,
            r#""notes":[{"id":"note_previous_definition","severity":"note","file":"dir/j.c","line":1,"col":9,"#,
            r#""message":"previous definition is here","group":null,"option":null,"spans":[],"fixits":[],"#,
            r#""inclusions":[],"inclusion_end":"main_file"}],"#,
            r#""spans":[{"file":"dir/j.c","line":2,"col":11,"end_line":2,"end_col":18,"label":"new \"body\""},"#,
            r#"{"file":"dir/j.c","line":2,"col":1,"end_line":2,"end_col":8,"label":""}],"#,
            r#""fixits":[{"file":"dir/j.c","line":2,"col":1,"end_line":3,"end_col":1,"text":""},"#,
            r#"{"file":"dir/j.c","line":1,"col":12,"end_line":1,"end_col":12,"text":"\n"}],"#,
            r#""inclusions":[],"inclusion_end":"main_file"}"#,
        )
    );
    assert_eq!(
        lines[2],
        r##"{"id":"pp_endif_without_if","severity":"error","file":null,"line":null,"col":null,"message":"#endif without #if","group":null,"option":null,"notes":[],"spans":[],"fixits":[],"inclusions":[],"inclusion_end":"no_location"}"##
    );
}

// spec: diag.md §10.1 (macro notes, fatal severity, -Werror option)
#[test]
fn macro_notes_and_levels() {
    let (sm, f) = source("m.c", "#define BAD bad\nint w = BAD;\n");
    let s = &sm;
    s.set_main_file(f);
    let lines = json(s, &["-Werror", "-Wfatal-errors"], |e| {
        let bad = mac(s, at(s, f, 1, 13), 3, sp(s, f, 2, 9, 3), sp(s, f, 2, 9, 3));
        // A fix-it inside a macro expansion is dropped, like clang's
        // parseable fix-its.
        Diag::new(DiagId::pp_warning_directive, sub(bad, 0, 3))
            .arg("tab\there")
            .fixit(FixIt::replace(sub(bad, 0, 3), "good"))
            .emit(e);
        Diag::new(DiagId::pp_warning_directive, sp(s, f, 2, 1, 3)).arg("suppressed").emit(e);
    });
    assert_eq!(lines.len(), 1, "{lines:#?}");
    assert_eq!(
        lines[0],
        concat!(
            r#"{"id":"pp_warning_directive","severity":"fatal","file":"m.c","line":2,"col":9,"#,
            r##""message":"tab\there","group":"#warnings","option":"-W#warnings","##,
            r#""notes":[{"id":"diag_expanded_from_macro","severity":"note","file":"m.c","line":1,"col":13,"#,
            r#""message":"expanded from macro 'BAD'","group":null,"option":null,"spans":[],"fixits":[],"#,
            r#""inclusions":[],"inclusion_end":"main_file"}],"#,
            r#""spans":[],"fixits":[],"inclusions":[],"inclusion_end":"main_file"}"#,
        )
    );
    let lines = json(s, &["-Werror"], |e| {
        Diag::new(DiagId::pp_warning_directive, sp(s, f, 2, 1, 3)).arg("x").emit(e);
    });
    assert!(lines[0].contains(r#""severity":"error""#), "{}", lines[0]);
    assert!(lines[0].contains(r#""option":"-Werror,-W#warnings""#), "{}", lines[0]);
}

// spec: diag.md §10.1 (every line is one object; output is valid JSON)
#[test]
fn lines_are_balanced() {
    let (sm, f) = source("q.c", "\"{[\\\n");
    let s = &sm;
    let lines = json(s, &[], |e| {
        Diag::new(DiagId::pp_warning_directive, sp(s, f, 1, 1, 4)).arg("\"{[\\\u{0}]}").emit(e);
    });
    assert_eq!(lines.len(), 1);
    // Outside strings, braces and brackets balance.
    let (mut depth, mut in_str, mut esc) = (0i32, false, false);
    for c in lines[0].chars() {
        match (in_str, esc, c) {
            (true, true, _) => esc = false,
            (true, false, '\\') => esc = true,
            (true, false, '"') | (false, _, '"') => in_str = !in_str,
            (false, _, '{' | '[') => depth += 1,
            (false, _, '}' | ']') => depth -= 1,
            _ => {}
        }
        assert!(c >= ' ', "raw control character in output");
    }
    assert_eq!((depth, in_str), (0, false));
}

// spec: diag.md §10.1, §10.7 (the chain of the head and of a note; the name
// of a forced include, as the option had it; a cut chain)
#[test]
fn inclusions() {
    let (sm, main) = source("m.c", "#include \"a\\b.h\"\n#include \"a\\b.h\"\n");
    let s = &sm;
    s.set_main_file(main);
    let h = s.add_virtual("a\\b.h", "int x;\n".into()).unwrap();
    let pre = s.add_virtual("<built-in>", "#include \"c.h\"\n?\n".into()).unwrap();
    s.add_command_line_buffer(pre);
    let entry = |from| s.add_inclusion(h, from).unwrap().with_offset(4);
    let second = entry(at(s, main, 2, 10));
    let first = entry(at(s, main, 1, 10));
    let forced = entry(at(s, pre, 1, 10));
    let odd = entry(at(s, pre, 2, 1));
    let x = |lo: kiln_source::Loc| Span::new(lo, lo.with_offset(1));
    let lines = json(s, &[], |e| {
        Diag::new(DiagId::pp_macro_redefined, x(second))
            .arg("A")
            .note(DiagId::note_previous_definition, x(first))
            .emit(e);
        for lo in [forced, odd] {
            Diag::new(DiagId::pp_endif_without_if, x(lo)).emit(e);
        }
    });
    let ends: Vec<&str> = lines.iter().flat_map(|l| l.split("\"inclusions\":").skip(1)).collect();
    assert_eq!(
        ends,
        [
            r#"[{"path":"m.c","offset":0}],"inclusion_end":"main_file"}],"spans":[],"fixits":[],"#,
            r#"[{"path":"m.c","offset":17}],"inclusion_end":"main_file"}"#,
            r#"[],"inclusion_end":"command_line","forced_include":"c.h"}"#,
            r#"[],"inclusion_end":"unknown"}"#,
        ]
    );
}

// spec: diag.md §10.1, §10.7 (a file that changed since it was recorded has
// no position, so no chain either, although its `#include` is known)
#[test]
fn a_changed_file_has_no_chain() {
    let dir = std::env::temp_dir().join(format!("kiln-diag-changed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("h.h");
    let (old, new) = ("struct A { int m; };\n", "struct A { int M; };\n");
    std::fs::write(&path, new).unwrap();
    let (sm, main) = source("m.c", "#include \"h.h\"\nstruct A;\n");
    let s = &sm;
    s.set_main_file(main);
    let hash = content_hash(old.as_bytes());
    let LazyFile::Added(h) = s.add_lazy_file("h.h", &path, old.len() as u32, hash, None) else {
        panic!("the lazy buffer was not added")
    };
    let lo = s.add_inclusion(h, at(s, main, 1, 10)).unwrap().with_offset(7);
    let emit = |e: &DiagEngine<'_>| {
        Diag::new(DiagId::pp_macro_redefined, sp(s, main, 2, 8, 1))
            .arg("A")
            .note(DiagId::note_previous_definition, Span::new(lo, lo.with_offset(1)))
            .emit(e);
    };
    let lines = json(s, &[], emit);
    assert_eq!(lines.len(), 1, "{lines:#?}");
    let note = concat!(
        r#""notes":[{"id":"note_previous_definition","severity":"note","file":null,"line":null,"#,
        r#""col":null,"message":"previous definition is here","group":null,"option":null,"#,
        r#""spans":[],"fixits":[],"inclusions":[],"inclusion_end":"no_location"}]"#,
    );
    assert!(lines[0].contains(note), "{}", lines[0]);
    assert!(lines[0].ends_with(r#""inclusions":[],"inclusion_end":"main_file"}"#), "{}", lines[0]);

    let opts = DiagOptions::default();
    let sink = MemorySink::new();
    let engine = DiagEngine::new(s, &opts, sink.clone());
    emit(&engine);
    let records = diag_records(s, &opts, &sink.take());
    let note = &records[0].notes[0];
    assert_eq!(note.location, None);
    assert_eq!(note.inclusions, []);
    assert_eq!(note.inclusion_end, InclusionEnd::NoLocation);
    let _ = std::fs::remove_dir_all(&dir);
}
