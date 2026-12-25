//! Behavioral tests for `kiln_source` (spec/source.md, "Tests").
//!
//! Standard references: [lex.phases]/1 (physical source file characters,
//! line structure, phase-1 decoding), [cpp.replace]/[cpp.rescan]
//! (macro expansion locations), [cpp.line] (presumed locations),
//! [cpp.predefined] (`__LINE__`/`__FILE__` read presumed locations).

use std::fs;
use std::path::PathBuf;

use kiln_source::{
    ExpansionKind, FileId, FileKind, InclusionRoot, LineCol, LoadError, Loc, SourceManager, Span,
};

/// A scratch directory under cargo's per-target temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("kiln_source-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Reference model of line/column: terminators `\n`, `\r\n`, lone `\r`.
fn naive_line_col(text: &str, off: usize) -> (u32, u32) {
    let b = text.as_bytes();
    let (mut line, mut line_start, mut i) = (1, 0, 0);
    while i < off {
        let term_end = match b[i] {
            b'\r' if b.get(i + 1) == Some(&b'\n') => Some(i + 2),
            b'\n' | b'\r' => Some(i + 1),
            _ => None,
        };
        match term_end {
            // The `\n` of a `\r\n` pair is still on the line it ends.
            Some(end) if end <= off => {
                line += 1;
                line_start = end;
                i = end;
            }
            _ => i += 1,
        }
    }
    (line, (off - line_start + 1) as u32)
}

const LINE_ENDING_CASES: &[(&str, &str)] = &[
    ("lf", "int a;\nint b;\n\nint c;\n"),
    ("crlf", "int a;\r\nint b;\r\n\r\nint c;\r\n"),
    ("mixed", "a\nb\r\nc\rd\n\re\r\r\nf"),
    ("no_trailing_newline", "int a;\nint b;"),
    ("empty", ""),
    ("only_newline", "\n"),
    ("lone_cr_at_eof", "x\r"),
];

// [lex.phases]/1: line structure of physical source files; round trip
// offset -> (line, col) -> offset for every byte and the end-of-file loc.
#[test]
fn lex_phases_line_col_round_trip() {
    let sm = SourceManager::new();
    for &(name, text) in LINE_ENDING_CASES {
        let f = sm.add_virtual(name, text.to_owned()).unwrap();
        for off in 0..=text.len() {
            let loc = sm.loc(f, off as u32);
            let LineCol { file, line, col } = sm.line_col(loc).unwrap();
            assert_eq!(file, f);
            assert_eq!((line, col), naive_line_col(text, off), "{name} offset {off}");
            // Back from (line, col) to the offset via line_text positions.
            let line_start = (1..line).fold(0usize, |acc, l| {
                let lt = sm.line_text(f, l).unwrap();
                let rest = &text[acc + lt.len()..];
                let term = if rest.starts_with("\r\n") { 2 } else { 1 };
                acc + lt.len() + term
            });
            assert_eq!(line_start + col as usize - 1, off, "{name} offset {off}");
        }
    }
}

// [lex.phases]/1: concatenating every line with its terminator rebuilds the
// file; terminators are stripped from line_text.
#[test]
fn lex_phases_line_text_strips_terminators() {
    let sm = SourceManager::new();
    let f = sm.add_virtual("mixed", "a\nb\r\nc\rd".to_owned()).unwrap();
    assert_eq!(sm.line_count(f), 4);
    assert_eq!(sm.line_text(f, 0), None);
    assert_eq!(sm.line_text(f, 1), Some("a"));
    assert_eq!(sm.line_text(f, 2), Some("b"));
    assert_eq!(sm.line_text(f, 3), Some("c"));
    assert_eq!(sm.line_text(f, 4), Some("d"));
    assert_eq!(sm.line_text(f, 5), None);

    let t = sm.add_virtual("trailing", "x\r\n".to_owned()).unwrap();
    assert_eq!(sm.line_count(t), 2);
    assert_eq!(sm.line_text(t, 1), Some("x"));
    assert_eq!(sm.line_text(t, 2), Some(""));
    // EOF location after a trailing newline is column 1 of the empty line.
    let eof = sm.file_span(t).hi;
    assert_eq!(sm.line_col(eof), Some(LineCol { file: t, line: 2, col: 1 }));

    let e = sm.add_virtual("empty", String::new()).unwrap();
    assert_eq!(sm.line_count(e), 1);
    assert_eq!(sm.line_text(e, 1), Some(""));
    assert_eq!(sm.line_col(sm.loc(e, 0)), Some(LineCol { file: e, line: 1, col: 1 }));
}

// [lex.phases]/1: columns are byte columns, also after non-ASCII text.
#[test]
fn lex_phases_columns_are_bytes() {
    let sm = SourceManager::new();
    let f = sm.add_virtual("u", "é = 1;".to_owned()).unwrap();
    assert_eq!(sm.line_col(sm.loc(f, 3)).unwrap().col, 4);
}

// [lex.phases]/1: invalid UTF-8 is replaced by U+FFFD per maximal invalid
// subsequence and reported with positions in the decoded text.
#[test]
fn lex_phases_invalid_utf8_replacement_positions() {
    let dir = TempDir::new("utf8");
    let path = dir.0.join("bad.cpp");
    fs::write(&path, b"ok\xFFx\n\xE2\x82y\xC0\xAFz").unwrap();
    let sm = SourceManager::new();
    let f = sm.load_file(&path).unwrap();
    assert_eq!(sm.text(f), "ok\u{FFFD}x\n\u{FFFD}y\u{FFFD}\u{FFFD}z");
    let reps = &sm.load_report(f).replacements;
    let got: Vec<(u32, &[u8])> = reps.iter().map(|r| (r.offset, &*r.bytes)).collect();
    assert_eq!(
        got,
        vec![(2, &b"\xFF"[..]), (7, &b"\xE2\x82"[..]), (11, &b"\xC0"[..]), (14, &b"\xAF"[..])]
    );
    for r in reps {
        assert_eq!(&sm.text(f)[r.offset as usize..r.offset as usize + 3], "\u{FFFD}");
    }
    // Positions after a replacement are byte columns in the decoded text.
    let y = sm.text(f).find('y').unwrap() as u32;
    assert_eq!(sm.line_col(sm.loc(f, y)), Some(LineCol { file: f, line: 2, col: 4 }));
    assert!(!sm.load_report(f).is_clean());

    let good = dir.0.join("good.cpp");
    fs::write(&good, "int x;\n").unwrap();
    let g = sm.load_file(&good).unwrap();
    assert!(sm.load_report(g).is_clean());
}

// [lex.phases]/1 (phase 1 maps the file's bytes): the bytes a buffer was
// decoded from are given back exactly, for invalid UTF-8 (rebuilt from
// the replacements), a byte-order mark and valid UTF-8 (borrowed);
// `file_ids` enumerates every buffer in id order with its origin
// (spec/source.md "`SourceManager` API").
#[test]
fn lex_phases_original_bytes_and_file_enumeration() {
    use kiln_source::FileOrigin;
    use std::borrow::Cow;
    let dir = TempDir::new("original");
    let cases: [(&str, &[u8]); 4] = [
        ("bad.cpp", b"ok\xFFx\n\xE2\x82y\xC0\xAFz"),
        ("bad-end.h", b"int a; \xF0\x9F"),
        ("bom.h", b"\xEF\xBB\xBFint b;\n"),
        ("good.h", "int \u{e9};\n".as_bytes()),
    ];
    let sm = SourceManager::new();
    let mut ids = Vec::new();
    for (name, bytes) in cases {
        let path = dir.0.join(name);
        fs::write(&path, bytes).unwrap();
        let f = sm.load_file(&path).unwrap();
        assert_eq!(sm.file_origin(f), FileOrigin::Disk);
        let got = sm.original_bytes(f).unwrap();
        assert_eq!(&*got, bytes, "{name}");
        // Valid UTF-8 (the byte-order mark included) is the text itself.
        assert_eq!(matches!(got, Cow::Borrowed(_)), std::str::from_utf8(bytes).is_ok(), "{name}");
        ids.push(f);
    }
    let v = sm.add_virtual("<built-in>", "#define X 1\n".to_owned()).unwrap();
    assert_eq!(sm.file_origin(v), FileOrigin::Virtual);
    assert_eq!(sm.original_bytes(v).as_deref(), Some(&b"#define X 1\n"[..]));
    ids.push(v);
    // Loading a file again gives its first buffer: no new id.
    sm.load_file(&dir.0.join("good.h")).unwrap();
    assert_eq!(sm.file_ids().collect::<Vec<_>>(), ids);
    assert_eq!(sm.file_ids().count(), sm.file_count());
}

