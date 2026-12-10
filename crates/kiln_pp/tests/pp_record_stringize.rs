//! Client API tests for WP-3720: `PpRecord::stringized_tokens`, exposing each
//! token of a stringized argument (`#x` or `#__VA_OPT__( )`) with the exact
//! white-space-before flag the preprocessor's stringizer used ([cpp.stringize]/2).
//!
//! Expected string literal bytes are verified against `clang++-19 -std=c++26 -E -P`.
#![forbid(unsafe_code)]

use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, LexOptions, Lexer, Std, TokKind};
use kiln_pp::{
    MadeKind, MemoryResolver, Origin, PpOptions, PpRecord, PpRecordScope, Preprocessor,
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

/// WP-5024: a carried `Full` record is the original plus `RESTORED` (the
/// prefix's fate logs are not carried): one bit of the encoding differs.
fn assert_carried_full(orig: &PpRecord, carried: &PpRecord) {
    assert_eq!(carried.gaps(), RecordFlags::RESTORED);
    let (o, c) = (to_bytes(orig), to_bytes(carried));
    let diff: Vec<u8> = o.iter().zip(&c).filter(|(x, y)| x != y).map(|(x, y)| x ^ y).collect();
    assert!(o.len() == c.len() && diff == [1], "carried record bytes differ");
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
