//! Tests for `PpRecord::invalid_paste_row` (spec/pp.md "Preprocessing record",
//! WP-5496): linking `DiagId::pp_paste_invalid_token` (`MadeKind::InvalidPaste`)
//! to its paired invalid `MadeKind::Paste` row and operand origins.
#![forbid(unsafe_code)]

mod common;

use common::PREDEFINES;
use kiln_diag::{DiagEngine, DiagId, DiagOptions, Diagnostic, MemorySink};
use kiln_lex::{CStd, Interner, Std, TokKind};
use kiln_pp::{MadeKind, MemoryResolver, Origin, PpOptions, PpRecord, PpRecordScope, Preprocessor};
use kiln_snap::{from_bytes, to_bytes};
use kiln_source::{Loc, SourceManager};

struct RunResult {
    sm: SourceManager,
    rec: PpRecord,
    diags: Vec<Diagnostic>,
    toks: Vec<(Loc, String)>,
}

fn run_pp(
    src: &str,
    headers: MemoryResolver,
    std: Std,
    c: Option<CStd>,
    scope: PpRecordScope,
    configure_diag: impl FnOnce(&mut DiagOptions),
) -> RunResult {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let sink = MemorySink::new();
    let mut diag_opts = DiagOptions::default();
    configure_diag(&mut diag_opts);
    let engine = DiagEngine::new(&sm, &diag_opts, sink.clone());
    let mut opts = PpOptions::new(std);
    opts.c = c;
    PREDEFINES.clone_into(&mut opts.predefines);
    opts.reproducible_time = Some(("Jan  1 2000".to_owned(), "00:00:00".to_owned()));
    opts.pp_record = true;
    opts.pp_record_scope = scope;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(headers));
    pp.enter_main_file(main);
    let mut toks = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        toks.push((t.span.lo, kiln_lex::spelling(&sm, &t, pp.lex_options()).into_owned()));
    }
    let rec = *pp.take_record().expect("recording is on");
    drop(pp);
    drop(engine);
    let diags = sink.diagnostics();
    RunResult { sm, rec, diags, toks }
}

fn run_cxx20(src: &str) -> RunResult {
    run_pp(src, MemoryResolver::new(), Std::Cxx20, None, PpRecordScope::Full, |_| {})
}

fn paste_diags(diags: &[Diagnostic]) -> Vec<&Diagnostic> {
    diags.iter().filter(|d| d.id == Some(DiagId::pp_paste_invalid_token)).collect()
}

fn spell_tok(sm: &SourceManager, loc: Loc) -> String {
    let sp = sm.spelling_loc(loc);
    let (f, off) = sm.offset_of(sp).expect("spelling offset");
    let rest = &sm.text(f)[off as usize..];
    if rest.starts_with("::") {
        return "::".to_owned();
    }
    if rest.starts_with("##") {
        return "##".to_owned();
    }
    if let Some(c) = rest.chars().next()
        && !c.is_ascii_alphanumeric()
        && c != '_'
    {
        return c.to_string();
    }
    let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(rest.len());
    rest[..end].to_owned()
}

fn arg_text(sm: &SourceManager, rec: &PpRecord, mut loc: Loc) -> Option<String> {
    let mut outermost_arg = None;
    while let Origin::Arg { exp, arg, from, .. } = rec.origin(sm, loc) {
        outermost_arg = Some((exp, arg));
        loc = from;
    }
    let (exp, arg) = outermost_arg?;
    let a = rec.args(exp).nth(arg as usize)?;
    let (f, lo) = sm.offset_of(sm.spelling_loc(a.span.lo))?;
    let (_, hi) = sm.offset_of(sm.spelling_loc(a.span.hi))?;
    Some(sm.text(f)[lo as usize..hi as usize].to_owned())
}