// [cpp.include]: file identity is by canonical path; the name is the path
// as first given.
#[test]
fn cpp_include_file_identity_by_device_and_inode() {
    let dir = TempDir::new("identity");
    let a = dir.0.join("a.h");
    let b = dir.0.join("b.h");
    fs::write(&a, "A\n").unwrap();
    fs::write(&b, "B\n").unwrap();
    fs::create_dir(dir.0.join("sub")).unwrap();

    let sm = SourceManager::new();
    let fa = sm.load_file(&a).unwrap();
    assert_eq!(sm.load_file(&a).unwrap(), fa);
    assert_eq!(sm.load_file(&dir.0.join("sub/../a.h")).unwrap(), fa);
    assert_eq!(sm.load_file(&dir.0.join("./a.h")).unwrap(), fa);
    #[cfg(unix)]
    {
        let link = dir.0.join("link.h");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        assert_eq!(sm.load_file(&link).unwrap(), fa);
        // The device and inode match even though the canonical paths differ.
        let hard = dir.0.join("hard.h");
        fs::hard_link(&a, &hard).unwrap();
        assert_eq!(sm.load_regular_file(&hard).unwrap(), fa);
    }
    let fb = sm.load_file(&b).unwrap();
    assert_ne!(fa, fb);
    assert_eq!(sm.file_name(fa), a.to_string_lossy());
    assert_eq!(sm.text(fb), "B\n");
    assert_eq!(sm.file_count(), 2);

    match sm.load_file(&dir.0.join("missing.h")) {
        Err(LoadError::Io(e)) => assert_eq!(e.kind(), std::io::ErrorKind::NotFound),
        other => panic!("expected NotFound, got {other:?}"),
    }
    assert!(matches!(sm.load_file(&dir.0.join("sub")), Err(LoadError::Io(_))));
    assert!(matches!(sm.load_regular_file(&dir.0.join("sub")), Err(LoadError::Io(_))));
}

// [cpp.predefined]: virtual buffers (<built-in>, <command line>) are never
// deduplicated and carry their given name.
#[test]
fn virtual_buffers() {
    let sm = SourceManager::new();
    let a = sm.add_virtual("<built-in>", "#define X 1\n".to_owned()).unwrap();
    let b = sm.add_virtual("<built-in>", "#define X 1\n".to_owned()).unwrap();
    assert_ne!(a, b);
    assert_eq!(sm.file_name(a), "<built-in>");
    assert_eq!(sm.text(b), "#define X 1\n");
    assert!(sm.load_report(a).is_clean());
    assert_eq!(a.index(), 0);
    assert_eq!(b.index(), 1);
}

// Loc space partitioning: each buffer owns [start, start + len], so the
// end-of-file location of one buffer is distinct from the next buffer's
// start; offset_of inverts loc for every buffer.
#[test]
fn loc_partitioning_and_offset_of() {
    let sm = SourceManager::new();
    let mut files = Vec::new();
    for i in 0..300u32 {
        let text = "x".repeat((i as usize * 7) % 23);
        files.push(sm.add_virtual(&format!("f{i}"), text).unwrap());
    }
    let mut prev_eof: Option<Loc> = None;
    for &f in &files {
        let span = sm.file_span(f);
        assert!(span.lo.is_file() && !span.lo.is_macro());
        if let Some(p) = prev_eof {
            assert!(p < span.lo, "ranges must not overlap");
        }
        let len = sm.text(f).len() as u32;
        for off in 0..=len {
            assert_eq!(sm.offset_of(sm.loc(f, off)), Some((f, off)));
        }
        assert_eq!(span.hi, sm.loc(f, len));
        prev_eof = Some(span.hi);
    }
    assert!(!Loc::INVALID.is_valid());
    assert_eq!(sm.offset_of(Loc::INVALID), None);
    assert_eq!(sm.line_col(Loc::INVALID), None);
    assert_eq!(sm.presumed_line_col(Loc::INVALID), None);
    // A file location past every buffer is unknown.
    let past = prev_eof.unwrap().with_offset(1);
    assert_eq!(sm.offset_of(past), None);
    assert_eq!(sm.line_col(past), None);
}

#[test]
#[should_panic(expected = "past end")]
fn loc_past_end_panics() {
    let sm = SourceManager::new();
    let f = sm.add_virtual("f", "ab".to_owned()).unwrap();
    let _ = sm.loc(f, 3);
}

// The layout obligation from spec/source.md: Loc 4 bytes, Span 8 bytes.
#[test]
fn loc_and_span_sizes() {
    assert_eq!(size_of::<Loc>(), 4);
    assert_eq!(size_of::<Span>(), 8);
    assert_eq!(size_of::<FileId>(), 4);
}

// Text borrowed from the manager stays valid while the preprocessor keeps
// appending buffers and expansion entries through the shared reference.
#[test]
fn text_borrow_survives_appends() {
    let sm = SourceManager::new();
    let f = sm.add_virtual("main", "int main();\n".to_owned()).unwrap();
    let text = sm.text(f);
    let start = sm.loc(f, 0);
    for i in 0..5000 {
        sm.add_virtual("<scratch space>", format!("tok{i}")).unwrap();
        sm.add_expansion(
            start,
            3,
            Span::new(start, start.with_offset(3)),
            ExpansionKind::Macro { name: Span::new(start, start.with_offset(3)) },
        )
        .unwrap();
    }
    assert_eq!(text, "int main();\n");
    assert_eq!(sm.text(f), text);
}

/// Byte offset of the `n`th occurrence (0-based) of `needle` in `hay`.
fn nth(hay: &str, needle: &str, n: usize) -> u32 {
    hay.match_indices(needle).nth(n).unwrap().0 as u32
}

/// Simulates the preprocessor on
/// ```text
/// #define A(x) x+1
/// #define B A(2)
/// B
/// ```
/// and returns the manager, the file and the result tokens' locations
/// `[2, +, 1]` plus the entry bases `[e_b, e_a, arg]`.
fn nested_expansion() -> (SourceManager, FileId, [Loc; 3], [Loc; 3]) {
    let src = "#define A(x) x+1\n#define B A(2)\nB\n";
    let sm = SourceManager::new();
    let f = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let at = |off: u32| sm.loc(f, off);

    // `B` at line 3 expands to the body of B, "A(2)" on line 2.
    let b_use = nth(src, "B", 1);
    let b_tok = Span::new(at(b_use), at(b_use + 1));
    let b_body = nth(src, "A(2)", 0);
    let e_b = sm.add_expansion(at(b_body), 4, b_tok, ExpansionKind::Macro { name: b_tok }).unwrap();
    // Tokens of B's expansion: A=e_b+0 (=e_b+1 = "(", e_b+2 = "2", e_b+3 = ")").

    // `A(2)` (all macro locations) expands to A's body "x+1" on line 1.
    let a_body = nth(src, "x+1", 0);
    let a_invocation = Span::new(e_b, e_b.with_offset(4));
    let a_name = Span::new(e_b, e_b.with_offset(1));
    let e_a = sm
        .add_expansion(at(a_body), 3, a_invocation, ExpansionKind::Macro { name: a_name })
        .unwrap();

    // The argument `2` (spelled at e_b+2) replaces parameter `x` (e_a+0).
    let arg = sm
        .add_expansion(
            e_b.with_offset(2),
            1,
            Span::new(e_a, e_a.with_offset(1)),
            ExpansionKind::MacroArg,
        )
        .unwrap();

    (sm, f, [arg, e_a.with_offset(1), e_a.with_offset(2)], [e_b, e_a, arg])
}

// [cpp.rescan]: nested expansion; spelling locations go to where each
// character was written, expansion locations go to the outermost
// invocation in the file.
#[test]
fn token_order_across_expansions_and_inclusions() {
    let (sm, f, [two, plus, one], [e_b, ..]) = nested_expansion();
    let b_loc = sm.loc(f, nth(sm.text(f), "B", 1));
    // `2+1` from `B`: the argument's location is above that of the `+`.
    assert!(two > plus);
    let after = b_loc.with_offset(1);
    let tokens = [sm.loc(f, 0), b_loc, e_b, two, plus, one, after];
    for (i, &a) in tokens.iter().enumerate() {
        for (j, &b) in tokens.iter().enumerate() {
            assert_eq!(sm.token_order(a, b), i.cmp(&j), "{i} {j}");
            assert_eq!(sm.token_place(a).cmp(&sm.token_place(b)), i.cmp(&j), "{i} {j}");
        }
        assert_eq!(sm.token_in(a, two, one), (3..=5).contains(&i));
        assert!(!sm.token_in(a, Loc::INVALID, after) && !sm.token_in(Loc::INVALID, a, after));
    }

    // One file included twice stands at each `#include`.
    let g = sm.add_virtual("m.inc", "x".to_owned()).unwrap();
    let first = sm.add_inclusion(g, sm.loc(f, 0)).unwrap();
    let second = sm.add_inclusion(g, b_loc).unwrap();
    let tokens = [sm.loc(f, 0), first, sm.loc(f, 1), second, after];
    assert!(tokens.windows(2).all(|w| sm.token_order(w[0], w[1]).is_lt()));
}

