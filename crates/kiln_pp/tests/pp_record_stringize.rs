//! Client API tests for WP-3720: `PpRecord::stringized_tokens`, exposing each
//! token of a stringized argument (`#x` or `#__VA_OPT__( )`) with the exact
//! white-space-before flag the preprocessor's stringizer used ([cpp.stringize]/2).
//!
//! Expected string literal bytes are verified against `clang++-19 -std=c++26 -E -P`.
#![forbid(unsafe_code)]

use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, LexOptions, Lexer, Std, TokKind};
use kiln_pp::{
    Fate, MadeKind, MemoryResolver, Origin, PpOptions, PpRecord, PpRecordScope, Preprocessor,
    RecordCarry, RecordFlags,
};
use kiln_snap::{Reader, Writer, from_bytes, to_bytes};
use kiln_source::{Loc, SourceManager};

/// Runs the preprocessor on `src` with `PpRecordScope::Full` and invokes `f`
/// with `(sm, interner, lex_opts, record, stringized_tokens)`.
fn with_stringizes<R>(
    src: &str,
    f: impl FnOnce(&SourceManager, &Interner, LexOptions, &PpRecord, &[(Loc, String)]) -> R,
) -> R {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.enter_main_file(main);
    let lex_opts = *pp.lex_options();
    let mut strings = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        if matches!(t.kind, TokKind::StringLit(_)) && sm.is_macro_loc(t.span.lo) {
            let sp = kiln_lex::spelling(&sm, &t, &lex_opts).into_owned();
            strings.push((t.span.lo, sp));
        }
    }
    let rec = pp.record().expect("recording is on");
    assert!(rec.is_complete(), "gaps: {:?}", rec.gaps());
    f(&sm, &interner, lex_opts, rec, &strings)
}

/// Lexes the single preprocessing token spelled at `sm.spelling_loc(loc)`.
fn lex_token_at(
    sm: &SourceManager,
    interner: &Interner,
    loc: Loc,
    lex_opts: LexOptions,
) -> (TokKind, String) {
    let sp = sm.spelling_loc(loc);
    let (file, off) = sm.offset_of(sp).expect("stringized token has valid spelling loc");
    let text_len = u32::try_from(sm.text(file).len()).unwrap();
    let base = sm.loc(file, 0);
    let mut lx = Lexer::new_in_range(sm, interner, file, off..text_len, base, lex_opts);
    let tok = lx.next();
    let spelled = kiln_lex::spelling(sm, &tok, &lex_opts).into_owned();
    (tok.kind, spelled)
}

/// Reconstructs the string literal's bytes purely from `(tok_loc, space_before)`
/// using the full stringizer recipe (`spec/pp.md`, matching `expand.rs::escape_into`
/// and `Preprocessor::stringify`): cleaned `kiln_lex::spelling`, escaping `\`, `"`,
/// and `\n`/`\r`/`\r\n`/`\n\r` -> `\n` on string/char/raw-string literals, and
/// dropping an odd trailing `\`. Returns `(vec![(spelling, space_before)], literal)`.
fn reconstruct(
    sm: &SourceManager,
    interner: &Interner,
    lex_opts: LexOptions,
    toks: &[(Loc, bool)],
) -> (Vec<(String, bool)>, String) {
    let mut items = Vec::with_capacity(toks.len());
    let mut out = String::from("\"");
    for &(loc, space_before) in toks {
        let (kind, sp) = lex_token_at(sm, interner, loc, lex_opts);
        if space_before {
            out.push(' ');
        }
        if matches!(kind, TokKind::StringLit(_) | TokKind::RawStringLit(_) | TokKind::CharLit(_)) {
            let mut it = sp.chars().peekable();
            while let Some(c) = it.next() {
                match c {
                    '\\' | '"' => {
                        out.push('\\');
                        out.push(c);
                    }
                    '\n' | '\r' => {
                        if let Some(&n) = it.peek()
                            && (n == '\n' || n == '\r')
                            && n != c
                        {
                            it.next();
                        }
                        out.push_str("\\n");
                    }
                    _ => out.push(c),
                }
            }
        } else {
            out.push_str(&sp);
        }
        items.push((sp, space_before));
    }
    if out.len() > 1 && out.ends_with('\\') {
        let n = out.len() - out.trim_end_matches('\\').len();
        if n % 2 == 1 {
            out.pop();
        }
    }
    out.push('"');
    (items, out)
}

/// Checks every stringized token in `src` against expected `(tokens, clang19_literal)`.
fn check_cases(src: &str, expected: &[(&[(&str, bool)], &str)]) {
    with_stringizes(src, |sm, interner, lex_opts, rec, strings| {
        assert_eq!(
            strings.len(),
            expected.len(),
            "expected {} stringized literals, got {} ({:?})",
            expected.len(),
            strings.len(),
            strings
        );
        for (idx, ((loc, lit_text), &(exp_toks, exp_lit))) in
            strings.iter().zip(expected.iter()).enumerate()
        {
            let made = rec.made(sm, *loc).expect("stringize token answers made()");
            assert_eq!(made.kind, MadeKind::Stringize, "case {idx}");
            assert_eq!(rec.made_text(sm, *loc), Some(lit_text.as_str()), "case {idx}");
            assert_eq!(lit_text, exp_lit, "case {idx}: preprocessor string differs from clang-19");

            let iter = rec
                .stringized_tokens(sm, *loc)
                .unwrap_or_else(|| panic!("case {idx}: stringized_tokens returned None"));
            assert_eq!(iter.len(), exp_toks.len(), "case {idx}: ExactSizeIterator len");
            let got_raw: Vec<(Loc, bool)> = iter.collect();
            if let Some(&(_, first_space)) = got_raw.first() {
                assert!(
                    !first_space,
                    "case {idx}: first stringized token must have space_before=false"
                );
            }
            let (got_items, rebuilt) = reconstruct(sm, interner, lex_opts, &got_raw);
            let exp_items: Vec<(String, bool)> =
                exp_toks.iter().map(|&(s, b)| (s.to_owned(), b)).collect();
            assert_eq!(got_items, exp_items, "case {idx} ({exp_lit}): token/flag mismatch");
            assert_eq!(rebuilt, exp_lit, "case {idx}: reconstructed bytes differ from clang-19");
            assert_eq!(
                Some(rebuilt.as_str()),
                rec.made_text(sm, *loc),
                "case {idx}: reconstructed bytes differ from made_text"
            );
        }
    });
}