/// (1) Reduced repro: `DROP(prefix_ ## x) x` with `USE(::n::X)` and clean
/// control `USE(X)`.
#[test]
fn repro_reaches_both_operands_and_argument_range() {
    let src = "\
#define DROP(...)
#define USE(x) DROP(prefix_ ## x) x
namespace n { struct X {}; }
using T = USE(::n::X);
";
    let r = run_cxx20(src);
    let pds = paste_diags(&r.diags);
    assert_eq!(pds.len(), 1, "diags={:?}", r.diags);
    let diag_loc = pds[0].span.lo;

    // The diagnostic's own entry is `InvalidPaste` with no operands.
    let inv = r.rec.made(&r.sm, diag_loc).expect("InvalidPaste entry");
    assert_eq!(inv.kind, MadeKind::InvalidPaste);
    assert!(inv.operands.is_empty());

    // Both byte offsets inside the 2-byte `##` entry resolve to the paired invalid `Paste` row.
    let row = r.rec.invalid_paste_row(&r.sm, diag_loc).expect("paired Paste row");
    assert_eq!(r.rec.invalid_paste_row(&r.sm, diag_loc.with_offset(1)), Some(row));
    assert_eq!(row.kind, MadeKind::Paste);
    assert!(row.invalid);
    assert_eq!(row.exp, inv.exp);
    assert_eq!(r.rec.made_text(&r.sm, row.base), Some("prefix_"));
    assert_eq!(row.operands.len(), 2);

    // Left operand: body token `prefix_`.
    assert!(
        matches!(r.rec.origin(&r.sm, row.operands[0]), Origin::Body { exp, .. } if Some(exp) == inv.exp)
    );
    assert_eq!(spell_tok(&r.sm, row.operands[0]), "prefix_");

    // Right operand: macro argument token `::`, whose argument range in the call is `::n::X`.
    assert!(
        matches!(r.rec.origin(&r.sm, row.operands[1]), Origin::Arg { exp, arg: 0, .. } if Some(exp) == inv.exp)
    );
    assert_eq!(spell_tok(&r.sm, row.operands[1]), "::");
    assert_eq!(arg_text(&r.sm, &r.rec, row.operands[1]).as_deref(), Some("::n::X"));

    // Clean control: `USE(X)` produces no invalid-paste diagnostic and `invalid_paste_row` returns None.
    let clean = "\
#define DROP(...)
#define USE(x) DROP(prefix_ ## x) x
struct X {};
using T = USE(X);
";
    let rc = run_cxx20(clean);
    assert!(paste_diags(&rc.diags).is_empty());
    for base in rc.rec.mades() {
        assert!(rc.rec.invalid_paste_row(&rc.sm, base).is_none());
    }
}