#[test]
fn cpp_rescan_nested_expansion_spelling_and_expansion() {
    let (sm, f, [two, plus, one], [e_b, e_a, arg]) = nested_expansion();
    let src = sm.text(f);
    let lc = |l: Loc| sm.line_col(l).map(|c| (c.line, c.col));

    for l in [two, plus, one, e_b, e_a, arg] {
        assert!(l.is_macro() && sm.is_macro_loc(l));
        assert_eq!(sm.offset_of(l), None);
    }

    // Spelling: `2` is written in B's body on line 2; `+`/`1` in A's body.
    assert_eq!(sm.spelling_loc(two), sm.loc(f, nth(src, "2", 0)));
    assert_eq!(lc(sm.spelling_loc(two)), Some((2, 13)));
    assert_eq!(sm.immediate_spelling_loc(two), e_b.with_offset(2));
    assert!(sm.immediate_spelling_loc(two).is_macro());
    assert_eq!(sm.spelling_loc(plus), sm.loc(f, nth(src, "+", 0)));
    assert_eq!(lc(sm.spelling_loc(one)), Some((1, 16)));

    // Expansion: everything comes from the `B` on line 3.
    let b_loc = sm.loc(f, nth(src, "B", 1));
    for l in [two, plus, one] {
        assert_eq!(sm.expansion_loc(l), b_loc);
        assert_eq!(lc(l), Some((3, 1)));
        assert_eq!(sm.expansion_span(l), Span::new(b_loc, b_loc.with_offset(1)));
    }

    // Token text through spelling.
    assert_eq!(sm.span_text(Span::new(two, two.with_offset(1))), Some("2"));
    assert_eq!(sm.span_text(Span::new(plus, one)), Some("+"));
    assert_eq!(sm.span_text(Span::new(e_b, e_b.with_offset(4))), Some("A(2)"));
    // Ends spelled out of order (`2` on line 2, `1` on line 1).
    assert_eq!(sm.span_text(Span::new(two, one)), None);

    // Entry metadata.
    let info = sm.expansion_info(two).unwrap();
    assert_eq!((info.base, info.len, info.kind), (arg, 1, ExpansionKind::MacroArg));
    assert_eq!(info.spelling, e_b.with_offset(2));
    assert_eq!(sm.expansion_info(b_loc), None);
}

// [cpp.rescan] + clang's "expanded from macro" notes: walking callers from
// a result token names each macro from innermost to outermost.
#[test]
fn cpp_rescan_expanded_from_notes_walk() {
    let (sm, f, [two, plus, _], _) = nested_expansion();
    let notes = |mut l: Loc| {
        let mut names = Vec::new();
        while let Some(info) = sm.expansion_info(l) {
            if let ExpansionKind::Macro { name } = info.kind {
                names.push(sm.span_text(name).unwrap().to_owned());
            }
            l = sm.immediate_macro_caller_loc(l);
        }
        (names, l)
    };
    let b_loc = sm.loc(f, nth(sm.text(f), "B", 1));
    // `+` comes from A's body, invoked inside B's body, invoked in the file.
    assert_eq!(notes(plus), (vec!["A".to_owned(), "B".to_owned()], b_loc));
    // `2` is an argument: its caller is where the argument was written
    // (B's body), whose caller is the `B` in the file.
    assert_eq!(sm.immediate_macro_caller_loc(two), sm.immediate_spelling_loc(two));
    assert_eq!(notes(two), (vec!["B".to_owned()], b_loc));
}

// [cpp.rescan]/1: a macro whose replacement list is another macro's name;
// the inner macro's name token is itself a macro location.
#[test]
fn cpp_rescan_macro_name_from_expansion() {
    let src = "#define F G\n#define G 42\nF\n";
    let sm = SourceManager::new();
    let f = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let at = |o: u32| sm.loc(f, o);
    let f_use = nth(src, "F", 1);
    let f_tok = Span::new(at(f_use), at(f_use + 1));
    let e_f = sm
        .add_expansion(at(nth(src, "G", 0)), 1, f_tok, ExpansionKind::Macro { name: f_tok })
        .unwrap();
    let g_tok = Span::new(e_f, e_f.with_offset(1));
    let e_g = sm
        .add_expansion(at(nth(src, "42", 0)), 2, g_tok, ExpansionKind::Macro { name: g_tok })
        .unwrap();
    assert_eq!(sm.span_text(Span::new(e_g, e_g.with_offset(2))), Some("42"));
    assert_eq!(sm.line_col(sm.spelling_loc(e_g)).map(|c| c.line), Some(2));
    assert_eq!(sm.expansion_loc(e_g), at(f_use));
    assert_eq!(sm.expansion_span(e_g.with_offset(1)), f_tok);
    let ExpansionKind::Macro { name } = sm.expansion_info(e_g).unwrap().kind else { panic!() };
    assert_eq!(sm.span_text(name), Some("G"));
}

// [cpp.replace]/10: a function-like invocation may span lines; the
// expansion span covers the whole invocation.
#[test]
fn cpp_replace_multiline_invocation_span() {
    let src = "#define M(a,b) a\nM(1,\n  2)\n";
    let sm = SourceManager::new();
    let f = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let start = nth(src, "M(1", 0);
    let end = nth(src, ")", 1) + 1;
    let inv = Span::new(sm.loc(f, start), sm.loc(f, end));
    let name = Span::new(inv.lo, inv.lo.with_offset(1));
    let body = nth(src, "a\n", 0);
    let e = sm.add_expansion(sm.loc(f, body), 1, inv, ExpansionKind::Macro { name }).unwrap();
    assert_eq!(sm.expansion_span(e), inv);
    let hi = sm.line_col(sm.expansion_span(e).hi).unwrap();
    assert_eq!((hi.line, hi.col), (3, 5));
}

// [support.srcloc.cons] (clang `getExpansionRange(Loc).getEnd()`): the last
// token of the outermost invocation, as the start of that token.
#[test]
fn cpp_rescan_last_token_of_the_outermost_invocation() {
    // The entry for `M(...)` in `src`, its name ending at `name_end`, its
    // `)` the last one of the text; the offset the query gives.
    let last = |src: &str, trigraphs: bool| {
        let sm = SourceManager::new();
        let f = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
        let (at, end) = (nth(src, "M", 0), src.rfind(')').unwrap() as u32 + 1);
        let name = Span::new(sm.loc(f, at), sm.loc(f, at + 1));
        let inv = Span::new(name.lo, sm.loc(f, end));
        let e = sm.add_expansion(sm.loc(f, at + 2), 1, inv, ExpansionKind::Macro { name }).unwrap();
        // An argument's token is inside the same invocation.
        let arg = Span::new(e, e.with_offset(1));
        let a = sm.add_expansion(sm.loc(f, at + 2), 1, arg, ExpansionKind::MacroArg).unwrap();
        let got = sm.expansion_last_token_loc(e, trigraphs);
        assert_eq!(sm.expansion_last_token_loc(a, trigraphs), got);
        let (file, off) = sm.offset_of(got).unwrap();
        assert_eq!(file, f);
        off as usize
    };
    for t in [false, true] {
        assert_eq!(last("M(1)", t), 3);
        assert_eq!(last("M(1\n  )", t), 6);
        assert_eq!(last("M(1\r\n)", t), 5);
        // A `)` after line splices starts at the first of them.
        assert_eq!(last("M(1\\\n)", t), 3);
        assert_eq!(last("M(1\\\r\n)", t), 3);
        assert_eq!(last("M(1 \\ \t\n\\\n)", t), 4);
        // Not when a blank or another line comes between.
        assert_eq!(last("M(1\\\n )", t), 6);
        assert_eq!(last("M(1\\\n\n)", t), 6);
    }
    assert_eq!(last("M(1??/\n)", true), 3);
    assert_eq!(last("M(1??/\n)", false), 7);

    // Nested: `B` is object-like in the file, `A(2)` in its body is not.
    let (sm, f, toks, _) = nested_expansion();
    let b_use = sm.loc(f, nth("#define A(x) x+1\n#define B A(2)\nB\n", "B", 1));
    for t in toks {
        assert_eq!(sm.expansion_last_token_loc(t, false), b_use);
    }
    // A file location is its own; an unknown macro location is invalid.
    assert_eq!(sm.expansion_last_token_loc(b_use, false), b_use);
    assert_eq!(SourceManager::new().expansion_last_token_loc(toks[0], false), Loc::INVALID);
}

// Unknown macro locations are treated as invalid rather than panicking.
#[test]
fn unknown_macro_locations() {
    let (sm, _, [_, _, one], _) = nested_expansion();
    let unknown = one.with_offset(100);
    assert!(unknown.is_macro());
    assert_eq!(sm.expansion_info(unknown), None);
    assert_eq!(sm.spelling_loc(unknown), Loc::INVALID);
    assert_eq!(sm.expansion_loc(unknown), Loc::INVALID);
    assert_eq!(sm.expansion_span(unknown), Span::INVALID);
    assert_eq!(sm.immediate_macro_caller_loc(unknown), Loc::INVALID);
    assert_eq!(sm.line_col(unknown), None);
    assert_eq!(sm.span_text(Span::new(unknown, unknown)), None);
}