/// [cpp.stringize]/2: basic spacing (`S( a  +b )`, `S(a+ b)`, `S(  f ( 1 ,2 ) )`).
#[test]
fn stringized_tokens_basic_spacing() {
    let src = "\
#define S(x) #x
const char *a = S( a  +b );
const char *b = S(a+ b);
const char *c = S(  f ( 1 ,2 ) );
";
    check_cases(
        src,
        &[
            (&[("a", false), ("+", true), ("b", false)], r#""a +b""#),
            (&[("a", false), ("+", false), ("b", true)], r#""a+ b""#),
            (
                &[("f", false), ("(", true), ("1", true), (",", true), ("2", false), (")", true)],
                r#""f ( 1 ,2 )""#,
            ),
        ],
    );
}

/// [cpp.stringize]/2: a comment between tokens becomes a single space; leading
/// and trailing comments are dropped.
#[test]
fn stringized_tokens_comments() {
    let src = "\
#define S(x) #x
const char *c1 = S(a/**/+b);
const char *c2 = S(a/* hi */+b);
const char *c3 = S(/*lead*/a/**/b/*trail*/);
";
    check_cases(
        src,
        &[
            (&[("a", false), ("+", true), ("b", false)], r#""a +b""#),
            (&[("a", false), ("+", true), ("b", false)], r#""a +b""#),
            (&[("a", false), ("b", true)], r#""a b""#),
        ],
    );
}

/// [cpp.stringize]/2: a newline inside the argument becomes a space (via
/// `START_OF_LINE` even with no leading spaces on the next line), whereas a
/// line splice deletes the backslash-newline with no space unless white space
/// precedes it.
#[test]
fn stringized_tokens_newlines_and_splices() {
    let src = "\
#define S(x) #x
const char *n1 = S(a
+b);
const char *n2 = S(a
  +b);
const char *s1 = S(a\\
+b);
const char *s2 = S(a \\
+b);
";
    check_cases(
        src,
        &[
            (&[("a", false), ("+", true), ("b", false)], r#""a +b""#),
            (&[("a", false), ("+", true), ("b", false)], r#""a +b""#),
            (&[("a", false), ("+", false), ("b", false)], r#""a+b""#),
            (&[("a", false), ("+", true), ("b", false)], r#""a +b""#),
        ],
    );
}

/// [cpp.stringize]/2: `#x` does not expand its argument; the tokens are the
/// unexpanded ones.
#[test]
fn stringized_tokens_unexpanded_macro_arg() {
    let src = "\
#define M 1 + 2
#define ADD(u, v) u + v
#define S(x) #x
const char *u1 = S(M);
const char *u2 = S(ADD(1, 2));
";
    check_cases(
        src,
        &[
            (&[("M", false)], r#""M""#),
            (
                &[
                    ("ADD", false),
                    ("(", false),
                    ("1", false),
                    (",", false),
                    ("2", true),
                    (")", false),
                ],
                r#""ADD(1, 2)""#,
            ),
        ],
    );
}

/// [cpp.stringize]/2: empty arguments (`S()`, `S(   )`) return `Some` with an
/// empty iterator.
#[test]
fn stringized_tokens_empty_args() {
    let src = "\
#define S(x) #x
const char *e1 = S();
const char *e2 = S(   );
";
    check_cases(src, &[(&[], r#""""#), (&[], r#""""#)]);
}

/// [cpp.stringize]/2: `#__VA_ARGS__` (empty, omitted, commas and their spacing).
#[test]
fn stringized_tokens_va_args() {
    let src = "\
#define V(...) #__VA_ARGS__
#define V2(a, ...) #__VA_ARGS__
const char *v1 = V();
const char *v2 = V(a,b);
const char *v3 = V(a , b);
const char *v4 = V( a ,  b ,c );
const char *v5 = V2(1);
const char *v6 = V2(1,);
const char *v7 = V2(1, x, y);
";
    check_cases(
        src,
        &[
            (&[], r#""""#),
            (&[("a", false), (",", false), ("b", false)], r#""a,b""#),
            (&[("a", false), (",", true), ("b", true)], r#""a , b""#),
            (&[("a", false), (",", true), ("b", true), (",", true), ("c", false)], r#""a , b ,c""#),
            (&[], r#""""#),
            (&[], r#""""#),
            (&[("x", false), (",", false), ("y", true)], r#""x, y""#),
        ],
    );
}

/// [cpp.stringize]/2, [cpp.subst]/1: nested expansion passing a pre-expanded
/// argument into `#x` (`#define T(y) S(y)`).
#[test]
fn stringized_tokens_nested_expansion() {
    let src = "\
#define M 1 + 2
#define ADD(u, v) u + v
#define S(x) #x
#define T(y) S(y)
const char *t1 = T(M);
const char *t2 = T(ADD(1,  2));
const char *t3 = T(a +b);
";
    check_cases(
        src,
        &[
            (&[("1", false), ("+", true), ("2", true)], r#""1 + 2""#),
            (&[("1", false), ("+", true), ("2", true)], r#""1 + 2""#),
            (&[("a", false), ("+", true), ("b", false)], r#""a +b""#),
        ],
    );
}

/// [cpp.subst]/3, [cpp.stringize]/2: `#__VA_OPT__(...)` (empty, non-empty,
/// commas/spacing, leading white space dropped, and inner token paste `##`).
#[test]
fn stringized_tokens_va_opt() {
    let src = "\
#define VO(...) #__VA_OPT__(a + __VA_ARGS__)
#define VO2(...) #__VA_OPT__(  __VA_ARGS__)
#define VO3(x, ...) #__VA_OPT__(x##_sfx + __VA_ARGS__)
const char *o1 = VO();
const char *o2 = VO(1, 2);
const char *o3 = VO(1,2);
const char *o4 = VO2(  x  +y );
const char *o5 = VO3(foo, 1 +2);
";
    check_cases(
        src,
        &[
            (&[], r#""""#),
            (&[("a", false), ("+", true), ("1", true), (",", false), ("2", true)], r#""a + 1, 2""#),
            (&[("a", false), ("+", true), ("1", true), (",", false), ("2", false)], r#""a + 1,2""#),
            (&[("x", false), ("+", true), ("y", false)], r#""x +y""#),
            (
                &[("foo_sfx", false), ("+", true), ("1", true), ("+", true), ("2", false)],
                r#""foo_sfx + 1 +2""#,
            ),
        ],
    );
}

/// [cpp.stringize]/2: string/char literal escaping and stringizing the same
/// parameter twice in one expansion.
#[test]
fn stringized_tokens_escapes_and_duplicate_use() {
    let src = "\
#define S(x) #x
#define D(x) #x #x
const char *e = S(\"a\\n\" + 'x');
const char *d = D( a  +b );
";
    check_cases(
        src,
        &[
            (&[(r#""a\n""#, false), ("+", true), ("'x'", true)], r#""\"a\\n\" + 'x'""#),
            (&[("a", false), ("+", true), ("b", false)], r#""a +b""#),
            (&[("a", false), ("+", true), ("b", false)], r#""a +b""#),
        ],
    );
}

/// Full reconstruction recipe (`spec/pp.md`, byte-checked against `clang++-19 -E -P`):
/// - raw-string literal containing a newline (`S(R"(a<newline>b)" c)` -> `"R\"(a\nb)\" c"`);
/// - token with an internal line splice uses cleaned `kiln_lex::spelling`
///   (`S(ab\<newline>cd e)` -> `"abcd e"`);
/// - odd trailing backslash is dropped (`S(a \)` -> `"a "`).
#[test]
fn stringized_tokens_raw_string_newline_and_trailing_backslash() {
    let src = "#define S(x) #x\n\
const char *r1 = S(R\"(a\nb)\" c);\n\
const char *r2 = S(ab\\\ncd e);\n\
const char *r3 = S(a \\);\n";
    check_cases(
        src,
        &[
            (&[("R\"(a\nb)\"", false), ("c", true)], r#""R\"(a\nb)\" c""#),
            (&[("abcd", false), ("e", true)], r#""abcd e""#),
            (&[("a", false), ("\\", true)], r#""a ""#),
        ],
    );
}

/// `stringized_tokens` takes the made token's own location, as for `made()`:
/// when a stringized token is forwarded through another macro's argument
/// (`#define F(x) x`, `F(S(a b))`), direct lookup returns `None` and following
/// `Origin::Arg` reaches the stringize location.
#[test]
fn stringized_tokens_through_macro_arg_origin() {
    let src = "\
#define S(x) #x
#define F(x) x
const char *a = F(S(a b));
const char *b = F(F(S( a  +b )));
";
    with_stringizes(src, |sm, interner, lex_opts, rec, strings| {
        assert_eq!(strings.len(), 2);
        let expected: &[(&[(&str, bool)], &str)] = &[
            (&[("a", false), ("b", true)], r#""a b""#),
            (&[("a", false), ("+", true), ("b", false)], r#""a +b""#),
        ];
        for (idx, ((loc, lit_text), &(exp_toks, exp_lit))) in
            strings.iter().zip(expected.iter()).enumerate()
        {
            assert_eq!(lit_text, exp_lit, "case {idx}");
            // Direct query on the `Origin::Arg` token returns `None`.
            assert!(
                matches!(rec.origin(sm, *loc), Origin::Arg { .. }),
                "case {idx}: expected Origin::Arg"
            );
            assert!(
                rec.stringized_tokens(sm, *loc).is_none(),
                "case {idx}: un-unwrapped Origin::Arg loc must return None"
            );
            // Follow `Origin::Arg` to the made token's own location.
            let mut made_loc = *loc;
            while let Origin::Arg { from, .. } = rec.origin(sm, made_loc) {
                made_loc = from;
            }
            let got_raw: Vec<(Loc, bool)> = rec
                .stringized_tokens(sm, made_loc)
                .unwrap_or_else(|| panic!("case {idx}: unwrapped loc returned None"))
                .collect();
            let (got_items, rebuilt) = reconstruct(sm, interner, lex_opts, &got_raw);
            let exp_items: Vec<(String, bool)> =
                exp_toks.iter().map(|&(s, b)| (s.to_owned(), b)).collect();
            assert_eq!(got_items, exp_items, "case {idx}: token/flag mismatch");
            assert_eq!(rebuilt, exp_lit, "case {idx}: reconstructed bytes mismatch");
        }
    });
}

/// [cpp.stringize]/2: long arguments (> 31 tokens, exercising the overflow
/// packed bitset) and two consecutive overflow stringizations (verifying bitset
/// slices do not bleed across entries).
#[test]
fn stringized_tokens_overflow_over_31_tokens() {
    // Build two 40-token arguments with distinct spacing patterns past index 31.
    let mut arg1 = String::new();
    let mut exp1: Vec<(&'static str, bool)> = Vec::new();
    let mut lit1 = String::from("\"");
    let mut arg2 = String::new();
    let mut exp2: Vec<(&'static str, bool)> = Vec::new();
    let mut lit2 = String::from("\"");
    for i in 0..40usize {
        let tok = if i % 2 == 0 { "a" } else { "+" };
        let sp1 = matches!(i, 1 | 30 | 31 | 32 | 39);
        let sp2 = matches!(i, 2 | 33 | 38);
        if sp1 {
            arg1.push(' ');
            lit1.push(' ');
        }
        arg1.push_str(tok);
        lit1.push_str(tok);
        exp1.push((tok, sp1));

        if sp2 {
            arg2.push(' ');
            lit2.push(' ');
        }
        arg2.push_str(tok);
        lit2.push_str(tok);
        exp2.push((tok, sp2));
    }
    lit1.push('"');
    lit2.push('"');
    let src =
        format!("#define S(x) #x\nconst char *x1 = S({arg1});\nconst char *x2 = S({arg2});\n");
    check_cases(&src, &[(&exp1, &lit1), (&exp2, &lit2)]);
}

/// Non-stringize locations (file, invalid, paste, builtin, `#embed`) and every
/// location on a `PpRecordScope::Structure` record return `None` cleanly.
#[test]
fn stringized_tokens_non_stringize_and_structure_scope() {
    let src = "\
#define S(x) #x
#define CAT(a, b) a##b
const char *s = S(a + b);
int CAT(v, 1) = __LINE__;
const unsigned char e[] = {
#embed \"e.bin\"
};
";
    let resolver = || MemoryResolver::new().with_resource("e.bin", &[7]);

    for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.pp_record = true;
        opts.pp_record_scope = scope;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(resolver()));
        pp.enter_main_file(main);
        let lex_opts = *pp.lex_options();
        let mut file_loc = Loc::INVALID;
        let mut str_loc = Loc::INVALID;
        let mut paste_loc = Loc::INVALID;
        let mut builtin_loc = Loc::INVALID;
        let mut embed_loc = Loc::INVALID;
        loop {
            let t = pp.next();
            if t.kind == TokKind::Eof {
                break;
            }
            let sp = kiln_lex::spelling(&sm, &t, &lex_opts).into_owned();
            if sm.is_macro_loc(t.span.lo) {
                match sp.as_str() {
                    r#""a + b""# => str_loc = t.span.lo,
                    "v1" => paste_loc = t.span.lo,
                    "4" => builtin_loc = t.span.lo,
                    "7" => embed_loc = t.span.lo,
                    _ => {}
                }
            } else if !file_loc.is_valid() {
                file_loc = t.span.lo;
            }
        }
        let rec = pp.record().unwrap();
        assert!(rec.stringized_tokens(&sm, Loc::INVALID).is_none());
        assert!(rec.stringized_tokens(&sm, file_loc).is_none());
        assert!(rec.stringized_tokens(&sm, paste_loc).is_none());
        assert!(rec.stringized_tokens(&sm, builtin_loc).is_none());
        assert!(rec.stringized_tokens(&sm, embed_loc).is_none());
        if scope == PpRecordScope::Structure {
            assert!(rec.stringized_tokens(&sm, str_loc).is_none());
        } else {
            let toks: Vec<_> = rec.stringized_tokens(&sm, str_loc).unwrap().collect();
            assert_eq!(toks.len(), 3);
        }
    }
}

/// WP-5043: a carried `Full` record is the original, fate logs included:
/// complete, and its encoding the original's byte for byte.
fn assert_carried_full(orig: &PpRecord, carried: &PpRecord) {
    assert_eq!(carried.gaps(), RecordFlags::default());
    assert!(to_bytes(orig) == to_bytes(carried), "carried record bytes differ");
}

/// Stringize space-before flags survive a `kiln_pp` snapshot round-trip (inline,
/// empty, all-false, `#__VA_OPT__`, and >31-token overflow in the prefix, plus
/// new stringizations in the main file) and are cleared cleanly when narrowing
/// `Full` -> `Structure`.
#[test]
fn stringized_tokens_pch_snapshot_roundtrip() {
    let mut long_arg = String::new();
    for i in 0..36usize {
        if matches!(i, 1 | 31 | 34) {
            long_arg.push(' ');
        }
        long_arg.push_str(if i % 2 == 0 { "p" } else { "+" });
    }
    let prefix = format!(
        "\
#define S(x) #x
#define VO(...) #__VA_OPT__(a + __VA_ARGS__)
const char *p1 = S( a  +b );
const char *p2 = S(a+b);
const char *p3 = S();
const char *p4 = VO(1, 2);
const char *p5 = S({long_arg});
"
    );
    let main = "\
const char *m1 = S(a/**/+b);
const char *m2 = VO(3,4);
";

    let run = |sm: &SourceManager, pp: &mut Preprocessor<'_, '_>| -> Vec<(Loc, String)> {
        let lex_opts = *pp.lex_options();
        let mut out = Vec::new();
        loop {
            let t = pp.next();
            if t.kind == TokKind::Eof {
                break;
            }
            if matches!(t.kind, TokKind::StringLit(_)) && sm.is_macro_loc(t.span.lo) {
                out.push((t.span.lo, kiln_lex::spelling(sm, &t, &lex_opts).into_owned()));
            }
        }
        out
    };

    // Producer: preprocess prefix, snapshot, then continue into main for reference.
    let interner1 = Interner::new();
    let sm1 = SourceManager::new();
    let engine1 = DiagEngine::new(&sm1, &DiagOptions::default(), MemorySink::new());
    let mut opts1 = PpOptions::new(Std::Cxx26);
    opts1.pp_record = true;
    let mut pp1 = Preprocessor::new(&sm1, &engine1, &interner1, opts1);
    let pf1 = sm1.add_virtual("prefix.h", prefix).unwrap();
    pp1.enter_main_file(pf1);
    let mut toks1 = run(&sm1, &mut pp1);
    pp1.end_main_file().unwrap();

    let mut w = Writer::new();
    pp1.snap_put(&mut w).unwrap();
    pp1.snap_put_record(&mut w);
    let snap_pp = w.into_bytes();
    let snap_interner = to_bytes(&interner1);
    let snap_sm = to_bytes(&sm1);

    let mf1 = sm1.add_virtual("t.cpp", main.to_owned()).unwrap();
    pp1.enter_next_main_file(mf1).unwrap();
    toks1.extend(run(&sm1, &mut pp1));
    let rec1 = pp1.record().unwrap();

    // Consumer (Full): restore snapshot and continue into main.
    let interner2: Interner = from_bytes(&snap_interner).unwrap();
    let sm2: SourceManager = from_bytes(&snap_sm).unwrap();
    let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
    let mut opts2 = PpOptions::new(Std::Cxx26);
    opts2.pp_record = true;
    let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, opts2);
    let mut r = Reader::new(&snap_pp);
    pp2.snap_restore(&mut r).unwrap();
    assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
    r.finish().unwrap();
    let mf2 = sm2.add_virtual("t.cpp", main.to_owned()).unwrap();
    pp2.enter_next_main_file(mf2).unwrap();
    let main_toks2 = run(&sm2, &mut pp2);
    let lex_opts2 = *pp2.lex_options();
    let rec2 = pp2.record().unwrap();

    assert_eq!(toks1.len(), 7);
    assert_eq!(main_toks2.len(), 2);
    assert_carried_full(rec1, rec2);

    // Verify every prefix and main stringized token matches on the restored record.
    for (idx, (loc, lit)) in toks1.iter().enumerate() {
        let a: Vec<(Loc, bool)> = rec1.stringized_tokens(&sm1, *loc).unwrap().collect();
        let b: Vec<(Loc, bool)> = rec2.stringized_tokens(&sm2, *loc).unwrap().collect();
        assert_eq!(a, b, "snapshot stringized_tokens mismatch at case {idx} ({lit})");
        let (_, rebuilt) = reconstruct(&sm2, &interner2, lex_opts2, &b);
        assert_eq!(&rebuilt, lit, "reconstructed literal mismatch after restore at case {idx}");
    }

    // Consumer (Structure): Full -> Structure narrows cleanly and returns None.
    let interner3: Interner = from_bytes(&snap_interner).unwrap();
    let sm3: SourceManager = from_bytes(&snap_sm).unwrap();
    let engine3 = DiagEngine::new(&sm3, &DiagOptions::default(), MemorySink::new());
    let mut opts3 = PpOptions::new(Std::Cxx26);
    opts3.pp_record = true;
    opts3.pp_record_scope = PpRecordScope::Structure;
    let mut pp3 = Preprocessor::new(&sm3, &engine3, &interner3, opts3);
    let mut r3 = Reader::new(&snap_pp);
    pp3.snap_restore(&mut r3).unwrap();
    assert_eq!(pp3.snap_restore_record(&mut r3).unwrap(), RecordCarry::Restored);
    r3.finish().unwrap();
    let rec3 = pp3.record().unwrap();
    assert_eq!(rec3.scope(), PpRecordScope::Structure);
    for (loc, _) in &toks1[..5] {
        assert!(rec3.stringized_tokens(&sm3, *loc).is_none());
    }
}

const OUTER_INNER_HDR: &str = "\
namespace old::detail { template <class T> int take(T &) { return 1; } }
int check(const char*,int,int);
#define INNER(v, m) check(#v, v, m)
#define OUTER(e, m) INNER(old::detail::take(e), m)
";

/// Preprocesses `main_src` with header `"t.h"` (`hdr_src`) under `PpRecordScope::Full`,
/// invoking `f` with `(sm, interner, lex_opts, record, received_locs, stringized_literals)`.
fn with_header<R>(
    hdr_src: &str,
    main_name: &str,
    main_src: &str,
    f: impl FnOnce(&SourceManager, &Interner, LexOptions, &PpRecord, &[Loc], &[(Loc, String)]) -> R,
) -> R {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual(main_name, main_src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx20);
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(MemoryResolver::new().with_header("t.h", hdr_src)));
    pp.enter_main_file(main);
    let lex_opts = *pp.lex_options();
    let mut received = Vec::new();
    let mut strings = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        received.push(t.span.lo);
        if matches!(t.kind, TokKind::StringLit(_)) && sm.is_macro_loc(t.span.lo) {
            let sp = kiln_lex::spelling(&sm, &t, &lex_opts).into_owned();
            strings.push((t.span.lo, sp));
        }
    }
    let rec = pp.record().expect("recording is on");
    assert!(rec.is_complete(), "gaps: {:?}", rec.gaps());
    f(&sm, &interner, lex_opts, rec, &received, &strings)
}

/// Reduced from real code (WP-5512): a call spelled in `OUTER`'s replacement list
/// (`old::detail::take(e)`) and forwarded to `INNER` where `#v` stringizes it,
/// both in an ordinary function (`m.cpp`) and in a function template (`b.cpp`).
///
/// Pins:
/// - `PpRecord::stringized_tokens`: all 8 tokens `old :: detail :: take ( x )`
///   with `space_before == false`, spelling locations in `t.h` line 4 (body) or
///   the call site (arg `x`), and exact `Origin::Body` / `Origin::Arg` into `OUTER`.
/// - `PpRecord::fates` (at the entered inclusion-range location) and
///   `PpRecord::fates_of_copy`: BOTH `Stringized { made }` and `Delivered { at }`
///   for every `OUTER` body token and for the argument token `x`.
/// - Both sides of the `fates` location contract: inclusion-range
///   `sm.spelling_loc(tloc)` (== `sm.unique_file_loc`) yields both fates;
///   buffer-range `sm.loc(hdr_file, off)` yields `[(None, Fate::Unrecorded)]`;
///   macro location `tloc` yields empty `[]` from `fates` while `fates_of_copy`
///   yields `[Stringized, Delivered]`.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins all 8 stringized tokens, origins, fates, and location contract"
)]
fn outer_body_stringized_by_inner_origins_and_fates() {
    let cases = [
        ("m.cpp", "#include \"t.h\"\nint run(int x){ return OUTER(x, 1); }\n", 2u32, 24u32, 30u32),
        (
            "b.cpp",
            "#include \"t.h\"\ntemplate<class T> int use(T x){ return OUTER(x, 1); }\ntemplate int use<int>(int);\n",
            2u32,
            40u32,
            46u32,
        ),
    ];

    for (main_name, main_src, call_line, call_col, arg_col) in cases {
        with_header(
            OUTER_INNER_HDR,
            main_name,
            main_src,
            |sm, interner, lex_opts, rec, received, strings| {
                assert_eq!(strings.len(), 1, "{main_name}: expected 1 stringized literal");
                let (made_loc, ref lit) = strings[0];
                assert_eq!(lit, "\"old::detail::take(x)\"", "{main_name}");

                let toks: Vec<(Loc, bool)> = rec
                    .stringized_tokens(sm, made_loc)
                    .expect("stringized_tokens present")
                    .collect();
                let (rebuilt_items, rebuilt_lit) = reconstruct(sm, interner, lex_opts, &toks);
                assert_eq!(rebuilt_lit, "\"old::detail::take(x)\"", "{main_name}");
                let expected_texts = ["old", "::", "detail", "::", "take", "(", "x", ")"];
                assert_eq!(toks.len(), expected_texts.len(), "{main_name}");
                for (i, (&exp_text, (got_text, sp_before))) in
                    expected_texts.iter().zip(&rebuilt_items).enumerate()
                {
                    assert_eq!(got_text, exp_text, "{main_name}[{i}]");
                    assert!(!sp_before, "{main_name}[{i}] expected space_before=false");
                }

                // First token gives OUTER's ExpIx and t.h's FileId.
                let Origin::Body { exp: outer_exp, tok: first_tok } = rec.origin(sm, toks[0].0)
                else {
                    panic!("{main_name}: expected Origin::Body for `old`");
                };
                assert_eq!(first_tok, 2, "{main_name}: `old` is tok 2 in OUTER's replacement list");
                // Verify outer_exp's definition is OUTER (at t.h line 4, not INNER at line 3)
                // and its outermost expansion site is main_name:call_line:call_col.
                let outer_def_lc = sm.line_col(rec.def(rec.exp(outer_exp).def).hash).unwrap();
                assert!(
                    sm.file_name(outer_def_lc.file).ends_with("t.h") && outer_def_lc.line == 4,
                    "{main_name}: expected outer_exp def to be OUTER at t.h:4, got {}:{}:{}",
                    sm.file_name(outer_def_lc.file),
                    outer_def_lc.line,
                    outer_def_lc.col
                );
                let exp_lc = sm.line_col(sm.expansion_loc(toks[0].0)).unwrap();
                assert_eq!((exp_lc.line, exp_lc.col), (call_line, call_col), "{main_name}");

                // Expected spelling columns in t.h line 4 for body tokens, and call_line:arg_col for `x`.
                let expected_cols: &[(bool, u32, u32)] = &[
                    (true, 4, 27),               // old (tok 2)
                    (true, 4, 30),               // ::  (tok 3)
                    (true, 4, 32),               // detail (tok 4)
                    (true, 4, 38),               // ::  (tok 5)
                    (true, 4, 40),               // take (tok 6)
                    (true, 4, 44),               // (   (tok 7)
                    (false, call_line, arg_col), // x (arg 0, use_tok 8)
                    (true, 4, 46),               // )   (tok 9)
                ];

                for (i, (&(tloc, _), &(is_body, want_line, want_col))) in
                    toks.iter().zip(expected_cols).enumerate()
                {
                    let sp = sm.spelling_loc(tloc);
                    let lc = sm.line_col(sp).unwrap();
                    assert_eq!(
                        (lc.line, lc.col),
                        (want_line, want_col),
                        "{main_name}[{i}] spelling"
                    );
                    let file_name = sm.file_name(lc.file);
                    if is_body {
                        assert!(
                            file_name.ends_with("t.h"),
                            "{main_name}[{i}] expected t.h, got {file_name}"
                        );
                        let want_tok = if i < 6 { (i + 2) as u32 } else { 9 };
                        assert_eq!(
                            rec.origin(sm, tloc),
                            Origin::Body { exp: outer_exp, tok: want_tok },
                            "{main_name}[{i}] origin"
                        );
                    } else {
                        assert!(
                            file_name.ends_with(main_name),
                            "{main_name}[{i}] expected {main_name}, got {file_name}"
                        );
                        assert_eq!(
                            rec.origin(sm, tloc),
                            Origin::Arg {
                                exp: outer_exp,
                                arg: 0,
                                use_tok: 8,
                                from: sp,
                                index: Some(0),
                            },
                            "{main_name}[{i}] origin"
                        );
                    }

                    // Right Loc for `fates`: inclusion-range spelling Loc (equals `unique_file_loc`).
                    let (fid, off) = sm.offset_of(sp).unwrap();
                    assert_eq!(
                        sm.unique_file_loc(fid, off),
                        Some(sp),
                        "{main_name}[{i}] unique_file_loc"
                    );
                    let fs: Vec<_> = rec.fates(sm, sp).collect();
                    let want_exp = if is_body { Some(outer_exp) } else { None };
                    assert_eq!(fs.len(), 2, "{main_name}[{i}] expected 2 fates, got {fs:?}");
                    assert_eq!(
                        fs[0],
                        (want_exp, Fate::Stringized { made: made_loc }),
                        "{main_name}[{i}]"
                    );
                    match fs[1] {
                        (e, Fate::Delivered { at }) => {
                            assert_eq!(e, want_exp, "{main_name}[{i}] delivered exp");
                            assert_eq!(
                                sm.spelling_loc(at),
                                sp,
                                "{main_name}[{i}] delivered spelling"
                            );
                        }
                        other => panic!("{main_name}[{i}] expected Delivered, got {other:?}"),
                    }

                    // `fates_of_copy` on the macro Loc answers the exact same [Stringized, Delivered] pair.
                    let fc: Vec<_> = rec.fates_of_copy(sm, tloc).collect();
                    assert_eq!(fc.len(), 2, "{main_name}[{i}] fates_of_copy: {fc:?}");
                    assert_eq!(fc[0], Fate::Stringized { made: made_loc }, "{main_name}[{i}]");
                    assert_eq!(fc[1], fs[1].1, "{main_name}[{i}] fates_of_copy delivered");

                    // Wrong Loc #1: macro Loc passed to `fates` returns empty `[]`.
                    assert!(
                        rec.fates(sm, tloc).next().is_none(),
                        "{main_name}[{i}] macro Loc to fates must be empty"
                    );

                    // Wrong Loc #2 (for included header tokens): buffer-range `sm.loc(fid, off)`
                    // differs from the entered inclusion-range `sp` and returns `[(None, Unrecorded)]`.
                    if is_body {
                        let buf_loc = sm.loc(fid, off);
                        assert_ne!(
                            buf_loc, sp,
                            "{main_name}[{i}] buffer range must differ from inclusion range"
                        );
                        let wrong_fs: Vec<_> = rec.fates(sm, buf_loc).collect();
                        assert_eq!(
                            wrong_fs,
                            vec![(None, Fate::Unrecorded)],
                            "{main_name}[{i}] buffer-range Loc to fates"
                        );
                    }
                }

                // Closed-world check (F1): zero mismatches, zero unrecorded tokens.
                let check = rec.check_fates(sm, received);
                assert!(
                    check.mismatches.is_empty(),
                    "{main_name}: mismatches={:?}",
                    check.mismatches
                );
                assert_eq!(check.unrecorded, 0, "{main_name}: unrecorded={}", check.unrecorded);
            },
        );
    }
}

/// Variants of the `OUTER` -> `INNER` stringized-body-call shape (WP-5512):
/// 1. `OUTER` called twice with different arguments (`x`, `y`): two expansions,
///    each body token's `fates` yields 4 entries (two `Stringized` + `Delivered`
///    pairs) and `fates_of_copy` isolates each expansion's single pair.
/// 2. `OUTER`'s argument is itself a macro call (`#define ARG(z) z`): the
///    pre-expanded argument token carries `Origin::Arg` into `OUTER` and retains
///    its spelling at the call site, with both `Stringized` and `Delivered` fates.
/// 3. Three levels of forwarding (`WRAP` -> `OUTER` -> `INNER`): `OUTER`'s body
///    tokens still carry `Origin::Body` into `OUTER`, `x` carries `Origin::Arg`
///    into `OUTER` with `from` in `WRAP`'s expansion (origin `Arg` into `WRAP`),
///    and both `Stringized` and `Delivered` fates hold for body and argument tokens.
/// 4. PCH snapshot carrying `t.h` (`#define INNER` and `#define OUTER` restored
///    from snapshot): `stringized_tokens` and `origin` match the non-PCH compile.
#[test]
#[allow(clippy::too_many_lines, reason = "pins all four preprocessor-record variants together")]
fn outer_body_stringized_by_inner_variants() {
    // Variant 1: OUTER called twice with different arguments.
    {
        let main_src =
            "#include \"t.h\"\nint run(int x, int y){ return OUTER(x, 1) + OUTER(y, 2); }\n";
        with_header(
            OUTER_INNER_HDR,
            "twice.cpp",
            main_src,
            |sm, interner, lex_opts, rec, received, strings| {
                assert_eq!(strings.len(), 2);
                assert_eq!(strings[0].1, "\"old::detail::take(x)\"");
                assert_eq!(strings[1].1, "\"old::detail::take(y)\"");
                let toks0: Vec<_> = rec.stringized_tokens(sm, strings[0].0).unwrap().collect();
                let toks1: Vec<_> = rec.stringized_tokens(sm, strings[1].0).unwrap().collect();
                let Origin::Body { exp: exp0, tok: 2 } = rec.origin(sm, toks0[0].0) else {
                    panic!("expected Body tok 2 for call 0");
                };
                let Origin::Body { exp: exp1, tok: 2 } = rec.origin(sm, toks1[0].0) else {
                    panic!("expected Body tok 2 for call 1");
                };
                assert_ne!(exp0, exp1);
                // Every OUTER body token has 4 fates: Stringized+Delivered for exp0, then exp1.
                for i in [0usize, 1, 2, 3, 4, 5, 7] {
                    let sp = sm.spelling_loc(toks0[i].0);
                    assert_eq!(sp, sm.spelling_loc(toks1[i].0));
                    let fs: Vec<_> = rec.fates(sm, sp).collect();
                    assert_eq!(fs.len(), 4, "twice body[{i}]: {fs:?}");
                    assert_eq!(fs[0], (Some(exp0), Fate::Stringized { made: strings[0].0 }));
                    assert!(matches!(fs[1], (Some(e), Fate::Delivered { .. }) if e == exp0));
                    assert_eq!(fs[2], (Some(exp1), Fate::Stringized { made: strings[1].0 }));
                    assert!(matches!(fs[3], (Some(e), Fate::Delivered { .. }) if e == exp1));
                    // `fates_of_copy` isolates each expansion's copy to its own 2 fates.
                    let fc0: Vec<_> = rec.fates_of_copy(sm, toks0[i].0).collect();
                    let fc1: Vec<_> = rec.fates_of_copy(sm, toks1[i].0).collect();
                    assert_eq!(fc0.len(), 2);
                    assert_eq!(fc0[0], Fate::Stringized { made: strings[0].0 });
                    assert!(matches!(fc0[1], Fate::Delivered { .. }));
                    assert_eq!(fc1.len(), 2);
                    assert_eq!(fc1[0], Fate::Stringized { made: strings[1].0 });
                    assert!(matches!(fc1[1], Fate::Delivered { .. }));
                }
                // Argument tokens `x` and `y` each have their own Origin::Arg and 2 fates.
                for (toks, exp, made, want_name) in
                    [(&toks0, exp0, strings[0].0, "x"), (&toks1, exp1, strings[1].0, "y")]
                {
                    let arg_loc = toks[6].0;
                    assert_eq!(lex_token_at(sm, interner, arg_loc, lex_opts).1, want_name);
                    let sp = sm.spelling_loc(arg_loc);
                    assert_eq!(
                        rec.origin(sm, arg_loc),
                        Origin::Arg { exp, arg: 0, use_tok: 8, from: sp, index: Some(0) }
                    );
                    let fs: Vec<_> = rec.fates(sm, sp).collect();
                    assert_eq!(fs.len(), 2);
                    assert_eq!(fs[0], (None, Fate::Stringized { made }));
                    assert!(matches!(fs[1], (None, Fate::Delivered { .. })));
                }
                let check = rec.check_fates(sm, received);
                assert!(check.mismatches.is_empty());
                assert_eq!(check.unrecorded, 0);
            },
        );
    }

    // Variant 2: OUTER's argument is itself a macro call (`ARG(x)` -> `x`).
    {
        let main_src = "\
#include \"t.h\"
#define ARG(z) z
int run(int x){ return OUTER(ARG(x), 1); }
";
        with_header(
            OUTER_INNER_HDR,
            "arg_macro.cpp",
            main_src,
            |sm, interner, lex_opts, rec, received, strings| {
                assert_eq!(strings.len(), 1);
                assert_eq!(strings[0].1, "\"old::detail::take(x)\"");
                let made = strings[0].0;
                let toks: Vec<_> = rec.stringized_tokens(sm, made).unwrap().collect();
                let (items, rebuilt) = reconstruct(sm, interner, lex_opts, &toks);
                assert_eq!(rebuilt, "\"old::detail::take(x)\"");
                assert_eq!(items.len(), 8);
                let Origin::Body { exp: outer_exp, tok: 2 } = rec.origin(sm, toks[0].0) else {
                    panic!("expected Body tok 2 for `old`");
                };
                let Origin::Arg { exp, arg: 0, use_tok: 8, from, index: None } =
                    rec.origin(sm, toks[6].0)
                else {
                    panic!(
                        "expected Origin::Arg into OUTER for `x`, got {:?}",
                        rec.origin(sm, toks[6].0)
                    );
                };
                assert_eq!(exp, outer_exp);
                let Origin::Arg { exp: arg_exp, arg: 0, use_tok: 0, from: call_x, index: Some(0) } =
                    rec.origin(sm, from)
                else {
                    panic!(
                        "expected Origin::Arg into ARG for `from`, got {:?}",
                        rec.origin(sm, from)
                    );
                };
                assert_ne!(arg_exp, outer_exp);
                assert_eq!(sm.spelling_loc(toks[6].0), call_x);
                let fs_x: Vec<_> = rec.fates(sm, call_x).collect();
                assert_eq!(fs_x.len(), 2, "arg_macro x fates: {fs_x:?}");
                assert_eq!(fs_x[0], (None, Fate::Stringized { made }));
                assert!(matches!(fs_x[1], (None, Fate::Delivered { .. })));
                let fs_take: Vec<_> = rec.fates(sm, sm.spelling_loc(toks[4].0)).collect();
                assert_eq!(fs_take.len(), 2);
                assert_eq!(fs_take[0], (Some(outer_exp), Fate::Stringized { made }));
                assert!(matches!(fs_take[1], (Some(e), Fate::Delivered { .. }) if e == outer_exp));
                let check = rec.check_fates(sm, received);
                assert!(check.mismatches.is_empty());
                assert_eq!(check.unrecorded, 0);
            },
        );
    }

    // Variant 3: Three levels of forwarding (`WRAP` -> `OUTER` -> `INNER`).
    {
        let hdr = format!("{OUTER_INNER_HDR}#define WRAP(e, m) OUTER(e, m)\n");
        let main_src = "#include \"t.h\"\nint run(int x){ return WRAP(x, 1); }\n";
        with_header(
            &hdr,
            "three_level.cpp",
            main_src,
            |sm, interner, lex_opts, rec, received, strings| {
                assert_eq!(strings.len(), 1);
                assert_eq!(strings[0].1, "\"old::detail::take(x)\"");
                let made = strings[0].0;
                let toks: Vec<_> = rec.stringized_tokens(sm, made).unwrap().collect();
                let (_, rebuilt) = reconstruct(sm, interner, lex_opts, &toks);
                assert_eq!(rebuilt, "\"old::detail::take(x)\"");
                let Origin::Body { exp: outer_exp, tok: 2 } = rec.origin(sm, toks[0].0) else {
                    panic!("expected Body tok 2 for `old`");
                };
                let Origin::Arg { exp, arg: 0, use_tok: 8, from: wrap_copy, index: Some(0) } =
                    rec.origin(sm, toks[6].0)
                else {
                    panic!("expected Origin::Arg into OUTER, got {:?}", rec.origin(sm, toks[6].0));
                };
                assert_eq!(exp, outer_exp);
                let Origin::Arg { exp: wrap_exp, arg: 0, from: written_x, index: Some(0), .. } =
                    rec.origin(sm, wrap_copy)
                else {
                    panic!("expected Origin::Arg into WRAP, got {:?}", rec.origin(sm, wrap_copy));
                };
                assert_ne!(wrap_exp, outer_exp);
                assert_eq!(sm.spelling_loc(toks[6].0), written_x);
                for i in [0usize, 1, 2, 3, 4, 5, 7] {
                    let sp = sm.spelling_loc(toks[i].0);
                    let fs: Vec<_> = rec.fates(sm, sp).collect();
                    assert_eq!(fs.len(), 2, "three_level body[{i}]: {fs:?}");
                    assert_eq!(fs[0], (Some(outer_exp), Fate::Stringized { made }));
                    assert!(matches!(fs[1], (Some(e), Fate::Delivered { .. }) if e == outer_exp));
                }
                let fs_x: Vec<_> = rec.fates(sm, written_x).collect();
                assert_eq!(fs_x.len(), 2, "three_level x: {fs_x:?}");
                assert_eq!(fs_x[0], (None, Fate::Stringized { made }));
                assert!(matches!(fs_x[1], (None, Fate::Delivered { .. })));
                let check = rec.check_fates(sm, received);
                assert!(check.mismatches.is_empty());
                assert_eq!(check.unrecorded, 0);
            },
        );
    }

    // Variant 4: PCH snapshot carrying `t.h` macros (`INNER`, `OUTER`).
    {
        let main =
            "template<class T> int use(T x){ return OUTER(x, 1); }\ntemplate int use<int>(int);\n";
        let interner1 = Interner::new();
        let sm1 = SourceManager::new();
        let pf1 = sm1.add_virtual("t.h", OUTER_INNER_HDR.to_owned()).unwrap();
        let engine1 = DiagEngine::new(&sm1, &DiagOptions::default(), MemorySink::new());
        let mut opts1 = PpOptions::new(Std::Cxx20);
        opts1.pp_record = true;
        let mut pp1 = Preprocessor::new(&sm1, &engine1, &interner1, opts1);
        pp1.enter_main_file(pf1);
        while pp1.next().kind != TokKind::Eof {}
        pp1.end_main_file().unwrap();

        let mut w = Writer::new();
        pp1.snap_put(&mut w).unwrap();
        pp1.snap_put_record(&mut w);
        let snap_pp = w.into_bytes();
        let snap_interner = to_bytes(&interner1);
        let snap_sm = to_bytes(&sm1);

        let interner2: Interner = from_bytes(&snap_interner).unwrap();
        let sm2: SourceManager = from_bytes(&snap_sm).unwrap();
        let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
        let mut opts2 = PpOptions::new(Std::Cxx20);
        opts2.pp_record = true;
        let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, opts2);
        let mut r = Reader::new(&snap_pp);
        pp2.snap_restore(&mut r).unwrap();
        assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
        r.finish().unwrap();
        let mf2 = sm2.add_virtual("b.cpp", main.to_owned()).unwrap();
        pp2.enter_next_main_file(mf2).unwrap();
        let lex_opts2 = *pp2.lex_options();
        let mut strings2 = Vec::new();
        loop {
            let t = pp2.next();
            if t.kind == TokKind::Eof {
                break;
            }
            if matches!(t.kind, TokKind::StringLit(_)) && sm2.is_macro_loc(t.span.lo) {
                let sp = kiln_lex::spelling(&sm2, &t, &lex_opts2).into_owned();
                strings2.push((t.span.lo, sp));
            }
        }
        let rec2 = pp2.record().unwrap();
        assert_eq!(strings2.len(), 1);
        assert_eq!(strings2[0].1, "\"old::detail::take(x)\"");
        let made = strings2[0].0;
        let toks: Vec<_> = rec2.stringized_tokens(&sm2, made).unwrap().collect();
        let (_, rebuilt) = reconstruct(&sm2, &interner2, lex_opts2, &toks);
        assert_eq!(rebuilt, "\"old::detail::take(x)\"");
        let Origin::Body { exp: outer_exp, tok: 2 } = rec2.origin(&sm2, toks[0].0) else {
            panic!("PCH: expected Origin::Body tok 2 for `old`");
        };
        for (i, &(tloc, _)) in toks.iter().enumerate().take(6) {
            assert_eq!(
                rec2.origin(&sm2, tloc),
                Origin::Body { exp: outer_exp, tok: (i + 2) as u32 },
                "PCH body[{i}]"
            );
        }
        let sp_x = sm2.spelling_loc(toks[6].0);
        assert_eq!(
            rec2.origin(&sm2, toks[6].0),
            Origin::Arg { exp: outer_exp, arg: 0, use_tok: 8, from: sp_x, index: Some(0) },
            "PCH arg x"
        );
        assert_eq!(
            rec2.origin(&sm2, toks[7].0),
            Origin::Body { exp: outer_exp, tok: 9 },
            "PCH body[7]"
        );
        // Written `x` in main file still reports BOTH Stringized and Delivered fates after PCH restore.
        let fs_x: Vec<_> = rec2.fates(&sm2, sp_x).collect();
        assert_eq!(fs_x.len(), 2, "PCH x fates: {fs_x:?}");
        assert_eq!(fs_x[0], (None, Fate::Stringized { made }));
        assert!(matches!(fs_x[1], (None, Fate::Delivered { .. })));
    }
}