/// (2) Chain `a ## x ## b`: first paste invalid, second paste invalid in a
/// single chain, and second paste whose left operand was made by an earlier
/// paste macro.
#[test]
fn chained_pastes_first_second_and_prior_made_operand() {
    // First paste invalid: `a ## ::` fails, then `:: ## b` also fails — two
    // distinct diagnostics, each linked to its own Paste row.
    let first_bad = "\
#define M(x) a ## x ## b
int u = M(::);
";
    let r = run_cxx20(first_bad);
    let pds = paste_diags(&r.diags);
    assert_eq!(pds.len(), 2, "diags={:?}", r.diags);
    let row0 = r.rec.invalid_paste_row(&r.sm, pds[0].span.lo).expect("first invalid paste");
    let row1 = r.rec.invalid_paste_row(&r.sm, pds[1].span.lo).expect("second invalid paste");
    assert_ne!(row0.base, row1.base);
    let ops0: Vec<_> = row0.operands.iter().map(|&o| spell_tok(&r.sm, o)).collect();
    let ops1: Vec<_> = row1.operands.iter().map(|&o| spell_tok(&r.sm, o)).collect();
    assert_eq!(ops0, ["a", "::"]);
    assert_eq!(ops1, ["::", "b"]);
    assert_eq!(r.rec.made_text(&r.sm, row0.base), Some("a"));
    assert_eq!(r.rec.made_text(&r.sm, row1.base), Some("::"));

    // Second paste invalid in one chain (`a ## b` succeeds -> `ab`, then
    // `ab ## ::` fails): one Paste row with all 3 operands `[a, b, ::]` and
    // text `"ab"`.
    let second_bad_chain = "\
#define M(x) a ## x ## ::
int u = M(b);
";
    let r2 = run_cxx20(second_bad_chain);
    let pds2 = paste_diags(&r2.diags);
    assert_eq!(pds2.len(), 1, "diags={:?}", r2.diags);
    let row = r2.rec.invalid_paste_row(&r2.sm, pds2[0].span.lo).expect("chain invalid paste");
    let ops: Vec<_> = row.operands.iter().map(|&o| spell_tok(&r2.sm, o)).collect();
    assert_eq!(ops, ["a", "b", "::"]);
    assert_eq!(r2.rec.made_text(&r2.sm, row.base), Some("ab"));

    // Earlier paste made the left operand of a second paste that fails:
    // following `Origin::Arg` from `operands[0]` reaches the first paste's
    // `MadeKind::Paste` row (`XQ` pre-expands `P(a, b)` before `Q` pastes).
    let prior_made = "\
#define P(a, b) a ## b
#define Q(x, y) x ## y
#define XQ(x, y) Q(x, y)
int u = XQ(P(a, b), ::);
";
    let r3 = run_cxx20(prior_made);
    let pds3 = paste_diags(&r3.diags);
    assert_eq!(pds3.len(), 1, "diags={:?}", r3.diags);
    let row = r3.rec.invalid_paste_row(&r3.sm, pds3[0].span.lo).expect("Q invalid paste");
    assert_eq!(row.operands.len(), 2);
    let mut left = row.operands[0];
    while let Origin::Arg { from, .. } = r3.rec.origin(&r3.sm, left) {
        left = from;
    }
    let first_paste = r3.rec.made(&r3.sm, left).expect("left operand came from P's paste");
    assert_eq!(first_paste.kind, MadeKind::Paste);
    assert!(!first_paste.invalid);
    assert_eq!(r3.rec.made_text(&r3.sm, first_paste.base), Some("ab"));
    let first_ops: Vec<_> = first_paste.operands.iter().map(|&o| spell_tok(&r3.sm, o)).collect();
    assert_eq!(first_ops, ["a", "b"]);
    assert_eq!(spell_tok(&r3.sm, row.operands[1]), "::");
}

/// (3) & (4) Multiple `##` in one body: valid+invalid, invalid+valid,
/// valid+invalid+valid (middle invalid), and two invalid pastes in one expansion.
#[test]
fn multiple_pastes_in_one_body_bind_to_their_own_row() {
    let valid_then_invalid = "\
#define M(x, y) a ## x  b ## y
int u = M(1, ::);
";
    let r = run_cxx20(valid_then_invalid);
    let pds = paste_diags(&r.diags);
    assert_eq!(pds.len(), 1);
    let row = r.rec.invalid_paste_row(&r.sm, pds[0].span.lo).unwrap();
    let ops: Vec<_> = row.operands.iter().map(|&o| spell_tok(&r.sm, o)).collect();
    assert_eq!(ops, ["b", "::"]);

    let invalid_then_valid = "\
#define M(x, y) a ## x  b ## y
int u = M(::, 2);
";
    let r = run_cxx20(invalid_then_valid);
    let pds = paste_diags(&r.diags);
    assert_eq!(pds.len(), 1);
    let row = r.rec.invalid_paste_row(&r.sm, pds[0].span.lo).unwrap();
    let ops: Vec<_> = row.operands.iter().map(|&o| spell_tok(&r.sm, o)).collect();
    assert_eq!(ops, ["a", "::"]);

    // Three pastes in one body, middle one invalid.
    let middle_invalid = "\
#define M(x, y, z) a ## x  b ## y  c ## z
int u = M(1, +, 3);
";
    let r = run_cxx20(middle_invalid);
    let pds = paste_diags(&r.diags);
    assert_eq!(pds.len(), 1);
    let row = r.rec.invalid_paste_row(&r.sm, pds[0].span.lo).unwrap();
    let ops: Vec<_> = row.operands.iter().map(|&o| spell_tok(&r.sm, o)).collect();
    assert_eq!(ops, ["b", "+"]);

    // Two invalid pastes in one expansion.
    let two_invalid = "\
#define M(x, y) p_ ## x  q_ ## y
int u = M(::, +);
";
    let r = run_cxx20(two_invalid);
    let pds = paste_diags(&r.diags);
    assert_eq!(pds.len(), 2);
    let row0 = r.rec.invalid_paste_row(&r.sm, pds[0].span.lo).unwrap();
    let row1 = r.rec.invalid_paste_row(&r.sm, pds[1].span.lo).unwrap();
    assert_ne!(row0.base, row1.base);
    assert_eq!(row0.exp, row1.exp);
    let ops0: Vec<_> = row0.operands.iter().map(|&o| spell_tok(&r.sm, o)).collect();
    let ops1: Vec<_> = row1.operands.iter().map(|&o| spell_tok(&r.sm, o)).collect();
    assert_eq!(ops0, ["p_", "::"]);
    assert_eq!(ops1, ["q_", "+"]);
}