#[test]
#[should_panic(expected = "bad spelling")]
fn add_expansion_rejects_unallocated_spelling() {
    let sm = SourceManager::new();
    let f = sm.add_virtual("f", "x".to_owned()).unwrap();
    let x = sm.file_span(f);
    let _ = sm.add_expansion(x.hi.with_offset(5), 1, x, ExpansionKind::MacroArg);
}

// [cpp.line]/3-5: `#line` changes the presumed line of the following line
// and optionally the presumed file name; a later `#line N` keeps the name.
#[test]
fn cpp_line_presumed_locations() {
    let src = "a\nb\n#line 100 \"foo.h\"\nc\nd\n#line 7\ne\n";
    let sm = SourceManager::new();
    let f = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let at = |s: &str| sm.loc(f, nth(src, s, 0));
    let off_c = nth(src, "c\n", 0);
    let off_e = nth(src, "e\n", 0);
    sm.add_line_directive(f, off_c, 100, Some("foo.h"));
    sm.add_line_directive(f, off_e, 7, None);

    let p = |l: Loc| {
        let p = sm.presumed_line_col(l).unwrap();
        (p.file_name.to_owned(), p.line, p.col)
    };
    assert_eq!(p(at("a")), ("t.cpp".to_owned(), 1, 1));
    assert_eq!(p(at("b")), ("t.cpp".to_owned(), 2, 1));
    // The directive line itself is still physical.
    assert_eq!(p(at("#line 100")), ("t.cpp".to_owned(), 3, 1));
    assert_eq!(p(at("c")), ("foo.h".to_owned(), 100, 1));
    assert_eq!(p(at("d")), ("foo.h".to_owned(), 101, 1));
    assert_eq!(p(at("7")), ("foo.h".to_owned(), 102, 7));
    assert_eq!(p(at("e\n")), ("foo.h".to_owned(), 7, 1));
    assert_eq!(p(sm.file_span(f).hi), ("foo.h".to_owned(), 8, 1));
    // Physical positions are unaffected.
    assert_eq!(sm.line_col(at("e\n")).unwrap().line, 7);
    assert_eq!(sm.presumed_line_col(at("e\n")).unwrap().file, f);
}

// [cpp.line]: a macro location's presumed position is that of its
// expansion (what `__LINE__` inside a macro body reports).
#[test]
fn cpp_line_presumed_for_macro_locations() {
    let (sm, f, [two, ..], _) = nested_expansion();
    let off_b = nth(sm.text(f), "B\n", 0);
    sm.add_line_directive(f, off_b, 50, Some("x.cpp"));
    let p = sm.presumed_line_col(two).unwrap();
    assert_eq!((p.file_name, p.line, p.col), ("x.cpp", 50, 1));
}

// [cpp.line]: directives may arrive out of order and re-adding at the same
// offset (a header entered twice) replaces rather than duplicates.
#[test]
fn cpp_line_directive_order_and_replacement() {
    let src = "l1\nl2\nl3\nl4\n";
    let sm = SourceManager::new();
    let f = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    sm.add_line_directive(f, nth(src, "l3", 0), 30, None);
    sm.add_line_directive(f, nth(src, "l2", 0), 20, Some("n.h"));
    sm.add_line_directive(f, nth(src, "l2", 0), 25, Some("m.h"));
    let p = |s: &str| {
        let p = sm.presumed_line_col(sm.loc(f, nth(src, s, 0))).unwrap();
        (p.file_name, p.line)
    };
    assert_eq!(p("l1"), ("t.cpp", 1));
    assert_eq!(p("l2"), ("m.h", 25));
    // l3's directive was added before l2's and inherited the original name.
    assert_eq!(p("l3"), ("t.cpp", 30));
    assert_eq!(p("l4"), ("t.cpp", 31));
}

// [cpp.line]/3 bounds line numbers; out-of-range values are pp's
// diagnostic, and the presumed line saturates instead of wrapping.
#[test]
fn cpp_line_presumed_line_saturates() {
    let sm = SourceManager::new();
    let f = sm.add_virtual("t.cpp", "a\nb\n".to_owned()).unwrap();
    sm.add_line_directive(f, 0, u32::MAX, None);
    assert_eq!(sm.presumed_line_col(sm.loc(f, 2)).unwrap().line, u32::MAX);
}

#[test]
fn manager_is_shareable_across_threads() {
    let sm = SourceManager::new();
    let f = sm.add_virtual("t", "a\nb\nc\n".to_owned()).unwrap();
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                for i in 0..100 {
                    let g = sm.add_virtual("v", format!("x{i}\n")).unwrap();
                    assert_eq!(sm.line_col(sm.loc(g, 1)).unwrap().col, 2);
                    assert_eq!(sm.line_col(sm.loc(f, 4)).unwrap().line, 3);
                }
            });
        }
    });
    assert_eq!(sm.file_count(), 401);
}

/// Tiny xorshift generator (no dependencies).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u32) -> u32 {
        (self.next() % u64::from(n.max(1))) as u32
    }
}

/// Reference distance: walks both spelling chains one link at a time in
/// lockstep (the slow path `kiln_pp` used before WP-056).
fn slow_distance(sm: &SourceManager, lo: Loc, hi: Loc) -> Option<u32> {
    let (mut a, mut b) = (lo, hi);
    while a.is_macro() && b.is_macro() {
        a = sm.immediate_spelling_loc(a);
        b = sm.immediate_spelling_loc(b);
    }
    let (fa, oa) = sm.offset_of(a)?;
    let (fb, ob) = sm.offset_of(b)?;
    (fa == fb && ob >= oa).then(|| ob - oa)
}

// Fast paths for [cpp.rescan] location chains (WP-056): `entry_bounds`
// and `same_entry_distance` (which use a cached last lookup and a chunked
// search) agree with brute force and with the chain-walking reference on
// a randomized set of deep expansion chains, queried in random order.
#[test]
fn cpp_rescan_same_entry_fast_paths_match_slow_walk() {
    let sm = SourceManager::new();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    // Model: every entry's inclusive bounds.
    let mut entries: Vec<(Loc, Loc)> = Vec::new();
    for i in 0..40 {
        let len = 1 + rng.below(200);
        let text: String = (0..len).map(|j| char::from(b'a' + ((i + j) % 26) as u8)).collect();
        let f = sm.add_virtual(&format!("r{i}"), text).unwrap();
        let s = sm.file_span(f);
        entries.push((s.lo, s.hi));
    }
    let file_entries = entries.len();
    for _ in 0..3000 {
        // Spell the new entry inside a random existing entry, preferring
        // recent ones so that chains get deep.
        let n = entries.len() as u32;
        let pick = if rng.below(4) == 0 { rng.below(n) } else { n - 1 - rng.below(n.min(30)) };
        let (lo, hi) = entries[pick as usize];
        let room = hi.to_raw() - lo.to_raw();
        let start = rng.below(room + 1);
        let len = rng.below(room - start + 1);
        let spelling = lo.with_offset(start);
        let exp = Span::new(spelling, spelling);
        let kind = if rng.below(2) == 0 {
            ExpansionKind::MacroArg
        } else {
            ExpansionKind::Macro { name: exp }
        };
        let base = sm.add_expansion(spelling, len, exp, kind).unwrap();
        entries.push((base, base.with_offset(len)));
    }
    let random_loc = |rng: &mut Rng| {
        let (lo, hi) = entries[rng.below(entries.len() as u32) as usize];
        lo.with_offset(rng.below(hi.to_raw() - lo.to_raw() + 1))
    };
    for _ in 0..20_000 {
        let a = random_loc(&mut rng);
        // Half the pairs share an entry.
        let b = if rng.below(2) == 0 {
            let (lo, hi) = sm.entry_bounds(a).unwrap();
            lo.with_offset(rng.below(hi.to_raw() - lo.to_raw() + 1))
        } else {
            random_loc(&mut rng)
        };
        let model = |l: Loc| entries.iter().copied().find(|&(lo, hi)| lo <= l && l <= hi);
        assert_eq!(sm.entry_bounds(a), model(a), "{a:?}");
        let same = model(a) == model(b);
        let fast = sm.same_entry_distance(a, b);
        assert_eq!(fast.is_some(), same && a <= b, "{a:?} {b:?}");
        if let Some(d) = fast {
            assert_eq!(slow_distance(&sm, a, b), Some(d), "{a:?} {b:?}");
            assert_eq!(sm.spelling_loc(b), sm.spelling_loc(a).with_offset(d));
            let slow_text = {
                let (fa, oa) = sm.offset_of(sm.spelling_loc(a)).unwrap();
                let (_, ob) = sm.offset_of(sm.spelling_loc(b)).unwrap();
                &sm.text(fa)[oa as usize..ob as usize]
            };
            assert_eq!(sm.span_text(Span::new(a, b)), Some(slow_text));
        }
    }
    // Locations past every entry are unknown, whatever the cached hint.
    let (_, last_file_end) = entries[file_entries - 1];
    let (_, last_exp_end) = *entries.last().unwrap();
    for l in [last_file_end.with_offset(1), last_exp_end.with_offset(1)] {
        assert_eq!(sm.entry_bounds(l), None);
        assert_eq!(sm.same_entry_distance(l, l), None);
    }
    assert_eq!(sm.entry_bounds(Loc::INVALID), None);
}

// spec: source.md "Inclusions"; [cpp.include]/7 (a file may be included
// more than once; each inclusion is a distinct range of locations).
#[test]
fn cpp_include_inclusion_ranges_alias_the_buffer() {
    let sm = SourceManager::new();
    let main = sm.add_virtual("main.cpp", "#include \"h\"\n#include \"h\"\n".into()).unwrap();
    let h = sm.add_virtual("h", "int a;\n#line 10\nint b;\n".into()).unwrap();
    sm.add_line_directive(h, 16, 10, None);
    let own = sm.loc(h, 0);
    let from1 = sm.loc(main, 9);
    let from2 = sm.loc(main, 22);
    let i1 = sm.add_inclusion(h, from1).unwrap();
    let i2 = sm.add_inclusion(h, from2).unwrap();
    assert!(i1 != own && i2 != own && i1 != i2);
    // `loc` keeps returning the buffer's own range.
    assert_eq!(sm.loc(h, 0), own);
    assert_eq!(sm.include_loc(own), Loc::INVALID);
    assert_eq!(sm.include_loc(sm.loc(main, 3)), Loc::INVALID);
    let len = sm.text(h).len() as u32;
    for (base, from) in [(i1, from1), (i2, from2)] {
        for off in [0, 4, 16, len] {
            let l = base.with_offset(off);
            assert_eq!(sm.offset_of(l), Some((h, off)));
            assert_eq!(sm.line_col(l), sm.line_col(own.with_offset(off)));
            assert_eq!(sm.include_loc(l), from);
            let (p, q) = (
                sm.presumed_line_col(l).unwrap(),
                sm.presumed_line_col(own.with_offset(off)).unwrap(),
            );
            assert_eq!((p.file, p.line, p.col, p.file_name), (q.file, q.line, q.col, q.file_name));
        }
        assert_eq!(sm.entry_bounds(base.with_offset(5)), Some((base, base.with_offset(len))));
        assert_eq!(sm.same_entry_distance(base, base.with_offset(len)), Some(len));
        assert_eq!(sm.span_text(Span::new(base.with_offset(4), base.with_offset(5))), Some("a"));
        assert_eq!(sm.spelling_loc(base.with_offset(4)), base.with_offset(4));
    }
    // The ranges are distinct entries.
    assert_eq!(sm.same_entry_distance(i1, i2), None);
    assert_eq!(sm.same_entry_distance(own, i1), None);
    // A macro location reports the inclusion of its expansion.
    let m = sm
        .add_expansion(
            i2.with_offset(4),
            1,
            Span::new(i2.with_offset(4), i2.with_offset(5)),
            ExpansionKind::Macro { name: Span::new(i2.with_offset(4), i2.with_offset(5)) },
        )
        .unwrap();
    assert_eq!(sm.include_loc(m), from2);
    // The include stack is followed through the includer's own range.
    assert_eq!(sm.include_loc(from1), Loc::INVALID);
}

// spec: source.md "Inclusion chains" (WP-6058): the directives innermost
// first, and an end that is the main file only when the manager was told.
#[test]
fn cpp_include_chain_and_where_it_ends() {
    use InclusionRoot::{CommandLine, MainFile, Unknown};
    let sm = SourceManager::new();
    let main = sm.add_virtual("main.cpp", "\n #include \"mid.h\"\n#include X\n".into()).unwrap();
    let mid = sm.add_virtual("mid.h", "#include \"h\"\n# /**/ include \"h\"\n".into()).unwrap();
    let h = sm.add_virtual("h", "int a;\n".into()).unwrap();
    let pre = sm.add_virtual("<built-in>", "#include \"mid.h\"\n".into()).unwrap();
    let include = |file, from: Loc| sm.add_inclusion(file, from).unwrap();
    let in_mid = include(mid, sm.loc(main, 11));
    let in_h = include(h, in_mid.with_offset(9));
    let hashes = vec![in_mid, sm.loc(main, 2)];

    // Not told which file is the main file: no claim. The `#`s are read
    // back from the text.
    assert_eq!(sm.inclusion_chain(in_h), (hashes.clone(), Unknown));
    assert_eq!(sm.inclusion_chain(sm.loc(main, 0)), (vec![], Unknown));
    sm.set_main_file(main);
    assert_eq!(sm.inclusion_chain(in_h), (hashes.clone(), MainFile));
    assert_eq!(sm.inclusion_chain(sm.loc(main, 0)), (vec![], MainFile));
    // The end of the file, and a macro whose expansion is in it.
    assert_eq!(sm.inclusion_chain(in_h.with_offset(7)), (hashes.clone(), MainFile));
    let name = Span::new(in_h.with_offset(4), in_h.with_offset(5));
    let m = sm.add_expansion(sm.loc(main, 2), 1, name, ExpansionKind::Macro { name }).unwrap();
    assert_eq!(sm.inclusion_chain(m), (hashes, MainFile));

    // A `#` that the text does not show cuts the chain, unless recorded.
    let hidden = include(h, in_mid.with_offset(28));
    assert_eq!(sm.inclusion_chain(hidden), (vec![], Unknown));
    let hash = in_mid.with_offset(13);
    sm.set_inclusion_directive(hidden, hash);
    assert_eq!(sm.inclusion_chain(hidden), (vec![hash, sm.loc(main, 2)], MainFile));

    // Predefines: this run's command line, or somebody else's.
    let forced = include(mid, sm.loc(pre, 9));
    let below = include(h, forced.with_offset(9));
    assert_eq!(sm.inclusion_chain(below), (vec![forced], Unknown));
    sm.add_command_line_buffer(pre);
    assert_eq!(sm.inclusion_chain(below), (vec![forced], CommandLine(sm.loc(pre, 9))));
    assert_eq!(sm.inclusion_chain(sm.loc(pre, 0)), (vec![], Unknown));

    // Below a buffer in its own range, and a chain cut before it.
    let own = sm.add_virtual("p.h", "#include \"h\"\n# /**/ include \"h\"\n".into()).unwrap();
    let whole = include(h, sm.loc(own, 9));
    let cut = include(h, sm.loc(own, 28));
    assert_eq!(sm.inclusion_chain(whole), (vec![sm.loc(own, 0)], Unknown));
    assert_eq!(sm.inclusion_chain(cut), (vec![], Unknown));

    // A file in its own range, a lost entry of the main file, no location.
    assert_eq!(sm.inclusion_chain(sm.loc(h, 0)), (vec![], Unknown));
    assert_eq!(sm.inclusion_chain(Loc::INVALID), (vec![], Unknown));
    sm.note_own_range_entry(main);
    assert_eq!(sm.inclusion_chain(sm.loc(main, 0)), (vec![], Unknown));
}

// spec: source.md "Inclusion chains" (WP-6058): only the main file's own
// range is the main file. Another range of the same buffer without an
// includer is an entry nobody recorded.
#[test]
fn cpp_include_chain_in_a_second_range_of_the_main_file() {
    use InclusionRoot::{MainFile, Unknown};
    let sm = SourceManager::new();
    let main = sm.add_virtual("self.h", "#include \"h\"\n".into()).unwrap();
    let h = sm.add_virtual("h", "int a;\n".into()).unwrap();
    sm.set_main_file(main);
    let own = sm.loc(main, 0);
    let second = sm.add_inclusion_as(main, Loc::INVALID, None).unwrap();
    assert_ne!(second, own);
    for (start, end) in [(own, MainFile), (second, Unknown)] {
        assert_eq!(sm.inclusion_chain(start.with_offset(3)), (vec![], end));
        let below = sm.add_inclusion(h, start.with_offset(9)).unwrap();
        assert_eq!(sm.inclusion_chain(below), (vec![start], end));
    }
}