/// (5) & (6) Same macro expanded twice with different arguments, multi-level
/// nesting, and argument pre-expansion.
#[test]
fn repeated_expansions_nested_forwarding_and_arg_preexpansion() {
    let twice = "\
#define DROP(...)
#define USE(x) DROP(prefix_ ## x)
USE(::n::X)
USE(+ 42)
";
    let r = run_cxx20(twice);
    let pds = paste_diags(&r.diags);
    assert_eq!(pds.len(), 2);
    let row0 = r.rec.invalid_paste_row(&r.sm, pds[0].span.lo).unwrap();
    let row1 = r.rec.invalid_paste_row(&r.sm, pds[1].span.lo).unwrap();
    assert_ne!(row0.exp, row1.exp);
    assert_eq!(spell_tok(&r.sm, row0.operands[1]), "::");
    assert_eq!(arg_text(&r.sm, &r.rec, row0.operands[1]).as_deref(), Some("::n::X"));
    assert_eq!(spell_tok(&r.sm, row1.operands[1]), "+");
    assert_eq!(arg_text(&r.sm, &r.rec, row1.operands[1]).as_deref(), Some("+ 42"));

    // Nested macro forwarding through two levels: origin chain reaches outermost call's argument.
    let nested = "\
#define DROP(...)
#define INNER(z) DROP(p_ ## z)
#define MID(y) INNER(y)
#define OUTER(x) MID(x)
OUTER(::deep::Type)
";
    let r = run_cxx20(nested);
    let pds = paste_diags(&r.diags);
    assert_eq!(pds.len(), 1);
    let row = r.rec.invalid_paste_row(&r.sm, pds[0].span.lo).unwrap();
    let mut hops = 0usize;
    let mut cur = row.operands[1];
    while let Origin::Arg { from, .. } = r.rec.origin(&r.sm, cur) {
        hops += 1;
        cur = from;
    }
    assert!(hops >= 3, "expected at least 3 Arg hops (INNER->MID->OUTER), got {hops}");
    assert_eq!(arg_text(&r.sm, &r.rec, row.operands[1]).as_deref(), Some("::deep::Type"));

    // Invalid paste in a function-like macro argument during argument pre-expansion.
    let preexpand = "\
#define DROP(...)
#define KEEP(a) DROP(a)
#define BAD(x) p_ ## x
KEEP(BAD(::n::Y))
";
    let r = run_cxx20(preexpand);
    let pds = paste_diags(&r.diags);
    assert_eq!(pds.len(), 1);
    let row = r.rec.invalid_paste_row(&r.sm, pds[0].span.lo).unwrap();
    assert_eq!(spell_tok(&r.sm, row.operands[0]), "p_");
    assert_eq!(spell_tok(&r.sm, row.operands[1]), "::");
    assert_eq!(arg_text(&r.sm, &r.rec, row.operands[1]).as_deref(), Some("::n::Y"));
}