// spec: source.md "Ranges are half-open and the mapping is monotone",
// `loc_in_range_of` (WP-3866); [cpp.include], [cpp.replace]. An offset
// read from a header's text maps back into the inclusion it was read
// from (`loc` gives the buffer's own range, another location space), and
// a half-open end at the end of a file, at the end of an inclusion and at
// the end of a macro expansion entry stays in its range, with a
// monotone, editable spelling.
#[test]
fn cpp_include_half_open_ends_stay_in_their_range() {
    let sm = SourceManager::new();
    let main = sm.add_virtual("main.cpp", "#include \"h\"\nint x;\n".into()).unwrap();
    let h = sm.add_virtual("h", "struct fp;\nint abc".into()).unwrap();
    let len = sm.text(h).len() as u32;
    let own = sm.loc(h, 0);
    let inc = sm.add_inclusion(h, sm.loc(main, 9)).unwrap();
    assert!(own < inc);
    // `abc` at the end of the header, read back from its text.
    let name = inc.with_offset(15);
    let (file, pos) = sm.offset_of(name).unwrap();
    assert_eq!((file, pos), (h, 15));
    let end = sm.loc_in_range_of(name, len).unwrap();
    assert_eq!(end, inc.with_offset(len));
    assert_eq!(sm.same_entry_distance(name, end), Some(3));
    // The defect: `loc` is the buffer's own range, before the inclusion.
    assert!(sm.loc(h, len) < name);
    assert_eq!(sm.same_entry_distance(name, sm.loc(h, len)), None);
    // In the buffer's own range (a main file) it is `loc`.
    assert_eq!(sm.loc_in_range_of(own.with_offset(3), 7), Some(sm.loc(h, 7)));
    assert_eq!(sm.loc_in_range_of(sm.loc(main, 0), 2), Some(sm.loc(main, 2)));
    // Past the end-of-file location, an invalid or a macro anchor: none.
    assert_eq!(sm.loc_in_range_of(name, len + 1), None);
    assert_eq!(sm.loc_in_range_of(Loc::INVALID, 0), None);
    let tok = Span::new(name, end);
    let m = sm.add_expansion(name, 3, tok, ExpansionKind::Macro { name: tok }).unwrap();
    assert_eq!(sm.loc_in_range_of(m, 0), None);
    // A half-open end: the file range's and the entry's last location.
    for (lo, hi) in [(name, end), (m, m.with_offset(3))] {
        assert_eq!(sm.same_entry_distance(lo, hi), Some(3));
        let sp = Span::new(sm.spelling_loc(lo), sm.spelling_loc(hi));
        assert_eq!(sp, Span::new(name, end));
        assert_eq!(sm.editable_file_range(sp), Some((h, 15, len)));
        assert_eq!(sm.span_text(sp), Some("abc"));
    }
}

// spec: reflection.md §3.9, driver.md `-fkiln-source-path-style=`;
// [support.srcloc.cons] (the file name is implementation-defined): under
// the gcc style an included file is named by the spelling the
// preprocessor recorded, canonicalized only for a system directory and
// only when that is shorter; the first record wins; the main file and a
// `#line` name are kept.
#[test]
fn gcc_file_name_follows_the_recorded_spelling() {
    use kiln_source::SourcePathStyle;
    let tmp = TempDir::new("gccname");
    let dir = tmp.0.canonicalize().unwrap();
    let dir = dir.to_str().unwrap();
    fs::create_dir_all(format!("{dir}/inc")).unwrap();
    for f in ["a.h", "b.h", "c.h"] {
        fs::write(format!("{dir}/inc/{f}"), "int x;\n#line 7 \"n.h\"\nint y;\n").unwrap();
    }
    let sm = SourceManager::new();
    sm.set_source_path_style(SourcePathStyle::Gcc);
    let main = sm.add_virtual("main.cpp", "#include <a.h>\n".into()).unwrap();
    let load = |f: &str, as_written: &str, system: bool| {
        let id = sm.load_file(std::path::Path::new(&format!("{dir}/inc/{f}"))).unwrap();
        sm.set_gcc_file_name(id, as_written, system);
        (id, sm.add_inclusion(id, sm.loc(main, 0)).unwrap())
    };
    let user = format!("{dir}//inc/../inc/./a.h");
    let sys = format!("{dir}//inc/../inc/./b.h");
    let (a, ia) = load("a.h", &user, false);
    let (_, ib) = load("b.h", &sys, true);
    // A relative spelling's realpath is absolute, so longer: kept.
    let (_, ic) = load("c.h", "inc/../inc/c.h", true);
    let name = |l: Loc| sm.presumed_file_name(&sm.presumed_line_col(l).unwrap(), l);
    assert_eq!(name(ia), user);
    assert_eq!(name(ib), format!("{dir}/inc/b.h"));
    assert_eq!(name(ic), "inc/../inc/c.h");
    // The first spelling recorded wins.
    sm.set_gcc_file_name(a, "other/a.h", false);
    assert_eq!(sm.gcc_file_name(a), user);
    // A `#line` name and the main file are kept as written.
    sm.add_line_directive(a, 21, 7, Some("n.h"));
    assert_eq!(name(ia.with_offset(22)), "n.h");
    assert_eq!(name(sm.loc(main, 0)), "main.cpp");
}

// spec: source.md "File kinds"; [cpp.include] (system headers are an
// implementation notion: clang's file characteristic per inclusion).
#[test]
fn cpp_include_file_kind_marks_per_inclusion() {
    let sm = SourceManager::new();
    let main = sm.add_virtual("main.cpp", "#include <h>\n#include \"h\"\nint z;\n".into()).unwrap();
    let h = sm.add_virtual("h", "int a;\n#pragma GCC system_header\nint b;\n".into()).unwrap();
    let i1 = sm.add_inclusion(h, sm.loc(main, 9)).unwrap();
    let i2 = sm.add_inclusion(h, sm.loc(main, 22)).unwrap();
    let len = sm.text(h).len() as u32;
    // Nothing marked: everything is a user file.
    assert_eq!(sm.file_kind(i1), FileKind::User);
    assert_eq!(sm.file_kind(Loc::INVALID), FileKind::User);
    // The first inclusion is a system header from its start; the second
    // becomes one at the pragma (offset 7).
    sm.set_file_kind(i1, FileKind::System);
    sm.set_file_kind(i2.with_offset(7), FileKind::System);
    for off in [0, 4, 7, 20, len] {
        assert!(sm.is_in_system_header(i1.with_offset(off)), "{off}");
        assert_eq!(sm.is_in_system_header(i2.with_offset(off)), off >= 7, "{off}");
    }
    // Neither the buffer's own range nor the includer is affected.
    assert!(!sm.is_in_system_header(sm.loc(h, 10)));
    assert!(!sm.is_in_system_header(sm.loc(main, 30)));
    // A later mark (a line marker without flag 3) ends the system part;
    // re-marking a location replaces its mark.
    sm.set_file_kind(i1.with_offset(14), FileKind::User);
    assert!(sm.is_in_system_header(i1.with_offset(13)));
    assert!(!sm.is_in_system_header(i1.with_offset(14)));
    sm.set_file_kind(i1.with_offset(14), FileKind::ExternCSystem);
    assert_eq!(sm.file_kind(i1.with_offset(20)), FileKind::ExternCSystem);
    // Marks in the main file's own range (line markers) work the same.
    sm.set_file_kind(sm.loc(main, 26), FileKind::System);
    assert!(!sm.is_in_system_header(sm.loc(main, 25)));
    assert!(sm.is_in_system_header(sm.loc(main, 26)));
    // A macro location takes the kind of its expansion location.
    let m = sm
        .add_expansion(
            sm.loc(main, 30),
            1,
            Span::new(i2.with_offset(1), i2.with_offset(2)),
            ExpansionKind::Macro { name: Span::new(i2.with_offset(1), i2.with_offset(2)) },
        )
        .unwrap();
    assert!(!sm.is_in_system_header(m));
    // Macro locations cannot be marked.
    sm.set_file_kind(m, FileKind::System);
    assert!(!sm.is_in_system_header(m));
    assert!(FileKind::User < FileKind::System && FileKind::System < FileKind::ExternCSystem);
}

// [lex.phases]/1 line terminators (`\n`, `\r\n`, lone `\r`): the
// word-at-a-time line table agrees with a byte-at-a-time reference on
// random texts dense and sparse in terminators, at every offset.
#[test]
fn lex_phases_line_table_matches_bytewise_reference() {
    let sm = SourceManager::new();
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for case in 0..200 {
        let len = rng.below(300) as usize;
        let sparse = case % 2 == 0;
        let text: String = (0..len)
            .map(|_| match rng.below(if sparse { 40 } else { 6 }) {
                0 => '\n',
                1 => '\r',
                2 => ' ',
                _ => 'x',
            })
            .collect();
        let f = sm.add_virtual(&format!("lines{case}"), text.clone()).unwrap();
        let b = text.as_bytes();
        let (mut line, mut col) = (1u32, 1u32);
        for off in 0..=b.len() {
            let lc = sm.line_col(sm.loc(f, off as u32)).unwrap();
            assert_eq!((lc.line, lc.col), (line, col), "case {case} offset {off}: {text:?}");
            match b.get(off) {
                Some(b'\n') => (line, col) = (line + 1, 1),
                Some(b'\r') if b.get(off + 1) != Some(&b'\n') => (line, col) = (line + 1, 1),
                _ => col += 1,
            }
        }
        assert_eq!(sm.line_count(f), line, "case {case}");
    }
}