/// (7) `__VA_ARGS__`, `__VA_OPT__`, `#__VA_OPT__`, placemarker empty arg,
/// `#if` condition, skipped region, kept vs discarded result, header included
/// twice, and `#undef` + redefinition.
#[test]
fn variadics_va_opt_placemarker_if_skipped_header_and_redef() {
    // __VA_ARGS__ + __VA_OPT__ + #__VA_OPT__
    let va_src = "\
#define VA(...) p_ ## __VA_ARGS__
#define VO(...) __VA_OPT__(q_ ## __VA_ARGS__)
#define SVO(...) #__VA_OPT__(r_ ## __VA_ARGS__)
#define PM(x) s_ ## x
int a = VA(::);
int b = VO(+);
const char* c = SVO(-);
int PM() = 0;
#if 0
int skipped = VA(::);
#endif
";
    let r = run_cxx20(va_src);
    let pds = paste_diags(&r.diags);
    assert_eq!(pds.len(), 3, "expected 3 invalid pastes (VA, VO, SVO), got {:?}", r.diags);
    let got: Vec<(String, String)> = pds
        .iter()
        .map(|d| {
            let row = r.rec.invalid_paste_row(&r.sm, d.span.lo).unwrap();
            (spell_tok(&r.sm, row.operands[0]), spell_tok(&r.sm, row.operands[1]))
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("p_".to_owned(), "::".to_owned()),
            ("q_".to_owned(), "+".to_owned()),
            ("r_".to_owned(), "-".to_owned()),
        ]
    );
    // Placemarker paste `PM()` produced no invalid paste and no Paste row.
    assert!(r.rec.mades().all(|b| r.rec.made_text(&r.sm, b) != Some("s_")));

    // Invalid paste inside `#if` condition.
    let if_src = "\
#define M(x) p_ ## x
#if M(+) 0
#endif
";
    let r = run_cxx20(if_src);
    let pds = paste_diags(&r.diags);
    assert_eq!(pds.len(), 1);
    let row = r.rec.invalid_paste_row(&r.sm, pds[0].span.lo).unwrap();
    assert_eq!(spell_tok(&r.sm, row.operands[0]), "p_");
    assert_eq!(spell_tok(&r.sm, row.operands[1]), "+");

    // Discarded (`DROP`) vs kept result in the same TU.
    let kept_vs_drop = "\
#define DROP(...)
#define USE_DROP(x) DROP(p_ ## x)
#define M(x) p_ ## x
USE_DROP(::)
int k = M(+);
";
    let r = run_cxx20(kept_vs_drop);
    let pds = paste_diags(&r.diags);
    assert_eq!(pds.len(), 2);
    assert_eq!(
        spell_tok(&r.sm, r.rec.invalid_paste_row(&r.sm, pds[0].span.lo).unwrap().operands[1]),
        "::"
    );
    assert_eq!(
        spell_tok(&r.sm, r.rec.invalid_paste_row(&r.sm, pds[1].span.lo).unwrap().operands[1]),
        "+"
    );

    // Header included twice + `#undef` / redefinition (`XM` pre-expands `ARG`).
    let hdrs = MemoryResolver::new().with_header("h.h", "int v = XM(ARG);\n");
    let main_src = "\
#define M(x) first_ ## x
#define XM(x) M(x)
#define ARG ::
#include \"h.h\"
#undef M
#undef ARG
#define M(x) second_ ## x
#define ARG +
#include \"h.h\"
";
    let r = run_pp(main_src, hdrs, Std::Cxx20, None, PpRecordScope::Full, |_| {});
    let pds = paste_diags(&r.diags);
    assert_eq!(pds.len(), 2);
    let row0 = r.rec.invalid_paste_row(&r.sm, pds[0].span.lo).unwrap();
    let row1 = r.rec.invalid_paste_row(&r.sm, pds[1].span.lo).unwrap();
    assert_eq!(spell_tok(&r.sm, row0.operands[0]), "first_");
    assert_eq!(spell_tok(&r.sm, row0.operands[1]), "::");
    assert_eq!(spell_tok(&r.sm, row1.operands[0]), "second_");
    assert_eq!(spell_tok(&r.sm, row1.operands[1]), "+");
}