// ----- lazy buffers (spec/source.md "Lazy buffers", WP-1070) -----------

#[test]
fn lazy_file_reads_on_first_use_and_shares_its_id() {
    use kiln_source::hash::content_hash;
    use kiln_source::{LazyFile, LazyOutcome};
    let d = TempDir::new("lazy");
    let p = d.0.join("h.h");
    let text = "int a;\nint b;\n";
    fs::write(&p, text).unwrap();
    let sm = SourceManager::new();
    let hash = content_hash(text.as_bytes());
    let LazyFile::Added(id) = sm.add_lazy_file("h.h", &p, text.len() as u32, hash, None) else {
        panic!("not added")
    };
    // Not read yet: no bytes, and asking does not read it.
    assert_eq!(sm.file_origin(id), kiln_source::FileOrigin::Lazy);
    assert_eq!(sm.original_bytes(id), None);
    assert_eq!(sm.original_bytes(id), None);
    assert_eq!(sm.file_name(id), "h.h");
    assert_eq!(sm.loaded_file(&p), Some(id));
    let lc = sm.line_col(sm.loc(id, 9)).unwrap();
    assert_eq!((lc.line, lc.col), (2, 3));
    assert!(sm.lazy_fallbacks().is_empty());
    // Read now, from the file.
    assert_eq!(sm.original_bytes(id).as_deref(), Some(text.as_bytes()));
    // A load of the same file finds the lazy buffer.
    assert_eq!(sm.load_file(&p).unwrap(), id);
    assert!(matches!(
        sm.add_lazy_file("h.h", &p, text.len() as u32, hash, None),
        LazyFile::Loaded(i) if i == id
    ));
    let _ = LazyOutcome::Disk;
}

#[test]
fn lazy_file_changed_uses_the_copy_or_reports_nothing() {
    use kiln_source::hash::content_hash;
    use kiln_source::{LazyFile, LazyOutcome};
    let d = TempDir::new("lazy-changed");
    let p = d.0.join("h.h");
    let text = "int a;\nint b;\n";
    fs::write(&p, "int x;\nint y;\n").unwrap();
    let sm = SourceManager::new();
    let hash = content_hash(text.as_bytes());
    let len = text.len() as u32;
    assert_eq!(sm.add_lazy_file("h.h", &d.0.join("none.h"), len, hash, None), LazyFile::Missing);
    assert_eq!(sm.add_lazy_file("h.h", &p, len + 1, hash, None), LazyFile::Changed);
    let copy: kiln_source::LazyCopy = Box::new(move || Some(text.to_owned()));
    let LazyFile::Added(id) = sm.add_lazy_file("h.h", &p, len, hash, Some(copy)) else {
        panic!("not added")
    };
    assert_eq!(sm.text(id), text);
    assert_eq!(sm.lazy_fallbacks(), vec![(id, LazyOutcome::Copy)]);
    // The text is the recorded copy, not bytes read from the file.
    assert_eq!(sm.original_bytes(id), None);
    // The importer's own load of the changed file gets its disk text.
    let other = sm.load_file(&p).unwrap();
    assert_ne!(other, id);
    assert_eq!(sm.text(other), "int x;\nint y;\n");

    // Without a copy: no line or column, text of the recorded length.
    let sm = SourceManager::new();
    let LazyFile::Added(id) = sm.add_lazy_file("h.h", &p, len, hash, None) else {
        panic!("not added")
    };
    assert_eq!(sm.line_col(sm.loc(id, 9)), None);
    assert!(sm.presumed_line_col(sm.loc(id, 9)).is_none());
    assert_eq!(sm.line_text(id, 1), None);
    assert_eq!(sm.text(id).len(), text.len());
    assert_eq!(sm.lazy_fallbacks(), vec![(id, LazyOutcome::Unavailable)]);
}

#[test]
fn file_queries_for_the_image_file_table() {
    let sm = SourceManager::new();
    let v = sm.add_virtual("<scratch space>", "a##b\n".into()).unwrap();
    assert!(sm.is_virtual(v));
    assert!(!sm.has_line_directives(v));
    sm.add_line_directive(v, 0, 10, Some("fake.h"));
    assert!(sm.has_line_directives(v));
    let at = sm.add_inclusion(v, Loc::INVALID).unwrap();
    sm.set_file_kind(at.with_offset(2), FileKind::System);
    assert_eq!(sm.file_kind_marks(at), vec![(2, FileKind::System)]);
    assert!(sm.file_kind_marks(sm.loc(v, 0)).is_empty());
}

/// WP-2622: scratch space is the in-memory `<scratch space>` buffer
/// itself, not a presumed name: a file whose `#line` names
/// `<scratch space>` is not scratch space, and a scratch buffer under a
/// `#line` of another name still is ([cpp.line]/3 changes the presumed
/// name only).
#[test]
fn scratch_space_is_the_buffer_not_the_presumed_name() {
    let sm = SourceManager::new();
    let f = sm.add_virtual("t.cpp", "int x;\nint y;\n".into()).unwrap();
    sm.add_line_directive(f, 7, 1, Some("<scratch space>"));
    let y = sm.loc(f, 11);
    assert_eq!(sm.presumed_line_col(y).unwrap().file_name, "<scratch space>");
    assert!(!sm.is_written_in_scratch_space(y));
    assert!(!sm.is_written_in_scratch_space(sm.loc(f, 0)));
    let v = sm.add_virtual("<scratch space>", "ab\n".into()).unwrap();
    assert!(sm.is_written_in_scratch_space(sm.loc(v, 0)));
    sm.add_line_directive(v, 0, 3, Some("other.h"));
    assert_eq!(sm.presumed_line_col(sm.loc(v, 1)).unwrap().file_name, "other.h");
    assert!(sm.is_written_in_scratch_space(sm.loc(v, 1)));
    assert!(!sm.is_written_in_scratch_space(Loc::INVALID));
}

/// `#define ID(x) x` / `#define F(x) (x)` invoked as `ID(a b)` and
/// `F(a b)` with each argument written as two entries (as the
/// preprocessor splits a run it cannot cover with one): returns the
/// manager, the file and the entries `[id_body, id_a, id_b, f_body, f_a,
/// f_b]`.
fn split_arguments() -> (SourceManager, FileId, [Loc; 6]) {
    let src = "#define ID(x) x\n#define F(x) (x)\nID(a b) F(a b)\n";
    let sm = SourceManager::new();
    let f = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let at = |off: u32| sm.loc(f, off);
    let span = |s: &str, n: usize, len: u32| {
        let o = nth(src, s, n);
        Span::new(at(o), at(o + len))
    };
    let mut out = Vec::new();
    // (macro, replacement list offset and length, parameter offset in it,
    // invocation number)
    let bodies = [("ID", nth(src, "x\n", 0), 1, 0, 0), ("F", nth(src, " (x)", 0) + 1, 3, 1, 1)];
    for (name, body, len, param_off, n) in bodies {
        let inv = span(&format!("{name}(a b)"), 0, name.len() as u32 + 5);
        let name = span(&format!("{name}(a b)"), 0, name.len() as u32);
        let body = sm.add_expansion(at(body), len, inv, ExpansionKind::Macro { name }).unwrap();
        let param = Span::new(body.with_offset(param_off), body.with_offset(param_off + 1));
        let a =
            sm.add_expansion(at(nth(src, "a b", n)), 1, param, ExpansionKind::MacroArg).unwrap();
        let b = sm
            .add_expansion(at(nth(src, "a b", n) + 2), 1, param, ExpansionKind::MacroArg)
            .unwrap();
        out.extend([body, a, b]);
    }
    (sm, f, out.try_into().unwrap())
}

/// spec/source.md "Editable file ranges": an argument that continues in
/// the next entry (or from the previous one) neither begins nor ends
/// its parameter's expansion; a range in one use of it maps to its
/// spelling ([cpp.subst]).
#[test]
fn cpp_subst_editable_ranges_of_split_arguments() {
    let (sm, f, [_, id_a, id_b, _, f_a, f_b]) = split_arguments();
    let text = |lo: Loc, hi: Loc| {
        let (file, b, e) = sm.editable_file_range(Span::new(lo, hi))?;
        assert_eq!(file, f);
        Some(sm.text(f)[b as usize..e as usize].to_owned())
    };
    let end = |l: Loc| l.with_offset(1);
    // `ID(a b)`: the whole argument is the whole expansion.
    assert_eq!(text(id_a, end(id_b)).as_deref(), Some("ID(a b)"));
    assert_eq!(text(id_a, end(id_a)).as_deref(), Some("a"));
    assert_eq!(text(id_b, end(id_b)).as_deref(), Some("b"));
    // `F(a b)`: inside the parentheses.
    assert_eq!(text(f_a, end(f_b)).as_deref(), Some("a b"));
    assert_eq!(text(f_b, end(f_b)).as_deref(), Some("b"));
    // From one invocation to the other: two expansions.
    assert_eq!(text(id_a, end(f_b)), None);
    assert_eq!(sm.file_loc_at_macro_start(id_b), None, "b continues the argument");
    assert_eq!(sm.file_loc_at_macro_end(end(id_a)), None, "a is continued");
    assert_eq!(sm.file_loc_at_macro_start(id_a), Some(sm.loc(f, nth(sm.text(f), "ID(a b)", 0))));
    // Insertions: before `a` moves to the invocation, before `b` stays.
    let ins = |l: Loc| sm.editable_file_range(Span::empty(l)).map(|(_, b, _)| b);
    assert_eq!(ins(id_a), Some(nth(sm.text(f), "ID(a b)", 0)));
    assert_eq!(ins(id_b), Some(nth(sm.text(f), "a b", 0) + 2));
}