/// (8) & (9) Resilience: non-InvalidPaste locations, `Structure` scope,
/// C mode, `-w` / error-limit suppression, and `kiln_snap` serialization
/// round-trip (the exact path PCH snapshots use to carry `PpRecord`).
#[test]
fn negative_cases_c_mode_error_limit_and_snap_roundtrip() {
    let src = "\
#define CAT(a, b) a ## b
#define STR(x) #x
#define BAD(x) p_ ## x
int CAT(ok, 1) = 0;
const char* s = STR(hello);
int ln = __LINE__;
int u = BAD(+);
int v = BAD(-);
";
    // Full record: invalid_paste_row returns None for file locs, Loc::INVALID,
    // valid Paste, Stringize, Builtin, and Arg locs.
    let r = run_cxx20(src);
    assert!(r.rec.invalid_paste_row(&r.sm, Loc::INVALID).is_none());
    for &(tok_loc, _) in &r.toks {
        assert!(r.rec.invalid_paste_row(&r.sm, tok_loc).is_none());
    }
    let pds = paste_diags(&r.diags);
    assert_eq!(pds.len(), 2);
    for base in r.rec.mades() {
        let m = r.rec.made(&r.sm, base).unwrap();
        if m.kind == MadeKind::InvalidPaste {
            let paired = r.rec.invalid_paste_row(&r.sm, base).expect("InvalidPaste pairs");
            assert!(paired.invalid && paired.kind == MadeKind::Paste);
        } else {
            assert!(r.rec.invalid_paste_row(&r.sm, base).is_none(), "kind={:?}", m.kind);
        }
    }

    // `PpRecordScope::Structure`: returns None without panicking.
    let rs = run_pp(src, MemoryResolver::new(), Std::Cxx20, None, PpRecordScope::Structure, |_| {});
    for d in paste_diags(&rs.diags) {
        assert!(rs.rec.invalid_paste_row(&rs.sm, d.span.lo).is_none());
    }

    // Error limit = 1 suppresses emitting the second diagnostic's print, yet
    // both InvalidPaste entries in `rec.mades()` still pair cleanly with their
    // own invalid Paste rows.
    let rl = run_pp(src, MemoryResolver::new(), Std::Cxx20, None, PpRecordScope::Full, |o| {
        o.error_limit = 1;
        o.ignore_warnings = true;
    });
    let invs: Vec<Loc> = rl
        .rec
        .mades()
        .filter(|&b| rl.rec.made(&rl.sm, b).is_some_and(|m| m.kind == MadeKind::InvalidPaste))
        .collect();
    assert_eq!(invs.len(), 2);
    let op0 = spell_tok(&rl.sm, rl.rec.invalid_paste_row(&rl.sm, invs[0]).unwrap().operands[1]);
    let op1 = spell_tok(&rl.sm, rl.rec.invalid_paste_row(&rl.sm, invs[1]).unwrap().operands[1]);
    assert_eq!((op0.as_str(), op1.as_str()), ("+", "-"));

    // C mode (C11): identical diagnostic text and operand resolution.
    let rc = run_pp(
        "#define BAD(x) p_ ## x\nint u = BAD(+);\n",
        MemoryResolver::new(),
        Std::Cxx11,
        Some(CStd::C11),
        PpRecordScope::Full,
        |_| {},
    );
    let cpds = paste_diags(&rc.diags);
    assert_eq!(cpds.len(), 1);
    assert_eq!(cpds[0].message, "pasting formed 'p_+', an invalid preprocessing token");
    let crow = rc.rec.invalid_paste_row(&rc.sm, cpds[0].span.lo).unwrap();
    assert_eq!(spell_tok(&rc.sm, crow.operands[0]), "p_");
    assert_eq!(spell_tok(&rc.sm, crow.operands[1]), "+");

    // `kiln_snap` round-trip of `PpRecord` carrying invalid pastes (as PCH snapshot does).
    let bytes = to_bytes(&r.rec);
    let restored: PpRecord = from_bytes(&bytes).expect("snap decode PpRecord");
    for d in &pds {
        let before = r.rec.invalid_paste_row(&r.sm, d.span.lo).unwrap();
        let after = restored.invalid_paste_row(&r.sm, d.span.lo).unwrap();
        assert_eq!(before.base, after.base);
        assert_eq!(before.exp, after.exp);
        assert_eq!(before.operands, after.operands);
        assert!(after.invalid);
    }
}