/// spec/source.md "Expansion entries": creation order, indices, the
/// parent of each entry, a start in the middle and past the end.
#[test]
fn cpp_rescan_expansion_entries_list_the_table() {
    let (sm, _, [e_b, e_a, arg]) = {
        let (sm, f, _, bases) = nested_expansion();
        (sm, f, bases)
    };
    let all: Vec<_> = sm.expansion_entries(0).collect();
    assert_eq!(sm.expansion_count(), 3);
    assert_eq!(all.iter().map(|e| e.info.base).collect::<Vec<_>>(), [e_b, e_a, arg]);
    assert_eq!(all.iter().map(|e| e.index).collect::<Vec<_>>(), [0, 1, 2]);
    // B's invocation is in the file; A's is in B's body; the argument
    // replaces a parameter of A's body.
    assert_eq!(all.iter().map(|e| e.parent).collect::<Vec<_>>(), [None, Some(0), Some(1)]);
    for e in &all {
        assert_eq!(sm.expansion_info(e.info.base), Some(e.info));
    }
    assert_eq!(all[2].info.spelling_range(), Span::new(e_b.with_offset(2), e_b.with_offset(3)));
    assert_eq!(sm.expansion_entries(1).collect::<Vec<_>>(), all[1..]);
    assert_eq!(sm.expansion_entries(1).len(), 2);
    assert_eq!(sm.expansion_entries(3).count(), 0);
    assert_eq!(sm.expansion_entries(u32::MAX).count(), 0);
    // Entries added later are listed from the old count.
    let more = sm.add_expansion(e_b, 1, Span::new(e_b, e_b), ExpansionKind::MacroArg).unwrap();
    let new: Vec<_> = sm.expansion_entries(3).collect();
    assert_eq!(new.len(), 1);
    assert_eq!((new[0].index, new[0].info.base, new[0].parent), (3, more, Some(0)));
}

/// spec/source.md "Ranges in one location space": the gap between two
/// tokens that leave macro arguments. Simulates
/// ```text
/// #define W(x) x
/// #define P(a, b) a b
/// #define Q(a, b) W(a) b
/// #define O a
/// W( a /**/) b W(a EF(j)) b W(EF(j) a) b P(a, b) Q(a, b) W(O) b
/// ```
/// (`EF(j)` expands to nothing).
#[test]
fn cpp_subst_gap_ranges_across_arguments() {
    let src = "#define W(x) x\n#define P(a, b) a b\n#define Q(a, b) W(a) b\n#define O a\n\
               W( a /**/) b W(a EF(j)) b W(EF(j) a) b P(a, b) Q(a, b) W(O) b\n";
    let sm = SourceManager::new();
    let f = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let at = |off: u32| sm.loc(f, off);
    let line = nth(src, "W( a", 0);
    let used = |s: &str| line + nth(&src[line as usize..], s, 0);
    let span_of = |s: &str| Span::new(at(used(s)), at(used(s) + s.len() as u32));
    let text = |s: Span| sm.span_text(s).map(str::to_owned);
    let w_body = nth(src, "x\n", 0);
    // A use of `W` with the argument spelled at `arg` (one token).
    let use_w = |inv: Span, arg: Loc| {
        let name = Span::new(inv.lo, inv.lo.with_offset(1));
        let body = sm.add_expansion(at(w_body), 1, inv, ExpansionKind::Macro { name }).unwrap();
        let param = Span::new(body, body.with_offset(1));
        sm.add_expansion(arg, 1, param, ExpansionKind::MacroArg).unwrap()
    };
    let b_after = |inv: &str| at(used(inv) + inv.len() as u32 + 1);

    // Only blanks between `a` and its argument's `)`: the gap is the
    // file text after the invocation.
    let inv = span_of("W( a /**/)");
    let arg_a = use_w(inv, at(used("a /**/")));
    let gap = sm.gap_range(arg_a.with_offset(1), b_after("W( a /**/)")).unwrap();
    assert_eq!(text(gap).as_deref(), Some(" "));
    let range = sm.one_space_range(Span::new(arg_a, b_after("W( a /**/)").with_offset(1))).unwrap();
    assert_eq!(text(range).as_deref(), Some("W( a /**/) b"));

    // An empty expansion after `a` in its argument: no gap.
    let arg_a = use_w(span_of("W(a EF(j))"), at(used("a EF")));
    assert_eq!(sm.gap_range(arg_a.with_offset(1), b_after("W(a EF(j))")), None);
    // ... before `a`: the range cannot begin at the invocation.
    let arg_a = use_w(span_of("W(EF(j) a)"), at(used("a) b P")));
    let b_tok = b_after("W(EF(j) a)");
    assert_eq!(sm.one_space_range(Span::new(arg_a, b_tok.with_offset(1))), None);
    assert_eq!(text(sm.gap_range(arg_a.with_offset(1), b_tok).unwrap()).as_deref(), Some(" "));

    // Two arguments of one invocation: the comma between them is in the
    // invocation's text.
    let inv = span_of("P(a, b)");
    let name = Span::new(inv.lo, inv.lo.with_offset(1));
    let p_exp =
        sm.add_expansion(at(nth(src, "a b\n", 0)), 3, inv, ExpansionKind::Macro { name }).unwrap();
    let pa = sm
        .add_expansion(
            at(used("a, b)")),
            1,
            Span::new(p_exp, p_exp.with_offset(1)),
            ExpansionKind::MacroArg,
        )
        .unwrap();
    let pb = sm
        .add_expansion(
            at(used("a, b)") + 3),
            1,
            Span::new(p_exp.with_offset(2), p_exp.with_offset(3)),
            ExpansionKind::MacroArg,
        )
        .unwrap();
    assert_eq!(sm.gap_range(pa.with_offset(1), pb), None);

    // The same through a nested macro: `a` leaves `W`'s argument for
    // `Q`'s body before it leaves `Q`'s argument; the flag sticks.
    let inv = span_of("Q(a, b)");
    let name = Span::new(inv.lo, inv.lo.with_offset(1));
    let q_body = nth(src, "W(a) b\n", 0);
    let q_exp = sm.add_expansion(at(q_body), 6, inv, ExpansionKind::Macro { name }).unwrap();
    let qa = sm
        .add_expansion(
            at(used("a, b) W")),
            1,
            Span::new(q_exp.with_offset(2), q_exp.with_offset(3)),
            ExpansionKind::MacroArg,
        )
        .unwrap();
    let wa = use_w(Span::new(q_exp, q_exp.with_offset(4)), qa);
    let qb = sm
        .add_expansion(
            at(used("a, b) W") + 3),
            1,
            Span::new(q_exp.with_offset(5), q_exp.with_offset(6)),
            ExpansionKind::MacroArg,
        )
        .unwrap();
    assert_eq!(sm.gap_range(wa.with_offset(1), qb), None);

    // A pre-expanded argument: its spelling is `O`'s body, which steps
    // out to the invocation `O` before its edge is read.
    let o_name = span_of("O");
    let o_exp = sm
        .add_expansion(at(nth(src, "a\nW(", 0)), 1, o_name, ExpansionKind::Macro { name: o_name })
        .unwrap();
    let arg_a = use_w(span_of("W(O)"), o_exp);
    let gap = sm.gap_range(arg_a.with_offset(1), b_after("W(O)")).unwrap();
    assert_eq!(text(gap).as_deref(), Some(" "));

    // Two arguments of one invocation with a body token between them: no
    // one-space range; one end inside `P`'s body at a parameter: none.
    assert_eq!(sm.one_space_range(Span::new(pa, pb.with_offset(1))), None);
    assert_eq!(sm.one_space_range(Span::new(p_exp.with_offset(1), pb.with_offset(1))), None);
    // `P`'s body alone keeps its locations.
    let body = Span::new(p_exp, p_exp.with_offset(3));
    assert_eq!(sm.one_space_range(body), Some(body));
}
