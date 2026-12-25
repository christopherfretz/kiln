//! The preprocessing record (spec/pp.md "Preprocessing record"): the
//! parameter-use classifier against real expansions, one definition
//! expanded many times, stability, `-E` identity with recording on and
//! off, a header's keys under two main files, and the gap flags
//! ([cpp.replace], [cpp.subst], [cpp.stringize], [cpp.concat],
//! [cpp.rescan]); stage 2: conditionals tile their range, determinism of
//! the conditional and inclusion rows, include contexts ([cpp.cond],
//! [cpp.include]); stage 3: made tokens complete, paste operands, the
//! same tokens with recording on and off, condition reads, `cond_at` and
//! `enclosing`, push/pop pairs, the bytes counted, and the completeness
//! checks on a real translation unit ([cpp.concat], [cpp.stringize],
//! [cpp.cond], [cpp.pragma]).

mod common;
#[path = "../../kiln_driver/tests/toolchain/mod.rs"]
mod toolchain;

use common::{PREDEFINES, run_with};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, Std, TokKind};
use kiln_pp::state::PpState;
use kiln_pp::{
    ClangFeatures, CondIx, CondKind, CondOutcome, DefIx, DefSource, DirGroup, ExpFlags, ExpIx,
    HeaderSearch, IncContext, IncIx, IncKind, IncOutcome, IncludeResolver, LineDirective, Made,
    MadeKind, MemoryResolver, ModuleOptions, Origin, ParamUse, PpOptions, PpRecord, PpRecordScope,
    Preprocessor, PrintOptions, ReadKind, ReadOwner, RealFs, RecordCarry, RecordFlags, RestoredWhy,
    SearchDirSpec, SearchList, SkippedIncIx, SkippedIncOperandKind, SkippedIncResolution,
    SpelledIn, StackEvent, StackKind,
};
use kiln_snap::{Reader, Writer, from_bytes, to_bytes};
use kiln_source::{Loc, SourceManager};
use std::collections::HashSet;
use std::fmt::Write as _;
use std::time::Instant;

/// Runs `src` (main file `t.cpp`, headers from `r`) with recording on,
/// reads every token, and calls `f` with the record and the tokens'
/// `(location, spelling)`.
fn with_record<R>(
    src: &str,
    r: MemoryResolver,
    f: impl FnOnce(&SourceManager, &Interner, &PpRecord, &[(Loc, String)]) -> R,
) -> R {
    with_record_opts(src, r, |_| {}, f)
}

/// [`with_record`] with the options changed by `set`.
fn with_record_opts<R>(
    src: &str,
    r: MemoryResolver,
    set: impl FnOnce(&mut PpOptions),
    f: impl FnOnce(&SourceManager, &Interner, &PpRecord, &[(Loc, String)]) -> R,
) -> R {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    PREDEFINES.clone_into(&mut opts.predefines);
    opts.reproducible_time = Some(("Jan  1 2000".to_owned(), "00:00:00".to_owned()));
    opts.pp_record = true;
    set(&mut opts);
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(r));
    pp.enter_main_file(main);
    let mut toks = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        toks.push((t.span.lo, kiln_lex::spelling(&sm, &t, pp.lex_options()).into_owned()));
    }
    let rec = pp.record().expect("recording is on");
    f(&sm, &interner, rec, &toks)
}

/// The dump of `src` with headers from `r`.
fn dump(src: &str, r: MemoryResolver) -> String {
    with_record(src, r, |sm, interner, rec, toks| rec.dump(sm, interner, toks))
}

#[test]
fn tested_read_tracks_the_operator_separately_from_its_operand() {
    let src = r#"
#pragma clang diagnostic ignored "-Wexpansion-to-defined"
#define D defined
#define P(x) defined(x)
#if D(X) || defined(Y)
#endif
#if 0 && P(Z)
#endif
#ifdef Q
#endif
#if 1
#elif D(SKIPPED)
#endif
"#;
    with_record(src, MemoryResolver::new(), |sm, syms, rec, _| {
        let reads: Vec<_> = (0..rec.conds().len())
            .flat_map(|i| rec.reads(CondIx::from_index(i)))
            .filter(|r| r.kind() == ReadKind::Tested)
            .map(|r| (syms.as_str(r.name), r.is_expanded_defined(), sm.is_macro_loc(r.at)))
            .collect();
        assert_eq!(
            reads,
            [("X", true, false), ("Y", false, false), ("Z", true, true), ("Q", false, false)]
        );
    });
}

#[test]
fn spelled_in_follows_arguments_to_their_exact_spelling() {
    let src = "\
#define ID(x) x
#define OUTER() ID(within_body)
#define SINGLE single_body
#define MULTI multi_body tail
#include \"header.h\"
main_text ID(ID(nested_arg)) OUTER() ID(SINGLE) MULTI
";
    let resolver = MemoryResolver::new().with_header("header.h", "header_text\n");
    with_record(src, resolver, |sm, interner, rec, toks| {
        let token = |name| toks.iter().find(|record| record.1 == name).unwrap().0;
        for name in ["main_text", "header_text"] {
            let loc = token(name).with_offset(2);
            assert_eq!(rec.spelled_in(sm, loc), SpelledIn::File(loc));
        }
        let arg = token("nested_arg");
        let Origin::Arg { from, .. } = rec.origin(sm, arg) else { panic!("outer substitution") };
        assert!(matches!(rec.origin(sm, from), Origin::Arg { .. }), "inner substitution");
        let arg = arg.with_offset(2);
        let spelling = sm.spelling_loc(arg);
        assert_eq!(sm.offset_of(spelling).unwrap().1 as usize, src.find("nested_arg").unwrap() + 2);
        assert_eq!(rec.spelled_in(sm, arg), SpelledIn::Arg(spelling));

        assert!(matches!(rec.origin(sm, token("within_body")), Origin::Arg { .. }));
        for (name, macro_name) in
            [("within_body", "OUTER"), ("single_body", "SINGLE"), ("multi_body", "MULTI")]
        {
            let loc = token(name).with_offset(2);
            let SpelledIn::Body(d, spelling) = rec.spelled_in(sm, loc) else {
                panic!("expected body spelling for {name}");
            };
            assert_eq!(rec.def(d).def.name(), interner.get(macro_name).unwrap());
            assert_eq!(rec.def(d).source, DefSource::File);
            assert_eq!(spelling, sm.spelling_loc(loc));
            assert_eq!(sm.offset_of(spelling).unwrap().1 as usize, src.find(name).unwrap() + 2);
        }
    });
}

#[test]
fn spelled_in_keeps_the_definition_that_made_a_token() {
    let src = "\
#define ID(x) x
#define CAT(a, b) a ## b
#define STR(x) #x
CAT(past, ed) ID(CAT(forw, arded)) STR(words) ID(STR(other words))
";
    with_record(src, MemoryResolver::new(), |sm, interner, rec, toks| {
        assert_eq!(toks.len(), 4);
        for ((loc, spelling), (want, macro_name, kind)) in toks.iter().zip([
            ("pasted", "CAT", MadeKind::Paste),
            ("forwarded", "CAT", MadeKind::Paste),
            ("\"words\"", "STR", MadeKind::Stringize),
            ("\"other words\"", "STR", MadeKind::Stringize),
        ]) {
            assert_eq!(spelling, want);
            let SpelledIn::Made(d, got) = rec.spelled_in(sm, *loc) else { panic!("{want}") };
            assert_eq!(got, kind);
            assert_eq!(rec.def(d).def.name(), interner.get(macro_name).unwrap());
            assert_eq!(rec.def(d).source, DefSource::File);
        }
    });
}

#[test]
fn spelled_in_preserves_utf8_byte_offsets_in_variadic_expansions() {
    let src = "\
#define ID(x) x
#define VA(...) __VA_ARGS__ __VA_OPT__(字body __VA_ARGS__)
VA()
ID(VA(é字arg))
";
    with_record(src, MemoryResolver::new(), |sm, interner, rec, toks| {
        assert_eq!(
            toks.iter().map(|t| t.1.as_str()).collect::<Vec<_>>(),
            ["é字arg", "字body", "é字arg"]
        );
        for (at, text) in toks {
            let start = u32::try_from(src.find(text).unwrap()).unwrap();
            let n = u32::try_from(text.len()).unwrap();
            for byte in 0..n {
                let loc = at.with_offset(byte);
                let spelling = sm.spelling_loc(loc);
                assert_eq!(sm.offset_of(spelling).unwrap().1, start + byte);
                if text == "字body" {
                    let SpelledIn::Body(d, exact) = rec.spelled_in(sm, loc) else {
                        panic!("expected a body spelling for byte {byte}");
                    };
                    assert_eq!(rec.def(d).def.name(), interner.get("VA").unwrap());
                    assert_eq!(exact, spelling);
                } else {
                    assert_eq!(rec.spelled_in(sm, loc), SpelledIn::Arg(spelling));
                }
            }
        }
    });
}

#[test]
fn spelled_in_leaves_made_pragma_text_outside() {
    let src = r#"#define ID(x) x
ID(_Pragma("push_macro(\"Q\")"))
"#;
    with_record(src, MemoryResolver::new(), |sm, interner, rec, _| {
        let mut pragmas = rec.mades().filter_map(|loc| match rec.origin(sm, loc) {
            Origin::Made { exp: Some(exp), kind: MadeKind::PragmaText, .. } => Some((loc, exp)),
            _ => None,
        });
        let (loc, exp) = pragmas.next().expect("made pragma text expansion");
        assert!(pragmas.next().is_none());
        let def = rec.def(rec.exp(exp).def);
        assert_eq!(def.def.name(), interner.get("_Pragma").unwrap());
        assert_eq!(def.source, DefSource::Builtin);
        assert_eq!(rec.spelled_in(sm, loc), SpelledIn::Outside);
    });
}

#[test]
fn spelled_in_nested_arguments_scale_with_queried_locations() {
    let bench = |count: usize| {
        let src = format!("#define ID(x) x\nID(ID(ID({})))\n", "word ".repeat(count));
        with_record(&src, MemoryResolver::new(), |sm, _, rec, toks| {
            assert_eq!(toks.len(), count);
            let queries: Vec<_> = toks
                .iter()
                .map(|&(loc, _)| {
                    // Token interiors do not have an argument token index.
                    let at = loc.with_offset(1);
                    (at, SpelledIn::Arg(sm.spelling_loc(at)))
                })
                .collect();
            (0..3)
                .map(|_| {
                    let start = Instant::now();
                    for &(at, expected) in &queries {
                        assert_eq!(rec.spelled_in(sm, at), expected);
                    }
                    start.elapsed()
                })
                .min()
                .unwrap()
        })
    };
    let small = bench(5_000);
    let large = bench(20_000);
    let ratio = large.as_secs_f64() / small.as_secs_f64().max(0.001);
    assert!(
        ratio < 10.0,
        "nested argument query scaled non-linearly: 5k={small:?}, 20k={large:?} ({ratio:.2}x)"
    );
}

#[test]
fn spelled_in_distinguishes_forced_includes_from_other_predefines() {
    use kiln_pp::{CmdMacro, PredefConfig, build_predefines};

    let sm = SourceManager::new();
    let interner = Interner::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let src = "PLATFORM USER CMD_PASTE(com, mand) __LINE__ FORCED FORCED_PASTE(for, ced) CMD_ARG(file_arg)\n";
    let main = sm.add_virtual("t.cpp", src.into()).unwrap();
    let mut cfg = PredefConfig::new(true);
    cfg.implicit_includes.push("forced.h".into());
    let mut opts = PpOptions::new(Std::Cxx26);
    opts.predefines = build_predefines(
        "#define PLATFORM predefined_body\n",
        &cfg,
        &[
            CmdMacro::Define("USER=command_line_body".into()),
            CmdMacro::Define("CMD_PASTE(a,b)=a##b".into()),
            CmdMacro::Define("CMD_ARG(x)=x".into()),
        ],
    );
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(MemoryResolver::new().with_header(
        "forced.h",
        "#define FORCED forced_body\n#define FORCED_PASTE(a,b) a ## b\n",
    )));
    pp.enter_main_file(main);
    for source in [
        DefSource::Predefined,
        DefSource::CommandLine,
        DefSource::CommandLine,
        DefSource::Builtin,
        DefSource::ForcedInclude,
        DefSource::ForcedInclude,
    ] {
        let loc = pp.next().span.lo;
        let rec = pp.record().unwrap();
        let exp = match rec.origin(&sm, loc) {
            Origin::Made { exp: Some(exp), .. } | Origin::Body { exp, .. } => exp,
            other => panic!("expected {source:?}, got {other:?}"),
        };
        let d = rec.exp(exp).def;
        let definition = rec.def(d);
        assert_eq!(definition.source, source);
        let want = match (source, rec.origin(&sm, loc)) {
            (DefSource::ForcedInclude, Origin::Body { .. }) => {
                let spelling = sm.spelling_loc(loc);
                assert_eq!(rec.spelled_in(&sm, spelling), SpelledIn::File(spelling));
                SpelledIn::Body(d, spelling)
            }
            (DefSource::ForcedInclude, Origin::Made { kind, .. }) => SpelledIn::Made(d, kind),
            _ => {
                assert_eq!(rec.spelled_in(&sm, definition.hash), SpelledIn::Outside);
                SpelledIn::Outside
            }
        };
        assert_eq!(rec.spelled_in(&sm, loc), want);
    }
    let loc = pp.next().span.lo;
    let rec = pp.record().unwrap();
    assert_eq!(rec.spelled_in(&sm, loc), SpelledIn::Arg(sm.spelling_loc(loc)));
    assert_eq!(engine.error_count(), 0);
}

#[test]
fn spelled_in_leaves_restored_definitions_outside() {
    let sm = SourceManager::new();
    let interner = Interner::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let header =
        sm.add_virtual("h.h", "#define RESTORED body\n#define CAT(a,b) a##b\n".into()).unwrap();
    let mut producer = Preprocessor::new(&sm, &engine, &interner, PpOptions::new(Std::Cxx26));
    let baseline = producer.state_baseline();
    producer.enter_main_file(header);
    while producer.next().kind != TokKind::Eof {}
    let state = producer.state_snapshot(&baseline);

    let main = sm.add_virtual("t.cpp", "RESTORED CAT(past, ed)\n".into()).unwrap();
    let mut opts = PpOptions::new(Std::Cxx26);
    opts.pp_record = true;
    let mut consumer = Preprocessor::new(&sm, &engine, &interner, opts);
    consumer.enter_main_file(main);
    consumer.install_state(&state, sm.loc(main, 0));
    for _ in 0..2 {
        let loc = consumer.next().span.lo;
        let rec = consumer.record().unwrap();
        let exp = match rec.origin(&sm, loc) {
            Origin::Body { exp, .. } | Origin::Made { exp: Some(exp), .. } => exp,
            other => panic!("expected a restored macro, got {other:?}"),
        };
        assert_eq!(rec.def(rec.exp(exp).def).source, DefSource::Restored);
        assert_eq!(rec.spelled_in(&sm, loc), SpelledIn::Outside);
    }
    // Both named causes: the state came without rows, and its definitions
    // were met unseen (WP-5043).
    let rec = consumer.record().unwrap();
    let why = RestoredWhy::STATE_RECORD.bits() | RestoredWhy::UNSEEN_DEFINITION.bits();
    assert_eq!((rec.gaps(), rec.restored_why().bits()), (RecordFlags::RESTORED, why));
    let last = "record incomplete: restored (state-record, unseen-definition)\n";
    assert!(rec.dump(&sm, &interner, &[]).ends_with(last));
    assert_eq!(engine.error_count(), 0);
}

/// Macros using every kind of parameter use, each expanded with
/// non-empty arguments so that every use produces a token.
const USES: &str = "\
#define CAT(a, b) a ## b
#define STR(x) #x
#define XSTR(x) STR(x)
#define ID(x) x
#define MIX(a, b) a #b a ## b b
#define VA(f, ...) f(__VA_ARGS__) __VA_OPT__(, __VA_ARGS__)
#define VS(...) #__VA_OPT__(__VA_ARGS__)
#define VP(a, ...) a ## __VA_OPT__(__VA_ARGS__)
#define TAIL(a, ...) __VA_ARGS__ ## a
#define G(n) (n)
#define CALL(f, v) f(v) + ID(v)
int CAT(ab, cd);
const char *s = STR(1 + 2);
const char *t = XSTR(ID(3));
MIX(p q, r s)
VA(g, 1, 2)
VS(a b)
VP(x, y z)
TAIL(k, m n)
CALL(G, ID(4))
";

/// Every origin the record gives agrees with the classifier: a
/// substituted argument token sits at a `Plain` or `PasteOperand` use of
/// its parameter, a pasted token's operands are `PasteOperand` uses, a
/// stringized token ends at a `Stringized` use, and every use the
/// classifier lists is seen in some expansion.
#[test]
fn param_uses_match_expansions() {
    with_record(USES, MemoryResolver::new(), |sm, _, rec, toks| {
        assert!(rec.is_complete());
        // Every macro location: the output tokens, the expansions' names
        // (a macro name substituted from an argument is consumed), the
        // arguments' tokens, and the locations before substitution,
        // transitively.
        let mut work: Vec<Loc> = toks.iter().map(|t| t.0).collect();
        for e in all_exps(rec) {
            work.push(rec.exp(e).name);
            for a in rec.args(e) {
                work.extend_from_slice(a.toks);
            }
        }
        let mut seen_locs = HashSet::new();
        // (definition index, body token) of every use observed.
        let mut observed = HashSet::new();
        while let Some(loc) = work.pop() {
            if !sm.is_macro_loc(loc) || !seen_locs.insert(loc) {
                continue;
            }
            match rec.origin(sm, loc) {
                Origin::Arg { exp, arg, use_tok, from, index } => {
                    let d = rec.exp(exp).def;
                    let uses = rec.param_uses(d, arg as usize);
                    let u = uses.iter().find(|u| u.tok == use_tok).unwrap_or_else(|| {
                        panic!("argument {arg} substituted at b{use_tok}, not a use: {uses:?}")
                    });
                    assert_ne!(u.kind, ParamUse::Stringized, "substituted at a `#` operand");
                    if let Some(i) = index {
                        let a = rec.args(exp).nth(arg as usize).unwrap();
                        assert_eq!(a.toks[i as usize], from, "index names `from`");
                    }
                    observed.insert((d.index(), use_tok));
                    work.push(from);
                }
                Origin::Made { exp: Some(exp), kind, body: Some((i, j)), .. } => {
                    let d = rec.exp(exp).def;
                    let def = &rec.def(d).def;
                    for p in 0..def.params().len() {
                        for u in rec.param_uses(d, p) {
                            if u.tok < i || u.tok > j {
                                continue;
                            }
                            match kind {
                                MadeKind::Paste if !u.in_va_opt => {
                                    assert_eq!(u.kind, ParamUse::PasteOperand, "paste b{i}..b{j}");
                                }
                                MadeKind::Stringize => {
                                    assert_eq!(u.kind, ParamUse::Stringized, "str b{i}..b{j}");
                                }
                                _ => {}
                            }
                            observed.insert((d.index(), u.tok));
                        }
                    }
                }
                Origin::Unknown => panic!("unknown origin for a location made while recording"),
                _ => {}
            }
        }
        let mut missing = Vec::new();
        for (di, d) in rec.defs().iter().enumerate() {
            if d.source != DefSource::File {
                continue;
            }
            for p in 0..d.def.params().len() {
                let ix = rec.def_of(&d.def).unwrap();
                for u in rec.param_uses(ix, p) {
                    if !observed.contains(&(di, u.tok)) {
                        missing.push(format!("def {di} param {p} {u:?}"));
                    }
                }
            }
        }
        assert!(missing.is_empty(), "uses never observed: {missing:#?}");
    });
}

/// The classifier's kinds for each macro of `USES`, by name.
#[test]
fn param_use_kinds() {
    with_record(USES, MemoryResolver::new(), |_, interner, rec, _| {
        let kinds = |name: &str| -> Vec<String> {
            let d = rec.defs().iter().position(|d| interner.as_str(d.def.name()) == name).unwrap();
            let ix = rec.def_of(&rec.defs()[d].def).unwrap();
            (0..rec.defs()[d].def.params().len())
                .flat_map(|p| rec.param_uses(ix, p))
                .map(|u| format!("{}{:?}{}", u.tok, u.kind, if u.in_va_opt { "/va" } else { "" }))
                .collect()
        };
        assert_eq!(kinds("CAT"), ["0PasteOperand", "2PasteOperand"]);
        assert_eq!(kinds("STR"), ["1Stringized"]);
        assert_eq!(kinds("XSTR"), ["2Plain"]);
        assert_eq!(
            kinds("MIX"),
            ["0Plain", "3PasteOperand", "2Stringized", "5PasteOperand", "6Plain"]
        );
        assert_eq!(kinds("VA"), ["0Plain", "2Plain", "7Plain/va"]);
        assert_eq!(kinds("VS"), ["3Stringized/va"]);
        assert_eq!(kinds("VP"), ["0PasteOperand", "4Plain/va"]);
        assert_eq!(kinds("TAIL"), ["2PasteOperand", "0PasteOperand"]);
    });
}

/// Inside `#__VA_OPT__(...)` (and `%:__VA_OPT__(...)`), direct `#` operands
/// stay `Stringized` (even before `##`), `##`/`%:%:` operands are
/// `PasteOperand` with `in_va_opt: true`, and other parameters stay
/// `Stringized` with `in_va_opt: true`.
#[test]
fn param_uses_hash_va_opt_paste() {
    let src = "\
#define M(...) #__VA_OPT__(__VA_ARGS__ ## _s)
#define N(a, ...) #__VA_OPT__(a ## x a)
#define H(a, ...) #__VA_OPT__(#a ## x)
#define D(...) %:__VA_OPT__(__VA_ARGS__ %:%: _s)
";
    with_record(src, MemoryResolver::new(), |_, interner, rec, _| {
        let uses = |name: &str, param: usize| -> Vec<(u32, ParamUse, bool)> {
            let d = rec.defs().iter().position(|d| interner.as_str(d.def.name()) == name).unwrap();
            let ix = rec.def_of(&rec.defs()[d].def).unwrap();
            rec.param_uses(ix, param).into_iter().map(|u| (u.tok, u.kind, u.in_va_opt)).collect()
        };
        assert_eq!(uses("M", 0), [(3, ParamUse::PasteOperand, true)]);
        assert_eq!(
            uses("N", 0),
            [(3, ParamUse::PasteOperand, true), (6, ParamUse::Stringized, true)]
        );
        assert_eq!(uses("H", 0), [(4, ParamUse::Stringized, true)]);
        assert_eq!(uses("D", 0), [(3, ParamUse::PasteOperand, true)]);
    });
}

/// Every expansion, through the definitions'.
fn all_exps(rec: &PpRecord) -> Vec<ExpIx> {
    let mut v: Vec<ExpIx> = rec
        .defs()
        .iter()
        .filter_map(|d| rec.def_of(&d.def))
        .flat_map(|d| rec.expansions_of(d).collect::<Vec<_>>())
        .collect();
    v.sort_unstable_by_key(|e| e.index());
    v.dedup();
    assert_eq!(v.len(), rec.exps().len());
    v
}

/// The index of the body token that put the token at `loc` into `e`'s
/// result: its own, its parameter's, or the first one of what made it.
fn body_index(sm: &SourceManager, rec: &PpRecord, loc: Loc, e: ExpIx) -> Option<u32> {
    match rec.origin(sm, loc) {
        Origin::Body { exp, tok } => (exp == e).then_some(tok),
        Origin::Arg { exp, use_tok, .. } => (exp == e).then_some(use_tok),
        Origin::Made { exp, body, .. } => body.filter(|_| exp == Some(e)).map(|b| b.0),
        _ => None,
    }
}

/// The operands that are in the token which paste `m` made: all, but the
/// last one of an `invalid` paste, which stays a token.
fn joined_operands<'a>(m: &Made<'a>) -> &'a [Loc] {
    &m.operands[..m.operands.len() - usize::from(m.invalid)]
}

/// `paste_chain` against every token made: the body tokens that a paste
/// joined, and those of a `#__VA_OPT__( )`, have equal answers, with
/// both ends of the row's body range in the chain (spec/pp.md "Paste chain
/// of a body token"). Returns the number of pastes compared.
fn check_chains(sm: &SourceManager, rec: &PpRecord) -> usize {
    let mut pastes = 0;
    for base in rec.mades() {
        let Some(made) = rec.made(sm, base) else { continue };
        let (Some(exp), Some((first, last))) = (made.exp, made.body) else { continue };
        let d = rec.exp(exp).def;
        let chain = rec.paste_chain(d, first);
        if made.kind == MadeKind::Stringize && made.va_opt {
            assert!((first..=last).all(|tok| rec.paste_chain(d, tok) == chain));
        }
        if made.kind != MadeKind::Paste || joined_operands(&made).len() < 2 {
            continue;
        }
        for &op in joined_operands(&made) {
            let tok = body_index(sm, rec, op, exp).expect("an operand of this expansion");
            assert_eq!(rec.paste_chain(d, tok), chain, "operand b{tok} of {first}..{last}");
        }
        if made.invalid {
            continue;
        }
        assert_eq!(rec.paste_chain(d, last), chain);
        // `None`: a list with two `##` in a row.
        assert!(
            chain.is_none_or(|c| c.0 <= first && last <= c.1 && first < last),
            "{chain:?} for {first}..{last}"
        );
        pastes += 1;
    }
    pastes
}

/// The definition `name` that is made last.
fn last_def(rec: &PpRecord, interner: &Interner, name: &str) -> DefIx {
    let i = rec.defs().iter().rposition(|d| interner.as_str(d.def.name()) == name);
    DefIx::from_index(i.unwrap_or_else(|| panic!("no definition of {name}")))
}

/// `d`'s chains, one character per body token: a letter per chain, `.` for
/// a token in none. A chain's letter must begin and end where the query
/// says that the chain does.
fn chain_map(rec: &PpRecord, d: DefIx) -> String {
    let n = u32::try_from(rec.def(d).def.body().len()).unwrap();
    let mut chains: Vec<(u32, u32)> = Vec::new();
    let mut map = String::new();
    for tok in 0..n {
        let c = rec.paste_chain(d, tok).expect("a recorded token");
        if c == (tok, tok) {
            map.push('.');
            continue;
        }
        let k = chains.iter().position(|&x| x == c).unwrap_or_else(|| {
            chains.push(c);
            chains.len() - 1
        });
        map.push(char::from(b'A' + u8::try_from(k).unwrap()));
    }
    for (k, &(first, last)) in chains.iter().enumerate() {
        let letter = char::from(b'A' + u8::try_from(k).unwrap());
        let ends = (map.find(letter).unwrap(), map.rfind(letter).unwrap());
        assert_eq!(ends, (first as usize, last as usize), "{map}");
    }
    assert_eq!(rec.paste_chain(d, n), None);
    assert_eq!(rec.paste_chain(d, u32::MAX), None);
    map
}

/// spec/pp.md "Paste chain of a body token": the chain is a fact of the
/// definition, so a call with empty arguments, whose paste row is shorter
/// or missing, gives the same one ([cpp.concat]).
#[test]
fn paste_chain_is_the_definitions() {
    let src = "\
enum { kw_alpha, kw_beta, kw_ };
#define TWO(N, M) kw_##N##M
int a = TWO(al, pha), b = TWO(beta, ), c = TWO(, ), d = TWO(, beta);
#define ARG(N, M) N##M
int e = ARG(kw_al, pha), f = ARG(kw_, );
#define ONLY(N) kw_##N
int g = ONLY();
";
    with_record(src, MemoryResolver::new(), |sm, interner, rec, toks| {
        let def = |name| last_def(rec, interner, name);
        assert_eq!(chain_map(rec, def("TWO")), "AAAAA");
        assert_eq!(chain_map(rec, def("ARG")), "AAA");
        assert_eq!(chain_map(rec, def("ONLY")), "AAA");
        // What the reader starts from: the initializer's token of each call.
        let at = |var: &str| toks[toks.iter().position(|t| t.1 == var).unwrap() + 2].0;
        let made = |var| rec.made(sm, at(var)).and_then(|m| m.body);
        assert_eq!(made("a"), Some((0, 4)));
        assert_eq!(made("b"), Some((0, 2)));
        assert_eq!(made("d"), Some((0, 4)));
        assert_eq!(made("e"), Some((0, 2)));
        for var in ["c", "f", "g"] {
            assert_eq!(made(var), None, "{var}");
        }
        let chain = |var| {
            let (exp, tok) = match rec.origin(sm, at(var)) {
                Origin::Body { exp, tok } => (exp, tok),
                Origin::Arg { exp, use_tok, .. } => (exp, use_tok),
                Origin::Made { exp: Some(exp), body: Some((first, _)), .. } => (exp, first),
                o => panic!("{var}: {o:?}"),
            };
            rec.paste_chain(rec.exp(exp).def, tok)
        };
        for (var, last) in [("a", 4), ("b", 4), ("c", 4), ("d", 4), ("e", 2), ("f", 2), ("g", 2)] {
            assert_eq!(chain(var), Some((0, last)), "{var}");
        }
        assert_eq!(check_chains(sm, rec), 4);
    });
}

/// Pastes that a call refuses, or that no call can make. A chain has what a
/// `##` is applied to, whatever comes of it: in the paste row marked
/// `invalid` the last operand stays a token and the ones before it are in
/// one, and all of them have equal answers. Which arguments make a token is
/// not to be told from the definition: a lone `'` makes one with a comma
/// ([cpp.concat]/3, spec/pp.md "Paste chain of a body token").
#[test]
fn paste_chain_beside_invalid_pastes() {
    let src = "\
#define C(f, N, ...) f , ## __VA_ARGS__ ## N
C(f, n)
#define Q(N, M) b ## N ## , ## M
Q(n, m)
#define A(N, M) N ## , ## M
A('
,'
)
#define P(N, M) N ## + ## M
P(,) P(1e,5) P(+,) P(,=)
#define L(M) ( ## M
L() L(a)
";
    with_record(src, MemoryResolver::new(), |sm, interner, rec, toks| {
        let text: Vec<&str> = toks.iter().map(|t| t.1.as_str()).collect();
        let want = "f , n bn , m ',' + 1e+5 ++ += ( ( a";
        assert_eq!(text, want.split(' ').collect::<Vec<_>>());
        let map = |name: &str| chain_map(rec, last_def(rec, interner, name));
        assert_eq!(map("C"), ".AAAAA");
        assert_eq!(map("Q"), "AAAAAAA");
        assert_eq!(map("A"), "AAAAA");
        assert_eq!(map("P"), "AAAAA");
        assert_eq!(map("L"), "AAA");

        // The operands of the paste that made a token, and whether they are
        // all in it.
        let row = |tok: usize| {
            let made = rec.made(sm, toks[tok].0).unwrap();
            assert_eq!(made.kind, MadeKind::Paste);
            let of = |&op: &Loc| body_index(sm, rec, op, made.exp.unwrap()).unwrap();
            (made.operands.iter().map(of).collect::<Vec<_>>(), !made.invalid)
        };
        assert_eq!(row(1), (vec![1, 5], false));
        assert_eq!(row(3), (vec![0, 2, 4], false), "`b` and `n` are in `bn`, the comma is not");
        assert_eq!(row(4), (vec![4, 6], false));
        assert_eq!(row(6), (vec![0, 2, 4], true));
        assert!(matches!(rec.origin(sm, toks[7].0), Origin::Body { tok: 2, .. }));
        assert_eq!(row(8), (vec![0, 2, 4], true));
        assert_eq!(row(9), (vec![0, 2], true));
        assert_eq!(row(10), (vec![2, 4], true));
        assert_eq!(row(12), (vec![0, 2], false));
    });
}

/// Long lists: the indices are not cut to 16 bits, and a question takes time
/// in proportion to the list. The bound is for the time of a query that
/// walks the list once per operand (minutes); one pass is well under a
/// second.
#[test]
fn paste_chain_long_lists() {
    let n = 70_000u32;
    let many = |s: &str, n: u32| s.repeat(n as usize);
    let lists = [
        (
            "TAIL a ## b",
            many(" c", n),
            vec![(0, (0, 2)), (65_536, (65_536, 65_536)), (n + 2, (n + 2, n + 2))],
        ),
        (
            "PLAIN a",
            many(" ## a", n),
            vec![(0, (0, 2 * n)), (65_537, (0, 2 * n)), (2 * n, (0, 2 * n))],
        ),
        // Eight tokens each, and the operand before them.
        ("GROUPS(N, M, ...) a", many(" ## __VA_OPT__(N M) ## a", n), vec![(8 * n, (0, 8 * n))]),
        (
            "ONLY(N, M, ...) a",
            many(" ## __VA_OPT__(N M)", n),
            vec![(5, (0, 6 * n - 2)), (6 * n - 1, (6 * n - 1, 6 * n - 1))],
        ),
        (
            "APART(N, ...) a",
            many(" ## __VA_OPT__(N b)", n),
            vec![(0, (0, 4)), (6 * n - 2, (6 * n - 7, 6 * n - 2))],
        ),
        ("VARS(...) a", many(" ## __VA_ARGS__", n), vec![(65_537, (0, 2 * n))]),
        (
            "COMMAS(...) a",
            many(" ## , ## __VA_ARGS__", n),
            vec![(0, (0, 4 * n - 2)), (4 * n, (4 * n, 4 * n))],
        ),
    ];
    let mut src = String::new();
    for (head, tail, _) in &lists {
        let _ = writeln!(src, "#define {head}{tail}");
    }
    with_record(&src, MemoryResolver::new(), |_, interner, rec, _| {
        let start = Instant::now();
        for (head, _, asked) in &lists {
            let d = last_def(rec, interner, &head[..head.find(['(', ' ']).unwrap()]);
            for &(tok, want) in asked {
                assert_eq!(rec.paste_chain(d, tok), Some(want), "{head} b{tok}");
            }
        }
        assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
    });
}

/// A generated replacement list, one string per token: `items` operands and
/// `__VA_OPT__( )`, most with a `##` between them. A group has up to three
/// operands, often only parameters. Every sixth list ends in the operands
/// that a comma can go through: `x __VA_OPT__(P) ## __VA_OPT__(Q va ## y)`,
/// each part with and without a `##`. With `once` no parameter but `va`
/// stands in it twice.
fn generated_list(
    below: &mut impl FnMut(u64) -> u64,
    items: u64,
    va: &'static str,
    once: bool,
) -> Vec<&'static str> {
    let mut params = vec!["P", "Q", "R", "S"];
    let mut operand = |below: &mut dyn FnMut(u64) -> u64, only_params: bool| {
        let k = if only_params { 0 } else { below(12) };
        let param = match params.len() {
            0 => "a",
            n if once => params.swap_remove(below(n as u64) as usize),
            _ => params[below(2) as usize],
        };
        match k {
            0..=3 => vec![param],
            4 => vec!["a"],
            5 => vec!["b"],
            6 | 7 => vec![va],
            8 | 9 => vec![","],
            10 => vec!["#", va],
            _ => vec!["(", param, ")"],
        }
    };
    let mut out = Vec::new();
    for item in 0..items {
        if item > 0 && below(5) > 0 {
            out.push("##");
        }
        if below(5) < 2 {
            if below(8) == 0 {
                out.push("#");
            }
            out.extend(["__VA_OPT__", "("]);
            let only_params = below(2) == 0;
            for k in 0..below(4) {
                if k > 0 && below(2) == 0 {
                    out.push("##");
                }
                out.extend(operand(below, only_params));
            }
            out.push(")");
        } else {
            out.extend(operand(below, false));
        }
    }
    if below(6) == 0 {
        let paste = |below: &mut dyn FnMut(u64) -> u64, out: &mut Vec<_>| {
            if below(4) > 0 {
                out.push("##");
            }
        };
        paste(below, &mut out);
        if below(2) == 0 {
            out.extend(operand(below, true));
            paste(below, &mut out);
        }
        if below(3) > 0 {
            out.extend(["__VA_OPT__", "("]);
            out.extend(operand(below, true));
            out.push(")");
            paste(below, &mut out);
        }
        out.extend(["__VA_OPT__", "("]);
        out.extend(operand(below, true));
        out.extend([va, "##"]);
        out.extend(operand(below, false));
        out.push(")");
    }
    out
}

/// The representative of `k`'s class.
fn class_of(class: &[usize], mut k: usize) -> usize {
    while class[k] != k {
        k = class[k];
    }
    k
}

/// The first token of each operand of `list` (and `__VA_OPT__` and its
/// parentheses, which are in no row). The tokens of a `#x` and of a
/// `#__VA_OPT__( )` are one operand, so they are put into one class.
fn operand_heads(list: &[&str], class: &mut [usize]) -> Vec<usize> {
    let mut heads = Vec::new();
    let mut k = 0;
    while k < list.len() {
        let end = match (list[k], list.get(k + 1)) {
            ("#", Some(&"__VA_OPT__")) => {
                let mut depth = 0;
                let close = list[k + 2..].iter().position(|&t| {
                    depth += i32::from(t == "(") - i32::from(t == ")");
                    depth == 0
                });
                k + 2 + close.unwrap()
            }
            ("#", _) => k + 1,
            _ => k,
        };
        for t in k + 1..=end {
            let (from, to) = (class_of(class, t), class_of(class, k));
            class[from] = to;
        }
        if list[k] != "##" {
            heads.push(k);
        }
        k = end + 1;
    }
    heads
}

/// Generated definitions, each called with every combination of empty and
/// other arguments: a lone `'` among them, which pastes to a character
/// literal, with a comma too, and a macro `C` that expands to one. Two body tokens have equal answers exactly when
/// a chain of calls applies a `##` to them. `None` in every second list,
/// where a parameter stands twice: only that no answer is too narrow, since
/// the query takes each use of a parameter for itself.
#[test]
fn paste_chain_is_what_some_call_joins() {
    const DEFS: usize = 800;
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut below = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) % n
    };
    let mut src = String::from("#define E\n#define C ,\n");
    let mut lists = Vec::new();
    for i in 0..DEFS {
        let (once, named) = (i % 2 == 0, i % 8 > 5);
        let va = if named { "args" } else { "__VA_ARGS__" };
        let items = 2 + below(5);
        let list = generated_list(&mut below, items, va, once);
        let dots = if named { "args..." } else { "..." };
        let _ = writeln!(src, "#define F{i}(P, Q, R, S, {dots}) {}", list.join(" "));
        let used: Vec<&str> =
            ["P", "Q", "R", "S"].into_iter().filter(|p| list.contains(p)).collect();
        // `C` and `E` are names beside a `##`, and a comma and nothing
        // elsewhere. So a parameter used twice can be empty in one place only.
        let kinds: usize = if once { 3 } else { 4 };
        for call in 0..kinds.pow(used.len() as u32) {
            for va in ["", ",", ",v", ",v w", ",'", ",E", ",,", ",v,", ",C"] {
                let mut arg = |p: &str| {
                    let k = used.iter().position(|&u| u == p).map_or(0, |k| k as u32);
                    match call / kinds.pow(k) % kinds {
                        _ if !used.contains(&p) => "",
                        0 => "",
                        1 => ["n", "n m", "'", "="][below(4) as usize],
                        2 => ["C", "C", "n C", "C n"][below(4) as usize],
                        _ => "E",
                    }
                };
                let args = ["P", "Q", "R", "S"].map(&mut arg);
                // A lone quote ends with its line.
                let _ = writeln!(src, "F{i}({}\n{va}\n)", args.join("\n,"));
            }
        }
        lists.push((list, once));
    }
    with_record(&src, MemoryResolver::new(), |sm, interner, rec, _| {
        // The classes that the calls give, per definition.
        let mut classes: Vec<Vec<usize>> =
            lists.iter().map(|(list, _)| (0..list.len()).collect()).collect();
        for base in rec.mades() {
            let m = rec.made(sm, base).unwrap();
            if m.kind != MadeKind::Paste {
                continue;
            }
            let e = m.exp.unwrap();
            let name = interner.as_str(rec.def(rec.exp(e).def).def.name());
            let class = &mut classes[name[1..].parse::<usize>().unwrap()];
            let mut toks = m.operands.iter().map(|&o| body_index(sm, rec, o, e).unwrap() as usize);
            let first = class_of(class, toks.next().unwrap());
            for t in toks {
                let other = class_of(class, t);
                class[other] = first;
            }
        }
        let (mut same, mut apart) = (0, 0);
        for (i, ((list, once), class)) in lists.iter().zip(&mut classes).enumerate() {
            let d = last_def(rec, interner, &format!("F{i}"));
            let map = chain_map(rec, d);
            let heads = operand_heads(list, class);
            let ask = |k: usize| rec.paste_chain(d, k as u32).unwrap();
            for (n, &x) in heads.iter().enumerate() {
                for &y in &heads[n + 1..] {
                    let by_calls = class_of(class, x) == class_of(class, y);
                    let by_query = ask(x) == ask(y);
                    let list = || list.join(" ");
                    assert!(!by_calls || by_query, "a call joins b{x} and b{y}: {} {map}", list());
                    assert!(
                        by_calls || !by_query || !once,
                        "no call joins b{x} and b{y}: {} {map}",
                        list()
                    );
                    same += usize::from(by_calls);
                    apart += usize::from(!by_calls);
                }
            }
        }
        assert!(same > 2000 && apart > 2000, "{same} {apart}");
    });
}

/// The chain map of each definition of `forms`.
fn check_forms(rec: &PpRecord, interner: &Interner, forms: &[(&str, &str)]) {
    for (def, want) in forms {
        let name = &def[..def.find(['(', ' ']).unwrap_or(def.len())];
        assert_eq!(chain_map(rec, last_def(rec, interner, name)), *want, "{def}");
    }
}

/// Chains with a comma ([cpp.concat]), and the GNU `, ## __VA_ARGS__`.
#[test]
fn paste_chain_beside_a_comma() {
    let forms = [
        // A `##` beside a comma is one like any other,
        ("CN(N, M) N ## , ## M", "AAAAA"),
        ("CB(a, b, ...) g(a, ## b)", "...AAA."),
        ("CO(...) , ## __VA_OPT__(x)", "AA..A."),
        ("CV(...) , ## __VA_OPT__(__VA_ARGS__)", "AA..A."),
        ("CH(...) , ## #__VA_ARGS__", "AAAA"),
        // but for the GNU `, ## __VA_ARGS__`, which pastes nothing. Without
        // variadic arguments the comma is pasted with what follows them.
        ("GC(f, ...) g(f, ##__VA_ARGS__)", "......."),
        ("GN(f, r...) g(f, ## r)", "......."),
        ("GP(f, r...) g(f, ## __VA_ARGS__)", "...AAA."),
        ("GL(f, ...) f ## , ##__VA_ARGS__", "AAA.."),
        ("GM(f, ...) g(f, ##__VA_ARGS__ ## 2)", "...AAAAA."),
        ("GE(...) , ## __VA_OPT__() ## __VA_ARGS__", "......."),
        ("GV(...) __VA_OPT__(, ##__VA_ARGS__) ## 2", "....A.AA"),
        ("GW(...) , ## __VA_OPT__(__VA_ARGS__ ## c)", "....AAA."),
        // With one token as the variadic arguments and an empty `N` that
        // token is dropped, and the comma pasted with the `c`.
        ("GQ(N, ...) , ## __VA_OPT__(N __VA_ARGS__ ## c)", "AA..AAAA."),
        ("GD(N, ...) , ## __VA_OPT__(N __VA_ARGS__ ## __VA_ARGS__)", "AA..AAAA."),
        ("GS(N, M, ...) , ## __VA_OPT__(N M ## __VA_ARGS__) ## __VA_OPT__(y)", "AA..ABBB.B..B."),
        // The comma also before operands that can be empty, or one that the
        // variadic arguments bring.
        ("GA(N, ...) , ## N ## __VA_OPT__(N __VA_ARGS__ ## c)", "AAAA..AAAA."),
        ("GF(N, ...) , ## __VA_OPT__(N) ## __VA_OPT__(N __VA_ARGS__ ## c)", "AA..A.A..AAAA."),
        ("GX(N, ...) __VA_ARGS__ ## __VA_OPT__(N __VA_ARGS__ ## c)", "AA..AAAA."),
        ("GT(N, ...) , ## x ## __VA_OPT__(N __VA_ARGS__ ## c)", "AAAA..ABBB."),
        ("GK(N, ...) , ## __VA_OPT__(x) ## __VA_OPT__(N __VA_ARGS__ ## c)", "AA..A.A..ABBB."),
        ("GU(N, M, ...) , ## __VA_OPT__(N M) ## __VA_OPT__(N __VA_ARGS__ ## c)", "AA..AA.A..AAAA."),
        (
            "GI(N, M, R, S, ...) , ## __VA_OPT__(N M ## R) ## __VA_OPT__(S __VA_ARGS__ ## c)",
            "AA..AAAA.A..AAAA.",
        ),
        ("GG(N, ...) , N ## __VA_OPT__(N __VA_ARGS__ ## c)", ".AA..ABBB."),
        ("GZ(N, ...) x ## N ## __VA_OPT__(N __VA_ARGS__ ## c)", "AAAA..ABBB."),
        // Or one that the argument of a named parameter expands to; with a
        // `##` beside it the argument is not expanded.
        (
            "NA(Q, N, M, R, ...) Q ## __VA_OPT__(N) ## __VA_OPT__(M __VA_ARGS__ ## R)",
            "AA..A.A..AAAA.",
        ),
        ("NB(N, M, R, ...) N ## __VA_OPT__(M __VA_ARGS__ ## R)", "AA..ABBB."),
        ("NE(M, N, S, ...) __VA_OPT__(M ## N) ## __VA_OPT__(S __VA_ARGS__ ## c)", "..AAA.A..ABBB."),
        ("NC(N) N ## , ## 1", "AAAAA"),
        ("GH(N, M, ...) , ## __VA_OPT__(N M) ## __VA_ARGS__", "AA..AB.BB"),
        ("GR(N, ...) , ## __VA_OPT__(N __VA_ARGS__) ## c", "AA..AA.AA"),
        ("GY(a, ...) g(a ; ## __VA_ARGS__)", "...AAA."),
        ("GO(...) q ## __VA_OPT__(,) ## __VA_ARGS__", "AA..A.AA"),
    ];
    let mut src = String::new();
    for (def, _) in forms {
        let _ = writeln!(src, "#define {def}");
    }
    with_record(&src, MemoryResolver::new(), |_, interner, rec, _| {
        check_forms(rec, interner, &forms);
    });
}

/// The comma can come from the argument of a named parameter: `','` is made
/// of the `Q`, of the comma that `N` expands to, and of the `R`.
#[test]
fn paste_chain_named_comma() {
    let src = "\
#define C ,
#define F(Q, N, M, R, ...) Q ## __VA_OPT__(N) ## __VA_OPT__(M __VA_ARGS__ ## R)
int a = F('
,C,,'
,v);
";
    with_record(src, MemoryResolver::new(), |sm, interner, rec, toks| {
        assert_eq!(toks[3].1, "','");
        assert!(!rec.made(sm, toks[3].0).unwrap().invalid);
        let d = last_def(rec, interner, "F");
        for tok in [0, 4, 10, 12] {
            assert_eq!(rec.paste_chain(d, tok), Some((0, 12)), "b{tok}");
        }
    });
}

/// Every other form of a chain ("Paste chain of a body token"), none of the
/// macros called ([cpp.concat], [cpp.stringize], [cpp.subst]).
#[test]
fn paste_chain_forms() {
    let forms = [
        // Plain chains, several in one list, and tokens beside them.
        ("NEVER(N) kw_##N##_t", "AAAAA"),
        ("SEP(a, b) a ## 1 + 2 ## b, a", "AAA.BBB.."),
        ("PLAIN(a) f(a)", "...."),
        ("OBJ kw_ ## a", "AAA"),
        ("HH # ## #", "AAA"),
        ("DIGRAPH(N) kw_ %:%: N", "AAA"),
        ("SPLICE(N) kw_ /* one */ ## \\\n N /* two */ #\\\n# b c", "AAAAA."),
        // `#x` is one operand.
        ("HL(x, y) #x ## y", "AAAA"),
        ("HR(p, x) p ## #x", "AAAA"),
        ("HM(p, x, s) f(p ## #x ## s)", "..AAAAAA."),
        ("STR(x) #x x ## 1", "..AAA"),
        // The end tokens of a `__VA_OPT__( )` are joined with what stands
        // outside, with the chains that they are in.
        ("VR(...) kw_ ## __VA_OPT__(a)", "AA..A."),
        ("VL(...) __VA_OPT__(kw_) ## a", "..A.AA"),
        ("VE(...) a ## __VA_OPT__() ## b", "AA...AA"),
        ("VZ(...) a ## __VA_OPT__()", "....."),
        ("VM(...) a ## __VA_OPT__(b m c) ## d", "AA..A.A.AA"),
        ("VF(...) a ## __VA_OPT__(b c) d", "AA..A..."),
        ("VB(...) a __VA_OPT__(b c) ## d", "....A.AA"),
        ("VP(...) __VA_OPT__(f(b) g(c)) ## d", ".........A.AA"),
        ("VN(N, ...) x __VA_OPT__(& kw_ ## N ## b) + 0", "....AAAAA..."),
        ("VK(N, ...) __VA_OPT__(+ tok::kw_ ## N)", ".....AAA."),
        ("VC(N, ...) a ## __VA_OPT__(N ## c m)", "AA..AAA.."),
        ("VD(...) a ## __VA_OPT__(b ## c x) ## d", "AA..AAAA.AA"),
        ("VX(N, ...) __VA_OPT__(m a ## N) ## c", "...AAA.AA"),
        ("VI(N, ...) a ## __VA_OPT__(b m ## N c) ## d", "AA..ABBBA.AA"),
        ("VS(x, ...) a ## __VA_OPT__(#x m #x) ## b", "AA..AA.AA.AA"),
        // No call joins the two ends of a `__VA_OPT__( )` when nothing
        // stands outside on both sides.
        ("VV(...) __VA_OPT__(a m) ## __VA_OPT__(m b)", "...A.A..A.."),
        ("VW(...) __VA_OPT__(p q) ## __VA_OPT__(r s) ## b", "...A.A..AB.BB"),
        ("VY(...) a ## __VA_OPT__(p q) ## __VA_OPT__(r s) ## b", "AA..AB.B..BA.AA"),
        // `#__VA_OPT__( )` makes one token of all that it has.
        ("SV(...) L ## #__VA_OPT__(a ## b c)", "AAAAAAAAAA"),
        ("SO(...) #__VA_OPT__(a ## b c) x", "AAAAAAAA."),
        // Without `...`, `__VA_OPT__` is a name like any other.
        ("NV(a) a ## __VA_OPT__(b c)", "AAA...."),
        // A group of parameters can be empty, so what stands before it is
        // joined with what follows; one with another operand cannot.
        ("PG(N, M, ...) a ## __VA_OPT__(N M) ## __VA_OPT__(b)", "AA..AA.A..A."),
        ("PH(N, M, ...) __VA_OPT__(t) ## __VA_OPT__(N M) ## y", "..A.A..AA.AA"),
        (
            "PI(N, M, ...) a ## __VA_OPT__(N M) ## __VA_OPT__(M N) ## __VA_OPT__(b)",
            "AA..AA.A..AA.A..A.",
        ),
        ("PJ(N, ...) a ## __VA_OPT__(N __VA_ARGS__) ## __VA_OPT__(b)", "AA..AB.B..B."),
        ("PK(N, ...) a ## __VA_OPT__(N #N) ## __VA_OPT__(b)", "AA..ABB.B..B."),
        ("PL(N, M, ...) a ## __VA_OPT__(N M) ## __VA_OPT__()", "AA..A......"),
        ("PM(N, M, ...) a __VA_OPT__(N M) ## b", "....A.AA"),
        // Each use of a parameter counts for itself: no call joins these
        // (an `N` that is there keeps the contents from being empty).
        ("PQ(N, M, K, ...) N ## __VA_OPT__(N ## M K) ## y", "AA..AAAA.AA"),
        // Whether a token can come of it is not asked.
        ("HP(M) ( ## M", "AAA"),
        ("EMPTY", ""),
    ];
    let mut src = String::new();
    for (def, _) in forms {
        let _ = writeln!(src, "#define {def}");
    }
    src += "\
int l = __LINE__;
#define RUN(N) a ## ## N
#define RA(N) x N ## ## b
#define RB(a, ...) g(a, ## %:%: __VA_ARGS__)
#define RC(...) x __VA_OPT__(a ## ## b)
";
    with_record(&src, MemoryResolver::new(), |_, interner, rec, _| {
        assert!(rec.exps().iter().all(|e| rec.def(e.def).source != DefSource::File));
        check_forms(rec, interner, &forms);
        // With two `##` in a row no token of the list has an answer.
        for name in ["RUN", "RA", "RB", "RC"] {
            let d = last_def(rec, interner, name);
            for tok in 0..u32::try_from(rec.def(d).def.body().len()).unwrap() {
                assert_eq!(rec.paste_chain(d, tok), None, "{name} b{tok}");
            }
        }
        // A builtin has no replacement list, and an index past the end of
        // the definitions names none.
        let builtin = rec.def(last_def(rec, interner, "__LINE__"));
        assert!(builtin.def.is_builtin());
        assert_eq!(rec.paste_chain(last_def(rec, interner, "__LINE__"), 0), None);
        for i in [rec.defs().len(), u32::MAX as usize] {
            assert_eq!(rec.paste_chain(DefIx::from_index(i), 0), None);
        }
    });
}

/// One numbering of the body tokens: the index that `origin` gives for a
/// body token, a parameter's use and a made token is the one `body()`,
/// `param_uses`, `body_tokens` and `paste_chain` count by, also behind a
/// `##`, a `#`, a `__VA_OPT__` and a parameter.
#[test]
fn paste_chain_counts_like_origin() {
    let src = "\
#define F(a, b, ...) p1 a b ## 1 #a p2 ## b __VA_OPT__(p3 a ## p4 b __VA_ARGS__) ## p5 p6 b
F(x, y, z w) F(, , z) F(x, y)
#define G(a, ...) a ## __VA_OPT__(a p1 #a ## _s) ## p2 #__VA_OPT__(p3 ## a p4) a p5, ##__VA_ARGS__
G(x, y) G(, y) G(x)
#define O p1 ## p2 p3 O ## p4 p5
O F(O, G(x, y), O)
";
    with_record(src, MemoryResolver::new(), |sm, interner, rec, toks| {
        let text = |lo: Loc, hi: Loc| {
            let (f, a) = sm.offset_of(sm.spelling_loc(lo)).unwrap();
            sm.text(f)[a as usize..(a + hi.to_raw() - lo.to_raw()) as usize].to_owned()
        };
        let mut seen = HashSet::new();
        let mut kinds = [0usize; 3];
        let mut work: Vec<Loc> = toks.iter().map(|t| t.0).collect();
        while let Some(loc) = work.pop() {
            if !seen.insert(loc) {
                continue;
            }
            let written = |d: DefIx, tok: u32| {
                let w = rec.body_tokens(sm, d, tok, tok).expect("a file definition");
                let t = rec.def(d).def.body().nth(tok as usize).unwrap();
                let w = sm.text(w.file)[w.lo as usize..w.hi as usize].to_owned();
                assert_eq!(w, text(t.span.lo, t.span.hi));
                let (first, last) = rec.paste_chain(d, tok).unwrap();
                assert!(first <= tok && tok <= last);
                w
            };
            match rec.origin(sm, loc) {
                Origin::Body { exp, tok } => {
                    let w = written(rec.exp(exp).def, tok);
                    let hi = loc.with_offset(u32::try_from(w.len()).unwrap());
                    assert_eq!(w, text(loc, hi));
                    kinds[0] += 1;
                }
                Origin::Arg { exp, arg, use_tok, from, .. } => {
                    let d = rec.exp(exp).def;
                    let name = rec.def(d).def.params()[arg as usize];
                    assert_eq!(written(d, use_tok), interner.as_str(name));
                    assert!(rec.param_uses(d, arg as usize).iter().any(|u| u.tok == use_tok));
                    work.push(from);
                    kinds[1] += 1;
                }
                Origin::Made { exp: Some(e), kind, body: Some((first, last)), .. } => {
                    let d = rec.exp(e).def;
                    written(d, last);
                    let m = rec.made(sm, loc).unwrap();
                    match kind {
                        MadeKind::Paste => {
                            assert_eq!(body_index(sm, rec, m.operands[0], e), Some(first));
                            let end = *m.operands.last().unwrap();
                            assert_eq!(body_index(sm, rec, end, e), Some(last));
                        }
                        MadeKind::Stringize if m.va_opt => {
                            assert_eq!(written(d, first), "__VA_OPT__");
                            assert_eq!(written(d, last), ")");
                        }
                        MadeKind::Stringize => assert_eq!(written(d, first), "#"),
                        k => panic!("{k:?}"),
                    }
                    work.extend(m.operands);
                    kinds[2] += 1;
                }
                Origin::File(_) => {}
                o => panic!("{o:?}"),
            }
        }
        assert!(kinds.iter().all(|&n| n > 15), "{kinds:?}");
        assert!(check_chains(sm, rec) > 20);
        let map = |name| chain_map(rec, last_def(rec, interner, name));
        assert_eq!(map("F"), "..AAA..BBB...CCC.D.DD..");
    });
}

/// Which definition answers: each `#define` met has its own row, so an
/// identical or a changed redefinition, one after `#undef` and each
/// inclusion of an X-macro file have their own chain; a nested macro's
/// belongs to its own definition; a `##` that an argument brings is in no
/// definition; and a rejected definition has no row.
#[test]
fn paste_chain_per_definition() {
    let src = "\
#define D(N) kw_##N
D(a)
#define D(N) kw_##N
D(a)
#undef D
#define D(N) x N##_kw
D(a)
#include \"x.def\"
#define SECOND
#include \"x.def\"
#define IN(N) kw_##N
#define OUT(N, M) IN(N##M)
OUT(a, b)
#define ID(x) x
ID(a ## b)
#define KEPT(N) N##1
#define KEPT(N) N##
#define BAD(N) ##N
#define BADO N##
#define BADV(...) a __VA_OPT__(b ##)
CMD(a)
";
    let x = "\
#ifdef SECOND
#define X(N) N##_second
#else
#define X(N) y first_##N##_t
#endif
X(a)
#undef X
";
    let set = |o: &mut PpOptions| o.defines.push(("CMD(N)".to_owned(), Some("q c##N".to_owned())));
    let r = MemoryResolver::new().with_header("x.def", x);
    with_record_opts(src, r, set, |sm, interner, rec, _| {
        let maps = |name: &str| -> Vec<String> {
            let named = |d: &kiln_pp::Definition| interner.as_str(d.def.name()) == name;
            let ix = (0..rec.defs().len()).filter(|&i| named(&rec.defs()[i]));
            ix.map(|i| chain_map(rec, DefIx::from_index(i))).collect()
        };
        assert_eq!(maps("D"), ["AAA", "AAA", ".AAA"]);
        assert_eq!(maps("X"), [".AAAAA", "AAA"]);
        assert_eq!(maps("IN"), ["AAA"]);
        assert_eq!(maps("OUT"), ["..AAA."]);
        assert_eq!(maps("ID"), ["."]);
        assert_eq!(maps("KEPT"), ["AAA"]);
        for name in ["BAD", "BADO", "BADV"] {
            assert!(maps(name).is_empty(), "{name}");
        }
        let cmd = last_def(rec, interner, "CMD");
        assert_eq!(rec.def(cmd).source, DefSource::CommandLine);
        assert_eq!(chain_map(rec, cmd), ".AAA");
        // Each call asks its own definition.
        let mut used: Vec<_> = rec
            .mades()
            .filter_map(|b| rec.made(sm, b))
            .filter(|m| m.kind == MadeKind::Paste)
            .map(|m| rec.exp(m.exp.unwrap()).def)
            .collect();
        used.dedup();
        assert_eq!(used.len(), 8, "{used:?}");
        assert_eq!(check_chains(sm, rec), 8);
    });
}

/// One definition expanded 500 times: one definition, 500 expansions of
/// it, and each `L` is body token 0 of its own expansion.
#[test]
fn one_definition_many_expansions() {
    let mut src = String::from("#define LOG(m) L::log(m)\n");
    for i in 0..500 {
        let _ = writeln!(src, "LOG({i});");
    }
    with_record(&src, MemoryResolver::new(), |sm, _, rec, toks| {
        let files: Vec<_> = rec.defs().iter().filter(|d| d.source == DefSource::File).collect();
        assert_eq!(files.len(), 1);
        let d = rec.def_of(&files[0].def).unwrap();
        assert_eq!(rec.exps().len(), 500);
        assert!(rec.exps().iter().all(|e| e.def == d));
        assert_eq!(rec.expansions_of(d).count(), 500);
        let mut exps = HashSet::new();
        for (loc, sp) in toks {
            if sp == "L" {
                let Origin::Body { exp, tok: 0 } = rec.origin(sm, *loc) else {
                    panic!("`L` is not body token 0: {:?}", rec.origin(sm, *loc));
                };
                exps.insert(exp);
            }
        }
        assert_eq!(exps.len(), 500);
        assert!(rec.bytes() > 0);
    });
}

/// The same input gives the same record (with `__DATE__`, `__TIME__` and
/// `__COUNTER__` among the expansions).
#[test]
fn stable() {
    let src = "#include \"h.h\"\n#define D __DATE__ __TIME__ __COUNTER__\nD H(D)\n";
    let r = || MemoryResolver::new().with_header("h.h", "#define H(x) [x] #x x ## 1\n");
    let a = dump(src, r());
    assert_eq!(a, dump(src, r()));
    assert!(a.contains("record complete"), "{a}");
}

/// `-E` and its diagnostics are the same with recording on and off.
#[test]
fn e_identical_on_and_off() {
    let srcs = [
        USES,
        "#define F(x, ...) x __VA_OPT__(+) __VA_ARGS__\nF(1) F(1,) F(1, 2, 3)\n#undef F\nF(1)\n",
        "#define P _Pragma(\"once\") __LINE__\n#pragma push_macro(\"P\")\n#undef P\nP\n#pragma pop_macro(\"P\")\nP\n",
        "#define A(x) x ## +\nA(+) A(-)\n#define B(\nB\n",
        "#include \"h.h\"\n#include \"h.h\"\n",
        COND,
        "#include \"g.h\"\n#include \"g.h\"\n#include \"o.h\"\n#include \"o.h\"\n#if 1\n",
        "#define HDR \"x.h\"\n#if 0\n#include \"y.h\"\n#include_next <a.h>\n#import \"b.h\"\n#include HDR\n#embed \"data.bin\"\n#include \"unterminated\n#include <x\n#include\n#endif\nint after = 1;\n",
    ];
    for print in
        [PrintOptions::default(), PrintOptions { line_markers: true, ..PrintOptions::default() }]
    {
        for src in srcs {
            let r = || {
                MemoryResolver::new()
                    .with_header("h.h", "#define K(n) n,\nK(a) K(b)\n#undef K\n")
                    .with_header("g.h", GUARDED)
                    .with_header("o.h", "#pragma once\nint o;\n")
            };
            let off = run_with(src, r(), print, |_| {});
            let on = run_with(src, r(), print, |o| o.pp_record = true);
            assert_eq!(on.text, off.text, "-E of:\n{src}");
            assert_eq!(on.diags, off.diags, "diagnostics of:\n{src}");
        }
    }
}

/// A header's lines in the dump are the same under two main files that
/// differ before the inclusion.
#[test]
fn header_keys_under_two_mains() {
    let h = "#define S(x) (x + 1)\nS(S(2))\n";
    // The `in i<n>` field numbers instances within one translation unit:
    // it is not part of a key, so the comparison drops it.
    let mine = |d: &str| -> Vec<String> {
        d.lines()
            .filter(|l| l.split(' ').nth(1).is_some_and(|k| k.starts_with("s.h:")))
            .chain(d.lines().filter(|l| l.starts_with("tok ") && l.contains(" s.h:")))
            .map(|l| match l.rfind(" in i") {
                Some(i) => l[..i].to_owned(),
                None => l.to_owned(),
            })
            .collect()
    };
    let h = format!("{h}#if defined(S)\nint s;\n#elif 1\n#endif\n");
    let r = || MemoryResolver::new().with_header("s.h", &h).with_header("o.h", "int o;\n");
    let a = dump("#include \"s.h\"\n", r());
    let b = dump("#define ONE 1\nint i = ONE + ONE;\n#include \"o.h\"\n#include \"s.h\"\n", r());
    let (ka, kb) = (mine(&a), mine(&b));
    assert!(ka.len() > 5, "{a}");
    assert!(ka.iter().any(|l| l.starts_with("cond s.h:")), "{a}");
    assert!(b.contains(" in i2"), "{b}");
    assert_eq!(ka, kb);
}

/// A guarded header.
const GUARDED: &str = "#ifndef G_H\n#define G_H\nint g;\n#endif\n";

/// Conditionals of every kind: live, skipped, dead, not evaluated, a
/// spliced directive name, comments over two lines, and one the file ends
/// in.
const COND: &str = "\
#define TWO 2
#if 0 /* two
  lines */
int a;
#  ifdef X
#  elif Y
#  else
#  endif
#elif TWO == 2
int b;
#el\\
if 3
#else
#endif
#ifndef TWO
#elifdef TWO
#if 1 /* dead,
  two lines */
#endif
#elifndef Z
#endif
#ifdef TWO
#else
";

/// Each conditional tiles its range: from its opener's `#`, every byte is
/// in exactly one directive line or one group, in chain order, and the
/// last group of an unterminated one runs to the end of the file.
#[test]
fn conditionals_tile() {
    let src = format!("{COND}#endif\n{COND}");
    with_record(&src, MemoryResolver::new(), |sm, _, rec, _| {
        let mut seen = 0;
        for (i, c) in rec.conds().iter().enumerate() {
            if !c.kind().is_opener() {
                assert!(c.opener().is_some(), "row {i} has no opener");
                continue;
            }
            seen += 1;
            let mut pos = c.hash;
            let mut at = CondIx::from_index(i);
            loop {
                let x = rec.cond(at);
                assert_eq!(x.directive().lo, pos, "row {}", at.index());
                assert!(x.directive().hi >= x.directive().lo);
                pos = x.directive().hi;
                match rec.group(sm, at) {
                    Some(g) => {
                        assert_eq!(g.lo, pos);
                        assert!(g.hi >= g.lo);
                        pos = g.hi;
                    }
                    None => assert_eq!(x.kind(), CondKind::Endif),
                }
                match x.next() {
                    Some(n) => {
                        assert_eq!(rec.cond(n).opener(), Some(CondIx::from_index(i)));
                        at = n;
                    }
                    None => break,
                }
            }
            let last = rec.cond(at);
            if c.is_unterminated() {
                assert_ne!(last.kind(), CondKind::Endif);
                let (f, off) = sm.offset_of(pos).unwrap();
                assert_eq!(off as usize, sm.text(f).len(), "the last group ends the file");
            } else {
                assert_eq!(last.kind(), CondKind::Endif, "conditional at row {i}");
            }
        }
        assert!(seen >= 10, "{seen} conditionals");
        let unterminated = rec.conds().iter().filter(|c| c.is_unterminated()).count();
        assert_eq!(unterminated, 1);
        let dead = rec.conds().iter().filter(|c| c.outcome() == CondOutcome::Dead).count();
        let not_evaluated =
            rec.conds().iter().filter(|c| c.outcome() == CondOutcome::NotEvaluated).count();
        assert!(dead >= 8 && not_evaluated >= 2, "dead {dead}, not evaluated {not_evaluated}");
    });
}

/// A header entered twice has its rows twice, each instance's rows
/// together and in directive order, and two runs give the same rows.
#[test]
fn rows_per_instance_and_stable() {
    let src = "#include \"c.h\"\n#define K 1\n#include \"c.h\"\n";
    let r =
        || MemoryResolver::new().with_header("c.h", "#ifdef K\nint k;\n#else\nint n;\n#endif\n");
    let a = dump(src, r());
    assert_eq!(a, dump(src, r()));
    with_record(src, r(), |sm, _, rec, _| {
        let entered: Vec<_> = rec
            .incs()
            .iter()
            .filter_map(|x| match x.outcome {
                IncOutcome::Entered { base } => Some(base),
                _ => None,
            })
            .collect();
        assert_eq!(entered.len(), 2);
        assert_eq!(rec.conds().len(), 6);
        for (k, base) in entered.iter().enumerate() {
            let rows = &rec.conds()[3 * k..3 * k + 3];
            let kinds: Vec<_> = rows.iter().map(kiln_pp::Conditional::kind).collect();
            assert_eq!(kinds, [CondKind::Ifdef, CondKind::Else, CondKind::Endif]);
            for c in rows {
                let IncContext::Inclusion(i) = rec.inclusion_of(sm, c.hash) else {
                    panic!("a header row outside an inclusion");
                };
                assert_eq!(rec.inc(i).outcome, IncOutcome::Entered { base: *base });
            }
        }
        let first: Vec<_> = rec.conds()[..3].iter().map(kiln_pp::Conditional::outcome).collect();
        let second: Vec<_> = rec.conds()[3..].iter().map(kiln_pp::Conditional::outcome).collect();
        assert_eq!(first, [CondOutcome::NotTaken, CondOutcome::Taken, CondOutcome::Closes]);
        assert_eq!(second, [CondOutcome::Taken, CondOutcome::NotTaken, CondOutcome::Closes]);
        // The same keys: equal offsets in each instance's range.
        let off = |c: &kiln_pp::Conditional| sm.offset_of(c.hash).unwrap().1;
        for k in 0..3 {
            assert_eq!(off(&rec.conds()[k]), off(&rec.conds()[k + 3]));
        }
    });
}

/// `inclusion_of` is total: the main file is `Main`, the predefines
/// `Builtin`, a header its instance, a macro location the context of its
/// outermost invocation, and anything else `Unknown`; a nested instance's
/// chain walks out to the main file's directive.
#[test]
fn include_contexts() {
    let src = "#define M(x) x\n#include \"w.h\"\nint m = M(1);\n";
    let r = MemoryResolver::new()
        .with_header("w.h", "#include \"c.h\"\nint w = M(2);\n")
        .with_header("c.h", "int c = M(3);\n");
    with_record(src, r, |sm, _, rec, toks| {
        let main = rec.incs()[0].hash;
        assert_eq!(rec.inclusion_of(sm, main), IncContext::Main);
        assert_eq!(rec.inclusion_of(sm, Loc::INVALID), IncContext::Unknown);
        let builtin = rec.defs().iter().find(|d| d.source == DefSource::Predefined).unwrap();
        assert_eq!(rec.inclusion_of(sm, builtin.hash), IncContext::Builtin);
        assert_eq!(rec.incs().len(), 2);
        let (w, c) = (rec.incs()[0].clone(), rec.incs()[1].clone());
        assert_eq!((w.kind, c.kind), (IncKind::Include, IncKind::Include));
        assert_eq!(w.parent(), None);
        let IncContext::Inclusion(wi) = rec.inclusion_of(sm, c.hash) else {
            panic!("c's directive")
        };
        assert_eq!(c.parent(), Some(wi));
        let ci = IncIx::from_index(1);
        let chain: Vec<_> = rec.context(ci).map(IncIx::index).collect();
        assert_eq!(chain, [1, 0]);
        assert_eq!(rec.instances_of(c.file.unwrap()).count(), 1);
        // Each `M(...)` result token's context is that of its invocation.
        let want = [IncContext::Inclusion(ci), IncContext::Inclusion(wi), IncContext::Main];
        let got: Vec<_> = toks
            .iter()
            .filter(|(l, _)| sm.is_macro_loc(*l))
            .map(|(l, _)| rec.inclusion_of(sm, *l))
            .collect();
        assert_eq!(got, want);
    });
}

/// Installing a preprocessor-state record makes the record incomplete.
#[test]
fn restored_state_is_a_gap() {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", "X\n".to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.enter_main_file(main);
    assert!(pp.record().unwrap().is_complete());
    pp.install_state(&PpState::default(), Loc::INVALID);
    let rec = pp.record().unwrap();
    assert!(!rec.is_complete());
    assert_eq!(rec.restored_why(), RestoredWhy::STATE_RECORD);
    assert!(
        rec.dump(&sm, &interner, &[]).ends_with("record incomplete: restored (state-record)\n")
    );
}

/// Recording off: no record.
#[test]
fn off_by_default() {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let pp = Preprocessor::new(&sm, &engine, &interner, PpOptions::new(Std::Cxx26));
    assert!(pp.record().is_none());
}

// ---- stage 3: made tokens, condition reads, queries, push/pop ----

/// Macros and conditions that use every stage-3 table: pastes (a chain,
/// placemarkers, a forwarded argument, a pasted operand, `#x ## y`, an
/// invalid one), `#__VA_OPT__`, `#__VA_ARGS__`, conditions with every
/// kind of read, feature queries and `push_macro`/`pop_macro`.
const STAGE3: &str = "\
#define CAT(a, b) a ## b
#define XCAT(a, b) CAT(a, b)
#define CAT3(a, b, c) a ## b ## c
#define UDL(x) #x ## _s
#define VS(...) #__VA_OPT__(a ## __VA_ARGS__ b)
#define S(...) #__VA_ARGS__
#define BAD(a) a ## +
#define D defined(E)
#define F(x) x
int CAT3(x, y, z), CAT3(, q, ), XCAT(CAT(p, q), r);
long operator\"\"_s(const char *, decltype(sizeof 0));
long u = UDL(w);
const char *s1 = VS(1 2), *s2 = VS(), *s3 = S(a, b);
int bad = BAD(1) 2;
#if defined(A) && B > 2 || 0 && defined(C)
#elif F(G) + H
#elif D
#endif
#ifdef A
#elifndef A
#endif
#if __has_include(\"h.h\") && __has_cpp_attribute(nodiscard) && __has_feature(cxx_rvalue_references)
#endif
#if 1 + 2 && true
#endif
#if V W
#endif
#pragma push_macro(\"F\")
#undef F
#pragma pop_macro(\"F\")
#pragma pop_macro(\"F\")
_Pragma(\"push_macro(\\\"D\\\")\") _Pragma(\"pop_macro(\\\"D\\\")\")
";

/// A condition with no identifier but `true`/`false` (after removing
/// comments, literals with their encoding prefixes, and pp-numbers): it
/// reads nothing.
fn literally_constant(text: &str) -> bool {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
        } else if c == b'/' && b.get(i + 1) == Some(&b'/') {
            break;
        } else if c == b'\'' || c == b'"' {
            i += 1;
            while i < b.len() && b[i] != c {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i += 1;
        } else if c.is_ascii_digit() {
            while i < b.len()
                && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'.' | b'\''))
            {
                i += 1;
            }
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let prefix = matches!(&text[s..i], "L" | "u" | "U" | "u8")
                && matches!(b.get(i), Some(b'\'' | b'"'));
            if !prefix && !matches!(&text[s..i], "true" | "false") {
                return false;
            }
        } else {
            i += 1;
        }
    }
    true
}

/// The directive's text after its name (`#  if` -> the condition).
fn condition_text(sm: &SourceManager, d: kiln_source::Span) -> &str {
    let (f, lo) = sm.offset_of(d.lo).unwrap();
    let (_, hi) = sm.offset_of(d.hi).unwrap();
    let t = &sm.text(f)[lo as usize..hi as usize];
    let t = t.trim_start_matches('#').trim_start();
    t.trim_start_matches(|c: char| c.is_ascii_alphabetic())
}

/// A host run's tokens and, with recording on, its coverage and
/// `bytes()`.
type HostRun = (Vec<String>, Option<(Coverage, usize)>);

/// What [`check_complete`] saw.
#[derive(Debug, Default)]
struct Coverage {
    made_tokens: usize,
    made_rows: usize,
    evaluated: usize,
    reads: usize,
    constant: usize,
    partial: usize,
}

fn check_stringize_made(sm: &SourceManager, rec: &PpRecord, base: Loc, m: &Made<'_>) {
    let toks: Vec<_> = rec
        .stringized_tokens(sm, base)
        .expect("a `Stringize` made entry answers stringized_tokens()")
        .collect();
    let exp_len = if m.va_opt {
        m.operands.len()
    } else {
        let arg = m.arg.expect("a `#x` without its argument") as usize;
        m.exp.and_then(|e| rec.args(e).nth(arg)).map_or(0, |a| a.toks.len())
    };
    assert_eq!(toks.len(), exp_len);
    if let Some(&(_, first_space)) = toks.first() {
        assert!(!first_space, "first stringized token never has space_before");
    }
}

/// The stage-3 completeness checks (spec/pp.md "Preprocessing record",
/// coverage): every token spelled in scratch space derives to a made
/// entry with its derivation (a paste's operands, a `#x`'s argument, a
/// `#__VA_OPT__`'s operands, or a builtin), every made entry answers
/// `made` and is listed by `mades_of` its expansion; every evaluated
/// condition has reads, is partial or is literally constant, each
/// `#ifdef` form has exactly one `tested` read, a condition not evaluated
/// has none, and the `expanded` reads are exactly the expansions entered
/// in the directive; and every paste lies in one chain of its definition
/// ([`check_chains`]).
fn check_complete(sm: &SourceManager, rec: &PpRecord, toks: &[Loc]) -> Coverage {
    let mut cov = Coverage::default();
    for &t in toks {
        if !sm.is_macro_loc(t) {
            continue;
        }
        let scratch = sm.is_written_in_scratch_space(sm.spelling_loc(t));
        let mut l = t;
        let made = loop {
            match rec.origin(sm, l) {
                Origin::Made { .. } => break true,
                Origin::Arg { from, .. } if sm.is_macro_loc(from) => l = from,
                Origin::Arg { .. } | Origin::Body { .. } | Origin::File(_) => break false,
                Origin::Unknown => panic!("a token the record did not see made"),
                Origin::Imported { .. } => panic!("a token of an image in a recorded unit"),
            }
        };
        if scratch {
            assert!(made, "a scratch-space token with no made origin");
            cov.made_tokens += 1;
        }
    }
    for (k, base) in rec.mades().enumerate() {
        let m = rec.made(sm, base).expect("a made entry answers made()");
        match m.kind {
            MadeKind::Paste => {
                assert!(m.operands.len() >= 2, "a paste with {} operands", m.operands.len());
                cov.made_rows += 1;
                for &op in m.operands {
                    assert!(sm.is_macro_loc(op), "an operand is a macro location");
                }
            }
            MadeKind::Stringize if m.va_opt => {
                cov.made_rows += 1;
                check_stringize_made(sm, rec, base, &m);
            }
            MadeKind::Stringize => check_stringize_made(sm, rec, base, &m),
            _ => assert!(m.operands.is_empty()),
        }
        // `mades_of` is a scan: check a prefix.
        if let Some(e) = m.exp
            && k < 300
        {
            assert!(rec.mades_of(e).any(|b| b == base), "mades_of misses a made entry");
        }
    }
    // The `IN_DIRECTIVE` expansions by the expansion location of their
    // name.
    let mut in_dir: Vec<(Loc, ExpIx)> = (0..rec.exps().len())
        .map(ExpIx::from_index)
        .filter(|&e| rec.flags(e).contains(ExpFlags::IN_DIRECTIVE))
        .map(|e| (sm.expansion_loc(rec.exp(e).name), e))
        .collect();
    in_dir.sort_unstable_by_key(|&(at, e)| (at, e.index()));
    for (i, c) in rec.conds().iter().enumerate() {
        let ix = CondIx::from_index(i);
        let reads = rec.reads(ix);
        let evaluated = !matches!(c.kind(), CondKind::Else | CondKind::Endif)
            && matches!(c.outcome(), CondOutcome::Taken | CondOutcome::NotTaken);
        if !evaluated {
            assert!(reads.is_empty() && !rec.reads_partial(ix), "reads of an unevaluated row");
            continue;
        }
        cov.evaluated += 1;
        cov.reads += reads.len();
        let partial = rec.reads_partial(ix);
        cov.partial += usize::from(partial);
        let text = condition_text(sm, c.directive());
        if reads.is_empty() && !partial {
            assert!(literally_constant(text), "no reads for `{text}`");
            cov.constant += 1;
        }
        let ifdef_form = matches!(
            c.kind(),
            CondKind::Ifdef | CondKind::Ifndef | CondKind::Elifdef | CondKind::Elifndef
        );
        if ifdef_form && !partial {
            assert_eq!(reads.len(), 1, "`{text}`");
            assert_eq!(reads[0].kind(), ReadKind::Tested);
        }
        let d = c.directive();
        let lo = in_dir.partition_point(|&(at, _)| at < d.lo);
        let hi = in_dir.partition_point(|&(at, _)| at < d.hi);
        let mut entered: Vec<ExpIx> = in_dir[lo..hi].iter().map(|&(_, e)| e).collect();
        entered.sort_unstable_by_key(|e| e.index());
        let expanded: Vec<ExpIx> = reads
            .iter()
            .filter_map(|r| match r.kind() {
                ReadKind::Expanded(e) => Some(e),
                _ => None,
            })
            .collect();
        assert_eq!(expanded, entered, "the expansions of `{text}`");
    }
    check_inc_reads(rec, &in_dir);
    check_chains(sm, rec);
    cov
}

fn check_inc_reads(rec: &PpRecord, in_dir: &[(Loc, ExpIx)]) {
    for (i, inc) in rec.incs().iter().enumerate() {
        let ix = IncIx::from_index(i);
        let reads = rec.reads(ix);
        assert!(
            reads.iter().all(|r| matches!(r.kind(), ReadKind::Expanded(_))),
            "inclusion reads are Expanded only: {reads:?}"
        );
        if !inc.hash.is_valid() || !inc.end.is_valid() {
            continue;
        }
        let d = inc.directive();
        let lo = in_dir.partition_point(|&(at, _)| at < d.lo);
        let hi = in_dir.partition_point(|&(at, _)| at < d.hi);
        let mut entered: Vec<ExpIx> = in_dir[lo..hi].iter().map(|&(_, e)| e).collect();
        entered.sort_unstable_by_key(|e| e.index());
        let expanded: Vec<ExpIx> = reads
            .iter()
            .filter_map(|r| match r.kind() {
                ReadKind::Expanded(e) => Some(e),
                _ => None,
            })
            .collect();
        assert_eq!(expanded, entered, "the expansions of inclusion {:?}", inc.written);
    }
}

/// The token locations of [`with_record`]'s tokens.
fn locs(toks: &[(Loc, String)]) -> Vec<Loc> {
    toks.iter().map(|t| t.0).collect()
}

fn stage3_headers() -> MemoryResolver {
    MemoryResolver::new()
        .with_header("h.h", "#define K(n) n,\nK(a) K(b)\n#undef K\n")
        .with_header("g.h", GUARDED)
}

/// [cpp.concat], [cpp.stringize], [cpp.subst]/3, [cpp.cond]: the stage-3
/// completeness checks over every table's cases.
#[test]
fn stage3_complete() {
    with_record(STAGE3, stage3_headers(), |sm, _, rec, toks| {
        let cov = check_complete(sm, rec, &locs(toks));
        assert!(cov.made_tokens >= 6 && cov.made_rows >= 6, "{cov:?}");
        assert!(cov.evaluated >= 8 && cov.constant >= 1 && cov.partial >= 1, "{cov:?}");
        assert!(rec.queries().len() >= 3);
        assert_eq!(rec.stack_events().len(), 5);
    });
    let src = format!("{USES}{COND}");
    with_record(&src, MemoryResolver::new(), |sm, _, rec, toks| {
        check_complete(sm, rec, &locs(toks));
    });
}

/// [cpp.concat]/3: the operands are the tokens pasted: for `CAT(ab, cd)`
/// they are spelled `ab` and `cd`, a pasted operand is itself made, and a
/// placemarker paste leaves the surviving token's origin unchanged.
#[test]
fn paste_operands() {
    let src = "#define CAT(a, b) a ## b\n#define XCAT(a, b) CAT(a, b)\n\
               int CAT(ab, cd);\nint XCAT(CAT(p, q), r);\nint CAT(, solo);\n";
    with_record(src, MemoryResolver::new(), |sm, _, rec, toks| {
        let at = |s: &str| toks.iter().find(|t| t.1 == s).unwrap().0;
        let spelled = |l: Loc| {
            let (f, o) = sm.offset_of(sm.spelling_loc(l)).unwrap();
            let t = &sm.text(f)[o as usize..];
            t[..t.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(t.len())].to_owned()
        };
        let m = rec.made(sm, at("abcd")).unwrap();
        assert_eq!(m.kind, MadeKind::Paste);
        let ops: Vec<_> = m.operands.iter().map(|&o| spelled(o)).collect();
        assert_eq!(ops, ["ab", "cd"]);
        let m = rec.made(sm, at("pqr")).unwrap();
        assert_eq!(m.operands.len(), 2);
        // The operand is the substituted argument token (forwarded by
        // `XCAT`): following `from` reaches the token the inner paste made.
        let mut op = m.operands[0];
        assert!(rec.made(sm, op).is_none());
        while let Origin::Arg { from, .. } = rec.origin(sm, op) {
            op = from;
        }
        let inner = rec.made(sm, op).expect("the pasted operand is made");
        assert_eq!(rec.made_text(sm, inner.base), Some("pq"));
        assert_eq!(spelled(m.operands[1]), "r");
        let solo = at("solo");
        assert!(rec.made(sm, solo).is_none());
        assert!(matches!(rec.origin(sm, solo), Origin::Arg { arg: 1, .. }));
        assert_eq!(rec.mades_of(m.exp.unwrap()).count(), 1);
    });
}

/// Recording on and off give the same tokens: every location, kind and
/// symbol (the record interns nothing and allocates no location).
#[test]
fn same_tokens_on_and_off() {
    let run = |src: &str, on: bool| {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut opts.predefines);
        opts.reproducible_time = Some(("Jan  1 2000".to_owned(), "00:00:00".to_owned()));
        opts.pp_record = on;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(stage3_headers()));
        pp.enter_main_file(main);
        let mut v = Vec::new();
        loop {
            let t = pp.next();
            if t.kind == TokKind::Eof {
                break;
            }
            v.push(format!("{} {} {:?}", t.span.lo.to_raw(), t.span.hi.to_raw(), t.kind));
        }
        v.push(format!("symbols {}", interner.intern("zz_last_symbol").index()));
        v
    };
    for src in [STAGE3, USES, COND] {
        assert_eq!(run(src, true), run(src, false), "{src}");
    }
}

/// [cpp.cond]/1, [cpp.include]: `cond_at` gives the innermost group
/// holding a location, in a skipped group too, each instance of a header
/// its own rows, a macro location through its expansion location, and
/// `None` on a directive line or outside every group; `enclosing` walks
/// out.
#[test]
fn cond_at_and_enclosing() {
    let h =
        "#ifdef K\nint k;\n#if 0\nint dead;\n#endif\nint k2;\n#else\nint n;\n#endif\nint after;\n";
    let src = "#include \"c.h\"\n#define K 1\n#include \"c.h\"\n#define M(x) x\n#if 1\nint M(y);\n#endif\n";
    let r = MemoryResolver::new().with_header("c.h", h);
    with_record(src, r, |sm, _, rec, toks| {
        let off = |s: &str| u32::try_from(h.find(s).unwrap()).unwrap();
        let row = |l: Loc| {
            let i = rec.conds().iter().position(|c| c.hash == l).unwrap();
            CondIx::from_index(i)
        };
        let bases: Vec<Loc> = rec
            .incs()
            .iter()
            .filter_map(|x| match x.outcome {
                IncOutcome::Entered { base } => Some(base),
                _ => None,
            })
            .collect();
        assert_eq!(bases.len(), 2);
        let mut seen = HashSet::new();
        for &b in &bases {
            let at = |s: &str| b.with_offset(off(s));
            let (ifdef, if0, els) = (row(at("#ifdef")), row(at("#if 0")), row(at("#else")));
            assert!(seen.insert(ifdef.index()), "each instance has its own rows");
            assert_eq!(rec.cond_at(sm, at("int k;")), Some(ifdef));
            assert_eq!(rec.cond_at(sm, at("int dead")), Some(if0));
            assert_eq!(rec.cond_at(sm, at("int k2")), Some(ifdef));
            assert_eq!(rec.cond_at(sm, at("int n")), Some(els));
            assert_eq!(rec.cond_at(sm, at("int after")), None);
            assert_eq!(rec.cond_at(sm, at("#if 0")), Some(ifdef), "a nested directive");
            assert_eq!(rec.cond_at(sm, at("#ifdef")), None, "the opener's own line");
            assert_eq!(rec.enclosing(if0), Some(ifdef));
            assert_eq!(rec.enclosing(row(at("#endif\nint k2"))), Some(ifdef));
            assert_eq!(rec.enclosing(ifdef), None);
            assert_eq!(rec.enclosing(els), None);
        }
        let y = toks.iter().find(|t| t.1 == "y").unwrap().0;
        assert!(sm.is_macro_loc(y));
        let main_if = rec.cond_at(sm, y).unwrap();
        assert_eq!(rec.cond(main_if).kind(), CondKind::If);
        assert_eq!(rec.inclusion_of(sm, rec.cond(main_if).hash), IncContext::Main);
        assert_eq!(rec.cond_at(sm, Loc::INVALID), None);
    });
}

/// [cpp.pragma]: each `pop_macro` names the `push_macro` it undid, nested
/// pushes of one name pop in reverse, other names do not interfere, and a
/// pop with nothing pushed is `PopUnmatched`.
#[test]
fn push_and_pop_pairs() {
    use StackKind::{Pop, PopUnmatched, Push};
    let src = "#define A 1\n#pragma push_macro(\"A\")\n#pragma push_macro(\"B\")\n\
               #pragma push_macro(\"A\")\n#undef A\n#pragma pop_macro(\"A\")\n\
               #pragma pop_macro(\"B\")\n#pragma pop_macro(\"A\")\n#pragma pop_macro(\"A\")\n";
    with_record(src, MemoryResolver::new(), |_, interner, rec, _| {
        let ev = rec.stack_events();
        let kinds: Vec<_> = ev.iter().map(StackEvent::kind).collect();
        assert_eq!(kinds, [Push, Push, Push, Pop, Pop, Pop, PopUnmatched]);
        let pairs: Vec<_> = (0..ev.len()).map(|i| rec.push_of(i)).collect();
        assert_eq!(pairs, [None, None, None, Some(2), Some(1), Some(0), None]);
        let name = |d: Option<DefIx>| d.map(|d| interner.as_str(rec.def(d).def.name()));
        assert_eq!(name(ev[0].def()), Some("A"));
        assert_eq!(ev[3].def(), ev[0].def(), "restores the saved definition");
        assert_eq!(ev[3].replaced(), None, "A was undefined");
        assert_eq!(ev[4].def(), None, "B was never defined");
        assert!(ev.iter().all(|e| e.exp().is_none()));
    });
}

/// The new tables are counted in `bytes()` (the memory report's row).
#[test]
fn stage3_bytes() {
    let base = "#define X 1\n";
    let mut src = base.to_owned();
    for _ in 0..200 {
        src.push_str("#pragma push_macro(\"X\")\n#if defined(X) && X\n#endif\n");
    }
    let b0 = with_record(base, MemoryResolver::new(), |_, _, rec, _| rec.bytes());
    with_record(&src, MemoryResolver::new(), |_, _, rec, _| {
        assert_eq!(rec.stack_events().len(), 200);
        let reads: usize =
            (0..rec.conds().len()).map(|i| rec.reads(CondIx::from_index(i)).len()).sum();
        assert_eq!(reads, 400);
        let floor = 200 * size_of::<StackEvent>() + reads * size_of::<kiln_pp::Read>();
        assert!(rec.bytes() >= b0 + floor, "{} < {b0} + {floor}", rec.bytes());
    });
}

/// The host's libstdc++ search list and predefines (spec/pp.md
/// "Preprocessing record", coverage); `None` without libstdc++ headers.
fn host_search(test: &str) -> Option<(&'static str, Vec<SearchDirSpec>, String)> {
    let triple = match std::env::consts::ARCH {
        "aarch64" => "aarch64-unknown-linux-gnu",
        "x86_64" => "x86_64-unknown-linux-gnu",
        _ => return None,
    };
    let resource = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resource");
    let list = toolchain::libstdcxx_search_list(&resource, triple)?;
    let res_inc = resource.join("include").display().to_string();
    let mut dirs = Vec::new();
    let mut on = false;
    for line in list.lines() {
        if line.starts_with("#include <...>") {
            on = true;
        } else if line.starts_with("End of search list") {
            on = false;
        } else if on && let Some(p) = line.strip_prefix(' ') {
            let p =
                if p.ends_with("/lib/clang/19/include") { res_inc.clone() } else { p.to_owned() };
            dirs.push(SearchDirSpec::new(p, DirGroup::System));
        }
    }
    if !dirs.iter().any(|d| std::path::Path::new(&d.path).join("vector").is_file()) {
        toolchain::missing(toolchain::REQUIRE_GCC, test, "no libstdc++ headers on this host");
        return None;
    }
    let pre =
        std::fs::read_to_string(resource.join(format!("predefines/{triple}.c++26.txt"))).ok()?;
    Some((triple, dirs, pre))
}

/// Runs `src` against the host's headers (plus `extra` `-I` directories
/// and `#define` lines) with recording `on`, returning the tokens'
/// locations and kinds, the record's coverage and `bytes()`.
fn host_run(test: &str, src: &str, extra: &[String], defines: &str, on: bool) -> Option<HostRun> {
    let (triple, mut dirs, pre) = host_search(test)?;
    let mut angled: Vec<_> =
        extra.iter().map(|p| SearchDirSpec::new(p.clone(), DirGroup::Angled)).collect();
    angled.append(&mut dirs);
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    opts.predefines = format!("{pre}{defines}");
    opts.reproducible_time = Some(("Jan  1 2000".to_owned(), "00:00:00".to_owned()));
    opts.pp_record = on;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    let mut fs = RealFs::new();
    let list = SearchList::build(&angled, true, &mut fs);
    pp.set_include_resolver(Box::new(HeaderSearch::new(fs, list)));
    pp.set_feature_queries(Box::new(ClangFeatures::new(triple, Std::Cxx26, &[]).unwrap()));
    pp.enter_main_file(main);
    let mut seen = Vec::new();
    let mut toks = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        seen.push(t.span.lo);
        toks.push(format!("{} {:?}", t.span.lo.to_raw(), t.kind));
    }
    toks.push(format!("symbols {}", interner.intern("zz_last_symbol").index()));
    let cov = pp.record().map(|rec| {
        assert!(rec.is_complete());
        (check_complete(&sm, rec, &seen), rec.bytes())
    });
    Some((toks, cov))
}

fn host_tu(test: &str, src: &str, extra: &[String], defines: &str) {
    let t = Instant::now();
    let Some((on, cov)) = host_run(test, src, extra, defines, true) else { return };
    let t_on = t.elapsed();
    let (off, _) = host_run(test, src, extra, defines, false).unwrap();
    assert_eq!(on.len(), off.len());
    assert!(on == off, "tokens differ with recording on and off");
    let (cov, bytes) = cov.unwrap();
    println!("{} tokens, {cov:?}, record {bytes} B, {t_on:?} with recording", on.len());
    assert!(cov.made_tokens > 0 && cov.evaluated > 1000 && cov.reads > 1000, "{cov:?}");
}

/// The completeness checks on a real translation unit: `<bits/stdc++.h>`
/// (skipped without libstdc++ headers).
#[test]
fn real_tu_complete() {
    host_tu("real_tu_complete", "#include <bits/stdc++.h>\n", &[], "");
}

/// The completeness checks on any file: `KILN_PP_RECORD_TU=<file>` with
/// `KILN_PP_RECORD_ARGS` holding its `-I<dir>` and `-D<name>[=<value>]`
/// (skipped when unset; used for large real sources).
#[test]
fn real_tu_from_env() {
    let Ok(file) = std::env::var("KILN_PP_RECORD_TU") else { return };
    let args = std::env::var("KILN_PP_RECORD_ARGS").unwrap_or_default();
    let mut dirs = Vec::new();
    let mut defines = String::new();
    for a in args.split_whitespace() {
        if let Some(d) = a.strip_prefix("-I") {
            dirs.push(d.to_owned());
        } else if let Some(d) = a.strip_prefix("-D") {
            let (n, v) = d.split_once('=').unwrap_or((d, "1"));
            let _ = writeln!(defines, "#define {n} {v}");
        }
    }
    host_tu("real_tu_from_env", &format!("#include \"{file}\"\n"), &dirs, &defines);
}

// ---- stage 4: carriage in a snapshot ----

/// How a carriage test configures each preprocessor (the producer, the
/// consumer, the producer going on): the same, as a consumer's command
/// line repeats the producer's.
struct Setup {
    predefines: String,
    resolver: Box<dyn Fn() -> Box<dyn IncludeResolver>>,
    triple: Option<&'static str>,
    /// `import std;` from this directory's `std.cppm`.
    std_dir: Option<std::path::PathBuf>,
}

impl Setup {
    fn memory(r: MemoryResolver) -> Setup {
        Setup {
            predefines: PREDEFINES.to_owned(),
            resolver: Box::new(move || Box::new(r.clone())),
            triple: None,
            std_dir: None,
        }
    }

    /// The host's headers: `dirs` first, then the C library and resource
    /// directories of the libstdc++ search list (`libcxx`: without its
    /// C++ directories); `None` without them.
    fn host(test: &str, dirs: &[&str], libcxx: bool) -> Option<Setup> {
        let (triple, list, pre) = host_search(test)?;
        let mut all: Vec<SearchDirSpec> =
            dirs.iter().map(|d| SearchDirSpec::new((*d).to_owned(), DirGroup::System)).collect();
        all.extend(list.into_iter().filter(|d| !libcxx || !d.path.contains("/c++/")));
        Some(Setup {
            predefines: pre,
            resolver: Box::new(move || {
                let mut fs = RealFs::new();
                let list = SearchList::build(&all, true, &mut fs);
                Box::new(HeaderSearch::new(fs, list))
            }),
            triple: Some(triple),
            std_dir: None,
        })
    }

    fn preprocessor<'a, 'd>(
        &self,
        sm: &'a SourceManager,
        engine: &'d DiagEngine<'a>,
        interner: &'a Interner,
        on: bool,
    ) -> Preprocessor<'a, 'd> {
        let mut o = PpOptions::new(Std::Cxx26);
        o.predefines.clone_from(&self.predefines);
        o.reproducible_time = Some(("Jan  1 2000".to_owned(), "00:00:00".to_owned()));
        o.main_is_header = true;
        o.pp_record = on;
        if let Some(d) = &self.std_dir {
            o.modules =
                Some(ModuleOptions { std_dir: Some(d.clone()), ..ModuleOptions::default() });
        }
        let mut pp = Preprocessor::new(sm, engine, interner, o);
        pp.set_include_resolver((self.resolver)());
        if let Some(t) = self.triple {
            pp.set_feature_queries(Box::new(ClangFeatures::new(t, Std::Cxx26, &[]).unwrap()));
        }
        pp
    }
}

/// Every token's location to the end of the main file.
fn all_locs(pp: &mut Preprocessor<'_, '_>) -> Vec<Loc> {
    let mut v = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            return v;
        }
        v.push(t.span.lo);
    }
}

/// The producer's snapshot of `prefix` (read as its main file, recording
/// `on`): the interner, the source manager, the engine, and the
/// preprocessor followed by its record (spec/pp.md "Preprocessing
/// record", stage 4), with the length of the preprocessor's part.
struct Carried {
    bytes: [Vec<u8>; 4],
    pp_len: usize,
}

/// What [`carry`] measured.
#[derive(Debug)]
struct CarryRun {
    cov: Coverage,
    bytes: usize,
    record_snap: usize,
    tokens: usize,
}

/// spec/pp.md "Preprocessing record", stage 4: `prefix` read as a
/// producer's main file, snapshotted with its record, and `main` read
/// after it two ways, by the producer going on (as if the prefix had been
/// read here) and by a fresh front end restored from the snapshot. The
/// two records are equal byte for byte in their encoding (every table,
/// index for index and `Loc` for `Loc`, the restore laying the prefix out
/// as the producer did) and in their dump, and the restored one passes the
/// completeness checks over the prefix's tokens and the main file's.
fn carry(s: &Setup, prefix: &str, main: &str) -> CarryRun {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut pp = s.preprocessor(&sm, &engine, &interner, true);
    let pf = sm.add_virtual("prefix.h", prefix.to_owned()).unwrap();
    pp.enter_main_file(pf);
    let mut toks = all_locs(&mut pp);
    pp.end_main_file().unwrap();
    let snap = snapshot_with_record(&interner, &sm, &engine, &pp);

    let interner2: Interner = from_bytes(&snap.bytes[0]).unwrap();
    let sm2: SourceManager = from_bytes(&snap.bytes[1]).unwrap();
    let mut engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
    engine2.snap_restore(&mut Reader::new(&snap.bytes[2])).unwrap();
    let mut pp2 = s.preprocessor(&sm2, &engine2, &interner2, true);
    let mut r = Reader::new(&snap.bytes[3]);
    pp2.snap_restore(&mut r).unwrap();
    assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
    r.finish().unwrap();

    let m1 = sm.add_virtual("t.cpp", main.to_owned()).unwrap();
    let m2 = sm2.add_virtual("t.cpp", main.to_owned()).unwrap();
    assert_eq!(m1, m2);
    pp.enter_next_main_file(m1).unwrap();
    pp2.enter_next_main_file(m2).unwrap();
    let main_toks = all_locs(&mut pp);
    assert_eq!(all_locs(&mut pp2), main_toks, "the restored front end read other tokens");
    toks.extend(&main_toks);
    let (a, b) = (pp.record().unwrap(), pp2.record().unwrap());
    assert!(a.is_complete());
    assert_same_record(a, b);
    assert_eq!(a.dump(&sm, &interner, &[]), b.dump(&sm2, &interner2, &[]));
    assert_same_fates((&sm, &interner, a, &toks), (&sm2, &interner2, b, &main_toks));
    let cov = check_complete(&sm2, b, &toks);
    let record_snap = snap.bytes[3].len() - snap.pp_len;
    CarryRun { cov, bytes: b.bytes(), record_snap, tokens: toks.len() }
}

/// A carried record is the original, fate logs included (WP-5043): its
/// encoding is the original's byte for byte, and it is complete.
fn assert_same_record(a: &PpRecord, b: &PpRecord) {
    assert_eq!(b.gaps(), RecordFlags::default());
    assert!(b.restored_why().is_empty());
    assert!(to_bytes(a) == to_bytes(b), "the restored record differs from the original");
}

/// KM-1 and KM-4 answer the same through a carried prefix as in the
/// producer going on (WP-5043): the restore lays the prefix out as the
/// producer did, so every answer is equal `Loc` for `Loc` (the fates dump:
/// every argument and copied replacement-list token, every carried
/// position) and for every token received. The restored F1 check, given
/// only the main file's tokens (`check_fates` counts a delivery in a
/// carried run as received), finds no mismatch the producer's, given every
/// token, does not (here the prefix is the producer's first main file, not
/// an inclusion, so its tokens are written `Outside` the unit in both), and
/// the carried checks are equal and clean.
fn assert_same_fates(
    (sm, interner, a, all): (&SourceManager, &Interner, &PpRecord, &[Loc]),
    (sm2, interner2, b, main): (&SourceManager, &Interner, &PpRecord, &[Loc]),
) {
    if b.scope() != PpRecordScope::Full {
        return;
    }
    let answers = |d: String| -> String {
        let check = |l: &str| l.starts_with("fates-check ") || l.starts_with("fates-mismatch ");
        d.lines().filter(|l| !check(l)).flat_map(|l| [l, "\n"]).collect()
    };
    let (da, db) = (a.dump_fates(sm, interner, all), b.dump_fates(sm2, interner2, main));
    assert_eq!(answers(da), answers(db));
    let (ca, cb) = (a.check_fates(sm, all), b.check_fates(sm2, main));
    assert!(cb.mismatches.iter().all(|m| ca.mismatches.contains(m)), "{ca:?}\n{cb:?}");
    assert!(cb.carried.mismatches.is_empty() && ca.carried == cb.carried, "{ca:?}\n{cb:?}");
    for &at in all {
        let fa: Vec<_> = a.fates(sm, at).collect();
        assert_eq!(fa, b.fates(sm2, at).collect::<Vec<_>>(), "fates at {at:?}");
    }
}

fn snapshot_with_record(
    interner: &Interner,
    sm: &SourceManager,
    engine: &DiagEngine<'_>,
    pp: &Preprocessor<'_, '_>,
) -> Carried {
    let mut we = Writer::new();
    engine.snap_put(&mut we).unwrap();
    let mut w = Writer::new();
    pp.snap_put(&mut w).unwrap();
    let pp_len = w.position();
    pp.snap_put_record(&mut w);
    Carried { bytes: [to_bytes(interner), to_bytes(sm), we.into_bytes(), w.into_bytes()], pp_len }
}

#[test]
fn spelled_in_requires_verified_snapshot_spelling() {
    use std::path::Path;

    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(format!("wp-4183-spelling-{}.h", std::process::id()));
    let original = "#define V 7\n#define JOIN(a,b) a##b\n";
    std::fs::write(&path, original).unwrap();
    let setup = Setup {
        predefines: PREDEFINES.to_owned(),
        resolver: Box::new(|| Box::new(HeaderSearch::new(RealFs::new(), SearchList::default()))),
        triple: None,
        std_dir: None,
    };
    let prefix = format!("#include \"{}\"\n", path.display());
    let interner = Interner::new();
    let sm = SourceManager::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut pp = setup.preprocessor(&sm, &engine, &interner, true);
    let prefix = sm.add_virtual("prefix.h", prefix).unwrap();
    pp.enter_main_file(prefix);
    all_locs(&mut pp);
    pp.end_main_file().unwrap();
    assert_eq!(engine.error_count(), 0);
    let snap = snapshot_with_record(&interner, &sm, &engine, &pp);

    let edited = original.replace('7', "8");
    for (disk, read_first) in
        [(original, false), (original, true), (&edited, false), (&edited, true)]
    {
        std::fs::write(&path, disk).unwrap();
        let interner: Interner = from_bytes(&snap.bytes[0]).unwrap();
        let sm: SourceManager = from_bytes(&snap.bytes[1]).unwrap();
        let mut engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        engine.snap_restore(&mut Reader::new(&snap.bytes[2])).unwrap();
        let mut pp = setup.preprocessor(&sm, &engine, &interner, true);
        let mut r = Reader::new(&snap.bytes[3]);
        pp.snap_restore(&mut r).unwrap();
        assert_eq!(pp.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
        r.finish().unwrap();
        let main = sm.add_virtual("main.cpp", "V JOIN(4, 2)\n".into()).unwrap();
        pp.enter_next_main_file(main).unwrap();
        let locs = all_locs(&mut pp);
        let [body, made] = locs[..] else { panic!("expected both restored macro expansions") };
        let rec = pp.record().unwrap();
        let Origin::Body { exp, .. } = rec.origin(&sm, body) else { panic!("expected body") };
        let def = rec.exp(exp).def;
        let raw = rec.def(def).hash;
        let Origin::Made { exp: Some(exp), kind, .. } = rec.origin(&sm, made) else {
            panic!("expected a paste")
        };
        let checks = [
            (raw, SpelledIn::File(raw)),
            (body, SpelledIn::Body(def, sm.spelling_loc(body))),
            (made, SpelledIn::Made(rec.exp(exp).def, kind)),
        ];
        let (file, _) = sm.offset_of(raw).unwrap();
        let check = |(loc, known)| {
            let want = if disk == original { known } else { SpelledIn::Outside };
            assert_eq!(rec.spelled_in(&sm, loc), want);
        };
        if read_first {
            let _ = sm.text(file);
            checks.into_iter().rev().for_each(check);
        } else {
            checks.into_iter().for_each(check);
        }
        let _ = sm.text(file);
        checks.into_iter().for_each(check);
        assert_eq!(engine.error_count(), 0);
    }
    std::fs::remove_file(path).unwrap();
}

/// A prefix with every stage's tables, and a main file that goes on from
/// it: expansions of the prefix's macros, conditions reading the prefix's
/// macros, an `#undef` and a pop of a name the prefix pushed. (No
/// lookup of a prefix header: a [`MemoryResolver`] makes a new buffer per
/// lookup, so the restored one would not find the same file; the host
/// runs below look up real files again.)
const CARRY_PREFIX: &str = "#include \"g.h\"\n#include \"h.h\"\n#pragma push_macro(\"CAT\")\n";
const CARRY_MAIN: &str = "\
#ifndef G_H
#error the prefix's guard
#endif
int CAT(m, n) = F(1);
#if defined(CAT) && !__has_include(<none.h>)
const char *t = S(x y);
#endif
#undef CAT
#pragma pop_macro(\"CAT\")
int CAT(o, p);
";

/// [cpp.include]/2, [cpp.replace]: the record goes on from a restored
/// snapshot exactly as the producer's goes on from its prefix.
#[test]
fn carried_record_goes_on_as_the_original() {
    let s = Setup::memory(stage3_headers());
    let prefix = format!("{CARRY_PREFIX}{STAGE3}{USES}");
    let run = carry(&s, &prefix, CARRY_MAIN);
    assert!(run.cov.made_tokens > 6 && run.cov.evaluated > 8, "{run:?}");
    assert!(run.record_snap > 0 && run.bytes > run.record_snap / 4 && run.tokens > 100);
}

/// Recording off writes nothing; a snapshot without the record leaves a
/// recording consumer's record `restored`; a consumer that does not
/// record skips the record's bytes.
#[test]
fn carriage_on_and_off() {
    let s = Setup::memory(stage3_headers());
    let prefix = format!("{CARRY_PREFIX}{USES}");
    let produce = |on: bool| {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut pp = s.preprocessor(&sm, &engine, &interner, on);
        pp.enter_main_file(sm.add_virtual("prefix.h", prefix.clone()).unwrap());
        all_locs(&mut pp);
        pp.end_main_file().unwrap();
        snapshot_with_record(&interner, &sm, &engine, &pp)
    };
    let off = produce(false);
    assert_eq!(off.pp_len, off.bytes[3].len(), "recording off wrote a record");
    let on = produce(true);
    assert_eq!(on.bytes[3][..on.pp_len], off.bytes[3][..], "the preprocessor's part differs");
    let consume = |snap: &Carried, on: bool| {
        let interner: Interner = from_bytes(&snap.bytes[0]).unwrap();
        let sm: SourceManager = from_bytes(&snap.bytes[1]).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut pp = s.preprocessor(&sm, &engine, &interner, on);
        let mut r = Reader::new(&snap.bytes[3]);
        pp.snap_restore(&mut r).unwrap();
        let carry = pp.snap_restore_record(&mut r).unwrap();
        r.finish().unwrap();
        pp.enter_next_main_file(sm.add_virtual("t.cpp", CARRY_MAIN.to_owned()).unwrap()).unwrap();
        all_locs(&mut pp);
        let dump = pp.record().map(|rec| rec.dump(&sm, &interner, &[]));
        (carry, dump)
    };
    let (c, dump) = consume(&off, true);
    assert_eq!(c, RecordCarry::NotCarried);
    // The prefix's definitions, met in the main file, were not seen made.
    let last = "record incomplete: restored (not-carried, unseen-definition)\n";
    assert!(dump.as_deref().unwrap().ends_with(last), "{dump:?}");
    assert_eq!(consume(&on, false), (RecordCarry::Off, None));
    assert_eq!(consume(&off, false), (RecordCarry::Off, None));
    let (c, dump) = consume(&on, true);
    assert_eq!(c, RecordCarry::Restored);
    // WP-5043: the prefix's fate logs are carried; the record is complete.
    assert!(dump.unwrap().ends_with("\nrecord complete\n"));
}

/// `paste_chain` for a definition of a restored prefix: with its record
/// carried, for every definition; without, for the ones met in the main
/// file, while one that is not met has no `DefIx` to ask with (and the
/// record is incomplete).
#[test]
fn paste_chain_of_a_restored_prefix() {
    let s = Setup::memory(MemoryResolver::new());
    let prefix = "#define USED(N, ...) p kw_##N ## __VA_OPT__(b c)\n#define UNUSED(N) N##_t\n";
    for on in [true, false] {
        let snap = {
            let interner = Interner::new();
            let sm = SourceManager::new();
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
            let mut pp = s.preprocessor(&sm, &engine, &interner, on);
            pp.enter_main_file(sm.add_virtual("prefix.h", prefix.to_owned()).unwrap());
            all_locs(&mut pp);
            pp.end_main_file().unwrap();
            snapshot_with_record(&interner, &sm, &engine, &pp)
        };
        let interner: Interner = from_bytes(&snap.bytes[0]).unwrap();
        let sm: SourceManager = from_bytes(&snap.bytes[1]).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut pp = s.preprocessor(&sm, &engine, &interner, true);
        let mut r = Reader::new(&snap.bytes[3]);
        pp.snap_restore(&mut r).unwrap();
        pp.snap_restore_record(&mut r).unwrap();
        r.finish().unwrap();
        let src = "USED(a) USED(, 1) USED()\n".to_owned();
        pp.enter_next_main_file(sm.add_virtual("t.cpp", src).unwrap()).unwrap();
        all_locs(&mut pp);
        let rec = pp.record().unwrap();
        assert_eq!(rec.is_complete(), on);
        let current =
            |name: &str| rec.def_of(pp.macros().get(interner.get(name).unwrap()).expect("defined"));
        assert_eq!(chain_map(rec, current("USED").unwrap()), ".AAAA..A..", "record {on}");
        assert_eq!(check_chains(&sm, rec), 2);
        let unused = current("UNUSED").map(|d| chain_map(rec, d));
        assert_eq!(unused.as_deref(), on.then_some("AAA"));
    }
}

/// A damaged record is refused with an error, never a panic: cut short
/// throughout and in its last 64 bytes, and with bytes changed throughout (a record that still
/// decodes and passes the checks is then read and dumped).
#[test]
fn damaged_record_refused() {
    let s = Setup::memory(stage3_headers());
    let prefix = format!("{CARRY_PREFIX}{STAGE3}");
    let interner = Interner::new();
    let sm = SourceManager::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut pp = s.preprocessor(&sm, &engine, &interner, true);
    pp.enter_main_file(sm.add_virtual("prefix.h", prefix).unwrap());
    all_locs(&mut pp);
    pp.end_main_file().unwrap();
    let snap = snapshot_with_record(&interner, &sm, &engine, &pp);
    let interner2: Interner = from_bytes(&snap.bytes[0]).unwrap();
    let sm2: SourceManager = from_bytes(&snap.bytes[1]).unwrap();
    let main = sm2.add_virtual("t.cpp", CARRY_MAIN.to_owned()).unwrap();
    let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
    let full = &snap.bytes[3];
    let n = full.len() - snap.pp_len;
    let (mut refused, mut taken) = (0, 0);
    let mut try_one = |bytes: &[u8]| {
        let mut pp2 = s.preprocessor(&sm2, &engine2, &interner2, true);
        let mut r = Reader::new(bytes);
        pp2.snap_restore(&mut r).unwrap();
        if pp2.snap_restore_record(&mut r).and_then(|c| r.finish().map(|()| c)).is_err() {
            refused += 1;
        } else {
            taken += 1;
            pp2.enter_next_main_file(main).unwrap();
            all_locs(&mut pp2);
            let rec = pp2.record().unwrap();
            let _ = rec.dump(&sm2, &interner2, &[]);
            // The carried fate logs (WP-5043): walked, never a panic.
            let _ = rec.dump_fates(&sm2, &interner2, &[]);
        }
    };
    let step = (n / 400).max(1);
    let cuts = (1..n).step_by(step).chain(n.saturating_sub(64).max(1)..n);
    let ncuts = cuts.clone().count();
    for cut in cuts {
        try_one(&full[..snap.pp_len + cut]);
    }
    for at in (snap.pp_len..full.len()).step_by(step) {
        for x in [0x01u8, 0x80, 0xff] {
            let mut b = full.clone();
            b[at] ^= x;
            try_one(&b);
        }
    }
    assert!(refused >= ncuts, "{refused} refused, {taken} taken");
    println!("{n} bytes of record: {refused} damaged copies refused, {taken} read");
}

/// The libc++ headers a translation unit can include in C++26 (the
/// standard library headers of `dir`, without the ones C++20 removed or
/// deprecated to an error).
fn libcxx_headers(dir: &str) -> Option<String> {
    let removed = ["ccomplex", "ciso646", "cstdalign", "cstdbool", "ctgmath"];
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.contains('.') && !n.starts_with('_') && !removed.contains(&n.as_str()))
        .collect();
    names.sort();
    (names.len() > 80).then(|| {
        names.iter().fold(String::new(), |mut s, n| {
            let _ = writeln!(s, "#include <{n}>");
            s
        })
    })
}

/// The host's libc++ directory, if any.
fn libcxx_dir() -> Option<&'static str> {
    ["/usr/lib/llvm-19/include/c++/v1", "/usr/include/c++/v1"]
        .into_iter()
        .find(|d| std::path::Path::new(d).join("vector").is_file())
}

const HOST_MAIN: &str = "\
#include <vector>
#if defined(__cplusplus) && __has_include(<map>)
#include <map>
#endif
std::vector<int> v;
";

/// Stage 4 on real headers: a prefix of `<bits/stdc++.h>` carried in a
/// snapshot (skipped without libstdc++ headers).
#[test]
fn carried_libstdcxx() {
    let Some(s) = Setup::host("carried_libstdcxx", &[], false) else { return };
    let t = Instant::now();
    let run = carry(&s, "#include <bits/stdc++.h>\n", HOST_MAIN);
    println!("{run:?}, {:?}", t.elapsed());
    assert!(run.cov.evaluated > 1000 && run.cov.reads > 1000, "{run:?}");
}

/// Stage 4 on every libc++ header (skipped without libc++ headers).
#[test]
fn carried_libcxx() {
    let Some(dir) = libcxx_dir() else {
        let why = "no libc++ headers on this host";
        toolchain::missing(toolchain::REQUIRE_LLVM, "carried_libcxx", why);
        return;
    };
    let Some(s) = Setup::host("carried_libcxx", &[dir], true) else { return };
    let prefix = libcxx_headers(dir).unwrap();
    let t = Instant::now();
    let run = carry(&s, &prefix, HOST_MAIN);
    println!("{run:?}, {:?}", t.elapsed());
    assert!(run.cov.evaluated > 1000 && run.cov.reads > 1000, "{run:?}");
}

/// The completeness checks through `import std;` (libc++'s `std.cppm`,
/// built in process and recorded as source; skipped without it).
#[test]
fn import_std_complete() {
    let dir = libcxx_dir().map(|d| (d, std::path::Path::new(d).join("../../../share/libc++/v1")));
    let Some((dir, std_dir)) = dir.filter(|(_, s)| s.join("std.cppm").is_file()) else {
        let why = "no libc++ with a std.cppm on this host";
        toolchain::missing(toolchain::REQUIRE_LLVM, "import_std_complete", why);
        return;
    };
    let Some(mut s) = Setup::host("import_std_complete", &[dir], true) else { return };
    s.std_dir = Some(std_dir);
    let interner = Interner::new();
    let sm = SourceManager::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut pp = s.preprocessor(&sm, &engine, &interner, true);
    let t = Instant::now();
    pp.enter_main_file(
        sm.add_virtual("t.cpp", "import std;\nstd::vector<int> v;\n".to_owned()).unwrap(),
    );
    let toks = all_locs(&mut pp);
    let rec = pp.record().unwrap();
    assert!(rec.is_complete(), "{}", rec.dump(&sm, &interner, &[]).lines().last().unwrap_or(""));
    let cov = check_complete(&sm, rec, &toks);
    println!("{} tokens, {cov:?}, record {} B, {:?}", toks.len(), rec.bytes(), t.elapsed());
    assert!(cov.evaluated > 1000 && cov.reads > 1000, "{cov:?}");
}

/// WP-3728: `#include "y.h"` inside a skipped group of `#pragma once` header
/// `x.h` (entered once while `DEP_WANTS_Y` is undefined, later `SkippedOnce`
/// from `dep.h`) records one `SkippedInclusion` row with its enclosing
/// `#if DEP_WANTS_Y` conditional and `x.h`'s entered instance.
#[test]
fn skipped_inclusions_pragma_once_shape() {
    let x_h = "#pragma once\n#if DEP_WANTS_Y\n#include \"y.h\"\n#endif\n";
    let y_h = "#pragma once\nint from_y;\n";
    let dep_h = "#define DEP_WANTS_Y 1\n#include \"x.h\"\n";
    let main = "#include \"x.h\"\n#include \"y.h\"\n#include \"dep.h\"\n";
    let r = MemoryResolver::new()
        .with_header("x.h", x_h)
        .with_header("y.h", y_h)
        .with_header("dep.h", dep_h);
    with_record(main, r, |sm, interner, rec, toks| {
        assert!(rec.is_complete());
        assert_eq!(rec.skipped_inclusions().len(), 1);
        let row = rec.skipped_inclusion(SkippedIncIx::from_index(0));
        assert_eq!(row.kind, IncKind::Include);
        assert_eq!(row.operand_kind, SkippedIncOperandKind::HeaderName);
        assert!(row.is_header_name());
        assert_eq!(&*row.written, "\"y.h\"");
        assert_eq!(row.angled(), Some(false));
        assert_eq!(sm.span_text(row.operand), Some("\"y.h\""));
        assert_eq!(sm.span_text(row.directive()), Some("#include \"y.h\""));

        // Enclosing conditional is `#if DEP_WANTS_Y` (NotTaken) in x.h.
        let cond_ix = row.cond().expect("enclosing conditional");
        let cond = rec.cond(cond_ix);
        assert_eq!(cond.kind(), CondKind::If);
        assert_eq!(cond.outcome(), CondOutcome::NotTaken);
        let group = rec.group(sm, cond_ix).unwrap();
        assert_eq!(
            rec.skipped_inclusions_in(group).collect::<Vec<_>>(),
            vec![SkippedIncIx::from_index(0)]
        );

        // Include context is x.h's entered instance (and dep.h's `#include "x.h"` is SkippedOnce).
        let x_inc = rec
            .incs()
            .iter()
            .enumerate()
            .find(|(_, i)| {
                &*i.written == "\"x.h\"" && matches!(i.outcome, IncOutcome::Entered { .. })
            })
            .map(|(i, _)| IncIx::from_index(i))
            .expect("x.h entered");
        assert_eq!(row.parent(), Some(x_inc));
        assert_eq!(rec.inclusion_of(sm, row.hash), IncContext::Inclusion(x_inc));
        assert!(
            rec.incs()
                .iter()
                .any(|i| &*i.written == "\"x.h\"" && i.outcome == IncOutcome::SkippedOnce)
        );

        let d = rec.dump(sm, interner, toks);
        assert!(
            d.contains("skipped-inc x.h:29 include \"y.h\" header-name operand x.h:38..x.h:43 cond x.h:13 in i1\n"),
            "{d}"
        );
    });
}

/// WP-3728: `#include_next`, `#import`, macro operands (`#include HDR`,
/// `#include MAKE(a, b)` unexpanded), `#embed`, and nested / `#elif` / `#else`
/// skipped groups.
#[test]
fn skipped_inclusions_kinds_and_nesting() {
    use CondKind as C;
    use CondOutcome as Co;
    use IncKind as K;
    use SkippedIncOperandKind as O;

    let src = "\
#define HDR \"expanded.h\"
#if 0
#include_next <a.h>
#import \"b.h\"
#include HDR
#include MAKE(a, b) /* trailing */
#embed \"data.bin\" limit(4)
#if NESTED
#include \"dead-if.h\"
#else
#include \"dead-else.h\"
#endif
#endif
#if 1
int live = 1;
#elif 1
#include \"after-taken-elif.h\"
#else
#include \"after-taken-else.h\"
#endif
";
    with_record(src, MemoryResolver::new(), |sm, interner, rec, toks| {
        assert!(rec.is_complete());
        let rows = rec.skipped_inclusions();
        assert_eq!(rows.len(), 9, "{rows:#?}");

        let summary: Vec<_> = rows
            .iter()
            .map(|r| {
                let c = rec.cond(r.cond().unwrap());
                (r.kind, r.operand_kind, &*r.written, r.angled(), c.kind(), c.outcome())
            })
            .collect();
        let expected = [
            (K::IncludeNext, O::HeaderName, "<a.h>", Some(true), C::If, Co::NotTaken),
            (K::Import, O::HeaderName, "\"b.h\"", Some(false), C::If, Co::NotTaken),
            (K::Include, O::Macro, "HDR", None, C::If, Co::NotTaken),
            (K::Include, O::Macro, "MAKE(a, b)", None, C::If, Co::NotTaken),
            (K::Embed, O::HeaderName, "\"data.bin\"", Some(false), C::If, Co::NotTaken),
            (K::Include, O::HeaderName, "\"dead-if.h\"", Some(false), C::If, Co::Dead),
            (K::Include, O::HeaderName, "\"dead-else.h\"", Some(false), C::Else, Co::Dead),
            (
                K::Include,
                O::HeaderName,
                "\"after-taken-elif.h\"",
                Some(false),
                C::Elif,
                Co::NotEvaluated,
            ),
            (
                K::Include,
                O::HeaderName,
                "\"after-taken-else.h\"",
                Some(false),
                C::Else,
                Co::NotTaken,
            ),
        ];
        assert_eq!(summary, expected);
        // `HDR` was NOT expanded!
        assert!(rec.exps().is_empty());
        assert_eq!(sm.span_text(rows[3].operand), Some("MAKE(a, b)"));
        assert_eq!(sm.span_text(rows[4].operand), Some("\"data.bin\""));
        for r in rows {
            assert_eq!(r.parent(), None);
            assert_eq!(rec.inclusion_of(sm, r.hash), IncContext::Main);
        }
        let d = rec.dump(sm, interner, toks);
        assert!(d.contains(" include_next <a.h> header-name "), "{d}");
        assert!(d.contains(" import \"b.h\" header-name "), "{d}");
        assert!(d.contains(" include HDR macro "), "{d}");
        assert!(d.contains(" embed \"data.bin\" header-name "), "{d}");
    });
}

/// WP-3728: malformed inclusion operands in a skipped group produce `Malformed`
/// rows with zero diagnostics and leave the rest of the file unchanged.
#[test]
fn skipped_inclusions_malformed_no_diags() {
    let src = "\
#if 0
#include \"unterminated
#include <x
#include
#include \"\"
#include <>
#endif
int ok = 7;
";
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let mut opts = PpOptions::new(Std::Cxx26);
    PREDEFINES.clone_into(&mut opts.predefines);
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.enter_main_file(main);
    let mut spellings = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        spellings.push(kiln_lex::spelling(&sm, &t, pp.lex_options()).into_owned());
    }
    assert!(sink.take().is_empty(), "malformed skipped inclusions must not diagnose");
    assert_eq!(spellings, vec!["int", "ok", "=", "7", ";"]);
    let rec = pp.record().unwrap();
    assert_eq!(rec.skipped_inclusions().len(), 5);
    for r in rec.skipped_inclusions() {
        assert_eq!(r.operand_kind, SkippedIncOperandKind::Malformed);
        assert!(r.is_malformed());
        assert!(r.written.is_empty());
        assert_eq!(r.angled(), None);
        assert!(r.cond().is_some());
    }
    // Check dump prints `- malformed`.
    let d = rec.dump(&sm, &interner, &[]);
    assert_eq!(d.lines().filter(|l| l.contains(" - malformed ")).count(), 5, "{d}");
}

/// WP-3728: skipped inclusion rows survive a `kiln_pp` snapshot round-trip.
#[test]
fn skipped_inclusions_survive_snapshot() {
    let prefix = "\
#pragma once
#if 0
#include \"skipped-in-prefix.h\"
#include HDR
#endif
";
    let main = "\
#if 0
#include <skipped-in-main.h>
#endif
int x = 1;
";
    let s = Setup::memory(MemoryResolver::new());
    let run = carry(&s, prefix, main);
    assert!(run.bytes > 0);
}

/// Runs `src` with `scope` and passes the source manager, interner, record,
/// and `(location, spelling)` tokens to `f`.
fn with_record_scope<R>(
    src: &str,
    r: MemoryResolver,
    scope: PpRecordScope,
    f: impl FnOnce(&SourceManager, &Interner, &PpRecord, &[(Loc, String)]) -> R,
) -> R {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    PREDEFINES.clone_into(&mut opts.predefines);
    opts.reproducible_time = Some(("Jan  1 2000".to_owned(), "00:00:00".to_owned()));
    opts.pp_record = true;
    opts.pp_record_scope = scope;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(r));
    pp.enter_main_file(main);
    let mut toks = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        toks.push((t.span.lo, kiln_lex::spelling(&sm, &t, pp.lex_options()).into_owned()));
    }
    let rec = pp.record().expect("recording is on");
    f(&sm, &interner, rec, &toks)
}

/// WP-3729: `PpOptions::pp_record_scope` defaults to `Full`; `Structure` keeps
/// the conditional, inclusion, skipped-inclusion, `#pragma once`, `#embed`
/// resource, and conditional-nesting rows identical to `Full` while omitting
/// all macro and stage-3 sections from both the record and its dump.
#[test]
#[allow(clippy::too_many_lines)]
fn structure_scope_option_and_dump() {
    assert_eq!(PpOptions::new(Std::Cxx26).pp_record_scope, PpRecordScope::Full);
    assert_eq!(PpOptions::default().pp_record_scope, PpRecordScope::Full);

    let once_h = "#pragma once\n#define ONCE_V 1\n#if 0\n#include \"dead-in-once.h\"\n#endif\n";
    let guarded_h = "#ifndef GUARDED_H\n#define GUARDED_H\n#define GV 2\n#endif\n";
    let main = "\
#include \"once.h\"
#include \"once.h\"
#include \"guarded.h\"
#include \"guarded.h\"
#define CAT(a, b) a##b
#define STR(x) #x
#define VA(a, ...) #__VA_OPT__(a __VA_ARGS__)
#pragma push_macro(\"GV\")
#undef GV
#define GV 99
#pragma pop_macro(\"GV\")
#if defined(ONCE_V) && ONCE_V == 1 && !__has_include(<missing.h>) && (__has_builtin(__builtin_trap) || 1)
int CAT(x, y) = GV + ONCE_V;
const char *s1 = STR(hello);
const char *s2 = VA(1, 2);
#elif 1
#include \"skipped-elif.h\"
#else
#include \"skipped-else.h\"
#endif
#if 0
#if NESTED
#include \"nested-dead.h\"
#endif
#endif
const unsigned char emb[] = {
#embed \"res.bin\"
};
";
    let resolver = || {
        MemoryResolver::new()
            .with_header("once.h", once_h)
            .with_header("guarded.h", guarded_h)
            .with_resource("res.bin", &[1, 2, 3])
    };

    // `-E` output is identical with recording off, Full, and Structure.
    let print = PrintOptions::default();
    let e_off = run_with(main, resolver(), print, |_| {});
    let e_full = run_with(main, resolver(), print, |o| {
        o.pp_record = true;
        o.pp_record_scope = PpRecordScope::Full;
    });
    let e_struct = run_with(main, resolver(), print, |o| {
        o.pp_record = true;
        o.pp_record_scope = PpRecordScope::Structure;
    });
    assert_eq!((&e_off.text, &e_off.diags), (&e_full.text, &e_full.diags));
    assert_eq!((&e_off.text, &e_off.diags), (&e_struct.text, &e_struct.diags));

    let (full_dump, full_bytes, full_kept) =
        with_record_scope(main, resolver(), PpRecordScope::Full, |sm, interner, rec, toks| {
            assert_eq!(rec.scope(), PpRecordScope::Full);
            assert!(rec.is_complete());
            assert!(!rec.defs().is_empty());
            assert!(!rec.exps().is_empty());
            assert!(!rec.undefs().is_empty());
            assert!(!rec.stack_events().is_empty());
            assert!(rec.queries().len() > 0);
            let dump = rec.dump(sm, interner, toks);
            let kept: Vec<String> = dump
                .lines()
                .filter(|l| {
                    l.starts_with("cond ")
                        || l.starts_with("skipped-inc ")
                        || l.starts_with("once ")
                        || l.starts_with("inc ")
                        || l.starts_with("record ")
                })
                .map(|l| {
                    // On `inc` lines, `guard <def>` links to the macro definition
                    // table, which `Structure` does not store.
                    if l.starts_with("inc ")
                        && let Some((head, _)) = l.split_once(" guard ")
                    {
                        head.to_owned()
                    } else {
                        l.to_owned()
                    }
                })
                .collect();
            (dump, rec.bytes(), kept)
        });

    let (struct_dump, struct_bytes) =
        with_record_scope(main, resolver(), PpRecordScope::Structure, |sm, interner, rec, toks| {
            assert_eq!(rec.scope(), PpRecordScope::Structure);
            assert!(rec.is_complete());
            assert!(rec.defs().is_empty());
            assert!(rec.exps().is_empty());
            assert!(rec.undefs().is_empty());
            assert!(rec.stack_events().is_empty());
            assert_eq!(rec.queries().len(), 0);
            assert!(rec.conds().len() >= 8);
            assert!(rec.incs().len() >= 5);
            assert_eq!(rec.skipped_inclusions().len(), 4);
            assert_eq!(rec.onces().len(), 1);
            // `SkippedGuard` has `def: None` in Structure scope.
            assert!(
                rec.incs()
                    .iter()
                    .any(|x| matches!(x.outcome, IncOutcome::SkippedGuard { def: None })),
                "{:#?}",
                rec.incs()
            );
            // `cond_at` and `enclosing` work on a Structure record.
            let nested_cond = rec
                .conds()
                .iter()
                .enumerate()
                .find(|(_, c)| c.outcome() == CondOutcome::Dead && c.kind() == CondKind::If)
                .map(|(i, _)| CondIx::from_index(i))
                .expect("nested dead #if");
            assert!(rec.enclosing(nested_cond).is_some());
            let nested_group = rec.group(sm, nested_cond).unwrap();
            assert_eq!(rec.cond_at(sm, nested_group.lo), Some(nested_cond));

            // `#embed` resource is preserved.
            let emb_ix = rec
                .incs()
                .iter()
                .enumerate()
                .find(|(_, x)| x.outcome == IncOutcome::Embedded)
                .map(|(i, _)| IncIx::from_index(i))
                .expect("embedded row");
            assert_eq!(rec.resource(emb_ix), Some("res.bin"));

            (rec.dump(sm, interner, toks), rec.bytes())
        });

    // No macro or stage-3 lines in the Structure dump.
    for forbidden in [
        "tok ", "def ", "param ", "undef ", "push ", "pop ", "exp ", "made ", "query ", "read ",
        "reads ",
    ] {
        assert!(
            !struct_dump.lines().any(|l| l.starts_with(forbidden)),
            "unexpected `{forbidden}` in Structure dump:\n{struct_dump}"
        );
    }
    assert!(full_dump.contains("\ndef "));
    assert!(full_dump.contains("\nexp "));
    assert_eq!(struct_dump.lines().map(str::to_owned).collect::<Vec<_>>(), full_kept);
    assert!(struct_bytes < full_bytes, "struct={struct_bytes} full={full_bytes}");
}

/// WP-3729: every query over unstored tables is safe (never panics) on a
/// `Structure` record and returns the same empty / `None` / `Unknown` answer
/// as when nothing was recorded.
#[test]
#[allow(clippy::too_many_lines)]
fn structure_scope_unstored_queries_safe() {
    let src = "\
#define A 1
#define F(x, ...) #x #__VA_OPT__(__VA_ARGS__)
#define CAT(a, b) a##b
#pragma push_macro(\"A\")
#undef A
#define A 2
#pragma pop_macro(\"A\")
#if defined(A) && (__has_builtin(__builtin_trap) || 1)
int CAT(v, 1) = A;
const char *s = F(hi, 1);
const unsigned char b[] = {
#embed \"e.bin\"
};
#endif
";
    let resolver = || MemoryResolver::new().with_resource("e.bin", &[42]);

    // Obtain a real `DefIx` from a Full run to verify even foreign-DefIx calls
    // do not panic on a Structure record.
    let foreign_def = with_record_scope(src, resolver(), PpRecordScope::Full, |_, _, rec, _| {
        assert!(!rec.defs().is_empty());
        rec.exps()[0].def
    });

    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    PREDEFINES.clone_into(&mut opts.predefines);
    opts.pp_record = true;
    opts.pp_record_scope = PpRecordScope::Structure;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(resolver()));
    pp.enter_main_file(main);
    let mut file_loc = Loc::INVALID;
    let mut macro_locs = Vec::new();
    let mut embed_loc = Loc::INVALID;
    let mut paste_loc = Loc::INVALID;
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        let sp = kiln_lex::spelling(&sm, &t, pp.lex_options()).into_owned();
        if sm.is_macro_loc(t.span.lo) {
            if sp == "v1" {
                paste_loc = t.span.lo;
            } else if sp == "42" {
                embed_loc = t.span.lo;
            }
            macro_locs.push(t.span.lo);
        } else if !file_loc.is_valid() {
            file_loc = t.span.lo;
        }
    }
    assert!(file_loc.is_valid());
    assert!(paste_loc.is_valid());
    assert!(embed_loc.is_valid());
    let a_sym = interner.get("A").unwrap();
    let a_def = pp.macros().get(a_sym).expect("A is still defined");
    let rec = pp.record().unwrap();

    assert_eq!(rec.scope(), PpRecordScope::Structure);
    assert!(rec.defs().is_empty());
    assert_eq!(rec.def_of(a_def), None);
    assert!(rec.exps().is_empty());
    let e0 = ExpIx::from_index(0);
    assert_eq!(rec.parent(e0), None);
    assert_eq!(rec.flags(e0), ExpFlags::empty());
    assert_eq!(rec.args(e0).len(), 0);
    assert!(rec.param_locs(foreign_def).is_empty());
    assert!(rec.param_uses(foreign_def, 0).is_empty());
    assert_eq!(rec.paste_chain(foreign_def, 0), None);
    assert_eq!(rec.expansions_of(foreign_def).count(), 0);
    assert!(rec.undefs().is_empty());

    assert_eq!(rec.origin(&sm, file_loc), Origin::File(file_loc));
    assert_eq!(rec.origin(&sm, paste_loc), Origin::Unknown);
    assert_eq!(rec.spelled_in(&sm, file_loc), SpelledIn::File(file_loc));
    assert_eq!(rec.spelled_in(&sm, paste_loc), SpelledIn::Outside);
    assert_eq!(rec.spelled_in(&sm, embed_loc), SpelledIn::Outside);
    assert!(matches!(
        rec.origin(&sm, embed_loc),
        Origin::Made { exp: None, kind: MadeKind::Embed, .. }
    ));
    for &ml in &macro_locs {
        if ml == embed_loc {
            assert!(matches!(rec.made(&sm, ml), Some(m) if m.kind == MadeKind::Embed));
        } else {
            assert_eq!(rec.origin(&sm, ml), Origin::Unknown);
            assert_eq!(rec.made(&sm, ml), None);
        }
        assert!(rec.stringized_tokens(&sm, ml).is_none());
    }
    assert_eq!(rec.made(&sm, file_loc), None);
    assert!(rec.stringized_tokens(&sm, file_loc).is_none());
    assert_eq!(rec.mades().count(), 0);
    assert_eq!(rec.mades_of(e0).count(), 0);
    assert_eq!(rec.made_text(&sm, paste_loc), Some("v1"));
    assert!(rec.made_buffer(&sm, paste_loc).is_some());

    for i in 0..rec.conds().len() {
        let c = CondIx::from_index(i);
        assert!(rec.reads(c).is_empty());
        assert!(!rec.reads_partial(c));
    }
    for i in 0..rec.incs().len() {
        let ix = IncIx::from_index(i);
        assert!(rec.reads(ix).is_empty());
        assert!(rec.reads(ReadOwner::Inc(ix)).is_empty());
    }
    assert_eq!(rec.queries().len(), 0);
    assert_eq!(rec.query(e0), None);
    assert!(rec.stack_events().is_empty());
    assert_eq!(rec.push_of(0), None);
}

/// WP-3729: `Structure` records survive `kiln_pp` snapshot round-trip, and
/// cross-scope snapshot restore behaves as specified:
/// - `Structure` -> `Structure`: `Restored`, complete, matches non-snapshot compile;
/// - `Full` -> `Structure`: `Restored`, narrowed to `Structure`, complete, zero macro tables;
/// - `Structure` -> `Full`: `NarrowerScope`, consumer's `Full` record marked `RESTORED`;
/// - `Off` -> `Structure`: `NotCarried`, marked `RESTORED`;
/// - `Structure` -> `Off`: `Off`.
#[test]
#[allow(clippy::too_many_lines)]
fn structure_scope_snapshot_roundtrip_and_cross_scope() {
    let prefix = "\
#pragma once
#define PX 10
#if defined(PX)
#if 0
#include \"dead-in-prefix.h\"
#endif
#endif
";
    let main = "\
#if PX == 10
int y = PX;
#else
#include \"dead-in-main.h\"
#endif
";
    let make_snap = |record: Option<PpRecordScope>| {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut opts.predefines);
        if let Some(scope) = record {
            opts.pp_record = true;
            opts.pp_record_scope = scope;
        }
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        let pf = sm.add_virtual("prefix.h", prefix.to_owned()).unwrap();
        pp.enter_main_file(pf);
        let _ = all_locs(&mut pp);
        pp.end_main_file().unwrap();
        snapshot_with_record(&interner, &sm, &engine, &pp)
    };
    let consume = |snap: &Carried, want: Option<PpRecordScope>| {
        let interner: Interner = from_bytes(&snap.bytes[0]).unwrap();
        let sm: SourceManager = from_bytes(&snap.bytes[1]).unwrap();
        let mut engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        engine.snap_restore(&mut Reader::new(&snap.bytes[2])).unwrap();
        let mut opts = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut opts.predefines);
        if let Some(scope) = want {
            opts.pp_record = true;
            opts.pp_record_scope = scope;
        }
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        let mut r = Reader::new(&snap.bytes[3]);
        pp.snap_restore(&mut r).unwrap();
        let carry = pp.snap_restore_record(&mut r).unwrap();
        r.finish().unwrap();
        let m = sm.add_virtual("t.cpp", main.to_owned()).unwrap();
        pp.enter_next_main_file(m).unwrap();
        let _ = all_locs(&mut pp);
        let info = pp.record().map(|rec| {
            (
                rec.scope(),
                (rec.gaps(), rec.restored_why()),
                rec.defs().len(),
                rec.exps().len(),
                rec.conds().len(),
                rec.skipped_inclusions().len(),
                rec.dump(&sm, &interner, &[]),
            )
        });
        (carry, info)
    };

    let s_off = make_snap(None);
    let s_full = make_snap(Some(PpRecordScope::Full));
    let s_struct = make_snap(Some(PpRecordScope::Structure));

    // Structure -> Structure: Restored, complete, identical to Full -> Structure.
    let (carry_same, same_info) = consume(&s_struct, Some(PpRecordScope::Structure));
    assert_eq!(carry_same, RecordCarry::Restored);
    let (sc, gaps, defs, exps, conds, skipped, same_dump) = same_info.unwrap();
    assert_eq!(sc, PpRecordScope::Structure);
    assert_eq!(gaps, (RecordFlags::empty(), RestoredWhy::empty()));
    assert_eq!((defs, exps), (0, 0));
    assert!(conds >= 6);
    assert_eq!(skipped, 2);

    // Full -> Structure: Restored (narrowed), complete, zero macro tables, same dump.
    let (carry_narrow, narrow_info) = consume(&s_full, Some(PpRecordScope::Structure));
    assert_eq!(carry_narrow, RecordCarry::Restored);
    let (sc, gaps, defs, exps, narrow_conds, narrow_skipped, narrow_dump) = narrow_info.unwrap();
    assert_eq!(sc, PpRecordScope::Structure);
    assert_eq!(gaps, (RecordFlags::empty(), RestoredWhy::empty()));
    assert_eq!((defs, exps), (0, 0));
    assert_eq!((narrow_conds, narrow_skipped), (conds, skipped));
    assert_eq!(narrow_dump, same_dump);

    // Structure -> Full: NarrowerScope, Full record marked RESTORED.
    let (carry_wider, wider_info) = consume(&s_struct, Some(PpRecordScope::Full));
    assert_eq!(carry_wider, RecordCarry::NarrowerScope);
    let (sc, gaps, _defs, exps, _conds, skipped, dump) = wider_info.unwrap();
    assert_eq!(sc, PpRecordScope::Full);
    let why = RestoredWhy::STRUCTURE_PREFIX.bits() | RestoredWhy::UNSEEN_DEFINITION.bits();
    assert_eq!((gaps.0, gaps.1.bits()), (RecordFlags::RESTORED, why));
    let last = "record incomplete: restored (structure-prefix, unseen-definition)\n";
    assert!(dump.ends_with(last), "{dump}");
    assert!(exps > 0, "main file expansions still recorded in Full scope");
    assert_eq!(skipped, 1, "only main file's skipped inclusion is in the fresh record");

    // Off -> Structure: NotCarried, marked RESTORED.
    let (carry_missing, missing_info) = consume(&s_off, Some(PpRecordScope::Structure));
    assert_eq!(carry_missing, RecordCarry::NotCarried);
    let (sc, gaps, defs, exps, _, _, _) = missing_info.unwrap();
    assert_eq!(sc, PpRecordScope::Structure);
    assert!(gaps.0 == RecordFlags::RESTORED && gaps.1.contains(RestoredWhy::NOT_CARRIED));
    assert!(!gaps.1.contains(RestoredWhy::STRUCTURE_PREFIX), "{gaps:?}");
    assert_eq!((defs, exps), (0, 0));

    // Structure -> Off: Off.
    let (carry_off, off_info) = consume(&s_struct, None);
    assert_eq!(carry_off, RecordCarry::Off);
    assert!(off_info.is_none());
}

/// WP-3828: computed `#include` directives carry `Expanded` reads in entry
/// order for command-line `-D` macros, nested function-like + object-like
/// macros, multi-token angled header names, and builtins; leftover identifiers
/// after expansion are not reads; plain `#include` has `&[]`.
#[test]
fn inc_reads_computed_include_and_cmdline_macro() {
    use kiln_pp::{CmdMacro, PredefConfig, build_predefines};
    let interner = Interner::new();
    let sm = SourceManager::new();
    let src = "\
#define HDR <vec.h>
#define PICK(x) x
#define LT <
#define NAME vec.h
#define GT >
#define STR(x) #x
#define XSTR(x) STR(x)
#define BAD not_a_header
#include CFG
#include PICK(HDR)
#include LT NAME GT
#include XSTR(__LINE__)
#include BAD
#include <vec.h>
#include \"plain.h\"
";
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    opts.predefines = build_predefines(
        PREDEFINES,
        &PredefConfig::new(true),
        &[CmdMacro::Define("CFG=\"cfg_fast.h\"".into())],
    );
    opts.reproducible_time = Some(("Jan  1 2000".to_owned(), "00:00:00".to_owned()));
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    let r = MemoryResolver::new()
        .with_header("cfg_fast.h", "int cfg = 1;\n")
        .with_header("vec.h", "int vec = 1;\n")
        .with_header("plain.h", "int plain = 1;\n")
        .with_header("12", "int by_line = 1;\n");
    pp.set_include_resolver(Box::new(r));
    pp.enter_main_file(main);
    let mut toks = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        toks.push((t.span.lo, kiln_lex::spelling(&sm, &t, pp.lex_options()).into_owned()));
    }
    let rec = pp.record().unwrap();
    check_complete(&sm, rec, &locs(&toks));

    let read_names = |ix: IncIx| -> Vec<&str> {
        rec.reads(ix)
            .iter()
            .map(|rd| {
                assert!(matches!(rd.kind(), ReadKind::Expanded(_)), "only Expanded on inc");
                interner.as_str(rd.name)
            })
            .collect()
    };

    assert_eq!(rec.incs().len(), 7);
    // 0: `#include CFG` (-D command-line macro)
    let i0 = IncIx::from_index(0);
    assert_eq!(read_names(i0), ["CFG"]);
    let rd0 = rec.reads(i0)[0];
    let ReadKind::Expanded(e0) = rd0.kind() else { unreachable!() };
    assert_eq!(Some(e0), rec.inc(i0).name_exp());
    assert_eq!(rec.def(rd0.def().unwrap()).source, DefSource::CommandLine);
    assert_eq!(rd0.at, rec.exp(e0).name);

    // 1: `#include PICK(HDR)` (function-like wrapping object-like)
    let i1 = IncIx::from_index(1);
    assert_eq!(read_names(i1), ["PICK", "HDR"]);
    let ReadKind::Expanded(e_pick) = rec.reads(i1)[0].kind() else { unreachable!() };
    let ReadKind::Expanded(e_hdr) = rec.reads(i1)[1].kind() else { unreachable!() };
    assert_eq!(rec.parent(e_hdr), Some(e_pick));
    assert_eq!(rec.inc(i1).name_exp(), Some(e_pick));

    // 2: `#include LT NAME GT`
    let i2 = IncIx::from_index(2);
    assert_eq!(read_names(i2), ["LT", "NAME", "GT"]);

    // 3: `#include XSTR(__LINE__)` (builtin expanded in entry order: XSTR -> __LINE__ -> STR)
    let i3 = IncIx::from_index(3);
    assert_eq!(read_names(i3), ["XSTR", "__LINE__", "STR"]);
    let rd_line = rec.reads(i3)[1];
    assert_eq!(rec.def(rd_line.def().unwrap()).source, DefSource::Builtin);

    // 4: `#include BAD` (malformed; leftover `not_a_header` is NOT a read)
    let i4 = IncIx::from_index(4);
    assert_eq!(rec.inc(i4).outcome, IncOutcome::Malformed);
    assert_eq!(read_names(i4), ["BAD"]);

    // 5 & 6: plain `#include <vec.h>` and `#include "plain.h"`
    assert!(rec.reads(IncIx::from_index(5)).is_empty());
    assert!(rec.reads(IncIx::from_index(6)).is_empty());

    // Dump emits `read <inc_key> expanded ...` lines matching conditions.
    let d = rec.dump(&sm, &interner, &[]);
    assert!(d.contains("expanded CFG command-line:CFG"), "{d}");
    assert!(d.contains("expanded PICK "), "{d}");
    assert!(d.contains("expanded HDR "), "{d}");
    assert!(d.contains("expanded __LINE__ builtin:__LINE__"), "{d}");
}

/// WP-3828: `#include_next` (in a header found via `-I`) and `#import` through
/// computed macro operands carry their `Expanded` reads in entry order.
#[test]
fn inc_reads_include_next_and_import() {
    use kiln_pp::MemoryFs;
    let interner = Interner::new();
    let sm = SourceManager::new();
    let mut fs = MemoryFs::new()
        .with_file(
            "/d1/wrap.h",
            "#define NEXT_PICK(x) x\n#define NEXT_HDR \"wrap.h\"\n#include_next NEXT_PICK(NEXT_HDR)\n",
        )
        .with_file("/d2/wrap.h", "int from_next = 1;\n")
        .with_file("/d1/imp.h", "int from_imp = 1;\n");
    let specs =
        [SearchDirSpec::new("/d1", DirGroup::Angled), SearchDirSpec::new("/d2", DirGroup::Angled)];
    let search = SearchList::build(&specs, true, &mut fs);
    let resolver = HeaderSearch::new(fs, search);

    let src = "\
#define IMP_HDR \"imp.h\"
#include \"wrap.h\"
#import IMP_HDR
#import IMP_HDR
";
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    PREDEFINES.clone_into(&mut opts.predefines);
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(resolver));
    pp.enter_main_file(main);
    let _ = all_locs(&mut pp);
    let rec = pp.record().unwrap();
    check_complete(&sm, rec, &[]);

    let names = |ix: IncIx| -> Vec<&str> {
        rec.reads(ix).iter().map(|rd| interner.as_str(rd.name)).collect()
    };

    assert_eq!(rec.incs().len(), 4);
    // 0: plain `#include "wrap.h"`
    assert_eq!(rec.inc(IncIx::from_index(0)).kind, IncKind::Include);
    assert!(rec.reads(IncIx::from_index(0)).is_empty());
    // 1: computed `#include_next NEXT_PICK(NEXT_HDR)` from /d1/wrap.h -> /d2/wrap.h
    let i_next = IncIx::from_index(1);
    assert_eq!(rec.inc(i_next).kind, IncKind::IncludeNext);
    assert!(matches!(rec.inc(i_next).outcome, IncOutcome::Entered { .. }));
    assert_eq!(names(i_next), ["NEXT_PICK", "NEXT_HDR"]);
    // 2: first `#import IMP_HDR` (entered)
    let i_imp1 = IncIx::from_index(2);
    assert_eq!(rec.inc(i_imp1).kind, IncKind::Import);
    assert!(matches!(rec.inc(i_imp1).outcome, IncOutcome::Entered { .. }));
    assert_eq!(names(i_imp1), ["IMP_HDR"]);
    // 3: second `#import IMP_HDR` (skipped-once, still carries read!)
    let i_imp2 = IncIx::from_index(3);
    assert_eq!(rec.inc(i_imp2).kind, IncKind::Import);
    assert_eq!(rec.inc(i_imp2).outcome, IncOutcome::SkippedOnce);
    assert_eq!(names(i_imp2), ["IMP_HDR"]);
}

/// WP-3828: `#embed` carries `Expanded` reads for both a computed resource
/// operand and macros expanded inside `#embed` parameters (`limit`, `prefix`,
/// `suffix`, `if_empty`, `clang::offset`), never `Left` reads for undefined
/// identifiers, and `&[]` for plain `#embed` with no macro expansion.
#[test]
fn inc_reads_embed_operand_and_params() {
    let src = "\
#define RES \"res.bin\"
#define EMPTY_RES \"empty.bin\"
#define LIM 2
#define ADD(a, b) ((a) + (b))
#define PRE 10,
#define SUF , 20
#define FALLBACK 99
unsigned char a[] = {
#embed RES limit(ADD(LIM, 1)) prefix(PRE) suffix(SUF)
};
unsigned char b[] = {
#embed EMPTY_RES if_empty(FALLBACK)
};
unsigned char c[] = {
#embed \"res.bin\" limit(LIM)
};
unsigned char d[] = {
#embed \"res.bin\" limit(UNDEF_ID)
};
unsigned char e[] = {
#embed \"res.bin\"
};
";
    let r = MemoryResolver::new().with_resource("res.bin", b"ABCD").with_resource("empty.bin", b"");
    with_record(src, r, |sm, interner, rec, toks| {
        check_complete(sm, rec, &locs(toks));
        let names = |ix: IncIx| -> Vec<&str> {
            rec.reads(ix)
                .iter()
                .map(|rd| {
                    assert!(matches!(rd.kind(), ReadKind::Expanded(_)));
                    interner.as_str(rd.name)
                })
                .collect()
        };
        assert_eq!(rec.incs().len(), 5);
        for i in 0..5 {
            assert_eq!(rec.inc(IncIx::from_index(i)).kind, IncKind::Embed);
            assert_eq!(rec.inc(IncIx::from_index(i)).outcome, IncOutcome::Embedded);
        }
        // 0: computed operand + limit(ADD(LIM, 1)) + prefix(PRE) + suffix(SUF)
        assert_eq!(names(IncIx::from_index(0)), ["RES", "ADD", "LIM", "PRE", "SUF"]);
        // 1: computed empty resource + if_empty(FALLBACK)
        assert_eq!(names(IncIx::from_index(1)), ["EMPTY_RES", "FALLBACK"]);
        // 2: literal resource + macro in limit(LIM)
        assert_eq!(rec.inc(IncIx::from_index(2)).name_exp(), None);
        assert_eq!(names(IncIx::from_index(2)), ["LIM"]);
        // 3: literal resource + undefined identifier in limit (NOT a Left read)
        assert!(rec.reads(IncIx::from_index(3)).is_empty());
        // 4: plain `#embed "res.bin"`
        assert!(rec.reads(IncIx::from_index(4)).is_empty());
    });
}

/// WP-3828: computed `#include` rows skipped by an include guard or `#pragma
/// once` still carry their operand's reads, and interleaved conditionals and
/// computed inclusions share the unified reads table with disjoint slices.
#[test]
fn inc_reads_skipped_guard_pragma_once_and_interleaved_conds() {
    let src = "\
#define CFG \"guarded.h\"
#define ONCE \"once.h\"
#define FLAG 1
#if FLAG
#include CFG
#endif
#if defined(GUARDED_H)
#include CFG
#endif
#include ONCE
#if FLAG
#include ONCE
#endif
";
    let r = MemoryResolver::new()
        .with_header("guarded.h", "#ifndef GUARDED_H\n#define GUARDED_H\nint g = 1;\n#endif\n")
        .with_header("once.h", "#pragma once\nint o = 1;\n");
    with_record(src, r, |sm, interner, rec, toks| {
        check_complete(sm, rec, &locs(toks));
        let inc_names = |ix: IncIx| -> Vec<&str> {
            rec.reads(ix).iter().map(|rd| interner.as_str(rd.name)).collect()
        };
        assert_eq!(rec.incs().len(), 4);
        // 0: entered guarded.h
        assert!(matches!(rec.inc(IncIx::from_index(0)).outcome, IncOutcome::Entered { .. }));
        assert_eq!(inc_names(IncIx::from_index(0)), ["CFG"]);
        // 1: skipped-guard guarded.h (STILL carries CFG!)
        assert!(matches!(
            rec.inc(IncIx::from_index(1)).outcome,
            IncOutcome::SkippedGuard { def: Some(_) }
        ));
        assert_eq!(inc_names(IncIx::from_index(1)), ["CFG"]);
        // 2: entered once.h
        assert!(matches!(rec.inc(IncIx::from_index(2)).outcome, IncOutcome::Entered { .. }));
        assert_eq!(inc_names(IncIx::from_index(2)), ["ONCE"]);
        // 3: skipped-once once.h (STILL carries ONCE!)
        assert_eq!(rec.inc(IncIx::from_index(3)).outcome, IncOutcome::SkippedOnce);
        assert_eq!(inc_names(IncIx::from_index(3)), ["ONCE"]);

        // Every evaluated conditional between/around the computed inclusions
        // keeps its exact own reads via the same `reads()` accessor.
        let cond_reads: Vec<Vec<&str>> = (0..rec.conds().len())
            .filter_map(|i| {
                let c = CondIx::from_index(i);
                let rs = rec.reads(c);
                (!rs.is_empty()).then(|| rs.iter().map(|rd| interner.as_str(rd.name)).collect())
            })
            .collect();
        assert_eq!(
            cond_reads,
            vec![vec!["FLAG"], vec!["GUARDED_H"], vec!["GUARDED_H"], vec!["FLAG"]]
        );
    });
}

/// WP-3828: `PpRecordScope::Structure` stores zero inclusion reads (zero cost),
/// `-E` output is identical across Off / Full / Structure, `bytes()` counts the
/// directive-reads table, and `kiln_pp` snapshot round-trip preserves inclusion
/// reads in `Full` scope and narrows them to empty in `Structure` scope.
#[test]
fn inc_reads_structure_scope_bytes_and_snapshot() {
    let base = "#define CFG \"h.h\"\n";
    let mut many = base.to_owned();
    for _ in 0..100 {
        many.push_str("#include CFG\n");
    }
    let resolver = || MemoryResolver::new().with_header("h.h", "#pragma once\nint h;\n");

    let print = PrintOptions::default();
    let e_off = run_with(&many, resolver(), print, |_| {});
    let e_full = run_with(&many, resolver(), print, |o| {
        o.pp_record = true;
        o.pp_record_scope = PpRecordScope::Full;
    });
    let e_struct = run_with(&many, resolver(), print, |o| {
        o.pp_record = true;
        o.pp_record_scope = PpRecordScope::Structure;
    });
    assert_eq!((&e_off.text, &e_off.diags), (&e_full.text, &e_full.diags));
    assert_eq!((&e_off.text, &e_off.diags), (&e_struct.text, &e_struct.diags));

    let b0 = with_record(base, resolver(), |_, _, rec, _| rec.bytes());
    let full_bytes = with_record(&many, resolver(), |_, _, rec, _| {
        assert_eq!(rec.incs().len(), 100);
        let inc_reads: usize =
            (0..rec.incs().len()).map(|i| rec.reads(IncIx::from_index(i)).len()).sum();
        assert_eq!(inc_reads, 100);
        let floor = 100 * size_of::<kiln_pp::Read>() + 100 * size_of::<(u32, u32)>();
        assert!(rec.bytes() >= b0 + floor, "{} < {b0} + {floor}", rec.bytes());
        rec.bytes()
    });
    let struct_bytes = with_record_scope(
        &many,
        resolver(),
        PpRecordScope::Structure,
        |sm, interner, rec, toks| {
            assert_eq!(rec.incs().len(), 100);
            for i in 0..rec.incs().len() {
                assert!(rec.reads(IncIx::from_index(i)).is_empty());
            }
            let d = rec.dump(sm, interner, toks);
            assert!(!d.lines().any(|l| l.starts_with("read ")), "{d}");
            rec.bytes()
        },
    );
    assert!(struct_bytes < full_bytes, "struct={struct_bytes} full={full_bytes}");
}

/// Helper: runs `src` with command-line `-D` / `-U` macros and full recording.
fn with_record_cmds<R>(
    src: &str,
    r: MemoryResolver,
    cmds: &[kiln_pp::CmdMacro],
    f: impl FnOnce(&SourceManager, &Interner, &PpRecord, &[(Loc, String)]) -> R,
) -> R {
    use kiln_pp::{PredefConfig, build_predefines};
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    opts.predefines = build_predefines(PREDEFINES, &PredefConfig::new(true), cmds);
    opts.reproducible_time = Some(("Jan  1 2000".to_owned(), "00:00:00".to_owned()));
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(r));
    pp.enter_main_file(main);
    let mut toks = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        toks.push((t.span.lo, kiln_lex::spelling(&sm, &t, pp.lex_options()).into_owned()));
    }
    let rec = pp.record().expect("recording is on");
    f(&sm, &interner, rec, &toks)
}

/// WP-3894: client repro `XCAT(PUSH_IF_, A)` with `-DA=1` vs `-DA=0`:
/// `-DA=1` produces `int no;` and records `Expanded` reads for `XCAT`, `A`,
/// `CAT`, `PUSH_IF_1`, and `_Pragma` on the triggered `Push` event;
/// `-DA=0` produces `int yes;` and has only the two plain `#pragma` events.
#[test]
fn stack_reads_xcat_push_if_repro() {
    use kiln_pp::CmdMacro;
    let src = "\
#define M 1
#pragma push_macro(\"M\")
#define M 0
#define PUSH_IF_1 _Pragma(\"push_macro(\\\"M\\\")\")
#define PUSH_IF_0
#define XCAT(a,b) CAT(a,b)
#define CAT(a,b) a##b
XCAT(PUSH_IF_, A)
#pragma pop_macro(\"M\")
#if M
int yes;
#else
int no;
#endif
";
    // -DA=1 -> extra push of M=0, so pop restores M=0 -> `int no;`
    with_record_cmds(
        src,
        MemoryResolver::new(),
        &[CmdMacro::Define("A=1".into())],
        |sm, interner, rec, toks| {
            check_complete(sm, rec, &locs(toks));
            let spellings: Vec<&str> = toks.iter().map(|t| t.1.as_str()).collect();
            assert_eq!(spellings, ["int", "no", ";"]);
            let user_ev: Vec<(usize, &StackEvent)> = rec
                .stack_events()
                .iter()
                .enumerate()
                .filter(|(_, e)| rec.inclusion_of(sm, e.at) != IncContext::Builtin)
                .collect();
            assert_eq!(user_ev.len(), 3);
            let (i0, ev0) = user_ev[0];
            let (i1, ev1) = user_ev[1];
            let (i2, ev2) = user_ev[2];
            assert_eq!(ev0.kind(), StackKind::Push);
            assert_eq!(ev1.kind(), StackKind::Push);
            assert_eq!(ev2.kind(), StackKind::Pop);
            assert_eq!(rec.push_of(i2), Some(i1));
            // Plain `#pragma push_macro("M")` and `#pragma pop_macro("M")` have empty reads.
            assert!(rec.reads(ReadOwner::Stack(i0 as u32)).is_empty());
            assert!(rec.reads(ReadOwner::Stack(i2 as u32)).is_empty());
            // The XCAT-triggered Push carries XCAT, A, CAT, PUSH_IF_1, _Pragma.
            assert!(!ev1.reads_incomplete());
            let rds = rec.reads(ReadOwner::Stack(i1 as u32));
            let expanded_names: Vec<&str> = rds
                .iter()
                .filter(|rd| matches!(rd.kind(), ReadKind::Expanded(_)))
                .map(|rd| interner.as_str(rd.name))
                .collect();
            assert_eq!(expanded_names, ["XCAT", "A", "CAT", "PUSH_IF_1", "_Pragma"]);
            // Verify `A`'s read points to the command-line definition of `A`.
            let a_rd = rds.iter().find(|rd| interner.as_str(rd.name) == "A").unwrap();
            assert_eq!(rec.def(a_rd.def().unwrap()).source, DefSource::CommandLine);
        },
    );

    // -DA=0 -> no extra push, so pop restores M=1 -> `int yes;`
    with_record_cmds(
        src,
        MemoryResolver::new(),
        &[CmdMacro::Define("A=0".into())],
        |sm, _, rec, toks| {
            check_complete(sm, rec, &locs(toks));
            let spellings: Vec<&str> = toks.iter().map(|t| t.1.as_str()).collect();
            assert_eq!(spellings, ["int", "yes", ";"]);
            let user_ev: Vec<(usize, &StackEvent)> = rec
                .stack_events()
                .iter()
                .enumerate()
                .filter(|(_, e)| rec.inclusion_of(sm, e.at) != IncContext::Builtin)
                .collect();
            assert_eq!(user_ev.len(), 2);
            assert_eq!(rec.push_of(user_ev[1].0), Some(user_ev[0].0));
            assert!(rec.reads(ReadOwner::Stack(user_ev[0].0 as u32)).is_empty());
            assert!(rec.reads(ReadOwner::Stack(user_ev[1].0 as u32)).is_empty());
        },
    );
}

/// WP-3894: `-DPROLOGUE=_Pragma("push_macro(\"M\")")`, `DOPUSH` under `#ifdef A` /
/// `#else`, `#pragma push_macro(S)`, `_Pragma(S)`, `_Pragma("push_macro(S)")`,
/// plain `#pragma push_macro("M")`, and `PopUnmatched` via macro / `_Pragma`.
#[test]
fn stack_reads_prologue_dopush_operands_and_unmatched() {
    use kiln_pp::CmdMacro;
    let src = "\
#define M 1
PROLOGUE
#ifdef A
#define DOPUSH _Pragma(\"push_macro(\\\"M\\\")\")
#else
#define DOPUSH
#endif
DOPUSH
#define S \"M\"
#pragma push_macro(S)
#define PS \"push_macro(\\\"M\\\")\"
_Pragma(PS)
_Pragma(\"push_macro(S)\")
#pragma push_macro(\"M\")
#define BAD_NAME \"NEVER_PUSHED\"
#define UNMATCHED_POP _Pragma(\"pop_macro(\\\"NEVER_PUSHED\\\")\")
UNMATCHED_POP
#pragma pop_macro(BAD_NAME)
";
    with_record_cmds(
        src,
        MemoryResolver::new(),
        &[
            CmdMacro::Define("PROLOGUE=_Pragma(\"push_macro(\\\"M\\\")\")".into()),
            CmdMacro::Define("A=1".into()),
        ],
        |sm, interner, rec, toks| {
            check_complete(sm, rec, &locs(toks));
            let user_ev: Vec<(usize, &StackEvent)> = rec
                .stack_events()
                .iter()
                .enumerate()
                .filter(|(_, e)| rec.inclusion_of(sm, e.at) != IncContext::Builtin)
                .collect();
            assert_eq!(user_ev.len(), 8);
            let exp_names = |k: usize| -> Vec<&str> {
                let idx = user_ev[k].0 as u32;
                rec.reads(ReadOwner::Stack(idx))
                    .iter()
                    .filter(|rd| matches!(rd.kind(), ReadKind::Expanded(_)))
                    .map(|rd| interner.as_str(rd.name))
                    .collect()
            };
            // 0: PROLOGUE
            assert_eq!(user_ev[0].1.kind(), StackKind::Push);
            assert_eq!(exp_names(0), ["PROLOGUE", "_Pragma"]);
            // 1: DOPUSH under #ifdef A
            assert_eq!(user_ev[1].1.kind(), StackKind::Push);
            assert_eq!(exp_names(1), ["DOPUSH", "_Pragma"]);
            // 2: #pragma push_macro(S)
            assert_eq!(user_ev[2].1.kind(), StackKind::Push);
            assert_eq!(user_ev[2].1.exp(), None);
            assert_eq!(exp_names(2), ["S"]);
            // 3: _Pragma(PS)
            assert_eq!(user_ev[3].1.kind(), StackKind::Push);
            assert_eq!(exp_names(3), ["PS", "_Pragma"]);
            // 4: _Pragma("push_macro(S)")
            assert_eq!(user_ev[4].1.kind(), StackKind::Push);
            assert_eq!(exp_names(4), ["_Pragma", "S"]);
            // 5: plain #pragma push_macro("M") -> empty read set!
            assert_eq!(user_ev[5].1.kind(), StackKind::Push);
            assert!(rec.reads(ReadOwner::Stack(user_ev[5].0 as u32)).is_empty());
            // 6: UNMATCHED_POP (PopUnmatched via macro / _Pragma)
            assert_eq!(user_ev[6].1.kind(), StackKind::PopUnmatched);
            assert_eq!(rec.push_of(user_ev[6].0), None);
            assert_eq!(exp_names(6), ["UNMATCHED_POP", "_Pragma"]);
            // 7: #pragma pop_macro(BAD_NAME) (PopUnmatched via directive macro operand)
            assert_eq!(user_ev[7].1.kind(), StackKind::PopUnmatched);
            assert_eq!(rec.push_of(user_ev[7].0), None);
            assert_eq!(exp_names(7), ["BAD_NAME"]);
        },
    );
}

/// WP-3894: `Left` reads on stack events — unbound identifier `A` after `#undef A`
/// in `XCAT(PUSH_IF_, A)`, and a function-like macro name not followed by `(`
/// carrying its `DefIx`.
#[test]
fn stack_reads_left_unbound_and_fn_like_macro() {
    let src = "\
#define M 1
#define A 1
#undef A
#define FN(x) x
#define PUSH_IF_A _Pragma(\"push_macro(\\\"M\\\")\")
#define PUSH_IF_FN _Pragma(\"push_macro(\\\"M\\\")\")
#define XCAT(a,b) CAT(a,b)
#define CAT(a,b) a##b
XCAT(PUSH_IF_, A)
XCAT(PUSH_IF_, FN)
";
    with_record(src, MemoryResolver::new(), |sm, interner, rec, toks| {
        check_complete(sm, rec, &locs(toks));
        assert_eq!(rec.stack_events().len(), 2);

        // Event 0: `A` was `#undef`ed -> `Left` read of `A` with `def() == None`.
        let rds0 = rec.reads(ReadOwner::Stack(0));
        let a_rd = rds0
            .iter()
            .find(|rd| interner.as_str(rd.name) == "A")
            .expect("expected Left read of A");
        assert_eq!(a_rd.kind(), ReadKind::Left);
        assert_eq!(a_rd.def(), None);

        // Event 1: `FN` is function-like not followed by `(` -> `Left` read of `FN` with its `def`.
        let rds1 = rec.reads(ReadOwner::Stack(1));
        let fn_rd = rds1
            .iter()
            .find(|rd| interner.as_str(rd.name) == "FN")
            .expect("expected Left read of FN");
        assert_eq!(fn_rd.kind(), ReadKind::Left);
        let fn_def = fn_rd.def().expect("function-like Left read carries DefIx");
        assert_eq!(interner.as_str(rec.def(fn_def).def.name()), "FN");
    });
}

/// WP-3894: scratch buffer overflow fails closed — marks `reads_incomplete()` on
/// the affected `StackEvent` (and in dump), never silently drops reads, and resets
/// cleanly for subsequent outermost expansions.
#[test]
fn stack_reads_overflow_marks_incomplete_fail_closed() {
    let src = "\
#define M 1
#define A4 u u u u
#define A16 A4 A4 A4 A4
#define A64 A16 A16 A16 A16
#define A256 A64 A64 A64 A64
#define A1024 A256 A256 A256 A256
#define A4096 A1024 A1024 A1024 A1024
#define BIG A4096 A4096 A16 _Pragma(\"push_macro(\\\"M\\\")\")
BIG
#define S \"M\"
#pragma pop_macro(S)
";
    with_record(src, MemoryResolver::new(), |sm, interner, rec, _| {
        let ev = rec.stack_events();
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].kind(), StackKind::Push);
        assert!(ev[0].reads_incomplete(), "overflowing outermost expansion must fail closed");
        assert!(rec.stack_reads_incomplete(0));
        assert!(
            rec.reads(ReadOwner::Stack(0)).is_empty(),
            "incomplete stack event skips copying reads"
        );
        // Next stack event in a fresh outermost scope is NOT marked incomplete.
        assert_eq!(ev[1].kind(), StackKind::Pop);
        assert!(!ev[1].reads_incomplete());
        assert!(!rec.stack_reads_incomplete(1));
        assert_eq!(rec.push_of(1), Some(0));
        let d = rec.dump(sm, interner, &[]);
        assert!(d.contains(" incomplete\n"), "dump must report incomplete reads:\n{d}");
    });
}

/// WP-3894: many stack events in one outermost expansion share a single growing
/// prefix in O(reads + events) memory, and events past the 8,192-read cap skip
/// copying reads altogether (O(events) memory).
#[test]
fn stack_reads_shared_prefix_many_events_and_overflow() {
    use std::fmt::Write as _;

    // 1. 2,000 push/pop pairs in one object macro (4,000 events, 4,001 reads — under cap).
    let mut src = String::from("#define Q 1\n#define MANY");
    for _ in 0..2000 {
        src.push_str(" _Pragma(\"push_macro(\\\"Q\\\")\") _Pragma(\"pop_macro(\\\"Q\\\")\")");
    }
    src.push_str("\nMANY\n");
    with_record(&src, MemoryResolver::new(), |_, interner, rec, _| {
        let ev = rec.stack_events();
        assert_eq!(ev.len(), 4000);
        let first_ptr = rec.reads(ReadOwner::Stack(0)).as_ptr();
        for (i, e) in ev.iter().enumerate() {
            assert!(!e.reads_incomplete(), "event {i} should fit under cap");
            let rds = rec.reads(ReadOwner::Stack(i as u32));
            assert_eq!(rds.len(), i + 2, "event {i} should have MANY + (i+1) _Pragma reads");
            assert_eq!(rds.as_ptr(), first_ptr, "events in one expansion must share one prefix");
        }
        let last = rec.reads(ReadOwner::Stack(3999));
        assert_eq!(interner.as_str(last[0].name), "MANY");
        assert_eq!(interner.as_str(last[1].name), "_Pragma");
        assert_eq!(interner.as_str(last[4000].name), "_Pragma");
        // O(reads + events): 4001 reads (~64 KiB) + 4000 events + 4001 exps — well under 4 MiB.
        assert!(rec.bytes() < 4 * 1024 * 1024, "record bytes too large: {}", rec.bytes());
    });

    // 2. Same 2,000 pairs with A4096 A4096 filler in front (past the 8,192-read cap).
    let mut big = String::from(
        "#define Q 1\n\
         #define E\n\
         #define A4 E E E E\n\
         #define A16 A4 A4 A4 A4\n\
         #define A64 A16 A16 A16 A16\n\
         #define A256 A64 A64 A64 A64\n\
         #define A1024 A256 A256 A256 A256\n\
         #define A4096 A1024 A1024 A1024 A1024\n\
         #define BIG A4096 A4096",
    );
    for _ in 0..2000 {
        let _ =
            write!(big, " _Pragma(\"push_macro(\\\"Q\\\")\") _Pragma(\"pop_macro(\\\"Q\\\")\")");
    }
    big.push_str("\nBIG\n");
    with_record(&big, MemoryResolver::new(), |_, _, rec, _| {
        let ev = rec.stack_events();
        assert_eq!(ev.len(), 4000);
        for (i, e) in ev.iter().enumerate() {
            assert!(e.reads_incomplete(), "event {i} past cap must be incomplete");
            assert!(
                rec.reads(ReadOwner::Stack(i as u32)).is_empty(),
                "incomplete event {i} must not copy reads"
            );
        }
        // Zero reads stored for the 4,000 incomplete events; record stays tiny.
        assert!(rec.bytes() < 4 * 1024 * 1024, "overflow record bytes too large: {}", rec.bytes());
    });

    // 3. Interleaved Left + Expanded reads across multiple events in one expansion,
    //    then crossing the cap mid-expansion leaves earlier events intact and marks
    //    only the post-overflow event incomplete.
    let mixed = "\
#define Q 1
#define H
#define A4 u u u u
#define A16 A4 A4 A4 A4
#define A64 A16 A16 A16 A16
#define A256 A64 A64 A64 A64
#define A1024 A256 A256 A256 A256
#define A4096 A1024 A1024 A1024 A1024
#define MIX u0 _Pragma(\"push_macro(\\\"Q\\\")\") u1 H u2 _Pragma(\"pop_macro(\\\"Q\\\")\") A4096 A4096 _Pragma(\"push_macro(\\\"Q\\\")\")
MIX
";
    with_record(mixed, MemoryResolver::new(), |_, interner, rec, _| {
        let ev = rec.stack_events();
        assert_eq!(ev.len(), 3);
        assert!(!ev[0].reads_incomplete());
        assert!(!ev[1].reads_incomplete());
        assert!(ev[2].reads_incomplete());
        assert!(rec.reads(ReadOwner::Stack(2)).is_empty());

        let r0 = rec.reads(ReadOwner::Stack(0));
        let r1 = rec.reads(ReadOwner::Stack(1));
        assert_eq!(r0.as_ptr(), r1.as_ptr());
        let fmt = |list: &[kiln_pp::Read]| -> Vec<(&str, bool)> {
            list.iter()
                .map(|r| (interner.as_str(r.name), matches!(r.kind(), ReadKind::Expanded(_))))
                .collect()
        };
        assert_eq!(fmt(r0), [("MIX", true), ("u0", false), ("_Pragma", true)]);
        assert_eq!(
            fmt(r1),
            [
                ("MIX", true),
                ("u0", false),
                ("_Pragma", true),
                ("u1", false),
                ("H", true),
                ("u2", false),
                ("_Pragma", true),
            ]
        );
    });
}

/// WP-3893(b): `#line` with macro operands, GNU linemarkers `# <n> "file"`,
/// `inclusion_of` context, `ReadOwner::Line(ix)`, and NO rows in skipped groups.
#[test]
fn line_directives_macro_gnu_and_skipped() {
    let hdr = "\
#define HL 100
#line HL \"virt_h.cpp\"
# 200 \"gnu_h.cpp\"
#if 0
#line 999 \"dead_h.cpp\"
#endif
int h_ok = 1;
";
    let main = "\
#define L 42
#define F \"virt.cpp\"
#line L F
# 77 \"gnu.cpp\" 1
#include \"h.h\"
#if 0
#line 99 \"dead.cpp\"
# 88 \"dead_gnu.cpp\"
#endif
#line 55
int m_ok = 1;
";
    let r = MemoryResolver::new().with_header("h.h", hdr);
    with_record(main, r, |sm, interner, rec, toks| {
        check_complete(sm, rec, &locs(toks));
        // Filter out `<built-in>` linemarkers from predefines; check user rows.
        let user_lines: Vec<(u32, LineDirective)> = rec
            .line_directives()
            .iter()
            .enumerate()
            .filter(|(_, l)| rec.inclusion_of(sm, l.hash) != IncContext::Builtin)
            .map(|(i, &l)| (i as u32, l))
            .collect();
        // 5 live rows: `#line L F`, `# 77 "gnu.cpp" 1`, `#line HL "virt_h.cpp"`, `# 200 "gnu_h.cpp"`, `#line 55`.
        // ZERO rows from `#if 0` skipped groups!
        assert_eq!(user_lines.len(), 5, "expected 5 live line directives, got {user_lines:?}");
        // Contexts: 0, 1, 4 in Main; 2, 3 in h.h's Inclusion instance.
        let h_inc = IncContext::Inclusion(IncIx::from_index(0));
        assert_eq!(rec.inclusion_of(sm, user_lines[0].1.hash), IncContext::Main);
        assert_eq!(rec.inclusion_of(sm, user_lines[1].1.hash), IncContext::Main);
        assert_eq!(rec.inclusion_of(sm, user_lines[2].1.hash), h_inc);
        assert_eq!(rec.inclusion_of(sm, user_lines[3].1.hash), h_inc);
        assert_eq!(rec.inclusion_of(sm, user_lines[4].1.hash), IncContext::Main);
        // Span text matches directive logical line.
        assert_eq!(sm.span_text(user_lines[0].1.directive()), Some("#line L F"));
        assert_eq!(sm.span_text(user_lines[1].1.directive()), Some("# 77 \"gnu.cpp\" 1"));
        assert_eq!(sm.span_text(user_lines[4].1.directive()), Some("#line 55"));
        // Macro reads on `ReadOwner::Line(ix)`:
        let line_read_names = |ix: u32| -> Vec<&str> {
            rec.reads(ReadOwner::Line(ix))
                .iter()
                .map(|rd| {
                    assert!(matches!(rd.kind(), ReadKind::Expanded(_)));
                    interner.as_str(rd.name)
                })
                .collect()
        };
        assert_eq!(line_read_names(user_lines[0].0), ["L", "F"]);
        assert!(line_read_names(user_lines[1].0).is_empty());
        assert_eq!(line_read_names(user_lines[2].0), ["HL"]);
        assert!(line_read_names(user_lines[3].0).is_empty());
        assert!(line_read_names(user_lines[4].0).is_empty());
        // Dump prints `line <key> dir ...` and `read <key> expanded ...`.
        let d = rec.dump(sm, interner, &[]);
        assert!(d.contains("line t.cpp:"), "{d}");
        assert!(d.contains("line h.h:"), "{d}");
        assert!(d.contains(" expanded L "), "{d}");
        assert!(d.contains(" expanded F "), "{d}");
        assert!(d.contains(" expanded HL "), "{d}");
        assert!(!d.contains("dead.cpp"), "{d}");
    });
}

/// WP-3893 + WP-3894: snapshot round-trip preserves `push_of` when `Push` is in
/// the PCH prefix and `Pop` is in the consumer TU, as well as `line_directives()`,
/// `ReadOwner::Line`, `ReadOwner::Stack`, and `reads_incomplete`.
#[test]
fn push_of_line_and_stack_reads_survive_snapshot() {
    let prefix = "\
#define M 1
#define S \"M\"
#pragma push_macro(\"M\")
#pragma push_macro(S)
#define M 2
#define PL 30
#line PL \"pre_virt.h\"
#define A4 u u u u
#define A16 A4 A4 A4 A4
#define A64 A16 A16 A16 A16
#define A256 A64 A64 A64 A64
#define A1024 A256 A256 A256 A256
#define A4096 A1024 A1024 A1024 A1024
#define BIG A4096 A4096 A16 _Pragma(\"push_macro(\\\"N\\\")\")
BIG
";
    let main = "\
#pragma pop_macro(\"M\")
#pragma pop_macro(S)
#pragma pop_macro(\"N\")
#pragma pop_macro(\"NEVER\")
#define ML 40
#line ML \"main_virt.cpp\"
int v = M;
";
    let s = Setup::memory(MemoryResolver::new());
    let _run = carry(&s, prefix, main);

    // Inspect the restored record directly to verify O(1) `push_of`,
    // `line_directives()`, `ReadOwner::Line`, `ReadOwner::Stack`, and `reads_incomplete`.
    let snap = {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut pp = s.preprocessor(&sm, &engine, &interner, true);
        let pf = sm.add_virtual("prefix.h", prefix.to_owned()).unwrap();
        pp.enter_main_file(pf);
        let _ = all_locs(&mut pp);
        pp.end_main_file().unwrap();
        snapshot_with_record(&interner, &sm, &engine, &pp)
    };
    let interner: Interner = from_bytes(&snap.bytes[0]).unwrap();
    let sm: SourceManager = from_bytes(&snap.bytes[1]).unwrap();
    let mut engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    engine.snap_restore(&mut Reader::new(&snap.bytes[2])).unwrap();
    let mut pp = s.preprocessor(&sm, &engine, &interner, true);
    let mut r = Reader::new(&snap.bytes[3]);
    pp.snap_restore(&mut r).unwrap();
    assert_eq!(pp.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
    r.finish().unwrap();
    let m = sm.add_virtual("t.cpp", main.to_owned()).unwrap();
    pp.enter_next_main_file(m).unwrap();
    let _ = all_locs(&mut pp);
    let rec = pp.record().unwrap();

    // Stack events:
    // 0: Push M (prefix)
    // 1: Push M via S (prefix, read S)
    // 2: Push N via BIG (prefix, reads_incomplete = true)
    // 3: Pop M (consumer -> matches prefix push 1!)
    // 4: Pop M via S (consumer -> matches prefix push 0!, read S)
    // 5: Pop N (consumer -> matches prefix push 2!)
    // 6: PopUnmatched NEVER (consumer -> None)
    let ev = rec.stack_events();
    assert_eq!(ev.len(), 7);
    assert_eq!(rec.push_of(3), Some(1));
    assert_eq!(rec.push_of(4), Some(0));
    assert_eq!(rec.push_of(5), Some(2));
    assert_eq!(rec.push_of(6), None);
    assert!(ev[2].reads_incomplete());
    assert!(!ev[3].reads_incomplete());
    assert_eq!(
        rec.reads(ReadOwner::Stack(1))
            .iter()
            .map(|rd| interner.as_str(rd.name))
            .collect::<Vec<_>>(),
        ["S"]
    );
    assert_eq!(
        rec.reads(ReadOwner::Stack(4))
            .iter()
            .map(|rd| interner.as_str(rd.name))
            .collect::<Vec<_>>(),
        ["S"]
    );
    // Line directives: prefix `#line PL` and consumer `#line ML`.
    let user_lines: Vec<u32> = rec
        .line_directives()
        .iter()
        .enumerate()
        .filter(|(_, l)| rec.inclusion_of(&sm, l.hash) != IncContext::Builtin)
        .map(|(i, _)| i as u32)
        .collect();
    assert_eq!(user_lines.len(), 2);
    assert_eq!(
        rec.reads(ReadOwner::Line(user_lines[0]))
            .iter()
            .map(|rd| interner.as_str(rd.name))
            .collect::<Vec<_>>(),
        ["PL"]
    );
    assert_eq!(
        rec.reads(ReadOwner::Line(user_lines[1]))
            .iter()
            .map(|rd| interner.as_str(rd.name))
            .collect::<Vec<_>>(),
        ["ML"]
    );
}

/// WP-3894: edge cases — tail-chained function-like macro (`GET_FOO(A)`),
/// deferred `_Pragma(S)` during argument pre-expansion (`ID(_Pragma(S))`),
/// `_Pragma("push_macro(...)")` inside `#if`, and `Structure` scope safety for
/// `line_directives()` / `ReadOwner::Line` / `ReadOwner::Stack` / `stack_reads_incomplete`.
#[test]
fn stack_reads_tricky_nesting_and_structure_scope() {
    let src = "\
#define M 1
#define FOO(x) x _Pragma(\"push_macro(\\\"M\\\")\")
#define GET_FOO FOO
#define ARG 7
int t1 = GET_FOO(ARG);
#define ID(x) x
#define PS \"push_macro(\\\"M\\\")\"
ID(_Pragma(PS))
#define IN_IF _Pragma(\"push_macro(\\\"M\\\")\") 1
#if IN_IF
int t2 = 1;
#endif
#define L 12
#line L \"edge.cpp\"
";
    with_record(src, MemoryResolver::new(), |sm, interner, rec, toks| {
        check_complete(sm, rec, &locs(toks));
        let ev = rec.stack_events();
        assert_eq!(ev.len(), 3);
        let exp_names = |i: u32| -> Vec<&str> {
            rec.reads(ReadOwner::Stack(i))
                .iter()
                .filter(|rd| matches!(rd.kind(), ReadKind::Expanded(_)))
                .map(|rd| interner.as_str(rd.name))
                .collect()
        };
        // 0: GET_FOO(ARG) -> GET_FOO, FOO, ARG, _Pragma
        assert_eq!(exp_names(0), ["GET_FOO", "FOO", "ARG", "_Pragma"]);
        // 1: ID(_Pragma(PS)) -> ID, PS, _Pragma
        assert_eq!(exp_names(1), ["ID", "PS", "_Pragma"]);
        // 2: #if IN_IF -> IN_IF, _Pragma (and the #if cond itself STILL has its own reads!)
        assert_eq!(exp_names(2), ["IN_IF", "_Pragma"]);
        let if_cond = rec
            .conds()
            .iter()
            .enumerate()
            .find(|(_, c)| {
                rec.inclusion_of(sm, c.hash) == IncContext::Main && c.kind() == CondKind::If
            })
            .map(|(i, _)| CondIx::from_index(i))
            .unwrap();
        let if_reads: Vec<&str> =
            rec.reads(if_cond).iter().map(|rd| interner.as_str(rd.name)).collect();
        assert_eq!(if_reads, ["IN_IF", "_Pragma"]);
    });

    // Structure scope keeps `line_directives()` rows, returns empty reads and false incomplete.
    with_record_scope(src, MemoryResolver::new(), PpRecordScope::Structure, |sm, _, rec, _| {
        let user_lines: Vec<u32> = rec
            .line_directives()
            .iter()
            .enumerate()
            .filter(|(_, l)| rec.inclusion_of(sm, l.hash) != IncContext::Builtin)
            .map(|(i, _)| i as u32)
            .collect();
        assert_eq!(user_lines.len(), 1);
        assert!(rec.reads(ReadOwner::Line(user_lines[0])).is_empty());
        assert!(rec.stack_events().is_empty());
        assert!(rec.reads(ReadOwner::Stack(0)).is_empty());
        assert!(!rec.stack_reads_incomplete(0));
    });
}

/// WP-3862: `Embedded` inclusion rows carry the resource's `FileId` (matching
/// the source-manager identity of `Entered` rows); a file only probed by
/// `__has_include` has a `queries()` row with `file` set and no inclusion row.
#[test]
fn wp3862_embed_carries_file_id_and_has_include_query_only() {
    use kiln_pp::MemoryFs;

    fn run_hs(
        src: &str,
        record: bool,
        f: impl FnOnce(&SourceManager, &Interner, Option<&PpRecord>),
    ) {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut opts.predefines);
        opts.pp_record = record;
        let mut fs = MemoryFs::new().with_file("b.h", "int y;\n");
        let list = SearchList::build(&[SearchDirSpec::new(".", DirGroup::Angled)], true, &mut fs);
        let hs = HeaderSearch::new(fs, list);
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(hs));
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        f(&sm, &interner, pp.record());
    }

    // 1. `__has_include("b.h")` alone: 1 query row with `file` set, NO inclusion row.
    run_hs("#if __has_include(\"b.h\")\nint y;\n#endif\n", true, |sm, _, rec| {
        let rec = rec.unwrap();
        assert!(rec.incs().is_empty(), "expected no inclusion rows, got {:?}", rec.incs());
        let qs: Vec<_> = rec.queries().collect();
        assert_eq!(qs.len(), 1);
        let f = qs[0].file.expect("query row must carry FileId");
        assert!(sm.file_name(f).ends_with("b.h"), "{}", sm.file_name(f));
    });

    // 2. `#embed "b.h"` alone: `Embedded` row carries `file` naming `b.h`.
    run_hs("const char d[] = {\n#embed \"b.h\"\n};\n", true, |sm, interner, rec| {
        let rec = rec.unwrap();
        assert_eq!(rec.incs().len(), 1);
        assert_eq!(rec.incs()[0].outcome, IncOutcome::Embedded);
        let f = rec.incs()[0].file.expect("WP-3862: Embedded row must carry FileId");
        assert!(sm.file_name(f).ends_with("b.h"), "{}", sm.file_name(f));
        let dump = rec.dump(sm, interner, &[]);
        assert!(dump.contains("embedded file b.h"), "{dump}");
    });

    // 3. `#include "b.h"` + `#embed "b.h"` (both orders): same `FileId`!
    for src in [
        "#include \"b.h\"\nconst char d[] = {\n#embed \"b.h\"\n};\n",
        "const char d[] = {\n#embed \"b.h\"\n};\n#include \"b.h\"\n",
    ] {
        run_hs(src, true, |_, _, rec| {
            let rec = rec.unwrap();
            assert_eq!(rec.incs().len(), 2);
            let entered = rec
                .incs()
                .iter()
                .find(|x| matches!(x.outcome, IncOutcome::Entered { .. }))
                .unwrap();
            let embedded = rec.incs().iter().find(|x| x.outcome == IncOutcome::Embedded).unwrap();
            assert!(entered.file.is_some());
            assert_eq!(
                embedded.file, entered.file,
                "WP-3862: Embedded and Entered FileIds must match"
            );
        });
    }

    // 4. Zero cost when `pp_record` is off: `#embed` does not allocate a `FileId` in `sm`.
    run_hs("const char d[] = {\n#embed \"b.h\"\n};\n", false, |sm, _, rec| {
        assert!(rec.is_none());
        let has_b = sm.file_ids().any(|f| sm.file_name(f).ends_with("b.h"));
        assert!(!has_b, "pp_record=false must not load embedded file into SourceManager");
    });
}

/// WP-3863: `#import` after `#include` of an unguarded file records `SkippedOnce`.
#[test]
fn wp3863_import_after_include_records_skipped_once() {
    let r = MemoryResolver::new().with_header("b.h", "inline int m() { return 1; }\n");
    with_record("#include \"b.h\"\n#import \"b.h\"\n#include \"b.h\"\n", r, |_, _, rec, _| {
        assert_eq!(rec.incs().len(), 3);
        assert!(matches!(rec.incs()[0].outcome, IncOutcome::Entered { .. }));
        assert_eq!(rec.incs()[1].kind, IncKind::Import);
        assert_eq!(rec.incs()[1].outcome, IncOutcome::SkippedOnce);
        assert_eq!(rec.incs()[1].file, rec.incs()[0].file);
        assert_eq!(rec.incs()[2].kind, IncKind::Include);
        assert_eq!(rec.incs()[2].outcome, IncOutcome::SkippedOnce);
        assert_eq!(rec.incs()[2].file, rec.incs()[0].file);
    });
}

/// WP-3862: `Embedded` `FileId` survives a `kiln_pp` snapshot round-trip and
/// works in both `Full` and `Structure` scopes.
#[test]
fn wp3862_embed_file_id_snapshot_and_structure_scope() {
    use kiln_pp::MemoryFs;

    for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let pre = sm
            .add_virtual("pre.h", "const char d[] = {\n#embed \"res.bin\"\n};\n".to_owned())
            .unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut opts.predefines);
        opts.pp_record = true;
        opts.pp_record_scope = scope;
        let mut fs = MemoryFs::new();
        fs.add_file("res.bin", b"\x01\x02\xFF");
        let list = SearchList::build(&[SearchDirSpec::new(".", DirGroup::Angled)], true, &mut fs);
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(HeaderSearch::new(fs, list)));
        pp.enter_main_file(pre);
        while pp.next().kind != TokKind::Eof {}
        pp.end_main_file().unwrap();

        let orig_fid = pp.record().unwrap().incs()[0].file.expect("Embedded FileId");
        assert!(sm.file_name(orig_fid).ends_with("res.bin"));

        let mut w = Writer::new();
        w.put(&sm);
        w.put(&interner);
        pp.snap_put(&mut w).unwrap();
        pp.snap_put_record(&mut w);
        let bytes = w.into_bytes();

        let mut r = Reader::new(&bytes);
        let sm2: SourceManager = r.get().unwrap();
        let interner2: Interner = r.get().unwrap();
        let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
        let mut opts2 = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut opts2.predefines);
        opts2.pp_record = true;
        opts2.pp_record_scope = scope;
        let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, opts2);
        pp2.snap_restore(&mut r).unwrap();
        assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
        let restored_fid = pp2.record().unwrap().incs()[0].file.expect("restored Embedded FileId");
        assert_eq!(restored_fid, orig_fid);
        assert!(sm2.file_name(restored_fid).ends_with("res.bin"));
    }
}

/// WP-3865: opt-in skipped-inclusion resolution across quote, angled,
/// `#include_next`, `#import`, `#embed`, `NotFound`, `Unresolved` (macro,
/// malformed, custom resolver, opt-in off), `Structure` scope, and snapshot
/// round-trip.
#[test]
#[allow(clippy::too_many_lines)]
fn wp3865_skipped_inclusion_resolution_forms_and_opt_in() {
    use kiln_pp::MemoryFs;

    assert!(!PpOptions::new(Std::Cxx26).pp_record_resolve_skipped);
    assert!(!PpOptions::default().pp_record_resolve_skipped);

    let build_fs = || {
        let mut fs = MemoryFs::new()
            .with_file("qdir/q.h", "int q;\n")
            .with_file("d1/chain.h", "#if 0\n#include_next \"chain.h\"\n#include_next <missing_next.h>\n#endif\nint c1;\n")
            .with_file("d2/chain.h", "#if 0\n#include_next \"chain.h\"\n#endif\nint c2;\n")
            .with_file("d1/ang.h", "int ang;\n")
            .with_file("local.h", "int loc;\n")
            .with_file("imp.h", "int imp;\n")
            .with_file("embdir/r.bin", "ABC");
        fs.add_file("local.bin", b"XYZ");
        fs
    };

    let main_src = "\
#define HDR \"local.h\"
#include \"chain.h\"
#if 0
#include \"local.h\"
#include \"q.h\"
#include <q.h>
#include <ang.h>
#import \"imp.h\"
#embed \"local.bin\"
#embed <r.bin>
#embed <missing.bin>
#include \"missing.h\"
#include HDR
#include
#endif
";

    let run = |resolve_skipped: bool, scope: PpRecordScope| {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("t.cpp", main_src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut opts.predefines);
        opts.pp_record = true;
        opts.pp_record_scope = scope;
        opts.pp_record_resolve_skipped = resolve_skipped;
        let mut fs = build_fs();
        let specs = [
            SearchDirSpec::new("qdir", DirGroup::Quoted),
            SearchDirSpec::new("d1", DirGroup::Angled),
            SearchDirSpec::new("d2", DirGroup::Angled),
        ];
        let list = SearchList::build(&specs, true, &mut fs);
        let q_before = fs.queries();
        let hs = HeaderSearch::new(fs, list).with_embed_dirs(vec!["embdir".to_owned()]);
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(hs));
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        assert_eq!(engine.error_count(), 0);
        assert_eq!(engine.warning_count(), 0);
        let rec = pp.record().unwrap();
        let rows: Vec<(String, SkippedIncResolution, Option<String>)> = rec
            .skipped_inclusions()
            .iter()
            .map(|s| {
                (
                    s.written.to_string(),
                    s.resolution,
                    s.resolved_file().map(|f| sm.file_name(f).to_owned()),
                )
            })
            .collect();
        let dump = rec.dump(&sm, &interner, &[]);
        // Snapshot round-trip check
        pp.end_main_file().unwrap();
        let mut w = Writer::new();
        w.put(&sm);
        w.put(&interner);
        pp.snap_put(&mut w).unwrap();
        pp.snap_put_record(&mut w);
        let bytes = w.into_bytes();
        let mut r = Reader::new(&bytes);
        let sm2: SourceManager = r.get().unwrap();
        let interner2: Interner = r.get().unwrap();
        let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
        let mut opts2 = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut opts2.predefines);
        opts2.pp_record = true;
        opts2.pp_record_scope = scope;
        opts2.pp_record_resolve_skipped = resolve_skipped;
        let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, opts2);
        pp2.snap_restore(&mut r).unwrap();
        assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
        let restored_rows: Vec<(String, SkippedIncResolution)> = pp2
            .record()
            .unwrap()
            .skipped_inclusions()
            .iter()
            .map(|s| (s.written.to_string(), s.resolution))
            .collect();
        assert_eq!(
            rows.iter().map(|(w, res, _)| (w.clone(), *res)).collect::<Vec<_>>(),
            restored_rows
        );
        (rows, dump, q_before)
    };

    // Opt-in OFF: every row is Unresolved and dump has no resolved annotations.
    let (off_rows, off_dump, _) = run(false, PpRecordScope::Full);
    assert_eq!(off_rows.len(), 13);
    for (w, res, _) in &off_rows {
        assert_eq!(*res, SkippedIncResolution::Unresolved, "off should be Unresolved for {w}");
    }
    assert!(!off_dump.contains(" not-found"), "{off_dump}");

    // Opt-in ON (both Full and Structure scopes):
    for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
        let (rows, dump, _) = run(true, scope);
        assert_eq!(rows.len(), 13);
        // 0: `#include_next "chain.h"` inside `d1/chain.h` -> resolves to `d2/chain.h`!
        assert_eq!(rows[0].0, "\"chain.h\"");
        assert!(matches!(rows[0].1, SkippedIncResolution::Found(_)));
        assert_eq!(rows[0].2.as_deref(), Some("d2/chain.h"));
        // 1: `#include_next <missing_next.h>` inside `d1/chain.h` -> NotFound.
        assert_eq!(rows[1].0, "<missing_next.h>");
        assert_eq!(rows[1].1, SkippedIncResolution::NotFound);
        // 2: `#include "local.h"` -> Found (`./local.h`).
        assert_eq!(rows[2].0, "\"local.h\"");
        assert!(matches!(rows[2].1, SkippedIncResolution::Found(_)));
        assert_eq!(rows[2].2.as_deref(), Some("./local.h"));
        // 3: `#include "q.h"` (-iquote) -> Found (`qdir/q.h`).
        assert_eq!(rows[3].0, "\"q.h\"");
        assert_eq!(rows[3].2.as_deref(), Some("qdir/q.h"));
        // 4: `#include <q.h>` (angled skips -iquote!) -> NotFound.
        assert_eq!(rows[4].0, "<q.h>");
        assert_eq!(rows[4].1, SkippedIncResolution::NotFound);
        // 5: `#include <ang.h>` -> Found (`d1/ang.h`).
        assert_eq!(rows[5].0, "<ang.h>");
        assert_eq!(rows[5].2.as_deref(), Some("d1/ang.h"));
        // 6: `#import "imp.h"` -> Found (`./imp.h`).
        assert_eq!(rows[6].0, "\"imp.h\"");
        assert_eq!(rows[6].2.as_deref(), Some("./imp.h"));
        // 7: `#embed "local.bin"` -> Found (`./local.bin`).
        assert_eq!(rows[7].0, "\"local.bin\"");
        assert_eq!(rows[7].2.as_deref(), Some("./local.bin"));
        // 8: `#embed <r.bin>` (--embed-dir) -> Found (`embdir/r.bin`).
        assert_eq!(rows[8].0, "<r.bin>");
        assert_eq!(rows[8].2.as_deref(), Some("embdir/r.bin"));
        // 9: `#embed <missing.bin>` -> NotFound.
        assert_eq!(rows[9].0, "<missing.bin>");
        assert_eq!(rows[9].1, SkippedIncResolution::NotFound);
        // 10: `#include "missing.h"` -> NotFound.
        assert_eq!(rows[10].0, "\"missing.h\"");
        assert_eq!(rows[10].1, SkippedIncResolution::NotFound);
        // 11: `#include HDR` (macro operand) -> Unresolved.
        assert_eq!(rows[11].0, "HDR");
        assert_eq!(rows[11].1, SkippedIncResolution::Unresolved);
        // 12: `#include` (malformed) -> Unresolved.
        assert_eq!(rows[12].0, "");
        assert_eq!(rows[12].1, SkippedIncResolution::Unresolved);

        assert!(dump.contains("file chain.h"), "{dump}");
        assert!(dump.contains("file q.h"), "{dump}");
        assert!(dump.contains("not-found"), "{dump}");
    }

    // Opt-in OFF performs ZERO filesystem lookups for skipped inclusions.
    {
        use std::cell::Cell;
        use std::rc::Rc;

        struct CountingResolver {
            probes: Rc<Cell<u32>>,
        }
        impl IncludeResolver for CountingResolver {
            fn resolve(
                &mut self,
                _: &SourceManager,
                _: &kiln_pp::IncludeRequest,
            ) -> Option<kiln_pp::ResolvedInclude> {
                None
            }
            fn probe_skipped(
                &mut self,
                _: &SourceManager,
                _: IncKind,
                _: &str,
                _: bool,
                _: Option<kiln_source::FileId>,
                _: Option<u32>,
            ) -> SkippedIncResolution {
                self.probes.set(self.probes.get() + 1);
                SkippedIncResolution::NotFound
            }
        }
        struct DefaultProbeResolver;
        impl IncludeResolver for DefaultProbeResolver {
            fn resolve(
                &mut self,
                _: &SourceManager,
                _: &kiln_pp::IncludeRequest,
            ) -> Option<kiln_pp::ResolvedInclude> {
                None
            }
        }
        let probes = Rc::new(Cell::new(0));
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("t.cpp", "#if 0\n#include \"a.h\"\n#endif\n".to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut opts.predefines);
        opts.pp_record = true;
        opts.pp_record_resolve_skipped = false;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(CountingResolver { probes: Rc::clone(&probes) }));
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        assert_eq!(probes.get(), 0, "opt-in OFF must make zero probe_skipped calls");

        // Custom resolver using default `probe_skipped` impl -> `Unresolved`.
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("t.cpp", "#if 0\n#include \"a.h\"\n#endif\n".to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut opts.predefines);
        opts.pp_record = true;
        opts.pp_record_resolve_skipped = true;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(DefaultProbeResolver));
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        assert_eq!(
            pp.record().unwrap().skipped_inclusions()[0].resolution,
            SkippedIncResolution::Unresolved
        );
    }
}

/// WP-3865 + WP-5181: non-perturbation invariants — resolving skipped
/// inclusions MUST NOT:
/// (1) emit callbacks / observer events (which feed `-M`/`-MD` and `consulted`),
/// (2) mark `#pragma once` / `#import` / `entered`,
/// (3) emit any diagnostic (missing file, bad path, `#include_next` in main),
/// (4) perturb `HeaderSearch::characteristic`, macros, include guards, or
///     parse/lex/open the skipped file's contents; while WP-5181 records each
///     probed skipped `HeaderName` lookup in `LookupLog` when lookup logging is
///     enabled (without adding malformed operands or opening target files).
#[test]
#[allow(clippy::too_many_lines)]
fn wp3865_skipped_inclusion_resolution_non_perturbation() {
    use kiln_pp::{Characteristic, FileChange, MemoryFs, PpCallbacks, SearchEvent};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone)]
    enum CbEv {
        Enter(kiln_source::FileId, bool, bool),
        Exit(kiln_source::FileId, kiln_source::FileId, bool, bool),
        Line(kiln_source::FileId),
        Inc(String, bool),
        Skip(Option<String>),
    }
    struct RecCallbacks {
        events: Rc<RefCell<Vec<CbEv>>>,
    }
    impl PpCallbacks for RecCallbacks {
        fn file_changed(&mut self, c: FileChange) {
            let ev = match c {
                FileChange::Enter { file, system, extern_c, .. } => {
                    CbEv::Enter(file, system, extern_c)
                }
                FileChange::Exit { file, exited, system, extern_c, .. } => {
                    CbEv::Exit(exited, file, system, extern_c)
                }
                FileChange::Rename { file, .. } | FileChange::SystemHeader { file, .. } => {
                    CbEv::Line(file)
                }
            };
            self.events.borrow_mut().push(ev);
        }
        fn inclusion_directive(
            &mut self,
            req: &kiln_pp::IncludeRequest,
            res: Option<&kiln_pp::ResolvedInclude>,
        ) {
            self.events.borrow_mut().push(CbEv::Inc(req.name.clone(), res.is_some()));
        }
        fn file_skipped(&mut self, r: &kiln_pp::ResolvedInclude, _sys: bool) {
            self.events.borrow_mut().push(CbEv::Skip(r.path.clone()));
        }
    }

    let src = "\
#if 0
#include \"boom.h\"
#import \"unguarded.h\"
#include \"once_hdr.h\"
#include <sys_only.h>
#include \"definitely_missing.h\"
#include_next \"unguarded.h\"
#embed \"res.bin\"
#include \"\"
#include <unterminated
#endif
#ifdef LEAKED_MACRO
#error LEAKED
#endif
#include \"unguarded.h\"
#include \"unguarded.h\"
#include \"once_hdr.h\"
#include \"once_hdr.h\"
";

    let run_case = |resolve_skipped: bool| {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut opts.predefines);
        opts.pp_record = true;
        opts.pp_record_resolve_skipped = resolve_skipped;
        let mut fs = MemoryFs::new()
            .with_file(
                "boom.h",
                "#ifndef BOOM_G\n#define BOOM_G\n#define LEAKED_MACRO 1\n#error MUST_NOT_PARSE\n#endif\n",
            )
            .with_file("unguarded.h", "int u;\n")
            .with_file("once_hdr.h", "#pragma once\nint o;\n")
            .with_file("sys/sys_only.h", "int s;\n")
            .with_file("res.bin", "DATA");
        let specs = [
            SearchDirSpec::new(".", DirGroup::Angled),
            SearchDirSpec::new("sys", DirGroup::System),
        ];
        let list = SearchList::build(&specs, true, &mut fs);
        let mut hs = HeaderSearch::new(fs, list);
        hs.record_lookups();
        let search_events: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let se2 = Rc::clone(&search_events);
        hs.set_observer(Box::new(move |_, ev| match ev {
            SearchEvent::HasInclude { path, .. } => se2.borrow_mut().push(format!("has:{path}")),
            SearchEvent::Embed { path, .. } => se2.borrow_mut().push(format!("emb:{path}")),
        }));

        let cb_events: Rc<RefCell<Vec<CbEv>>> = Rc::new(RefCell::new(Vec::new()));
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(hs));
        pp.set_callbacks(Box::new(RecCallbacks { events: Rc::clone(&cb_events) }));
        pp.enter_main_file(main);
        let mut toks = Vec::new();
        loop {
            let t = pp.next();
            if t.kind == TokKind::Eof {
                break;
            }
            toks.push(kiln_lex::spelling(&sm, &t, pp.lex_options()).into_owned());
        }
        assert_eq!(engine.error_count(), 0);
        assert_eq!(engine.warning_count(), 0);
        let lookups = pp.take_lookup_log().unwrap();
        let rec = pp.record().unwrap();

        if resolve_skipped {
            let s = rec.skipped_inclusions();
            let boom_fid = s[0].resolved_file().expect("boom.h found");
            let unguarded_fid = s[1].resolved_file().expect("unguarded.h found");
            let once_fid = s[2].resolved_file().expect("once_hdr.h found");
            let sys_fid = s[3].resolved_file().expect("sys_only.h found");
            assert_eq!(s[4].resolution, SkippedIncResolution::NotFound);
            assert_eq!(s[5].resolved_file(), Some(unguarded_fid));
            assert!(s[6].resolved_file().is_some()); // res.bin
            assert_eq!(s[7].resolution, SkippedIncResolution::Unresolved);
            assert_eq!(s[8].resolution, SkippedIncResolution::Unresolved);

            // Invariant 2 & 4: boom.h and sys_only.h were NEVER entered or loaded!
            assert!(!pp.was_entered(boom_fid));
            assert!(!pp.was_entered(sys_fid));
            assert!(!sm.is_loaded(boom_fid));
            assert!(!sm.is_loaded(sys_fid));
            assert_eq!(sm.file_origin(boom_fid), kiln_source::FileOrigin::Identified);
            assert_eq!(sm.file_origin(sys_fid), kiln_source::FileOrigin::Identified);
            // Live `#include "unguarded.h"` ran TWICE (not blocked by skipped `#import`)!
            let live_unguarded: Vec<_> =
                rec.incs().iter().filter(|x| x.file == Some(unguarded_fid)).collect();
            assert_eq!(live_unguarded.len(), 2);
            assert!(matches!(live_unguarded[0].outcome, IncOutcome::Entered { .. }));
            assert!(matches!(live_unguarded[1].outcome, IncOutcome::Entered { .. }));
            // Live `#include "once_hdr.h"` entered on 1st, skipped-once on 2nd (not blocked by skipped `#include`)!
            let live_once: Vec<_> =
                rec.incs().iter().filter(|x| x.file == Some(once_fid)).collect();
            assert_eq!(live_once.len(), 2);
            assert!(matches!(live_once[0].outcome, IncOutcome::Entered { .. }));
            assert_eq!(live_once[1].outcome, IncOutcome::SkippedOnce);
        }

        let cb: Vec<String> = cb_events
            .borrow()
            .iter()
            .map(|e| match e {
                CbEv::Enter(f, s, c) => format!("enter:{}:{s}:{c}", sm.file_name(*f)),
                CbEv::Exit(ex, f, s, c) => {
                    format!("exit:{}->{}:{s}:{c}", sm.file_name(*ex), sm.file_name(*f))
                }
                CbEv::Line(f) => format!("line:{}", sm.file_name(*f)),
                CbEv::Inc(n, ok) => format!("inc:{n}:{ok}"),
                CbEv::Skip(p) => format!("skip:{p:?}"),
            })
            .collect();
        let se = search_events.borrow().clone();
        (toks, cb, se, lookups)
    };

    let (toks_off, cb_off, se_off, log_off) = run_case(false);
    let (toks_on, cb_on, se_on, log_on) = run_case(true);

    // Identical token stream, identical callbacks, identical search observer events!
    assert_eq!(toks_off, toks_on, "token stream perturbed!");
    assert_eq!(cb_off, cb_on, "PpCallbacks perturbed!");
    assert_eq!(se_off, se_on, "SearchObserver events perturbed!");
    assert!(se_on.is_empty(), "expected no SearchEvents, got {se_on:?}");

    // WP-5181: opt-in OFF logs only the live includes; opt-in ON also records
    // each probed skipped `HeaderName` directive (without malformed ones).
    let off_names: Vec<&str> = log_off.lookups.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(off_names, ["unguarded.h", "once_hdr.h"]);
    let on_entries: Vec<(&str, kiln_pp::LookupForm, bool, &kiln_pp::Found)> =
        log_on.lookups.iter().map(|l| (l.name.as_str(), l.form, l.angled, &l.found)).collect();
    let sys_idx = log_on.dirs.iter().position(|d| d == "sys").expect("sys dir in log") as u32;
    assert_eq!(
        on_entries,
        [
            ("boom.h", kiln_pp::LookupForm::Include, false, &kiln_pp::Found::Includer),
            ("unguarded.h", kiln_pp::LookupForm::Include, false, &kiln_pp::Found::Includer),
            ("once_hdr.h", kiln_pp::LookupForm::Include, false, &kiln_pp::Found::Includer),
            (
                "sys_only.h",
                kiln_pp::LookupForm::Include,
                true,
                &kiln_pp::Found::Dir { dir: sys_idx, characteristic: Characteristic::System },
            ),
            ("definitely_missing.h", kiln_pp::LookupForm::Include, false, &kiln_pp::Found::Missing),
            (
                "res.bin",
                kiln_pp::LookupForm::Embed,
                false,
                &kiln_pp::Found::Embed { path: "./res.bin".to_owned() },
            ),
        ]
    );
    assert_eq!(log_on.validate(), Ok(()));

    // Also verify `HeaderSearch::characteristic` (`dir_info`) is untouched by `probe_skipped`!
    {
        let sm = SourceManager::new();
        let mut fs = MemoryFs::new().with_file("sys/s.h", "int s;\n");
        let list = SearchList::build(&[SearchDirSpec::new("sys", DirGroup::System)], true, &mut fs);
        let mut hs = HeaderSearch::new(fs, list);
        let res = hs.probe_skipped(&sm, IncKind::Include, "s.h", true, None, None);
        let SkippedIncResolution::Found(fid) = res else { panic!("expected Found, got {res:?}") };
        assert_eq!(
            hs.characteristic(fid),
            Characteristic::User,
            "probe_skipped must not write dir_info"
        );
    }
}

/// WP-3862 (HIGH 1): `#embed "big.bin" limit(4)` with `PpRecord` on identifies
/// the resource by `(dev, ino)` without loading/UTF-8-decoding it into
/// `SourceManager` or consuming `FILE_SPACE_END` loc space, and shares the
/// exact same `FileId` with `#include` in both orders!
#[test]
fn wp3862_large_binary_embed_identify_only_and_shared_file_id() {
    use kiln_pp::{DirGroup, HeaderSearch, RealFs, SearchDirSpec, SearchList};
    use kiln_source::{FileOrigin, WorkDir};

    let dir = std::env::temp_dir().join(format!("kiln-pp-wp3862-big-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // 16 MiB of invalid UTF-8 bytes (0x80..=0xFF) so decoding would have blown up RSS + loc space.
    let big_bytes: Vec<u8> = (0..(16 * 1024 * 1024)).map(|i| 0x80u8 + (i % 128) as u8).collect();
    std::fs::write(dir.join("big.bin"), &big_bytes).unwrap();
    std::fs::write(dir.join("first_embed.h"), "inline int fe = 1;\n").unwrap();
    std::fs::write(dir.join("first_inc.h"), "inline int fi = 2;\n").unwrap();
    let main_src = "\
const unsigned char b[] = {
#embed \"big.bin\" limit(4)
};
const unsigned char e1[] = {
#embed \"first_embed.h\" limit(4)
};
#include \"first_embed.h\"
#include \"first_inc.h\"
const unsigned char e2[] = {
#embed \"first_inc.h\" limit(4)
};
";
    std::fs::write(dir.join("main.cpp"), main_src).unwrap();

    let wd = WorkDir::at(&dir).unwrap();
    let sm = SourceManager::new();
    sm.set_work_dir(wd.clone());
    let interner = Interner::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    opts.pp_record = true;
    let main = sm.load_file(std::path::Path::new("main.cpp")).unwrap();

    let mut fs = RealFs::in_dir(wd);
    let list = SearchList::build(&[SearchDirSpec::new(".", DirGroup::Angled)], true, &mut fs);
    let hs = HeaderSearch::new(fs, list);

    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(hs));
    pp.enter_main_file(main);
    while pp.next().kind != TokKind::Eof {}
    assert_eq!(engine.error_count(), 0);

    let rec = pp.record().unwrap();
    let incs = rec.incs();
    assert_eq!(incs.len(), 5, "expected 5 inclusion rows, got {incs:?}");

    // 1. big.bin: Embedded with Some(file_id), identify-only, zero loc space consumed!
    assert_eq!(incs[0].outcome, IncOutcome::Embedded);
    let big_fid = incs[0].file.expect("big.bin must have Some(FileId)");
    assert_eq!(sm.file_origin(big_fid), FileOrigin::Identified);
    assert!(!sm.is_loaded(big_fid));
    assert!(sm.original_bytes(big_fid).is_none());
    assert!(
        sm.file_loc_space_used() < 64 * 1024,
        "16 MiB embed leaked into loc space: {}",
        sm.file_loc_space_used()
    );

    // 2. `#embed "first_embed.h"` THEN `#include "first_embed.h"`: exact same FileId, promoted!
    assert_eq!(incs[1].outcome, IncOutcome::Embedded);
    assert!(matches!(incs[2].outcome, IncOutcome::Entered { .. }));
    let embed_first_emb = incs[1].file.expect("first_embed.h embed FileId");
    let embed_first_ent = incs[2].file.expect("first_embed.h enter FileId");
    assert_eq!(embed_first_emb, embed_first_ent);
    assert_eq!(sm.file_origin(embed_first_emb), FileOrigin::Disk);
    assert!(sm.is_loaded(embed_first_emb));

    // 3. `#include "first_inc.h"` THEN `#embed "first_inc.h"`: exact same FileId!
    assert!(matches!(incs[3].outcome, IncOutcome::Entered { .. }));
    assert_eq!(incs[4].outcome, IncOutcome::Embedded);
    let inc_first_ent = incs[3].file.expect("first_inc.h enter FileId");
    let inc_first_emb = incs[4].file.expect("first_inc.h embed FileId");
    assert_eq!(inc_first_ent, inc_first_emb);

    let _ = std::fs::remove_dir_all(&dir);
}

/// WP-3865 (HIGH 2): `#if 0 / #embed "big.bin" / #endif` with
/// `pp_record_resolve_skipped` identifies without reading or consuming loc
/// space, and a skipped include via an alternate path does not perturb
/// `__FILE__` when live-included later.
#[test]
fn wp3865_skipped_embed_identify_only_and_alt_path_no_perturbation() {
    use kiln_pp::{DirGroup, HeaderSearch, RealFs, SearchDirSpec, SearchList};
    use kiln_source::{FileOrigin, WorkDir};

    let dir = std::env::temp_dir().join(format!("kiln-pp-wp3865-big-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub")).unwrap();

    let big_bytes: Vec<u8> = (0..(16 * 1024 * 1024)).map(|i| 0x80u8 + (i % 128) as u8).collect();
    std::fs::write(dir.join("big.bin"), &big_bytes).unwrap();
    std::fs::write(dir.join("sub/a.h"), "const char* p = __FILE__;\n").unwrap();
    let main_src = "\
#if 0
#embed \"big.bin\"
#include \"sub/../sub/a.h\"
#endif
#include \"sub/a.h\"
";
    std::fs::write(dir.join("main.cpp"), main_src).unwrap();

    let run_real = |resolve_skipped: bool| {
        let wd = WorkDir::at(&dir).unwrap();
        let sm = SourceManager::new();
        sm.set_work_dir(wd.clone());
        let interner = Interner::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.pp_record = true;
        opts.pp_record_resolve_skipped = resolve_skipped;
        let main = sm.load_file(std::path::Path::new("main.cpp")).unwrap();
        let mut fs = RealFs::in_dir(wd);
        let list = SearchList::build(&[SearchDirSpec::new(".", DirGroup::Angled)], true, &mut fs);
        let hs = HeaderSearch::new(fs, list);
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(hs));
        pp.enter_main_file(main);
        let mut toks = Vec::new();
        loop {
            let t = pp.next();
            if t.kind == TokKind::Eof {
                break;
            }
            toks.push(kiln_lex::spelling(&sm, &t, pp.lex_options()).into_owned());
        }
        assert_eq!(engine.error_count(), 0);
        let rec = pp.record().unwrap();
        if resolve_skipped {
            let skipped = rec.skipped_inclusions();
            let big_fid = skipped[0].resolved_file().expect("big.bin Found");
            assert_eq!(sm.file_origin(big_fid), FileOrigin::Identified);
            assert!(!sm.is_loaded(big_fid));
            assert!(
                sm.file_loc_space_used() < 64 * 1024,
                "16 MiB skipped embed leaked into loc space: {}",
                sm.file_loc_space_used()
            );
            let a_skipped = skipped[1].resolved_file().expect("a.h Found");
            let a_entered = rec.incs()[0].file.expect("a.h Entered");
            assert_eq!(a_skipped, a_entered);
            assert_eq!(sm.file_origin(a_entered), FileOrigin::Disk);
            assert!(!sm.file_name(a_entered).contains(".."), "{}", sm.file_name(a_entered));
        }
        (toks, sm.file_loc_space_used())
    };

    let (toks_off, loc_off) = run_real(false);
    let (toks_on, loc_on) = run_real(true);
    assert_eq!(toks_off, toks_on, "skipped alternate path must not perturb __FILE__");
    assert_eq!(loc_off, loc_on, "identify-only skipped probe must consume 0 loc space");
    let _ = std::fs::remove_dir_all(&dir);
}

/// WP-3865 (LOW 5): a failed `HeaderFs::identify` (simulating `EACCES` /
/// unreadable file) returns `NotFound` consistently in `probe_skipped`,
/// matching live include (never `Unresolved`).
#[test]
fn wp3865_probe_skipped_eacces_parity() {
    use kiln_pp::{
        DirGroup, HeaderFs, HeaderSearch, IncludeResolver, MemoryFs, SearchDirSpec, SearchList,
    };
    use std::sync::Arc;

    struct FailingIdentifyFs {
        inner: MemoryFs,
        fail_identify: bool,
    }
    impl HeaderFs for FailingIdentifyFs {
        fn dir_identity(&mut self, path: &str) -> Option<String> {
            self.inner.dir_identity(path)
        }
        fn is_dir(&mut self, path: &str) -> bool {
            self.inner.is_dir(path)
        }
        fn open(&mut self, sm: &SourceManager, path: &str) -> Option<kiln_source::FileId> {
            if self.fail_identify { None } else { self.inner.open(sm, path) }
        }
        fn identify(&mut self, sm: &SourceManager, path: &str) -> Option<kiln_source::FileId> {
            if self.fail_identify { None } else { self.inner.identify(sm, path) }
        }
        fn read(&mut self, path: &str) -> Option<Arc<[u8]>> {
            self.inner.read(path)
        }
    }

    let sm = SourceManager::new();
    let mut fs = FailingIdentifyFs {
        inner: MemoryFs::new().with_file("inc/secret.h", "int s;\n"),
        fail_identify: true,
    };
    let list = SearchList::build(&[SearchDirSpec::new("inc", DirGroup::Angled)], true, &mut fs);
    let mut hs = HeaderSearch::new(fs, list);
    assert_eq!(
        hs.probe_skipped(&sm, IncKind::Include, "secret.h", true, None, None),
        SkippedIncResolution::NotFound
    );
    assert_eq!(
        hs.probe_skipped(&sm, IncKind::Embed, "secret.h", false, None, None),
        SkippedIncResolution::NotFound
    );
}

/// WP-3963: identical `-D` redefinition of an active predefined macro keeps
/// `DefSource::Predefined`, and `Provenance` (`CMDLINE` / `PREDEFINE`) flows
/// transitively through conditionals, definitions, and `#undef`s.
#[test]
#[allow(clippy::too_many_lines)]
fn wp3963_identical_cmdline_redef_and_transitive_predefine() {
    use kiln_pp::{CmdMacro, PredefConfig, Provenance, build_predefines};

    let base = "#define _GNU_SOURCE 1\n#define __STDC_HOSTED__ 1\n";
    let repro = "\
#ifdef _GNU_SOURCE
#define DEP_G 1
#endif
#ifndef DEP_G
#include \"own.h\"
#endif
#if __STDC_HOSTED__
#define DEP_H 1
#endif
#ifndef DEP_H
#include \"own2.h\"
#endif
int ok = DEP_G + DEP_H;
";

    let run_repro = |cmds: &[CmdMacro]| {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("t.cpp", repro.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.predefines = build_predefines(base, &PredefConfig::new(true), cmds);
        opts.pp_record = true;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        let rec = pp.record().unwrap();
        let dump = rec.dump(&sm, &interner, &[]);
        let gnu_dep_sym = interner.intern("DEP_G");
        let hosted_dep_sym = interner.intern("DEP_H");
        let gnu_dep = rec.defs().iter().find(|d| d.def.name() == gnu_dep_sym).unwrap();
        let hosted_dep = rec.defs().iter().find(|d| d.def.name() == hosted_dep_sym).unwrap();
        let conds_prov: Vec<(CondKind, CondOutcome, Provenance)> = rec
            .conds()
            .iter()
            .enumerate()
            .filter(|(_, c)| rec.inclusion_of(&sm, c.hash) == IncContext::Main)
            .map(|(i, c)| (c.kind(), c.outcome(), rec.cond_provenance(CondIx::from_index(i))))
            .collect();
        (
            gnu_dep.source,
            gnu_dep.provenance,
            hosted_dep.source,
            hosted_dep.provenance,
            conds_prov,
            dump,
        )
    };

    let base_res = run_repro(&[]);
    let gnu_flag = run_repro(&[CmdMacro::Define("_GNU_SOURCE".into())]);
    let hosted_flag = run_repro(&[CmdMacro::Define("__STDC_HOSTED__=1".into())]);
    let both_flags = run_repro(&[
        CmdMacro::Define("_GNU_SOURCE=1".into()),
        CmdMacro::Define("__STDC_HOSTED__=1".into()),
    ]);

    assert_eq!(base_res.0, DefSource::File);
    assert_eq!(base_res.1, Provenance::PREDEFINE);
    assert_eq!(base_res.2, DefSource::File);
    assert_eq!(base_res.3, Provenance::PREDEFINE);
    // All four conditional openers (#ifdef _GNU_SOURCE, #ifndef DEP_G,
    // #if __STDC_HOSTED__, #ifndef DEP_H) carry PREDEFINE and NOT CMDLINE.
    let openers: Vec<_> = base_res.4.iter().filter(|(k, _, _)| k.is_opener()).collect();
    assert_eq!(openers.len(), 4);
    for &(_, _, p) in &openers {
        assert_eq!(*p, Provenance::PREDEFINE);
    }
    // Identical `-D_GNU_SOURCE` and `-D__STDC_HOSTED__=1` give IDENTICAL provenance and dump!
    assert_eq!(gnu_flag, base_res);
    assert_eq!(hosted_flag, base_res);
    assert_eq!(both_flags, base_res);

    // Negative control 1: non-identical `-D_GNU_SOURCE=2` gets CMDLINE (not PREDEFINE).
    let diff_val = run_repro(&[CmdMacro::Define("_GNU_SOURCE=2".into())]);
    assert_eq!(diff_val.1, Provenance::CMDLINE);
    assert_eq!(diff_val.4[0].2, Provenance::CMDLINE); // #ifdef _GNU_SOURCE
    assert_eq!(diff_val.4[2].2, Provenance::CMDLINE); // #ifndef DEP_G

    // Negative control 2: `-U_GNU_SOURCE -D_GNU_SOURCE=1` gets CMDLINE (not PREDEFINE).
    let undef_redef = run_repro(&[
        CmdMacro::Undef("_GNU_SOURCE".into()),
        CmdMacro::Define("_GNU_SOURCE=1".into()),
    ]);
    assert_eq!(undef_redef.1, Provenance::CMDLINE);
    assert_eq!(undef_redef.4[0].2, Provenance::CMDLINE);

    // Negative control 3: `-U_GNU_SOURCE` alone gives CMDLINE to `#undef` and `#ifdef _GNU_SOURCE`.
    {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("u.cpp", "#ifdef _GNU_SOURCE\nint x;\n#endif\n".into()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.predefines = build_predefines(
            base,
            &PredefConfig::new(true),
            &[CmdMacro::Undef("_GNU_SOURCE".into())],
        );
        opts.pp_record = true;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        let rec = pp.record().unwrap();
        let gnu_sym = interner.intern("_GNU_SOURCE");
        let u = rec.undefs().iter().find(|u| u.name == gnu_sym).unwrap();
        assert_eq!(u.source, DefSource::CommandLine);
        assert_eq!(u.provenance, Provenance::CMDLINE);
        let c_ix = rec
            .conds()
            .iter()
            .enumerate()
            .find(|(_, c)| {
                rec.inclusion_of(&sm, c.hash) == IncContext::Main && c.kind().is_opener()
            })
            .map(|(i, _)| CondIx::from_index(i))
            .unwrap();
        assert_eq!(rec.cond_provenance(c_ix), Provenance::CMDLINE);
    }

    // Negative control 4: `#ifdef USER_FLAG` (CMDLINE only), combined `#ifdef _GNU_SOURCE`
    // + `#ifdef USER_FLAG` (BOTH PREDEFINE and CMDLINE), and `#else`/`#elif` propagation.
    {
        let src = "\
#ifdef USER_FLAG
#define ONLY_CMD 1
#endif
#if defined(_GNU_SOURCE) && defined(USER_FLAG)
#define BOTH_EXPR 1
#endif
#ifdef _GNU_SOURCE
#ifdef USER_FLAG
#define BOTH_NESTED 1
#endif
#else
#define ELSE_BRANCH 1
#endif
#ifdef NO_SUCH_MACRO
#define PURE_SKIP 1
#else
#define PURE_FILE 1
#endif
";
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("neg.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.predefines = build_predefines(
            base,
            &PredefConfig::new(true),
            &[CmdMacro::Define("USER_FLAG".into())],
        );
        opts.pp_record = true;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        let rec = pp.record().unwrap();
        let prov_of = |name: &str| {
            let sym = interner.intern(name);
            rec.defs().iter().find(|d| d.def.name() == sym).unwrap().provenance
        };
        assert_eq!(prov_of("ONLY_CMD"), Provenance::CMDLINE);
        assert_eq!(prov_of("BOTH_EXPR"), Provenance::PREDEFINE | Provenance::CMDLINE);
        assert_eq!(prov_of("BOTH_NESTED"), Provenance::PREDEFINE | Provenance::CMDLINE);
        assert_eq!(prov_of("PURE_FILE"), Provenance::EMPTY);
        // `#else` after `#ifdef _GNU_SOURCE` carries PREDEFINE even though it has no reads.
        let else_c = rec
            .conds()
            .iter()
            .enumerate()
            .find(|(_, c)| {
                rec.inclusion_of(&sm, c.hash) == IncContext::Main
                    && c.kind() == CondKind::Else
                    && c.outcome() == CondOutcome::NotTaken
            })
            .map(|(i, _)| CondIx::from_index(i))
            .unwrap();
        assert_eq!(rec.cond_provenance(else_c), Provenance::PREDEFINE);
    }
}

/// WP-3970: `#define` and `#undef` inside skipped conditional groups are
/// recorded in `PpRecord::skipped_macros()` without polluting `defs()`,
/// `undefs()`, `MacroTable`, or emitting diagnostics on malformed lines.
#[test]
#[allow(clippy::too_many_lines)]
fn wp3970_skipped_defines_and_undefs() {
    use kiln_pp::{SkippedMacroIx, SkippedMacroKind};

    let src = "\
#define LIVE 1
#if 0
#define SKIP_OBJ 1
#define SKIP_FN(x, y) ((x) + (y))
#define SKIP_SPACE_OBJ (x)
#undef LIVE
#ifdef NESTED_DEAD
#define INNER_DEF 42
#undef INNER_DEF
#endif
#define
#define 123 bad
#define BAD_STR \"unterminated
#undef
#undef 99
#endif
#ifdef LIVE
int keep = LIVE;
#else
#define ELSE_SKIP 2
#undef ELSE_SKIP
#endif
";
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("skip_mac.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx20);
    PREDEFINES.clone_into(&mut opts.predefines);
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.enter_main_file(main);
    while pp.next().kind != TokKind::Eof {}
    assert_eq!(engine.error_count(), 0, "skipped #define/#undef must emit zero errors");
    assert_eq!(engine.warning_count(), 0, "skipped #define/#undef must emit zero warnings");

    // Live macro table must NOT see any skipped #define or #undef!
    assert!(pp.macros().is_defined(interner.intern("LIVE")));
    assert!(!pp.macros().is_defined(interner.intern("SKIP_OBJ")));
    assert!(!pp.macros().is_defined(interner.intern("SKIP_FN")));
    assert!(!pp.macros().is_defined(interner.intern("INNER_DEF")));
    assert!(!pp.macros().is_defined(interner.intern("ELSE_SKIP")));

    let rec = pp.record().unwrap();
    // Live defs/undefs must NOT contain any skipped #define/#undef!
    let live_file_defs: Vec<_> =
        rec.defs().iter().filter(|d| d.source == DefSource::File).map(|d| d.def.name()).collect();
    assert_eq!(live_file_defs, vec![interner.intern("LIVE")]);
    assert!(rec.undefs().iter().all(|u| u.source != DefSource::File));

    // Check all 13 skipped macro directives in order.
    let smacs = rec.skipped_macros();
    assert_eq!(smacs.len(), 13, "got: {smacs:?}");
    let summary: Vec<(SkippedMacroKind, Option<&str>, bool)> =
        smacs.iter().map(|m| (m.kind, m.name(), m.is_function_like())).collect();
    assert_eq!(
        summary,
        vec![
            (SkippedMacroKind::Define, Some("SKIP_OBJ"), false),
            (SkippedMacroKind::Define, Some("SKIP_FN"), true),
            (SkippedMacroKind::Define, Some("SKIP_SPACE_OBJ"), false),
            (SkippedMacroKind::Undef, Some("LIVE"), false),
            (SkippedMacroKind::Define, Some("INNER_DEF"), false),
            (SkippedMacroKind::Undef, Some("INNER_DEF"), false),
            (SkippedMacroKind::Define, None, false),
            (SkippedMacroKind::Define, None, false),
            (SkippedMacroKind::Define, Some("BAD_STR"), false),
            (SkippedMacroKind::Undef, None, false),
            (SkippedMacroKind::Undef, None, false),
            (SkippedMacroKind::Define, Some("ELSE_SKIP"), false),
            (SkippedMacroKind::Undef, Some("ELSE_SKIP"), false),
        ]
    );
    // Enclosing conditionals: INNER_DEF sits inside the nested Dead `#ifdef NESTED_DEAD`.
    let outer_if = smacs[0].cond().unwrap();
    let nested_ifdef = smacs[4].cond().unwrap();
    assert_ne!(outer_if, nested_ifdef);
    assert_eq!(rec.cond(nested_ifdef).outcome(), CondOutcome::Dead);
    assert_eq!(smacs[5].cond(), Some(nested_ifdef));
    let else_cond = smacs[11].cond().unwrap();
    assert_eq!(rec.cond(else_cond).kind(), CondKind::Else);
    assert_eq!(rec.cond(else_cond).outcome(), CondOutcome::NotTaken);
    // Indexed and span lookup helpers.
    assert_eq!(rec.skipped_macro(SkippedMacroIx::from_index(1)).name(), Some("SKIP_FN"));
    let all_in: Vec<_> = rec
        .skipped_macros_in(kiln_source::Span::new(sm.loc(main, 0), sm.loc(main, src.len() as u32)))
        .collect();
    assert_eq!(all_in.len(), 13);

    // Dump contains `skipped-def` and `skipped-undef` lines.
    let dump = rec.dump(&sm, &interner, &[]);
    assert!(dump.contains("skipped-def skip_mac.cpp:"), "{dump}");
    assert!(dump.contains(" SKIP_FN fn dir "), "{dump}");
    assert!(dump.contains("skipped-undef skip_mac.cpp:"), "{dump}");

    // Structure scope does not record skipped macros.
    {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("skip_mac.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        PREDEFINES.clone_into(&mut opts.predefines);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Structure;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        assert!(pp.record().unwrap().skipped_macros().is_empty());
    }
}

/// WP-3971: `#define` and `#undef` in `-include` and `-imacros` files — and
/// transitively in files `#include`d from them — get `DefSource::ForcedInclude`
/// and `Provenance::CMDLINE` (flowing transitively into conditionals).
#[test]
#[allow(clippy::too_many_lines)]
fn wp3971_forced_include_and_imacros_provenance() {
    use kiln_pp::{MemoryFs, PredefConfig, Provenance, build_predefines};

    let base = "#define _GNU_SOURCE 1\n";

    // Case 1: `-include dep/pre.h` defining `_GNU_SOURCE 1` and `#include`ing `sub.h`.
    {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm
            .add_virtual(
                "main.cpp",
                "#include \"dep/dep.h\"\n#include \"normal.h\"\nint v = SUB_MAC + NORM_MAC;\n"
                    .into(),
            )
            .unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut cfg = PredefConfig::new(true);
        cfg.implicit_includes.push("dep/pre.h".into());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.predefines = build_predefines(base, &cfg, &[]);
        opts.pp_record = true;
        let mut fs = MemoryFs::new()
            .with_file("dep/pre.h", "#define _GNU_SOURCE 1\n#include \"sub.h\"\n")
            .with_file("dep/sub.h", "#define SUB_MAC 7\n")
            .with_file("dep/dep.h", "#ifndef _GNU_SOURCE\n#include \"own.h\"\n#endif\n#ifdef SUB_MAC\n#define FROM_SUB 1\n#endif\n")
            .with_file("normal.h", "#define NORM_MAC 3\n");
        let list = SearchList::build(&[SearchDirSpec::new(".", DirGroup::Angled)], true, &mut fs);
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(HeaderSearch::new(fs, list)));
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        assert_eq!(engine.error_count(), 0);
        let rec = pp.record().unwrap();

        let gnu_sym = interner.intern("_GNU_SOURCE");
        let sub_sym = interner.intern("SUB_MAC");
        let from_sub_sym = interner.intern("FROM_SUB");
        let norm_sym = interner.intern("NORM_MAC");

        let gnu_forced = rec.defs().iter().rfind(|d| d.def.name() == gnu_sym).unwrap();
        assert_eq!(gnu_forced.source, DefSource::ForcedInclude);
        assert_eq!(gnu_forced.provenance, Provenance::CMDLINE);

        let sub_def = rec.defs().iter().find(|d| d.def.name() == sub_sym).unwrap();
        assert_eq!(sub_def.source, DefSource::ForcedInclude);
        assert_eq!(sub_def.provenance, Provenance::CMDLINE);

        let from_sub_def = rec.defs().iter().find(|d| d.def.name() == from_sub_sym).unwrap();
        assert_eq!(from_sub_def.source, DefSource::File);
        assert_eq!(from_sub_def.provenance, Provenance::CMDLINE);

        let norm_def = rec.defs().iter().find(|d| d.def.name() == norm_sym).unwrap();
        assert_eq!(norm_def.source, DefSource::File);
        assert_eq!(norm_def.provenance, Provenance::EMPTY);

        // `#ifndef _GNU_SOURCE` in `dep/dep.h` gets CMDLINE!
        let ifndef_c = rec
            .conds()
            .iter()
            .enumerate()
            .find(|(_, c)| {
                c.kind() == CondKind::Ifndef && rec.inclusion_of(&sm, c.hash) != IncContext::Builtin
            })
            .map(|(i, _)| CondIx::from_index(i))
            .unwrap();
        assert_eq!(rec.cond_provenance(ifndef_c), Provenance::CMDLINE);
    }

    // Case 2 (mirror): `-include dep/pre.h` with `#undef _GNU_SOURCE`, then `#ifdef _GNU_SOURCE`.
    {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("main.cpp", "#include \"dep/dep.h\"\nint x;\n".into()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut cfg = PredefConfig::new(true);
        cfg.implicit_includes.push("dep/pre.h".into());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.predefines = build_predefines(base, &cfg, &[]);
        opts.pp_record = true;
        let mut fs = MemoryFs::new()
            .with_file("dep/pre.h", "#undef _GNU_SOURCE\n")
            .with_file("dep/dep.h", "#ifdef _GNU_SOURCE\n#include \"own.h\"\n#endif\n");
        let list = SearchList::build(&[SearchDirSpec::new(".", DirGroup::Angled)], true, &mut fs);
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(HeaderSearch::new(fs, list)));
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        assert_eq!(engine.error_count(), 0);
        let rec = pp.record().unwrap();

        let gnu_sym = interner.intern("_GNU_SOURCE");
        let u = rec.undefs().iter().find(|u| u.name == gnu_sym).unwrap();
        assert_eq!(u.source, DefSource::ForcedInclude);
        assert_eq!(u.provenance, Provenance::CMDLINE);

        let ifdef_c = rec
            .conds()
            .iter()
            .enumerate()
            .find(|(_, c)| {
                c.kind() == CondKind::Ifdef && rec.inclusion_of(&sm, c.hash) != IncContext::Builtin
            })
            .map(|(i, _)| CondIx::from_index(i))
            .unwrap();
        assert_eq!(rec.cond_provenance(ifdef_c), Provenance::CMDLINE);
    }

    // Case 3: `-imacros dep/macs.h` (including transitive `#include "sub.h"`).
    {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm
            .add_virtual("main.cpp", "#ifdef IMAC_SUB\nint x = IMAC_SUB;\n#endif\n".into())
            .unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut cfg = PredefConfig::new(true);
        cfg.implicit_macro_includes.push("dep/macs.h".into());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.predefines = build_predefines(base, &cfg, &[]);
        opts.pp_record = true;
        let mut fs = MemoryFs::new()
            .with_file(
                "dep/macs.h",
                "int discarded_token;\n#include \"sub.h\"\n#undef _GNU_SOURCE\n",
            )
            .with_file("dep/sub.h", "#define IMAC_SUB 99\n");
        let list = SearchList::build(&[SearchDirSpec::new(".", DirGroup::Angled)], true, &mut fs);
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(HeaderSearch::new(fs, list)));
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        assert_eq!(engine.error_count(), 0);
        let rec = pp.record().unwrap();

        let sym = interner.intern("IMAC_SUB");
        let d = rec.defs().iter().find(|d| d.def.name() == sym).unwrap();
        assert_eq!(d.source, DefSource::ForcedInclude);
        assert_eq!(d.provenance, Provenance::CMDLINE);
        let u = rec.undefs().iter().find(|u| u.name == interner.intern("_GNU_SOURCE")).unwrap();
        assert_eq!(u.source, DefSource::ForcedInclude);
        assert_eq!(u.provenance, Provenance::CMDLINE);
        let ifdef_c = rec
            .conds()
            .iter()
            .enumerate()
            .find(|(_, c)| {
                c.kind() == CondKind::Ifdef && rec.inclusion_of(&sm, c.hash) == IncContext::Main
            })
            .map(|(i, _)| CondIx::from_index(i))
            .unwrap();
        assert_eq!(rec.cond_provenance(ifdef_c), Provenance::CMDLINE);
    }
}

/// WP-3977: `MacroDef::builtin()` exposes the `Builtin` enum variant for every
/// builtin macro (`__COUNTER__`, `__LINE__`, `__FILE__`, `__FILE_NAME__`,
/// `__INCLUDE_LEVEL__`, etc.) and returns `None` for non-builtin macros.
#[test]
fn wp3977_macro_def_builtin_accessor() {
    use kiln_pp::Builtin;

    let src = "\
#define USER_MAC 42
int a = __COUNTER__;
int b = __LINE__;
const char* c = __FILE__;
const char* d = __FILE_NAME__;
int e = __INCLUDE_LEVEL__;
int f = USER_MAC;
";
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("b.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx20);
    PREDEFINES.clone_into(&mut opts.predefines);
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.enter_main_file(main);
    while pp.next().kind != TokKind::Eof {}
    assert_eq!(engine.error_count(), 0);

    let expected = [
        ("__COUNTER__", Some(Builtin::Counter)),
        ("__LINE__", Some(Builtin::Line)),
        ("__FILE__", Some(Builtin::File)),
        ("__FILE_NAME__", Some(Builtin::FileName)),
        ("__INCLUDE_LEVEL__", Some(Builtin::IncludeLevel)),
        ("USER_MAC", None),
    ];
    let rec = pp.record().unwrap();
    for (name, want) in expected {
        let sym = interner.intern(name);
        assert_eq!(pp.macros().get(sym).unwrap().builtin(), want, "MacroTable: {name}");
        let exp = rec
            .exps()
            .iter()
            .find(|e| rec.def(e.def).def.name() == sym)
            .unwrap_or_else(|| panic!("expected expansion of {name}"));
        assert_eq!(rec.def(exp.def).def.builtin(), want, "PpRecord: {name}");
    }
}

/// HIGH-1 (WP-3963/WP-3970): skipped `#define` (and skipped `#undef` of a
/// currently-defined macro) inside a provenanced conditional propagates that
/// provenance to later conditionals testing or expanding the macro, without
/// mutating `Interner`, OR-accumulating across multiple provenanced skipped
/// groups, and clearing on a live `#define` / `#undef`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp3963_high1_skipped_macro_provenance_propagation() {
    use kiln_pp::{CmdMacro, PredefConfig, Provenance, SkippedMacroIx, build_predefines};

    let base = "#define _GNU_SOURCE 1\n";

    // Case 1: Exact HIGH-1 repro with `-U_GNU_SOURCE` vs default.
    let repro = "\
#ifdef _GNU_SOURCE
#define DEP_G 1
#endif
#ifndef DEP_G
int a;
#endif
";
    for (undef_gnu, want_ifdef, want_ifndef, want_prov) in [
        (false, CondOutcome::Taken, CondOutcome::NotTaken, Provenance::PREDEFINE),
        (true, CondOutcome::NotTaken, CondOutcome::Taken, Provenance::CMDLINE),
    ] {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("h1.cpp", repro.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let cmds: Vec<CmdMacro> =
            if undef_gnu { vec![CmdMacro::Undef("_GNU_SOURCE".into())] } else { Vec::new() };
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.predefines = build_predefines(base, &PredefConfig::new(true), &cmds);
        opts.pp_record = true;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        assert_eq!(engine.error_count(), 0);
        let rec = pp.record().unwrap();
        let main_conds: Vec<(CondIx, CondKind, CondOutcome, Provenance)> = rec
            .conds()
            .iter()
            .enumerate()
            .filter(|(_, c)| rec.inclusion_of(&sm, c.hash) == IncContext::Main)
            .map(|(i, c)| {
                let ix = CondIx::from_index(i);
                (ix, c.kind(), c.outcome(), rec.cond_provenance(ix))
            })
            .collect();
        assert_eq!(main_conds[0].1, CondKind::Ifdef);
        assert_eq!(main_conds[0].2, want_ifdef);
        assert_eq!(main_conds[0].3, want_prov);
        assert_eq!(main_conds[2].1, CondKind::Ifndef);
        assert_eq!(main_conds[2].2, want_ifndef);
        assert_eq!(main_conds[2].3, want_prov);
        if undef_gnu {
            assert_eq!(rec.skipped_macros().len(), 1);
            assert_eq!(rec.skipped_macros()[0].name(), Some("DEP_G"));
            assert_eq!(
                rec.skipped_macro_provenance(SkippedMacroIx::from_index(0)),
                Provenance::CMDLINE
            );
            let dump = rec.dump(&sm, &interner, &[]);
            assert!(dump.contains("skipped-def h1.cpp:19 DEP_G prov cmdline dir"), "{dump}");
        }
    }

    // Case 2: Skipped `#undef` of a defined macro vs an already-undefined macro,
    // skipped `#define` of a defined macro, OR-accumulation across `PREDEFINE`
    // and `CMDLINE`, live `#define`/`#undef` clearing, and Interner non-perturbation.
    let src = "\
#define KEEP_DEF 1
#define REDEF_VAL 1
#ifdef CMD_OFF
#undef KEEP_DEF
#undef ALREADY_UNDEF
#define REDEF_VAL 2
#define CLEARED_DEF 1
#define CLEARED_UNDEF 1
#define ONLY_SKIPPED_NAME 1
#endif
#ifdef KEEP_DEF
#endif
#ifndef ALREADY_UNDEF
#endif
#if REDEF_VAL == 1
#endif
#define CLEARED_DEF 2
#ifdef CLEARED_DEF
#endif
#undef CLEARED_UNDEF
#ifndef CLEARED_UNDEF
#endif
#ifndef _GNU_SOURCE
#define BOTH_SKIP 1
#endif
#ifdef CMD_OFF
#define BOTH_SKIP 2
#endif
#ifndef BOTH_SKIP
#endif
";
    let run = |record: bool| {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("h1b.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let cmds = [CmdMacro::Undef("CMD_OFF".into())];
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.predefines = build_predefines(base, &PredefConfig::new(true), &cmds);
        opts.pp_record = record;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        assert_eq!(engine.error_count(), 0);
        let syms = interner.len();
        let only_skipped_interned = interner.get("ONLY_SKIPPED_NAME").is_some();
        let provs: Vec<(CondKind, CondOutcome, Provenance)> =
            pp.record().map_or_else(Vec::new, |r| {
                r.conds()
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| {
                        r.inclusion_of(&sm, c.hash) == IncContext::Main
                            && c.kind() != CondKind::Endif
                    })
                    .map(|(i, c)| (c.kind(), c.outcome(), r.cond_provenance(CondIx::from_index(i))))
                    .collect()
            });
        (syms, only_skipped_interned, provs)
    };

    let (syms_off, sk_off, _) = run(false);
    let (syms_on, sk_on, provs) = run(true);
    assert_eq!(syms_on, syms_off, "skipped macro recording must not perturb Interner");
    assert!(!sk_off && !sk_on, "skipped-only name must never be interned");

    // Expected non-Endif conditionals in order:
    // 0: #ifdef CMD_OFF -> NotTaken, CMDLINE
    // 1: #ifdef KEEP_DEF -> Taken, CMDLINE (from skipped #undef KEEP_DEF)
    // 2: #ifndef ALREADY_UNDEF -> Taken, EMPTY (skipped #undef of already-undefined is no-op)
    // 3: #if REDEF_VAL == 1 -> Taken, CMDLINE (from skipped #define REDEF_VAL 2)
    // 4: #ifdef CLEARED_DEF -> Taken, EMPTY (cleared by live #define CLEARED_DEF 2)
    // 5: #ifndef CLEARED_UNDEF -> Taken, EMPTY (cleared by live #undef CLEARED_UNDEF)
    // 6: #ifndef _GNU_SOURCE -> NotTaken, PREDEFINE
    // 7: #ifdef CMD_OFF -> NotTaken, CMDLINE
    // 8: #ifndef BOTH_SKIP -> Taken, ALL (OR-accumulated PREDEFINE | CMDLINE)
    assert_eq!(
        provs,
        vec![
            (CondKind::Ifdef, CondOutcome::NotTaken, Provenance::CMDLINE),
            (CondKind::Ifdef, CondOutcome::Taken, Provenance::CMDLINE),
            (CondKind::Ifndef, CondOutcome::Taken, Provenance::EMPTY),
            (CondKind::If, CondOutcome::Taken, Provenance::CMDLINE),
            (CondKind::Ifdef, CondOutcome::Taken, Provenance::EMPTY),
            (CondKind::Ifndef, CondOutcome::Taken, Provenance::EMPTY),
            (CondKind::Ifndef, CondOutcome::NotTaken, Provenance::PREDEFINE),
            (CondKind::Ifdef, CondOutcome::NotTaken, Provenance::CMDLINE),
            (CondKind::Ifndef, CondOutcome::Taken, Provenance::ALL),
        ]
    );
}

/// MED-2 (WP-3963): `push_macro` / `pop_macro` preserves `-U` and skipped-directive
/// provenance across define/undef/nested push-pop, and combines enclosing
/// conditional provenance on `pop_macro`.
#[test]
fn wp3963_med2_push_pop_preserves_undef_and_skipped_provenance() {
    use kiln_pp::{CmdMacro, PredefConfig, Provenance, build_predefines};

    let base = "#define _GNU_SOURCE 1\n";
    let src = "\
#pragma push_macro(\"_GNU_SOURCE\")
#define _GNU_SOURCE 2
#pragma push_macro(\"_GNU_SOURCE\")
#undef _GNU_SOURCE
#pragma pop_macro(\"_GNU_SOURCE\")
#ifdef _GNU_SOURCE
#endif
#pragma pop_macro(\"_GNU_SOURCE\")
#ifdef _GNU_SOURCE
#endif
#ifdef _GNU_SOURCE
#define DEP_S 1
#endif
#pragma push_macro(\"DEP_S\")
#define DEP_S 2
#pragma pop_macro(\"DEP_S\")
#ifndef DEP_S
#endif
#define LOCAL 1
#pragma push_macro(\"LOCAL\")
#undef LOCAL
#pragma pop_macro(\"LOCAL\")
#ifdef LOCAL
#endif
#pragma push_macro(\"LOCAL\")
#undef LOCAL
#ifdef CMD_ON
#pragma pop_macro(\"LOCAL\")
#endif
#ifdef LOCAL
#endif
";
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("m2.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let cmds = [CmdMacro::Undef("_GNU_SOURCE".into()), CmdMacro::Define("CMD_ON=1".into())];
    let mut opts = PpOptions::new(Std::Cxx20);
    opts.predefines = build_predefines(base, &PredefConfig::new(true), &cmds);
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.enter_main_file(main);
    while pp.next().kind != TokKind::Eof {}
    assert_eq!(engine.error_count(), 0);
    let rec = pp.record().unwrap();
    let provs: Vec<(CondKind, CondOutcome, Provenance)> = rec
        .conds()
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            rec.inclusion_of(&sm, c.hash) == IncContext::Main && c.kind() != CondKind::Endif
        })
        .map(|(i, c)| (c.kind(), c.outcome(), rec.cond_provenance(CondIx::from_index(i))))
        .collect();
    assert_eq!(
        provs,
        vec![
            // After inner pop: restored `#define _GNU_SOURCE 2` (file, EMPTY)
            (CondKind::Ifdef, CondOutcome::Taken, Provenance::EMPTY),
            // After outer pop: restored `-U_GNU_SOURCE` (CMDLINE)
            (CondKind::Ifdef, CondOutcome::NotTaken, Provenance::CMDLINE),
            // Guard for skipped `#define DEP_S 1`
            (CondKind::Ifdef, CondOutcome::NotTaken, Provenance::CMDLINE),
            // After push/define/pop of DEP_S: restored skipped_macro_prov (CMDLINE)
            (CondKind::Ifndef, CondOutcome::Taken, Provenance::CMDLINE),
            // Unconditional push/undef/pop of LOCAL: restored LOCAL (EMPTY)
            (CondKind::Ifdef, CondOutcome::Taken, Provenance::EMPTY),
            // `#ifdef CMD_ON` around conditional pop_macro("LOCAL")
            (CondKind::Ifdef, CondOutcome::Taken, Provenance::CMDLINE),
            // `#ifdef LOCAL` after conditional pop_macro inside `#ifdef CMD_ON`: CMDLINE
            (CondKind::Ifdef, CondOutcome::Taken, Provenance::CMDLINE),
        ]
    );
}

/// MED-A / LOW-2 (WP-3970): `Lexer::peek_macro_name_readonly` matches
/// `kiln_lex`'s exact identifier-extent rules (UTF-8, XID, math profile,
/// continuation recovery on non-XID UTF-8/UCN like `foo—bar`/`x€`/`ab—`,
/// UCNs `\uXXXX`/`\UXXXXXXXX`/`\u{...}`/`\N{...}` including loose-matched
/// `\N{...}`, `$` with/without `dollar_in_identifiers`, C89/C99/C11 tables,
/// literal prefixes, `defined`, splices, comments, digraphs, raw strings,
/// unterminated quotes, CRLF, `#elifdef`) with zero diagnostics and zero
/// `Interner` perturbation, and matches live `Preprocessor` on the exact same
/// lines.
#[test]
#[allow(clippy::too_many_lines)]
fn wp3970_med3_skipped_macro_utf8_xid_ucn_and_edge_cases() {
    use kiln_lex::CStd;
    use kiln_pp::SkippedMacroKind;
    type ModeCase = (&'static str, fn() -> PpOptions, Option<&'static str>);

    let src = concat!(
        "#if 0\n",
        "#define ab\u{00e9} 2\n",
        "#define \u{00c1}x 1\n",
        "#define ab\\u00e9 2\n",
        "#define \\u00c1x 1\n",
        "#define ab\\U000000e9 2\n",
        "#define ab\\u{e9}(a) (a)\n",
        "#define ab\\N{LATIN SMALL LETTER E WITH ACUTE} 2\n",
        "#define ab\\N{latin small letter e with acute} 2\n",
        "#define ab\\u00\\\ne9 2\n",
        "#define ab\\u12 1\n",
        "#define \\u12 1\n",
        "#define ab\\N{NO_SUCH} 1\n",
        "#define ab\\u2014 1\n",
        "#define ab\\x 1\n",
        "#define \\u0301 1\n",
        "#define a\\u0301 1\n",
        "#define foo\u{2014}bar 1\n",
        "#define x\u{20ac} 1\n",
        "#define ab\u{2014} 1\n",
        "#define \u{2014}bad 1\n",
        "#define \u{2202}x 1\n",
        "#define x\u{00b2} 1\n",
        "#define $foo 1\n",
        "#define foo$bar 1\n",
        "#define ab\\u00a0cd 1\n",
        "#define ab\u{00a0}cd 1\n",
        "#define L\"foo\"\n",
        "#define defined 1\n",
        "#define ab\\\r\ncd(x) x\r\n",
        "#define /* c */ COMM_FN(x) x\n",
        "%:define DIG_MAC 1\n",
        "const char* raw = R\"(\n#define INSIDE_RAW_STRING 1\n)\";\n",
        "#define UNTERM_STR \"unterminated\n",
        "#elifdef SOME_MACRO\n",
        "#undef ab\\u00e9\n",
        "#endif\n",
    );

    let run = |record: bool| {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("m3.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut opts.predefines);
        opts.pp_record = record;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        assert_eq!(engine.error_count(), 0);
        let rows: Vec<(SkippedMacroKind, Option<String>, bool)> =
            pp.record().map_or_else(Vec::new, |r| {
                r.skipped_macros()
                    .iter()
                    .map(|m| (m.kind, m.name().map(str::to_owned), m.is_function_like()))
                    .collect()
            });
        (interner.len(), rows)
    };

    let (syms_off, _) = run(false);
    let (syms_on, rows) = run(true);
    assert_eq!(syms_on, syms_off, "skipped UTF-8/UCN scan must not perturb Interner");

    let expected: Vec<(SkippedMacroKind, Option<&str>, bool)> = vec![
        (SkippedMacroKind::Define, Some("ab\u{00e9}"), false),
        (SkippedMacroKind::Define, Some("\u{00c1}x"), false),
        (SkippedMacroKind::Define, Some("ab\u{00e9}"), false),
        (SkippedMacroKind::Define, Some("\u{00c1}x"), false),
        (SkippedMacroKind::Define, Some("ab\u{00e9}"), false),
        (SkippedMacroKind::Define, Some("ab\u{00e9}"), true),
        (SkippedMacroKind::Define, Some("ab\u{00e9}"), false),
        (SkippedMacroKind::Define, Some("ab\u{00e9}"), false), // loose \N{...} recovers like kiln_lex
        (SkippedMacroKind::Define, Some("ab\u{00e9}"), false),
        (SkippedMacroKind::Define, Some("ab"), false), // \u12 malformed stops ident like kiln_lex & clang
        (SkippedMacroKind::Define, None, false),       // leading \u12 -> None
        (SkippedMacroKind::Define, Some("ab\\N{NO_SUCH}"), false), // invalid UCN kept like kiln_lex
        (SkippedMacroKind::Define, Some("ab\u{2014}"), false), // non-XID UCN kept like kiln_lex & clang
        (SkippedMacroKind::Define, Some("ab"), false), // \x non-UCN stops ident like kiln_lex & clang
        (SkippedMacroKind::Define, None, false),       // \u0301 not XID_Start -> None
        (SkippedMacroKind::Define, Some("a\u{0301}"), false),
        (SkippedMacroKind::Define, Some("foo\u{2014}bar"), false), // non-XID UTF-8 kept like kiln_lex & clang
        (SkippedMacroKind::Define, Some("x\u{20ac}"), false),      // € kept like kiln_lex & clang
        (SkippedMacroKind::Define, Some("ab\u{2014}"), false), // trailing — kept like kiln_lex & clang
        (SkippedMacroKind::Define, None, false),               // leading — not allowed_initially
        (SkippedMacroKind::Define, Some("\u{2202}x"), false),  // math profile start
        (SkippedMacroKind::Define, Some("x\u{00b2}"), false),  // math profile continue
        (SkippedMacroKind::Define, Some("$foo"), false),
        (SkippedMacroKind::Define, Some("foo$bar"), false),
        (SkippedMacroKind::Define, Some("ab"), false), // \u00a0 Unicode whitespace ends ident
        (SkippedMacroKind::Define, Some("ab"), false), // raw U+00A0 whitespace ends ident
        (SkippedMacroKind::Define, None, false),       // L"foo" is a string literal, not an ident
        (SkippedMacroKind::Define, None, false),       // `defined` is rejected as a macro name
        (SkippedMacroKind::Define, Some("abcd"), true), // CRLF line splice
        (SkippedMacroKind::Define, Some("COMM_FN"), true),
        (SkippedMacroKind::Define, Some("DIG_MAC"), false), // digraph %:define
        // INSIDE_RAW_STRING inside R"(...)" is NOT a directive!
        (SkippedMacroKind::Define, Some("UNTERM_STR"), false),
        (SkippedMacroKind::Undef, Some("ab\u{00e9}"), false),
    ];
    let got: Vec<(SkippedMacroKind, Option<&str>, bool)> =
        rows.iter().map(|(k, n, f)| (*k, n.as_deref(), *f)).collect();
    assert_eq!(got, expected);

    // Direct live-vs-skipped parity check: every single `#define` line made
    // live in `kiln_pp` must yield the EXACT same `(Option<name>, fn_like)` as
    // the skipped scanner!
    let live_cases: &[&str] = &[
        "#define ab\u{00e9} 2\n",
        "#define \u{00c1}x 1\n",
        "#define ab\\u00e9 2\n",
        "#define \\u00c1x 1\n",
        "#define ab\\U000000e9 2\n",
        "#define ab\\u{e9}(a) (a)\n",
        "#define ab\\N{LATIN SMALL LETTER E WITH ACUTE} 2\n",
        "#define ab\\N{latin small letter e with acute} 2\n",
        "#define ab\\u00\\\ne9 2\n",
        "#define ab\\u12 1\n",
        "#define \\u12 1\n",
        "#define ab\\N{NO_SUCH} 1\n",
        "#define ab\\u2014 1\n",
        "#define ab\\x 1\n",
        "#define \\u0301 1\n",
        "#define a\\u0301 1\n",
        "#define foo\u{2014}bar 1\n",
        "#define x\u{20ac} 1\n",
        "#define ab\u{2014} 1\n",
        "#define \u{2014}bad 1\n",
        "#define \u{2202}x 1\n",
        "#define x\u{00b2} 1\n",
        "#define $foo 1\n",
        "#define foo$bar 1\n",
        "#define ab\\u00a0cd 1\n",
        "#define ab\u{00a0}cd 1\n",
        "#define L\"foo\"\n",
        "#define defined 1\n",
        "#define ab\\\r\ncd(x) x\r\n",
        "#define /* c */ COMM_FN(x) x\n",
        "%:define DIG_MAC 1\n",
        "#define UNTERM_STR \"unterminated\n",
    ];
    for &line in live_cases {
        let eval_one = |skipped: bool, opts: PpOptions| -> (Option<String>, bool) {
            let interner = Interner::new();
            let sm = SourceManager::new();
            let text = if skipped { format!("#if 0\n{line}#endif\n") } else { line.to_owned() };
            let main = sm.add_virtual("parity.cpp", text).unwrap();
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
            let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
            pp.enter_main_file(main);
            while pp.next().kind != TokKind::Eof {}
            let rec = pp.record().unwrap();
            if skipped {
                let row = rec.skipped_macros().first().expect("expected skipped row");
                (row.name().map(str::to_owned), row.is_function_like())
            } else {
                rec.defs().iter().find(|d| d.source == DefSource::File).map_or((None, false), |d| {
                    (Some(interner.as_str(d.def.name()).to_owned()), d.def.is_function_like())
                })
            }
        };
        let mut opts_live = PpOptions::new(Std::Cxx26);
        opts_live.pp_record = true;
        let mut opts_skip = PpOptions::new(Std::Cxx26);
        opts_skip.pp_record = true;
        assert_eq!(
            eval_one(true, opts_skip),
            eval_one(false, opts_live),
            "skipped vs live mismatch for {line:?}"
        );
    }

    // LOW-2: `-fno-dollars-in-identifiers` and C89/C99/C11 modes match live `kiln_lex`.
    let mode_cases: &[ModeCase] = &[
        (
            "#define $foo 1\n",
            || {
                let mut o = PpOptions::new(Std::Cxx26);
                o.dollar_in_identifiers = false;
                o.pp_record = true;
                o
            },
            None,
        ),
        (
            "#define foo$bar 1\n",
            || {
                let mut o = PpOptions::new(Std::Cxx26);
                o.dollar_in_identifiers = false;
                o.pp_record = true;
                o
            },
            Some("foo"),
        ),
        (
            "#define ab\\u00e9 1\n",
            || {
                let mut o = PpOptions::new(Std::Cxx26);
                o.c = Some(CStd::C89);
                o.gnu = false;
                o.pp_record = true;
                o
            },
            Some("ab"),
        ),
        (
            "#define \u{2202}x 1\n",
            || {
                let mut o = PpOptions::new(Std::Cxx26);
                o.c = Some(CStd::C99);
                o.gnu = false;
                o.pp_record = true;
                o
            },
            None, // C99 Annex D does not allow U+2202 initially (unlike XID + math profile)
        ),
        (
            "#define \u{00e9}x 1\n",
            || {
                let mut o = PpOptions::new(Std::Cxx26);
                o.c = Some(CStd::C11);
                o.gnu = false;
                o.pp_record = true;
                o
            },
            Some("\u{00e9}x"),
        ),
    ];
    for &(line, make_opts, want) in mode_cases {
        let eval = |skipped: bool| -> Option<String> {
            let interner = Interner::new();
            let sm = SourceManager::new();
            let text = if skipped { format!("#if 0\n{line}#endif\n") } else { line.to_owned() };
            let main = sm.add_virtual("mode.c", text).unwrap();
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
            let mut pp = Preprocessor::new(&sm, &engine, &interner, make_opts());
            pp.enter_main_file(main);
            while pp.next().kind != TokKind::Eof {}
            let rec = pp.record().unwrap();
            if skipped {
                rec.skipped_macros().first().and_then(|r| r.name().map(str::to_owned))
            } else {
                rec.defs()
                    .iter()
                    .find(|d| d.source == DefSource::File)
                    .map(|d| interner.as_str(d.def.name()).to_owned())
            }
        };
        let sk = eval(true);
        let lv = eval(false);
        assert_eq!(sk.as_deref(), want, "skipped mismatch for {line:?}");
        assert_eq!(sk, lv, "skipped vs live mismatch for {line:?}");
    }
}

/// MED-4: `SkippedGuard` and `SkippedOnce` inclusions (`#pragma once` and
/// `#ifndef` include guards) carry provenance from `-include` / provenanced
/// conditionals, while normal un-provenanced includes stay `EMPTY`.
/// LOW-1: `PpRecord::dump` prints `prov ...` on `inc`, `skipped-inc`,
/// `skipped-def`, and `skipped-undef` lines.
/// LOW-2: conditionals inside `-include` / `-imacros` files and their transitive
/// `#include`s carry `Provenance::CMDLINE` (OR'd with condition provenance).
#[test]
#[allow(clippy::too_many_lines)]
fn wp3963_med4_low1_low2_skipped_inc_once_guard_and_forced_conds() {
    use kiln_pp::{MemoryFs, PredefConfig, Provenance, SkippedMacroIx, build_predefines};

    let base = "#define _GNU_SOURCE 1\n";

    // Case 1: `-include a.h` -> `a.h` includes `once.h` (`#pragma once`) and
    // `guard.h` (`#ifndef G_H / #define G_H`), plus conditionals inside
    // `-include` / `-imacros` and transitive `#include` (LOW-2).
    {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm
            .add_virtual(
                "main.cpp",
                "\
#include \"once.h\"
#include \"guard.h\"
#include \"norm_once.h\"
#include \"norm_once.h\"
#include \"norm_guard.h\"
#include \"norm_guard.h\"
"
                .to_owned(),
            )
            .unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut cfg = PredefConfig::new(true);
        cfg.implicit_includes.push("a.h".into());
        cfg.implicit_macro_includes.push("imac.h".into());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.predefines = build_predefines(base, &cfg, &[]);
        opts.pp_record = true;
        let mut fs = MemoryFs::new()
            .with_file(
                "a.h",
                "\
#include \"once.h\"
#include \"guard.h\"
#include \"sub.h\"
#if 1
#define IN_FORCED_IF 1
#elif 0
#define IN_FORCED_ELIF 1
#else
#define IN_FORCED_ELSE 1
#endif
#ifdef _GNU_SOURCE
#define IN_FORCED_GNU 1
#endif
",
            )
            .with_file(
                "sub.h",
                "\
#ifndef SUB_COND
#define SUB_COND 1
#endif
",
            )
            .with_file(
                "imac.h",
                "\
#ifdef IMAC_UNSET
#define IMAC_DEAD 1
#else
#define IMAC_LIVE 1
#endif
",
            )
            .with_file("once.h", "#pragma once\nint from_once;\n")
            .with_file("guard.h", "#ifndef G_H\n#define G_H 1\nint from_guard;\n#endif\n")
            .with_file("norm_once.h", "#pragma once\nint norm_o;\n")
            .with_file("norm_guard.h", "#ifndef NG_H\n#define NG_H 1\nint norm_g;\n#endif\n");
        let list = SearchList::build(&[SearchDirSpec::new(".", DirGroup::Angled)], true, &mut fs);
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(HeaderSearch::new(fs, list)));
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        assert_eq!(engine.error_count(), 0);

        let rec = pp.record().unwrap();
        let main_incs: Vec<(&str, IncKind, IncOutcome, Provenance)> = rec
            .incs()
            .iter()
            .filter(|x| x.source.is_file() && rec.inclusion_of(&sm, x.hash) == IncContext::Main)
            .map(|x| (&*x.written, x.kind, x.outcome, x.provenance))
            .collect();
        assert_eq!(main_incs.len(), 6);
        // Forced-include induced skips get `Provenance::CMDLINE`:
        assert_eq!(main_incs[0].0, "\"once.h\"");
        assert_eq!(main_incs[0].2, IncOutcome::SkippedOnce);
        assert_eq!(main_incs[0].3, Provenance::CMDLINE);

        assert_eq!(main_incs[1].0, "\"guard.h\"");
        assert!(matches!(main_incs[1].2, IncOutcome::SkippedGuard { def: Some(_) }));
        assert_eq!(main_incs[1].3, Provenance::CMDLINE);

        // Normal (non-forced) skips stay `Provenance::EMPTY`:
        assert_eq!(main_incs[3].0, "\"norm_once.h\"");
        assert_eq!(main_incs[3].2, IncOutcome::SkippedOnce);
        assert_eq!(main_incs[3].3, Provenance::EMPTY);

        assert_eq!(main_incs[5].0, "\"norm_guard.h\"");
        assert!(matches!(main_incs[5].2, IncOutcome::SkippedGuard { def: Some(_) }));
        assert_eq!(main_incs[5].3, Provenance::EMPTY);

        // LOW-2: every non-Endif conditional inside `a.h`, `sub.h`, `imac.h` carries `CMDLINE`
        // (and `#ifdef _GNU_SOURCE` inside `a.h` carries `ALL` = `CMDLINE | PREDEFINE`),
        // while `#endif` stays `EMPTY`.
        let mut saw_a_if = false;
        let mut saw_a_elif = false;
        let mut saw_a_else = false;
        let mut saw_a_gnu = false;
        let mut saw_sub_ifndef = false;
        let mut saw_imac_ifdef = false;
        let mut saw_imac_else = false;
        for (i, c) in rec.conds().iter().enumerate() {
            let Some((f, _)) = sm.offset_of(c.hash) else { continue };
            let full_name = sm.file_name(f);
            let fname = full_name.rsplit('/').next().unwrap_or(full_name);
            let prov = rec.cond_provenance(CondIx::from_index(i));
            if c.kind() == CondKind::Endif {
                assert_eq!(prov, Provenance::EMPTY, "Endif in {fname} must have EMPTY prov");
                continue;
            }
            if matches!(fname, "a.h" | "sub.h" | "imac.h" | "guard.h") {
                assert!(
                    prov.contains(Provenance::CMDLINE),
                    "{fname} {:?} missing CMDLINE",
                    c.kind()
                );
            }
            match (fname, c.kind()) {
                ("a.h", CondKind::If) => {
                    assert_eq!(prov, Provenance::CMDLINE);
                    saw_a_if = true;
                }
                ("a.h", CondKind::Elif) => {
                    assert_eq!(prov, Provenance::CMDLINE);
                    saw_a_elif = true;
                }
                ("a.h", CondKind::Else) => {
                    assert_eq!(prov, Provenance::CMDLINE);
                    saw_a_else = true;
                }
                ("a.h", CondKind::Ifdef) => {
                    assert_eq!(prov, Provenance::ALL);
                    saw_a_gnu = true;
                }
                ("sub.h", CondKind::Ifndef) => {
                    assert_eq!(prov, Provenance::CMDLINE);
                    saw_sub_ifndef = true;
                }
                ("imac.h", CondKind::Ifdef) => {
                    assert_eq!(prov, Provenance::CMDLINE);
                    saw_imac_ifdef = true;
                }
                ("imac.h", CondKind::Else) => {
                    assert_eq!(prov, Provenance::CMDLINE);
                    saw_imac_else = true;
                }
                _ => {}
            }
        }
        assert!(
            saw_a_if
                && saw_a_elif
                && saw_a_else
                && saw_a_gnu
                && saw_sub_ifndef
                && saw_imac_ifdef
                && saw_imac_else
        );

        // LOW-1: dump prints `prov cmdline` on `inc` and `skipped-def` lines.
        let dump = rec.dump(&sm, &interner, &[]);
        assert!(dump.contains("include \"once.h\""), "{dump}");
        assert!(dump.contains("skipped-once file once.h prov cmdline"), "{dump}");
        assert!(
            dump.contains("skipped-guard file guard.h guard guard.h:20 prov cmdline"),
            "{dump}"
        );
        assert!(dump.contains("IN_FORCED_ELIF prov cmdline dir"), "{dump}");
        assert!(dump.contains("IMAC_DEAD prov cmdline dir"), "{dump}");
        // Verify API matches dump for `skipped_macro_provenance`.
        for (i, sm_row) in rec.skipped_macros().iter().enumerate() {
            if matches!(sm_row.name(), Some("IN_FORCED_ELIF" | "IN_FORCED_ELSE" | "IMAC_DEAD")) {
                assert_eq!(
                    rec.skipped_macro_provenance(SkippedMacroIx::from_index(i)),
                    Provenance::CMDLINE
                );
            }
        }
    }

    // Case 2: `#pragma once` inside a header first entered under `#ifdef _GNU_SOURCE`
    // propagates `Provenance::PREDEFINE` onto a later `SkippedOnce` inclusion.
    {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm
            .add_virtual(
                "main2.cpp",
                "\
#ifdef _GNU_SOURCE
#include \"p_once.h\"
#endif
#include \"p_once.h\"
"
                .to_owned(),
            )
            .unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.predefines = build_predefines(base, &PredefConfig::new(true), &[]);
        opts.pp_record = true;
        let mut fs = MemoryFs::new().with_file("p_once.h", "#pragma once\nint pv;\n");
        let list = SearchList::build(&[SearchDirSpec::new(".", DirGroup::Angled)], true, &mut fs);
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(HeaderSearch::new(fs, list)));
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        assert_eq!(engine.error_count(), 0);
        let rec = pp.record().unwrap();
        let incs: Vec<(&str, IncOutcome, Provenance)> =
            rec.incs().iter().map(|x| (&*x.written, x.outcome, x.provenance)).collect();
        assert_eq!(incs[0].2, Provenance::PREDEFINE);
        assert_eq!(incs[1].1, IncOutcome::SkippedOnce);
        assert_eq!(incs[1].2, Provenance::PREDEFINE);
    }
}

/// HIGH-A (WP-3970): non-ASCII skipped macro names decode in O(1) per char
/// (O(N) total), never quadratically scanning the remainder of the file.
#[test]
fn wp3970_high_a_non_ascii_skipped_macro_linear_scaling() {
    let bench = |lines: usize| -> (std::time::Duration, usize) {
        let mut src = String::with_capacity(lines * 24 + 16);
        src.push_str("#if 0\n");
        for i in 0..lines {
            use std::fmt::Write as _;
            let _ = writeln!(src, "#define \u{00e9}x{i} 1");
        }
        src.push_str("#endif\n");
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("scale.cpp", src).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.pp_record = true;
        let t0 = Instant::now();
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        let dt = t0.elapsed();
        assert_eq!(engine.error_count(), 0);
        let rec = pp.record().unwrap();
        assert_eq!(rec.skipped_macros().len(), lines);
        assert_eq!(rec.skipped_macros()[0].name(), Some("\u{00e9}x0"));
        assert_eq!(
            rec.skipped_macros()[lines - 1].name(),
            Some(format!("\u{00e9}x{}", lines - 1).as_str())
        );
        (dt, rec.skipped_macros().len())
    };

    let (t_small, _) = bench(5_000);
    let (t_large, _) = bench(20_000);
    // 4x input must remain linear (nowhere near 16x quadratic blowup, and fast
    // even under debug builds + busy CI).
    let ratio = t_large.as_secs_f64() / t_small.as_secs_f64().max(0.001);
    assert!(
        ratio < 10.0 && t_large.as_secs_f64() < 5.0,
        "non-ASCII skipped macro scan scaled non-linearly: 5k={t_small:?}, 20k={t_large:?} (ratio={ratio:.2})"
    );
}

/// HIGH-B (WP-3963, WP-3971): Provenance crosses `#include` boundaries via
/// `FileFrame::base_prov` while preserving `DefSource::File` (not
/// `ForcedInclude`) for normal `#include`s:
/// - Repro 1: `#ifdef CMD / #include "g.h" / #endif / #include "g.h"` with
///   include guard `G_H` gives `skipped-guard ... prov cmdline`, matching
///   `#pragma once`'s `skipped-once ... prov cmdline`.
/// - Repro 2: `#ifdef CMD / #include "g.h" / #endif / #ifdef FROM_G` gives
///   `prov cmdline` on `def FROM_G`, `undef`, `cond`, and the outer
///   `#ifdef FROM_G`.
/// - Transitive across nested includes (`#ifdef _GNU_SOURCE` -> `a.h` -> `b.h`)
///   and macro-expanded `#include HDR` (`-DHDR="g.h"`).
#[test]
#[allow(clippy::too_many_lines)]
fn wp3963_high_b_provenance_crosses_include_boundaries() {
    use kiln_pp::{CmdMacro, MemoryFs, PredefConfig, Provenance, build_predefines};

    let base = "#define _GNU_SOURCE 1\n";

    // Repro 1 & 2: `-DCMD` with guarded `g.h` and `#pragma once` `p.h`.
    {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm
            .add_virtual(
                "main.cpp",
                "\
#ifdef CMD
#include \"g.h\"
#include \"p.h\"
#endif
#include \"g.h\"
#include \"p.h\"
#ifdef FROM_G
int x = 1;
#endif
"
                .to_owned(),
            )
            .unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let cmds = [CmdMacro::Define("CMD=1".into())];
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.predefines = build_predefines(base, &PredefConfig::new(true), &cmds);
        opts.pp_record = true;
        let mut fs = MemoryFs::new()
            .with_file(
                "g.h",
                "\
#ifndef G_H
#define G_H 1
#define FROM_G 1
#define TMP_G 1
#undef TMP_G
#endif
",
            )
            .with_file("p.h", "#pragma once\nint from_p;\n");
        let list = SearchList::build(&[SearchDirSpec::new(".", DirGroup::Angled)], true, &mut fs);
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(HeaderSearch::new(fs, list)));
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        assert_eq!(engine.error_count(), 0);

        let rec = pp.record().unwrap();
        // `G_H` and `FROM_G` keep `DefSource::File` (normal `#include`) while
        // inheriting `Provenance::CMDLINE` across the `#include` boundary.
        let g_h = interner.intern("G_H");
        let from_g = interner.intern("FROM_G");
        let tmp_g = interner.intern("TMP_G");
        let g_h_def = rec.defs().iter().find(|d| d.def.name() == g_h).unwrap();
        assert_eq!(g_h_def.source, DefSource::File);
        assert_eq!(g_h_def.provenance, Provenance::CMDLINE);
        let from_g_def = rec.defs().iter().find(|d| d.def.name() == from_g).unwrap();
        assert_eq!(from_g_def.source, DefSource::File);
        assert_eq!(from_g_def.provenance, Provenance::CMDLINE);
        let tmp_undef = rec.undefs().iter().find(|u| u.name == tmp_g).unwrap();
        assert_eq!(tmp_undef.source, DefSource::File);
        assert_eq!(tmp_undef.provenance, Provenance::CMDLINE);

        // Both second `#include "g.h"` (`SkippedGuard`) and `#include "p.h"`
        // (`SkippedOnce`) agree: both carry `Provenance::CMDLINE`!
        let dump = rec.dump(&sm, &interner, &[]);
        assert!(
            dump.contains("skipped-guard file g.h guard g.h:20 prov cmdline"),
            "Repro 1 failed:\n{dump}"
        );
        assert!(
            dump.contains("skipped-once file p.h prov cmdline"),
            "Repro 1 pragma once failed:\n{dump}"
        );

        // Inside `g.h`, `#ifndef G_H` has `CMDLINE`; after `#endif`, `#ifdef FROM_G`
        // in `main.cpp` also has `CMDLINE`!
        let main_conds: Vec<(CondKind, CondOutcome, Provenance)> = rec
            .conds()
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                rec.inclusion_of(&sm, c.hash) == IncContext::Main && c.kind() != CondKind::Endif
            })
            .map(|(i, c)| (c.kind(), c.outcome(), rec.cond_provenance(CondIx::from_index(i))))
            .collect();
        assert_eq!(
            main_conds,
            vec![
                (CondKind::Ifdef, CondOutcome::Taken, Provenance::CMDLINE),
                (CondKind::Ifdef, CondOutcome::Taken, Provenance::CMDLINE),
            ]
        );
        let g_cond = rec
            .conds()
            .iter()
            .enumerate()
            .find(|(_, c)| {
                sm.offset_of(c.hash).is_some_and(|(f, _)| sm.file_name(f).ends_with("g.h"))
                    && c.kind() == CondKind::Ifndef
            })
            .unwrap();
        assert_eq!(rec.cond_provenance(CondIx::from_index(g_cond.0)), Provenance::CMDLINE);
    }

    // Nested `#ifdef _GNU_SOURCE` -> `a.h` -> `b.h` (`PREDEFINE` transitive)
    // AND macro-expanded `#include HDR` (`-DHDR="h.h"` -> `CMDLINE` transitive).
    {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm
            .add_virtual(
                "nested.cpp",
                "\
#ifdef _GNU_SOURCE
#include \"a.h\"
#endif
#include \"b.h\"
#ifdef FROM_B
int y = 1;
#endif
#include HDR
#include \"h.h\"
#ifdef FROM_H
int z = 1;
#endif
"
                .to_owned(),
            )
            .unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let cmds = [CmdMacro::Define("HDR=\"h.h\"".into())];
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.predefines = build_predefines(base, &PredefConfig::new(true), &cmds);
        opts.pp_record = true;
        let mut fs = MemoryFs::new()
            .with_file("a.h", "#include \"b.h\"\n")
            .with_file("b.h", "#ifndef B_H\n#define B_H 1\n#define FROM_B 1\n#endif\n")
            .with_file("h.h", "#ifndef H_H\n#define H_H 1\n#define FROM_H 1\n#endif\n");
        let list = SearchList::build(&[SearchDirSpec::new(".", DirGroup::Angled)], true, &mut fs);
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(HeaderSearch::new(fs, list)));
        pp.enter_main_file(main);
        while pp.next().kind != TokKind::Eof {}
        assert_eq!(engine.error_count(), 0);

        let rec = pp.record().unwrap();
        let dump = rec.dump(&sm, &interner, &[]);
        assert!(
            dump.contains("skipped-guard file b.h guard b.h:20 prov predefine"),
            "nested PREDEFINE guard failed:\n{dump}"
        );
        assert!(
            dump.contains("skipped-guard file h.h guard h.h:20 prov cmdline"),
            "macro-expanded #include HDR guard failed:\n{dump}"
        );
        let main_conds: Vec<(CondKind, Provenance)> = rec
            .conds()
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                rec.inclusion_of(&sm, c.hash) == IncContext::Main && c.kind() != CondKind::Endif
            })
            .map(|(i, c)| (c.kind(), rec.cond_provenance(CondIx::from_index(i))))
            .collect();
        assert_eq!(
            main_conds,
            vec![
                (CondKind::Ifdef, Provenance::PREDEFINE), // #ifdef _GNU_SOURCE
                (CondKind::Ifdef, Provenance::PREDEFINE), // #ifdef FROM_B
                (CondKind::Ifdef, Provenance::CMDLINE),   // #ifdef FROM_H
            ]
        );
    }
}

/// LOW-3 (WP-3963): Live `#undef` and skipped `#undef` of an already-undefined
/// macro inside a provenanced conditional behave consistently (both are no-ops
/// on `undef_prov`), while `-U` on the command line and live/skipped `#undef`
/// of a defined macro still propagate provenance.
#[test]
fn wp3963_low3_live_and_skipped_undef_of_undefined_consistent() {
    use kiln_pp::{CmdMacro, PredefConfig, Provenance, build_predefines};

    let base = "#define _GNU_SOURCE 1\n";
    let src = "\
#define KEEP_LIVE 1
#define KEEP_SKIP 1
#ifdef CMD_ON
#undef ALREADY_UNDEF_LIVE
#undef KEEP_LIVE
#endif
#ifdef CMD_OFF
#undef ALREADY_UNDEF_SKIP
#undef KEEP_SKIP
#endif
#ifndef ALREADY_UNDEF_LIVE
#endif
#ifndef ALREADY_UNDEF_SKIP
#endif
#ifndef KEEP_LIVE
#endif
#ifdef KEEP_SKIP
#endif
#ifdef NEVER_DEF_CMDLINE
#endif
#ifndef _GNU_SOURCE
#define PRIOR_SKIP 1
#endif
#ifdef CMD_ON
#undef PRIOR_SKIP
#endif
#ifndef PRIOR_SKIP
#endif
";
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("low3.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let cmds = [
        CmdMacro::Define("CMD_ON=1".into()),
        CmdMacro::Undef("CMD_OFF".into()),
        CmdMacro::Undef("NEVER_DEF_CMDLINE".into()),
    ];
    let mut opts = PpOptions::new(Std::Cxx20);
    opts.predefines = build_predefines(base, &PredefConfig::new(true), &cmds);
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.enter_main_file(main);
    while pp.next().kind != TokKind::Eof {}
    assert_eq!(engine.error_count(), 0);

    let rec = pp.record().unwrap();
    // The live `#undef ALREADY_UNDEF_LIVE` row itself still carries `CMDLINE`
    // because the directive sits inside `#ifdef CMD_ON`.
    let already_live = interner.intern("ALREADY_UNDEF_LIVE");
    let u_row = rec.undefs().iter().find(|u| u.name == already_live).unwrap();
    assert_eq!(u_row.provenance, Provenance::CMDLINE);

    let main_conds: Vec<(CondKind, CondOutcome, Provenance)> = rec
        .conds()
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            rec.inclusion_of(&sm, c.hash) == IncContext::Main && c.kind() != CondKind::Endif
        })
        .map(|(i, c)| (c.kind(), c.outcome(), rec.cond_provenance(CondIx::from_index(i))))
        .collect();
    assert_eq!(
        main_conds,
        vec![
            (CondKind::Ifdef, CondOutcome::Taken, Provenance::CMDLINE), // #ifdef CMD_ON
            (CondKind::Ifdef, CondOutcome::NotTaken, Provenance::CMDLINE), // #ifdef CMD_OFF
            (CondKind::Ifndef, CondOutcome::Taken, Provenance::EMPTY), // ALREADY_UNDEF_LIVE (consistent!)
            (CondKind::Ifndef, CondOutcome::Taken, Provenance::EMPTY), // ALREADY_UNDEF_SKIP (consistent!)
            (CondKind::Ifndef, CondOutcome::Taken, Provenance::CMDLINE), // KEEP_LIVE
            (CondKind::Ifdef, CondOutcome::Taken, Provenance::CMDLINE), // KEEP_SKIP
            (CondKind::Ifdef, CondOutcome::NotTaken, Provenance::CMDLINE), // -UNEVER_DEF_CMDLINE
            (CondKind::Ifndef, CondOutcome::NotTaken, Provenance::PREDEFINE), // #ifndef _GNU_SOURCE
            (CondKind::Ifdef, CondOutcome::Taken, Provenance::CMDLINE), // #ifdef CMD_ON
            (CondKind::Ifndef, CondOutcome::Taken, Provenance::ALL), // PRIOR_SKIP: PREDEFINE | CMDLINE
        ]
    );
}

/// WP-4075 (repro `vh`): macro-produced `_Pragma("once")` keeps its macro
/// location in `PpRecord::onces()` (matching `StackEvent::at`) in both `Full`
/// and `Structure` scopes, so `sm.is_macro_loc`, `sm.spelling_loc`,
/// `sm.expansion_loc`, `origin`, `inclusion_of`, and `dump` all distinguish it
/// from a literal `#pragma once`.
#[test]
fn wp4075_once_macro_body_vh() {
    let owned_h = "#define ONCE_HERE _Pragma(\"once\")\n";
    let dep_h = "ONCE_HERE\nint dep_f();\n";
    let main = "#include \"owned.h\"\n#include \"dep.h\"\n#include \"dep.h\"\n";
    let resolver =
        || MemoryResolver::new().with_header("owned.h", owned_h).with_header("dep.h", dep_h);

    for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
        with_record_scope(main, resolver(), scope, |sm, interner, rec, toks| {
            if scope.is_full() {
                check_complete(sm, rec, &locs(toks));
            }
            assert!(rec.is_complete());
            assert_eq!(rec.onces().len(), 1);
            let at = rec.onces()[0];
            assert!(sm.is_macro_loc(at), "macro-produced _Pragma(\"once\") must keep macro Loc");

            let sp = sm.spelling_loc(at);
            let exp = sm.expansion_loc(at);
            let (sp_file, sp_off) = sm.offset_of(sp).expect("spelling file loc");
            let (exp_file, exp_off) = sm.offset_of(exp).expect("expansion file loc");
            assert_eq!(sm.file_name(sp_file), "owned.h");
            assert_eq!(sp_off, 18);
            assert!(sm.text(sp_file)[sp_off as usize..].starts_with("_Pragma(\"once\")"));
            assert_eq!(sm.file_name(exp_file), "dep.h");
            assert_eq!(exp_off, 0);
            assert!(sm.text(exp_file)[exp_off as usize..].starts_with("ONCE_HERE"));

            // `inclusion_of(at)` resolves through expansion_loc -> dep.h; spelling is in owned.h.
            let IncContext::Inclusion(dep_inc) = rec.inclusion_of(sm, at) else {
                panic!("expected dep.h inclusion context");
            };
            assert_eq!(rec.inc(dep_inc).file, Some(exp_file));
            let IncContext::Inclusion(owned_inc) = rec.inclusion_of(sm, sp) else {
                panic!("expected owned.h inclusion context for spelling");
            };
            assert_eq!(rec.inc(owned_inc).file, Some(sp_file));

            // Second `#include "dep.h"` was skipped by once.
            let dep_incs: Vec<_> = rec.incs().iter().filter(|i| i.file == Some(exp_file)).collect();
            assert_eq!(dep_incs.len(), 2);
            assert!(matches!(dep_incs[0].outcome, IncOutcome::Entered { .. }));
            assert_eq!(dep_incs[1].outcome, IncOutcome::SkippedOnce);

            let dump = rec.dump(sm, interner, toks);
            let once_lines: Vec<_> = dump.lines().filter(|l| l.starts_with("once ")).collect();
            if scope.is_full() {
                match rec.origin(sm, at) {
                    Origin::Body { exp: e, tok } => {
                        assert_eq!(tok, 0);
                        assert_eq!(
                            interner.as_str(rec.def(rec.exp(e).def).def.name()),
                            "ONCE_HERE"
                        );
                    }
                    other => panic!("expected Origin::Body, got {other:?}"),
                }
                assert_eq!(once_lines, ["once dep.h:0 spelling owned.h:18 at dep.h:0:b0 in i2"]);
            } else {
                assert_eq!(once_lines, ["once dep.h:0 spelling owned.h:18 in i2"]);
            }
        });
    }
}

/// Asserts a macro-produced `_Pragma("once")` entry's spelling and expansion
/// locations (by file suffix and byte offset).
fn assert_macro_once_loc(sm: &SourceManager, at: Loc, want_sp: (&str, u32), want_exp: (&str, u32)) {
    assert!(sm.is_macro_loc(at), "expected macro Loc");
    let (sp_file, sp_off) = sm.offset_of(sm.spelling_loc(at)).unwrap();
    let (exp_file, exp_off) = sm.offset_of(sm.expansion_loc(at)).unwrap();
    assert!(
        sm.file_name(sp_file).ends_with(want_sp.0) && sp_off == want_sp.1,
        "spelling got ({}, {sp_off}), want {want_sp:?}",
        sm.file_name(sp_file)
    );
    assert!(
        sm.file_name(exp_file).ends_with(want_exp.0) && exp_off == want_exp.1,
        "expansion got ({}, {exp_off}), want {want_exp:?}",
        sm.file_name(exp_file)
    );
}

/// WP-4075 (repro `vj`): `_Pragma("once")` passed as a macro argument under
/// `#if` (direct argument, nested forwarding macro, and macro-in-argument) keeps
/// its macro location and spelling location in `PpRecord::onces()` and dump,
/// while skipped `#if 0` and dropped arguments record nothing.
#[test]
fn wp4075_once_macro_arg_under_if_vj() {
    let owned_h = "#define PASS(x) x\n#define CALL(x) PASS(x)\n#define DROP(x)\n\
                   #define ONCE_HERE _Pragma(\"once\")\n";
    let dep_direct_h =
        "#define LOCAL_PASS(x) x\n#if 1\nLOCAL_PASS(_Pragma(\"once\"))\n#endif\nint d1();\n";
    let dep_nested_h = "#if 1\nCALL(_Pragma(\"once\"))\n#endif\nint d2();\n";
    let dep_both_h = "#if 1\nCALL(ONCE_HERE)\n#endif\nint d3();\n";
    let dep_none_h = "#if 0\nPASS(_Pragma(\"once\"))\n#endif\nDROP(_Pragma(\"once\"))\nint d4();\n";
    let main = "#include \"owned.h\"\n#include \"dep_direct.h\"\n#include \"dep_direct.h\"\n\
                #include \"dep_nested.h\"\n#include \"dep_nested.h\"\n\
                #include \"dep_both.h\"\n#include \"dep_both.h\"\n\
                #include \"dep_none.h\"\n#include \"dep_none.h\"\n";
    let resolver = || {
        MemoryResolver::new()
            .with_header("owned.h", owned_h)
            .with_header("dep_direct.h", dep_direct_h)
            .with_header("dep_nested.h", dep_nested_h)
            .with_header("dep_both.h", dep_both_h)
            .with_header("dep_none.h", dep_none_h)
    };
    let dc = dep_direct_h.find("LOCAL_PASS(_Pragma").unwrap() as u32;
    let dp = dep_direct_h.find("_Pragma(\"once\")").unwrap() as u32;
    let nc = dep_nested_h.find("CALL(_Pragma").unwrap() as u32;
    let np = dep_nested_h.find("_Pragma(\"once\")").unwrap() as u32;
    let bc = dep_both_h.find("CALL(ONCE_HERE)").unwrap() as u32;
    let ba = dep_both_h.find("ONCE_HERE").unwrap() as u32;
    let op = owned_h.find("_Pragma(\"once\")").unwrap() as u32;

    for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
        with_record_scope(main, resolver(), scope, |sm, interner, rec, toks| {
            if scope.is_full() {
                check_complete(sm, rec, &locs(toks));
            }
            assert!(rec.is_complete());
            assert_eq!(rec.onces().len(), 3);
            let none_entered = rec
                .incs()
                .iter()
                .filter(|i| {
                    i.file.is_some_and(|f| sm.file_name(f) == "dep_none.h")
                        && matches!(i.outcome, IncOutcome::Entered { .. })
                })
                .count();
            assert_eq!(none_entered, 2);

            let want = [
                (("dep_direct.h", dp), ("dep_direct.h", dc)),
                (("dep_nested.h", np), ("dep_nested.h", nc)),
                (("owned.h", op), ("dep_both.h", bc)),
            ];
            for (&at, (sp, ex)) in rec.onces().iter().zip(want) {
                assert_macro_once_loc(sm, at, sp, ex);
                assert!(rec.cond_at(sm, at).is_some(), "vj once must sit inside #if 1");
                if scope.is_full() {
                    assert!(matches!(
                        rec.origin(sm, at),
                        Origin::Arg { arg: 0, index: Some(0), .. }
                    ));
                }
            }

            let dump = rec.dump(sm, interner, toks);
            let once_lines: Vec<_> = dump.lines().filter(|l| l.starts_with("once ")).collect();
            let expected = if scope.is_full() {
                [
                    format!(
                        "once dep_direct.h:{dc} spelling dep_direct.h:{dp} \
                         at dep_direct.h:{dc}:a0@b0[0]<dep_direct.h:{dp} in i2"
                    ),
                    format!(
                        "once dep_nested.h:{nc} spelling dep_nested.h:{np} \
                         at dep_nested.h:{nc}/1:a0@b0[0]<dep_nested.h:{nc}:a0@b2[0]<dep_nested.h:{np} in i3"
                    ),
                    format!(
                        "once dep_both.h:{bc} spelling owned.h:{op} \
                         at dep_both.h:{bc}/1:a0@b0[0]<dep_both.h:{bc}:a0@b2<dep_both.h:{ba}:b0 in i4"
                    ),
                ]
            } else {
                [
                    format!("once dep_direct.h:{dc} spelling dep_direct.h:{dp} in i2"),
                    format!("once dep_nested.h:{nc} spelling dep_nested.h:{np} in i3"),
                    format!("once dep_both.h:{bc} spelling owned.h:{op} in i4"),
                ]
            };
            assert_eq!(once_lines, expected);
        });
    }
}

/// WP-4075: literal `#pragma once` and literal `_Pragma("once")` outside any
/// macro stay file locations (`!sm.is_macro_loc`), while a command-line
/// `-DONCE_CMD=_Pragma("once")` records a macro location whose dump uses
/// `<built-in>` without an unstable predefines byte offset.
#[test]
fn wp4075_once_literal_controls_and_cmdline_macro() {
    let lit_hash_h = "#pragma once\nint a;\n";
    let lit_op_h = "_Pragma(\"once\")\nint b;\n";
    let cmd_h = "ONCE_CMD\nint c;\n";
    let main = "\
#include \"lit_hash.h\"
#include \"lit_hash.h\"
#include \"lit_op.h\"
#include \"lit_op.h\"
#include \"cmd.h\"
#include \"cmd.h\"
";
    for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main_id = sm.add_virtual("main.cpp", main.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.predefines = kiln_pp::build_predefines(
            "",
            &kiln_pp::PredefConfig::new(true),
            &[kiln_pp::CmdMacro::Define("ONCE_CMD=_Pragma(\"once\")".into())],
        );
        opts.pp_record = true;
        opts.pp_record_scope = scope;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(
            MemoryResolver::new()
                .with_header("lit_hash.h", lit_hash_h)
                .with_header("lit_op.h", lit_op_h)
                .with_header("cmd.h", cmd_h),
        ));
        pp.enter_main_file(main_id);
        while !pp.next().is_eof() {}
        assert_eq!(engine.error_count(), 0);

        let rec = pp.record().unwrap();
        assert!(rec.is_complete());
        assert_eq!(rec.onces().len(), 3);

        // 0: literal `#pragma once`
        let at_hash = rec.onces()[0];
        assert!(!sm.is_macro_loc(at_hash));
        assert_eq!(sm.spelling_loc(at_hash), at_hash);
        assert_eq!(sm.expansion_loc(at_hash), at_hash);
        assert_eq!(rec.origin(&sm, at_hash), Origin::File(at_hash));
        let (f0, o0) = sm.offset_of(at_hash).unwrap();
        assert_eq!((sm.file_name(f0), o0), ("lit_hash.h", 0));
        assert!(sm.text(f0)[o0 as usize..].starts_with("#pragma once"));

        // 1: literal `_Pragma("once")` outside any macro
        let at_op = rec.onces()[1];
        assert!(!sm.is_macro_loc(at_op));
        assert_eq!(sm.spelling_loc(at_op), at_op);
        assert_eq!(sm.expansion_loc(at_op), at_op);
        assert_eq!(rec.origin(&sm, at_op), Origin::File(at_op));
        let (f1, o1) = sm.offset_of(at_op).unwrap();
        assert_eq!((sm.file_name(f1), o1), ("lit_op.h", 0));
        assert!(sm.text(f1)[o1 as usize..].starts_with("_Pragma(\"once\")"));
        if scope.is_full() {
            // In Full scope, literal `_Pragma("once")` has a top-level `_Pragma` expansion.
            let op_exp = rec
                .exps()
                .iter()
                .enumerate()
                .find(|(_, x)| x.name == at_op)
                .map(|(i, _)| ExpIx::from_index(i))
                .expect("literal _Pragma(\"once\") has a builtin _Pragma expansion");
            assert_eq!(interner.as_str(rec.def(rec.exp(op_exp).def).def.name()), "_Pragma");
            assert_eq!(rec.parent(op_exp), None);
        }

        // 2: command-line `-DONCE_CMD=_Pragma("once")`
        let at_cmd = rec.onces()[2];
        assert!(sm.is_macro_loc(at_cmd));
        assert_eq!(rec.inclusion_of(&sm, sm.spelling_loc(at_cmd)), IncContext::Builtin);
        let (f2, o2) = sm.offset_of(sm.expansion_loc(at_cmd)).unwrap();
        assert_eq!((sm.file_name(f2), o2), ("cmd.h", 0));

        let dump = rec.dump(&sm, &interner, &[]);
        let once_lines: Vec<_> = dump.lines().filter(|l| l.starts_with("once ")).collect();
        if scope.is_full() {
            assert_eq!(
                once_lines,
                [
                    "once lit_hash.h:0 in i1",
                    "once lit_op.h:0 in i2",
                    "once cmd.h:0 spelling <built-in> at cmd.h:0:b0 in i3",
                ]
            );
        } else {
            assert_eq!(
                once_lines,
                [
                    "once lit_hash.h:0 in i1",
                    "once lit_op.h:0 in i2",
                    "once cmd.h:0 spelling <built-in> in i3",
                ]
            );
        }
    }
}

/// WP-4075: macro-produced `_Pragma("once")` locations in `PpRecord::onces()`
/// survive a `kiln_pp` snapshot round-trip in `Full`, `Structure`, and
/// `Full -> Structure` narrowing modes with identical Rust API answers and dump.
#[test]
fn wp4075_once_macro_locs_survive_snapshot_roundtrip() {
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let dir = std::env::temp_dir().join(format!("kiln-pp-wp4075-snap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _guard = Cleanup(dir.clone());
    for (name, body) in [
        ("owned.h", "#define ONCE_HERE _Pragma(\"once\")\n#define PASS(x) x\n"),
        ("vh.h", "ONCE_HERE\nint vh_f();\n"),
        ("vj.h", "#if 1\nPASS(_Pragma(\"once\"))\n#endif\nint vj_f();\n"),
        ("lit.h", "#pragma once\nint lit_f();\n"),
        ("op.h", "_Pragma(\"once\")\nint op_f();\n"),
    ] {
        std::fs::write(dir.join(name), body).unwrap();
    }
    let prefix = "#include \"owned.h\"\n#include \"vh.h\"\n#include \"vj.h\"\n#include \"lit.h\"\n#include \"op.h\"\n";
    let tail = "#include \"vh.h\"\n#include \"vj.h\"\n#include \"lit.h\"\n#include \"op.h\"\nint ok = 1;\n";
    let dir_str = dir.to_string_lossy().into_owned();
    let resolver = || {
        let mut fs = RealFs::new();
        let list = SearchList::build(
            &[SearchDirSpec::new(dir_str.clone(), DirGroup::Angled)],
            true,
            &mut fs,
        );
        HeaderSearch::new(fs, list)
    };

    for (prod_scope, cons_scope) in [
        (PpRecordScope::Full, PpRecordScope::Full),
        (PpRecordScope::Structure, PpRecordScope::Structure),
        (PpRecordScope::Full, PpRecordScope::Structure),
    ] {
        let (sm, interner) = (SourceManager::new(), Interner::new());
        let pre = sm.add_virtual("pre.h", prefix.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.pp_record = true;
        opts.pp_record_scope = prod_scope;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(resolver()));
        pp.enter_main_file(pre);
        while !pp.next().is_eof() {}
        pp.end_main_file().unwrap();
        let mut w = Writer::new();
        w.put(&sm);
        w.put(&interner);
        pp.snap_put(&mut w).unwrap();
        pp.snap_put_record(&mut w);
        let bytes = w.into_bytes();

        let mut r = Reader::new(&bytes);
        let sm2: SourceManager = r.get().unwrap();
        let interner2: Interner = r.get().unwrap();
        let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
        let mut opts2 = PpOptions::new(Std::Cxx26);
        opts2.pp_record = true;
        opts2.pp_record_scope = cons_scope;
        let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, opts2);
        pp2.set_include_resolver(Box::new(resolver()));
        pp2.snap_restore(&mut r).unwrap();
        assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
        r.finish().unwrap();
        let main2 = sm2.add_virtual("t.cpp", tail.to_owned()).unwrap();
        pp2.enter_next_main_file(main2).unwrap();
        while !pp2.next().is_eof() {}

        let rec = pp2.record().unwrap();
        // A carried record is complete (WP-5043: the prefix's fate logs too).
        let gaps = RecordFlags::default();
        assert!(rec.gaps() == gaps && rec.scope() == cons_scope && rec.onces().len() == 4);
        assert_macro_once_loc(&sm2, rec.onces()[0], ("owned.h", 18), ("vh.h", 0));
        assert_macro_once_loc(&sm2, rec.onces()[1], ("vj.h", 11), ("vj.h", 6));
        assert!(!sm2.is_macro_loc(rec.onces()[2]) && !sm2.is_macro_loc(rec.onces()[3]));
        let skipped = rec.incs().iter().filter(|i| i.outcome == IncOutcome::SkippedOnce).count();
        assert_eq!(skipped, 4);

        let dump = rec.dump(&sm2, &interner2, &[]);
        let once_lines: Vec<_> = dump.lines().filter(|l| l.starts_with("once ")).collect();
        let expected = if cons_scope.is_full() {
            [
                "once vh.h:0 spelling owned.h:18 at vh.h:0:b0 in i2",
                "once vj.h:6 spelling vj.h:11 at vj.h:6:a0@b0[0]<vj.h:11 in i3",
                "once lit.h:0 in i4",
                "once op.h:0 in i5",
            ]
        } else {
            [
                "once vh.h:0 spelling owned.h:18 in i2",
                "once vj.h:6 spelling vj.h:11 in i3",
                "once lit.h:0 in i4",
                "once op.h:0 in i5",
            ]
        };
        assert_eq!(once_lines, expected);
    }
}

/// WP-5183: local Boolean `__has_include` / `__has_include_next` guard proof on
/// `SkippedInclusion` across `ClangCompat::Clang19` & `Clang22` and both `Full`
/// and `Structure` scopes: GCC 14 `<cstdint>` short-circuited `&&`, nested
/// conjunctions, parentheses, `defined(...)`, C++ `and`/`not`, macro-expanded
/// conjuncts, `#elif` chains (evaluated and unevaluated), enclosing skipped
/// `#if` groups, `__has_include_next` + `#include_next` start matching, ALL
/// refused twins, opt-in off independence, and snapshot round-trip.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5183_has_include_guard_proof_positive_and_refused() {
    use kiln_pp::{ClangCompat, MemoryFs, PredefConfig, build_predefines};

    let build_fs = || {
        MemoryFs::new()
            .with_file("d1/stdint.h", "typedef int fake_int32_t;\n")
            .with_file(
                "d1/chain.h",
                "\
#if 0 && __has_include_next(<next_missing.h>)
#include_next <next_missing.h>
#endif
#if 0 && __has_include_next(\"next_quoted.h\")
#include_next \"next_quoted.h\"
#endif
#if 0 && __has_include(<wrong_next1.h>)
#include_next <wrong_next1.h>
#endif
#if 0 && __has_include_next(<wrong_next2.h>)
#include <wrong_next2.h>
#endif
int from_chain;
",
            )
            .with_file("d2/found_next.h", "int found_next;\n")
    };

    let main_src = "\
#define _GLIBCXX_HOSTED 1
#define HAS_MACRO_CONJ __has_include(<macro_conj.h>)
#define BOTH(a, b) ((a) && (b))
#define UNSAFE_OR 1 || 0
#define HDR_A <mac_op1.h>
#define HDR_Q \"mac_op2.h\"
#define HDR_INC <mac_inc.h>
#define CHECK_PARAM(H) __has_include(H)
#define FOO 0

#include <chain.h>

// 1. GCC 14 <cstdint> shape: `!_GLIBCXX_HOSTED` is 0, short-circuiting `&&`.
#if ! _GLIBCXX_HOSTED && __has_include(<stdint-gcc.h>)
# include <stdint-gcc.h>
#elif __has_include(<stdint.h>)
# include <stdint.h>
#endif

// 2. Unevaluated `#elif __has_include(...)` after a taken `#if`.
#if 1
int taken_branch;
#elif __has_include(<uneval_elif.h>)
# include <uneval_elif.h>
#endif

// 3. Nested conjunctions, parens, `defined(...)`, C++ `and`, arithmetic conjunct.
#if (defined(UNDEF_A) && (__has_include(<nested1.h>) && !defined(UNDEF_B)))
#include <nested1.h>
#endif
#if 0 && ((__has_include(\"quoted_ok.h\") && 1))
#include \"quoted_ok.h\"
#endif
#if __cplusplus >= 202002L && 0 && __has_include(<cmp_conj.h>)
#include <cmp_conj.h>
#endif
#if !1 and __has_include(<alt_and.h>)
#include <alt_and.h>
#endif
#if (0 && __has_include(<factored.h>)) || (0 && __has_include(<factored.h>))
#include <factored.h>
#endif
#if 0 && HAS_MACRO_CONJ
#include <macro_conj.h>
#endif
#if BOTH(0, __has_include(<both_arg.h>))
#include <both_arg.h>
#endif
#if !__has_include(<neg_else.h>)
int neg_else_taken;
#else
#include <neg_else.h>
#endif

// 4. Evaluated `#elif` chain + non-leakage across `#elif` / `#else`.
#if 0
int dead0;
#elif 0 && __has_include(<elif_eval.h>)
#include <elif_eval.h>
#endif

#if __has_include(<first_only.h>)
#include <first_only.h>
#elif 0
#include <first_only.h>
#else
int fallback_first_only;
#endif

#if 1
int taken_for_else_leak;
#elif __has_include(<elif_no_leak.h>)
#include <elif_no_leak.h>
#else
#include <elif_no_leak.h>
#endif

// 5. Enclosing skipped `#if` groups (outer evaluated + inner dead; outer `#if 0` + inner dead).
#if 0 && __has_include(<outer_guard.h>)
  #if SOME_INNER
    #include <outer_guard.h>
  #endif
#endif

#if 0
  #if defined(X) && __has_include(<inner_dead.h>)
    #include <inner_dead.h>
  #endif
  #if UNSAFE_OR && __has_include(<inner_dead_macro.h>)
    #include <inner_dead_macro.h>
  #endif
#endif

// 6. ALL REFUSED TWINS (must all have `guarded_by_has_include == false`).
#if 0 || __has_include(<disj1.h>)
#include <disj1.h>
#endif
#if FOO || __has_include(<disj2.h>)
#include <disj2.h>
#endif
#if !__has_include(<neg_guard.h>) && 0
#include <neg_guard.h>
#endif
#if __has_include(<other_name.h>)
#include <different_name.h>
#endif
#if __has_include(\"qa_mismatch.h\")
#include <qa_mismatch.h>
#endif
#if __has_include(<aq_mismatch.h>)
#include \"aq_mismatch.h\"
#endif
#if __has_include(HDR_A)
#include <mac_op1.h>
#endif
#if __has_include(HDR_Q)
#include \"mac_op2.h\"
#endif
#if __has_include(<mac_inc.h>)
#include HDR_INC
#endif
#if CHECK_PARAM(<mac_param.h>)
#include <mac_param.h>
#endif
#if __has_include(\"imp_skip.h\")
#import \"imp_skip.h\"
#endif
#if __has_include(\"emb_skip.bin\")
#embed \"emb_skip.bin\"
#endif
#if (__has_include(<arith_guard.h>) + 0) && 0
#include <arith_guard.h>
#endif
";

    let expected: &[(&str, IncKind, bool)] = &[
        // From d1/chain.h:
        ("<next_missing.h>", IncKind::IncludeNext, true),
        ("\"next_quoted.h\"", IncKind::IncludeNext, true),
        ("<wrong_next1.h>", IncKind::IncludeNext, false),
        ("<wrong_next2.h>", IncKind::Include, false),
        // From main:
        ("<stdint-gcc.h>", IncKind::Include, true),
        ("<uneval_elif.h>", IncKind::Include, true),
        ("<nested1.h>", IncKind::Include, true),
        ("\"quoted_ok.h\"", IncKind::Include, true),
        ("<cmp_conj.h>", IncKind::Include, true),
        ("<alt_and.h>", IncKind::Include, true),
        ("<factored.h>", IncKind::Include, true),
        ("<macro_conj.h>", IncKind::Include, true),
        ("<both_arg.h>", IncKind::Include, true),
        ("<neg_else.h>", IncKind::Include, true),
        ("<elif_eval.h>", IncKind::Include, true),
        ("<first_only.h>", IncKind::Include, true),
        ("<first_only.h>", IncKind::Include, false),
        ("<elif_no_leak.h>", IncKind::Include, true),
        ("<elif_no_leak.h>", IncKind::Include, false),
        ("<outer_guard.h>", IncKind::Include, true),
        ("<inner_dead.h>", IncKind::Include, true),
        ("<inner_dead_macro.h>", IncKind::Include, false),
        // Refused twins:
        ("<disj1.h>", IncKind::Include, false),
        ("<disj2.h>", IncKind::Include, false),
        ("<neg_guard.h>", IncKind::Include, false),
        ("<different_name.h>", IncKind::Include, false),
        ("<qa_mismatch.h>", IncKind::Include, false),
        ("\"aq_mismatch.h\"", IncKind::Include, false),
        ("<mac_op1.h>", IncKind::Include, false),
        ("\"mac_op2.h\"", IncKind::Include, false),
        ("HDR_INC", IncKind::Include, false),
        ("<mac_param.h>", IncKind::Include, false),
        ("\"imp_skip.h\"", IncKind::Import, false),
        ("\"emb_skip.bin\"", IncKind::Embed, false),
        ("<arith_guard.h>", IncKind::Include, false),
    ];

    for compat in ClangCompat::ALL {
        for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
            for resolve_skipped in [false, true] {
                let interner = Interner::new();
                let sm = SourceManager::new();
                let main = sm.add_virtual("t.cpp", main_src.to_owned()).unwrap();
                let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
                let mut opts = PpOptions::new(Std::Cxx26);
                let mut cfg = PredefConfig::new(true);
                cfg.clang_compat = compat;
                opts.predefines = build_predefines(PREDEFINES, &cfg, &[]);
                opts.clang19_escapes = compat == ClangCompat::Clang19;
                opts.pp_record = true;
                opts.pp_record_scope = scope;
                opts.pp_record_resolve_skipped = resolve_skipped;
                let mut fs = build_fs();
                let specs = [
                    SearchDirSpec::new("d1", DirGroup::Angled),
                    SearchDirSpec::new("d2", DirGroup::Angled),
                ];
                let list = SearchList::build(&specs, true, &mut fs);
                let hs = HeaderSearch::new(fs, list);
                let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
                pp.set_include_resolver(Box::new(hs));
                let features =
                    ClangFeatures::new("x86_64-unknown-linux-gnu", Std::Cxx26, &[]).unwrap();
                pp.set_feature_queries(Box::new(features.with_compat(compat)));
                pp.enter_main_file(main);
                while pp.next().kind != TokKind::Eof {}
                assert_eq!(
                    engine.error_count(),
                    0,
                    "compat={compat:?} scope={scope:?} resolve={resolve_skipped}"
                );
                let rec = pp.record().unwrap();
                let rows = rec.skipped_inclusions();
                assert_eq!(
                    rows.len(),
                    expected.len(),
                    "compat={compat:?} scope={scope:?}: got {:?}",
                    rows.iter()
                        .map(|r| (&*r.written, r.guarded_by_has_include))
                        .collect::<Vec<_>>()
                );
                for (i, (row, &(want_w, want_kind, want_guard))) in
                    rows.iter().zip(expected.iter()).enumerate()
                {
                    assert_eq!(
                        (&*row.written, row.kind, row.guarded_by_has_include),
                        (want_w, want_kind, want_guard),
                        "row {i} ({want_w}) compat={compat:?} scope={scope:?} resolve={resolve_skipped}"
                    );
                    if resolve_skipped && row.is_header_name() {
                        assert_eq!(
                            row.resolution,
                            SkippedIncResolution::NotFound,
                            "row {i} ({want_w})"
                        );
                        assert_eq!(row.is_settled_missing(), want_guard, "row {i} ({want_w})");
                    } else {
                        assert_eq!(
                            row.resolution,
                            SkippedIncResolution::Unresolved,
                            "row {i} ({want_w})"
                        );
                        assert!(!row.is_settled_missing(), "row {i} ({want_w})");
                    }
                }

                // Dump format carries `has-include-guard` iff `guarded_by_has_include`.
                let dump = rec.dump(&sm, &interner, &[]);
                let dump_skipped: Vec<_> =
                    dump.lines().filter(|l| l.starts_with("skipped-inc ")).collect();
                assert_eq!(dump_skipped.len(), expected.len());
                for (line, &(want_w, _, want_guard)) in dump_skipped.iter().zip(expected.iter()) {
                    assert_eq!(
                        line.contains(" has-include-guard"),
                        want_guard,
                        "dump line for {want_w}: {line}"
                    );
                }

                let orig: Vec<(String, bool, SkippedIncResolution)> = rows
                    .iter()
                    .map(|s| (s.written.to_string(), s.guarded_by_has_include, s.resolution))
                    .collect();

                // Snapshot round-trip (including Full -> Structure narrowing).
                pp.end_main_file().unwrap();
                let mut w = Writer::new();
                w.put(&sm);
                w.put(&interner);
                pp.snap_put(&mut w).unwrap();
                pp.snap_put_record(&mut w);
                let bytes = w.into_bytes();

                let mut r = Reader::new(&bytes);
                let sm2: SourceManager = r.get().unwrap();
                let interner2: Interner = r.get().unwrap();
                let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
                let mut opts2 = PpOptions::new(Std::Cxx26);
                opts2.pp_record = true;
                opts2.pp_record_scope = if scope.is_full() && resolve_skipped {
                    PpRecordScope::Structure
                } else {
                    scope
                };
                opts2.pp_record_resolve_skipped = resolve_skipped;
                let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, opts2);
                pp2.snap_restore(&mut r).unwrap();
                assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
                r.finish().unwrap();
                let restored: Vec<(String, bool, SkippedIncResolution)> = pp2
                    .record()
                    .unwrap()
                    .skipped_inclusions()
                    .iter()
                    .map(|s| (s.written.to_string(), s.guarded_by_has_include, s.resolution))
                    .collect();
                assert_eq!(restored, orig, "snapshot round-trip compat={compat:?} scope={scope:?}");
            }
        }
    }
}

/// WP-5182: local vs ambient conditional provenance separation (Repro 1,
/// mixed ambient/local bits, `#if 0` negative control, unbound+builtin witness,
/// and `Structure` scope).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5182_repro1_local_vs_ambient_and_skipped_define_variants() {
    use kiln_pp::{CmdMacro, PredefConfig, Provenance, build_predefines};

    type CondRow = (CondKind, CondOutcome, Provenance, Provenance, Provenance);

    let run = |base: &str,
               cmds: &[CmdMacro],
               main_src: &str,
               dep_src: &str,
               scope: PpRecordScope|
     -> (Vec<CondRow>, String) {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("main.cpp", main_src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.predefines = build_predefines(base, &PredefConfig::new(true), cmds);
        opts.pp_record = true;
        opts.pp_record_scope = scope;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        let res = MemoryResolver::new()
            .with_header("dep.h", dep_src)
            .with_header("owned.h", "int owned_decl;\n");
        pp.set_include_resolver(Box::new(res));
        pp.enter_main_file(main);
        while !pp.next().is_eof() {}
        assert_eq!(engine.error_count(), 0);
        let rec = pp.record().unwrap();
        let dep_conds = rec
            .conds()
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.kind() != CondKind::Endif
                    && matches!(rec.inclusion_of(&sm, c.hash), IncContext::Inclusion(_))
            })
            .map(|(i, c)| {
                let ix = CondIx::from_index(i);
                (
                    c.kind(),
                    c.outcome(),
                    rec.cond_local_provenance(ix),
                    rec.cond_ambient_provenance(ix),
                    rec.cond_provenance(ix),
                )
            })
            .collect();
        let dump = rec.dump(&sm, &interner, &[]);
        (dep_conds, dump)
    };

    // Variant A (Repro 1 exact): `-DAMBIENT -DLOCAL`.
    let dep_repro1 = "\
#ifndef LOCAL
#define ENABLE 1
#endif
#ifdef ENABLE
#include \"owned.h\"
#endif
";
    let (conds_a, dump_a) = run(
        "",
        &[CmdMacro::Define("AMBIENT=1".into()), CmdMacro::Define("LOCAL=1".into())],
        "#ifdef AMBIENT\n#include \"dep.h\"\n#endif\n",
        dep_repro1,
        PpRecordScope::Full,
    );
    assert_eq!(
        conds_a,
        vec![
            // #ifndef LOCAL: ambient=CMDLINE (AMBIENT), local=CMDLINE (LOCAL)
            (
                CondKind::Ifndef,
                CondOutcome::NotTaken,
                Provenance::CMDLINE,
                Provenance::CMDLINE,
                Provenance::CMDLINE,
            ),
            // #ifdef ENABLE: ambient=CMDLINE (AMBIENT), local=CMDLINE (via skipped #define under LOCAL)
            (
                CondKind::Ifdef,
                CondOutcome::NotTaken,
                Provenance::CMDLINE,
                Provenance::CMDLINE,
                Provenance::CMDLINE,
            ),
        ]
    );
    assert!(dump_a.contains("ifdef not-taken prov cmdline local-prov cmdline"), "{dump_a}");

    // Variant B: ambient PREDEFINE (`_GNU_SOURCE`), local CMDLINE (`-DLOCAL`).
    // `#ifdef ENABLE` MUST exclude ambient PREDEFINE from local provenance and
    // attribute `ENABLE` solely to LOCAL (`CMDLINE`).
    let (conds_b, dump_b) = run(
        "#define _GNU_SOURCE 1\n",
        &[CmdMacro::Define("LOCAL=1".into())],
        "#ifdef _GNU_SOURCE\n#include \"dep.h\"\n#endif\n",
        dep_repro1,
        PpRecordScope::Full,
    );
    assert_eq!(
        conds_b,
        vec![
            (
                CondKind::Ifndef,
                CondOutcome::NotTaken,
                Provenance::CMDLINE,
                Provenance::PREDEFINE,
                Provenance::ALL,
            ),
            (
                CondKind::Ifdef,
                CondOutcome::NotTaken,
                Provenance::CMDLINE,
                Provenance::PREDEFINE,
                Provenance::ALL,
            ),
        ]
    );
    assert!(
        dump_b.contains("ifdef not-taken prov cmdline,predefine local-prov cmdline"),
        "{dump_b}"
    );

    // Variant C (negative control): skipped `#define ENABLE 1` sits inside
    // `#if 0` (local EMPTY) inside `dep.h` entered under `-DAMBIENT`.
    // `#ifdef ENABLE` MUST have local EMPTY (ambient CMDLINE excluded!).
    let dep_if0 = "\
#if 0
#define ENABLE 1
#endif
#ifdef ENABLE
#include \"owned.h\"
#endif
";
    let (conds_c, dump_c) = run(
        "",
        &[CmdMacro::Define("AMBIENT=1".into())],
        "#ifdef AMBIENT\n#include \"dep.h\"\n#endif\n",
        dep_if0,
        PpRecordScope::Full,
    );
    assert_eq!(
        conds_c,
        vec![
            (
                CondKind::If,
                CondOutcome::NotTaken,
                Provenance::EMPTY,
                Provenance::CMDLINE,
                Provenance::CMDLINE,
            ),
            (
                CondKind::Ifdef,
                CondOutcome::NotTaken,
                Provenance::EMPTY,
                Provenance::CMDLINE,
                Provenance::CMDLINE,
            ),
        ]
    );
    assert!(dump_c.contains("ifdef not-taken prov cmdline local-prov none"), "{dump_c}");

    // Variant D (Repro 2 shape): unbound name + builtin under ambient PREDEFINE.
    let dep_repro2 = "\
#if defined(__MVS__) && __has_include(\"owned.h\")
#include \"owned.h\"
#endif
";
    let (conds_d, dump_d) = run(
        "#define _GNU_SOURCE 1\n",
        &[],
        "#ifdef _GNU_SOURCE\n#include \"dep.h\"\n#endif\n",
        dep_repro2,
        PpRecordScope::Full,
    );
    assert_eq!(
        conds_d,
        vec![(
            CondKind::If,
            CondOutcome::NotTaken,
            Provenance::EMPTY,
            Provenance::PREDEFINE,
            Provenance::PREDEFINE,
        )]
    );
    assert!(dump_d.contains("if not-taken prov predefine local-prov none"), "{dump_d}");

    // Variant E (`Structure` scope): both local and ambient return EMPTY.
    let (conds_e, _) = run(
        "#define _GNU_SOURCE 1\n",
        &[CmdMacro::Define("LOCAL=1".into())],
        "#ifdef _GNU_SOURCE\n#include \"dep.h\"\n#endif\n",
        dep_repro1,
        PpRecordScope::Structure,
    );
    assert_eq!(
        conds_e,
        vec![
            (
                CondKind::Ifndef,
                CondOutcome::NotTaken,
                Provenance::EMPTY,
                Provenance::EMPTY,
                Provenance::EMPTY,
            ),
            (
                CondKind::Ifdef,
                CondOutcome::NotTaken,
                Provenance::EMPTY,
                Provenance::EMPTY,
                Provenance::EMPTY,
            ),
        ]
    );
}

/// WP-5182: LCA/nesting rules for skipped `#define`, `Dead` nested groups, and
/// live `#define` inside vs outside an enclosing conditional group.
#[test]
fn wp5182_lca_nesting_inside_vs_outside_enclosing_group() {
    use kiln_pp::{CmdMacro, PredefConfig, Provenance, build_predefines};

    let base = "#define _GNU_SOURCE 1\n#define OUTER_PREDEF 1\n";
    let main_src = "\
#ifdef _GNU_SOURCE
#include \"dep.h\"
#endif
#ifdef LIVE_IN_DEP
#endif
";
    let dep_src = "\
#define LIVE_IN_DEP 1
#ifdef LIVE_IN_DEP
#endif
#ifdef OUTER_PREDEF
  #ifndef LOCAL
    #define ENABLE 1
    #if 1
      #define DEAD_DEF 1
    #endif
  #endif
  #ifdef ENABLE
  #endif
#endif
#ifdef ENABLE
#endif
#ifdef DEAD_DEF
#endif
";
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("main.cpp", main_src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx20);
    opts.predefines =
        build_predefines(base, &PredefConfig::new(true), &[CmdMacro::Define("LOCAL=1".into())]);
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    let res = MemoryResolver::new().with_header("dep.h", dep_src);
    pp.set_include_resolver(Box::new(res));
    pp.enter_main_file(main);
    while !pp.next().is_eof() {}
    assert_eq!(engine.error_count(), 0);

    let rec = pp.record().unwrap();
    let all_conds: Vec<(bool, CondKind, CondOutcome, Provenance, Provenance)> = rec
        .conds()
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            c.kind() != CondKind::Endif
                && !matches!(rec.inclusion_of(&sm, c.hash), IncContext::Builtin)
        })
        .map(|(i, c)| {
            let ix = CondIx::from_index(i);
            (
                rec.inclusion_of(&sm, c.hash) == IncContext::Main,
                c.kind(),
                c.outcome(),
                rec.cond_local_provenance(ix),
                rec.cond_ambient_provenance(ix),
            )
        })
        .collect();

    assert_eq!(
        all_conds,
        vec![
            // main: #ifdef _GNU_SOURCE
            (true, CondKind::Ifdef, CondOutcome::Taken, Provenance::PREDEFINE, Provenance::EMPTY),
            // dep.h: #ifdef LIVE_IN_DEP (unconditional in dep.h -> local EMPTY, ambient PREDEFINE)
            (false, CondKind::Ifdef, CondOutcome::Taken, Provenance::EMPTY, Provenance::PREDEFINE),
            // dep.h: #ifdef OUTER_PREDEF
            (
                false,
                CondKind::Ifdef,
                CondOutcome::Taken,
                Provenance::PREDEFINE,
                Provenance::PREDEFINE,
            ),
            // dep.h: #ifndef LOCAL (inside OUTER_PREDEF)
            (
                false,
                CondKind::Ifndef,
                CondOutcome::NotTaken,
                Provenance::CMDLINE,
                Provenance::PREDEFINE,
            ),
            // dep.h: #if 1 (Dead inside #ifndef LOCAL -> local EMPTY, ambient ALL)
            (false, CondKind::If, CondOutcome::Dead, Provenance::EMPTY, Provenance::ALL),
            // dep.h: #ifdef ENABLE INSIDE OUTER_PREDEF -> local CMDLINE only (OUTER_PREDEF still open!)
            (
                false,
                CondKind::Ifdef,
                CondOutcome::NotTaken,
                Provenance::CMDLINE,
                Provenance::PREDEFINE,
            ),
            // dep.h: #ifdef ENABLE OUTSIDE OUTER_PREDEF -> local ALL (BOTH OUTER_PREDEF and LOCAL closed!)
            (false, CondKind::Ifdef, CondOutcome::NotTaken, Provenance::ALL, Provenance::PREDEFINE,),
            // dep.h: #ifdef DEAD_DEF OUTSIDE OUTER_PREDEF -> local ALL (via #ifndef LOCAL inside OUTER_PREDEF)
            (false, CondKind::Ifdef, CondOutcome::NotTaken, Provenance::ALL, Provenance::PREDEFINE,),
            // main: #ifdef LIVE_IN_DEP (outside dep.h -> local PREDEFINE, ambient EMPTY)
            (true, CondKind::Ifdef, CondOutcome::Taken, Provenance::PREDEFINE, Provenance::EMPTY),
        ]
    );
}

/// WP-5182: `#elif`/`#elifdef`/`#elifndef`/`#else` chains, all read forms
/// (`defined(E)`, `E`, `#ifdef`, `#ifndef`, `#elifdef`, `#elifndef`),
/// transitive macro chains (live + skipped), skipped/live `#undef`,
/// `push_macro`/`pop_macro`, and `#include HDR` macro-expanded header name.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5182_chains_read_forms_transitive_undef_push_pop_and_macro_include() {
    use kiln_pp::{CmdMacro, PredefConfig, Provenance, build_predefines};

    let base = "#define _GNU_SOURCE 1\n";
    let main_src = "\
#ifdef _GNU_SOURCE
#include \"dep.h\"
#include HDR
#ifdef FROM_SUB
#endif
#endif
#ifdef FROM_SUB
#endif
";
    let sub_src = "\
#define FROM_SUB 1
#ifdef FROM_SUB
#endif
";
    let dep_src = "\
#ifndef LOCAL
#define ENABLE 1
#endif
// 1. All read forms of ENABLE (ambient PREDEFINE, local CMDLINE)
#if defined(ENABLE)
#elif ENABLE
#elifdef ENABLE
#elifndef ENABLE
#else
#endif
// 2. Chain where opener is local EMPTY, elif adds CMDLINE, else inherits CMDLINE
#if 0
#elif !defined(LOCAL)
#else
#endif
// 3. Taken opener with CMDLINE -> NotEvaluated elif + NotTaken else inherit CMDLINE
#ifdef LOCAL
#elif 1
#else
#endif
// 4. Transitive live wrapper -> Left read of ENABLE
#define WRAP ENABLE
#if WRAP
#endif
// 5. Transitive skipped -> skipped chain (A -> B)
#ifndef LOCAL
#define CHAIN_A 1
#endif
#ifdef CHAIN_A
#define CHAIN_B 1
#endif
#ifdef CHAIN_B
#endif
// 6. Skipped #undef of defined macro vs undefined macro
#define LIVE_DEF 1
#ifndef LOCAL
#undef LIVE_DEF
#undef NEVER_DEF
#endif
#ifdef LIVE_DEF
#endif
#ifdef NEVER_DEF
#endif
// 7. Live #undef inside ambient scope (local EMPTY inside dep.h)
#define TEMP_M 1
#undef TEMP_M
#ifdef TEMP_M
#endif
// 8. push_macro / pop_macro preserving skipped LOCAL while excluding ambient PREDEFINE
#pragma push_macro(\"ENABLE\")
#define ENABLE 99
#pragma pop_macro(\"ENABLE\")
#ifdef ENABLE
#endif
";
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("main.cpp", main_src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx23);
    opts.predefines = build_predefines(
        base,
        &PredefConfig::new(true),
        &[CmdMacro::Define("LOCAL=1".into()), CmdMacro::Define("HDR=\"sub.h\"".into())],
    );
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    let res = MemoryResolver::new().with_header("dep.h", dep_src).with_header("sub.h", sub_src);
    pp.set_include_resolver(Box::new(res));
    pp.enter_main_file(main);
    while !pp.next().is_eof() {}
    assert_eq!(engine.error_count(), 0);

    let rec = pp.record().unwrap();
    let rows: Vec<(CondKind, CondOutcome, Provenance, Provenance)> = rec
        .conds()
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            c.kind() != CondKind::Endif
                && !matches!(rec.inclusion_of(&sm, c.hash), IncContext::Builtin)
        })
        .map(|(i, c)| {
            let ix = CondIx::from_index(i);
            (c.kind(), c.outcome(), rec.cond_local_provenance(ix), rec.cond_ambient_provenance(ix))
        })
        .collect();

    assert_eq!(
        rows,
        vec![
            // main: #ifdef _GNU_SOURCE
            (CondKind::Ifdef, CondOutcome::Taken, Provenance::PREDEFINE, Provenance::EMPTY),
            // dep.h: #ifndef LOCAL
            (CondKind::Ifndef, CondOutcome::NotTaken, Provenance::CMDLINE, Provenance::PREDEFINE),
            // 1. All read forms of ENABLE:
            (CondKind::If, CondOutcome::NotTaken, Provenance::CMDLINE, Provenance::PREDEFINE),
            (CondKind::Elif, CondOutcome::NotTaken, Provenance::CMDLINE, Provenance::PREDEFINE),
            (CondKind::Elifdef, CondOutcome::NotTaken, Provenance::CMDLINE, Provenance::PREDEFINE),
            (CondKind::Elifndef, CondOutcome::Taken, Provenance::CMDLINE, Provenance::PREDEFINE),
            (CondKind::Else, CondOutcome::NotTaken, Provenance::CMDLINE, Provenance::PREDEFINE),
            // 2. #if 0 / #elif !defined(LOCAL) / #else:
            (CondKind::If, CondOutcome::NotTaken, Provenance::EMPTY, Provenance::PREDEFINE),
            (CondKind::Elif, CondOutcome::NotTaken, Provenance::CMDLINE, Provenance::PREDEFINE),
            (CondKind::Else, CondOutcome::Taken, Provenance::CMDLINE, Provenance::PREDEFINE),
            // 3. #ifdef LOCAL / #elif 1 (NotEvaluated) / #else:
            (CondKind::Ifdef, CondOutcome::Taken, Provenance::CMDLINE, Provenance::PREDEFINE),
            (CondKind::Elif, CondOutcome::NotEvaluated, Provenance::CMDLINE, Provenance::PREDEFINE,),
            (CondKind::Else, CondOutcome::NotTaken, Provenance::CMDLINE, Provenance::PREDEFINE),
            // 4. #if WRAP (live WRAP -> Left ENABLE):
            (CondKind::If, CondOutcome::NotTaken, Provenance::CMDLINE, Provenance::PREDEFINE),
            // 5. #ifndef LOCAL -> CHAIN_A -> CHAIN_B:
            (CondKind::Ifndef, CondOutcome::NotTaken, Provenance::CMDLINE, Provenance::PREDEFINE),
            (CondKind::Ifdef, CondOutcome::NotTaken, Provenance::CMDLINE, Provenance::PREDEFINE),
            (CondKind::Ifdef, CondOutcome::NotTaken, Provenance::CMDLINE, Provenance::PREDEFINE),
            // 6. Skipped #undef of LIVE_DEF (defined -> CMDLINE) vs NEVER_DEF (undefined -> EMPTY):
            (CondKind::Ifndef, CondOutcome::NotTaken, Provenance::CMDLINE, Provenance::PREDEFINE),
            (CondKind::Ifdef, CondOutcome::Taken, Provenance::CMDLINE, Provenance::PREDEFINE),
            (CondKind::Ifdef, CondOutcome::NotTaken, Provenance::EMPTY, Provenance::PREDEFINE),
            // 7. Live #undef TEMP_M inside dep.h -> local EMPTY inside dep.h:
            (CondKind::Ifdef, CondOutcome::NotTaken, Provenance::EMPTY, Provenance::PREDEFINE),
            // 8. push_macro/pop_macro ENABLE -> local CMDLINE (excludes ambient PREDEFINE):
            (CondKind::Ifdef, CondOutcome::NotTaken, Provenance::CMDLINE, Provenance::PREDEFINE),
            // sub.h (entered via #include HDR inside #ifdef _GNU_SOURCE): ambient ALL, local EMPTY!
            (CondKind::Ifdef, CondOutcome::Taken, Provenance::EMPTY, Provenance::ALL),
            // main (still inside #ifdef _GNU_SOURCE, after #include HDR): local CMDLINE, ambient PREDEFINE!
            (CondKind::Ifdef, CondOutcome::Taken, Provenance::CMDLINE, Provenance::PREDEFINE),
            // main (outside #ifdef _GNU_SOURCE): local ALL, ambient EMPTY!
            (CondKind::Ifdef, CondOutcome::Taken, Provenance::ALL, Provenance::EMPTY),
        ]
    );
}

/// WP-5182: in-process snapshot carry preserves `cond_local_provenance` and
/// `cond_ambient_provenance` across `snap_put_record` / `snap_restore_record`,
/// and narrowing `Full -> Structure` clears them cleanly.
#[test]
fn wp5182_snapshot_carry_preserves_local_and_ambient_provenance() {
    use kiln_pp::{CmdMacro, PredefConfig, Provenance, build_predefines};

    let base = "#define _GNU_SOURCE 1\n";
    let pre = "\
#ifdef _GNU_SOURCE
#include \"dep.h\"
#endif
#pragma push_macro(\"ENABLE\")
#define ENABLE 2
";
    let dep = "\
#ifndef LOCAL
#define ENABLE 1
#endif
#ifdef ENABLE
#endif
";
    let tail = "\
#pragma pop_macro(\"ENABLE\")
#ifdef ENABLE
#endif
";

    for cons_scope in [PpRecordScope::Full, PpRecordScope::Structure] {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let pre_f = sm.add_virtual("pre.h", pre.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.predefines =
            build_predefines(base, &PredefConfig::new(true), &[CmdMacro::Define("LOCAL=1".into())]);
        opts.pp_record = true;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        let res = MemoryResolver::new().with_header("dep.h", dep);
        pp.set_include_resolver(Box::new(res));
        pp.enter_main_file(pre_f);
        while !pp.next().is_eof() {}
        pp.end_main_file().unwrap();

        let mut w = Writer::new();
        w.put(&sm);
        w.put(&interner);
        pp.snap_put(&mut w).unwrap();
        pp.snap_put_record(&mut w);
        let bytes = w.into_bytes();

        let mut r = Reader::new(&bytes);
        let sm2: SourceManager = r.get().unwrap();
        let interner2: Interner = r.get().unwrap();
        let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
        let mut opts2 = PpOptions::new(Std::Cxx20);
        opts2.pp_record = true;
        opts2.pp_record_scope = cons_scope;
        let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, opts2);
        pp2.snap_restore(&mut r).unwrap();
        assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
        r.finish().unwrap();

        let main2 = sm2.add_virtual("tail.cpp", tail.to_owned()).unwrap();
        pp2.enter_next_main_file(main2).unwrap();
        while !pp2.next().is_eof() {}
        assert_eq!(engine2.error_count(), 0);

        let rec = pp2.record().unwrap();
        let rows: Vec<(CondKind, Provenance, Provenance)> = rec
            .conds()
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.kind() != CondKind::Endif
                    && !matches!(rec.inclusion_of(&sm2, c.hash), IncContext::Builtin)
            })
            .map(|(i, c)| {
                let ix = CondIx::from_index(i);
                (c.kind(), rec.cond_local_provenance(ix), rec.cond_ambient_provenance(ix))
            })
            .collect();
        if cons_scope.is_full() {
            assert_eq!(
                rows,
                vec![
                    // pre.h: #ifdef _GNU_SOURCE
                    (CondKind::Ifdef, Provenance::PREDEFINE, Provenance::EMPTY),
                    // dep.h: #ifndef LOCAL
                    (CondKind::Ifndef, Provenance::CMDLINE, Provenance::PREDEFINE),
                    // dep.h: #ifdef ENABLE (carried local=CMDLINE, ambient=PREDEFINE!)
                    (CondKind::Ifdef, Provenance::CMDLINE, Provenance::PREDEFINE),
                    // tail.cpp: #ifdef ENABLE after pop_macro (outside dep.h -> local=ALL, ambient=EMPTY!)
                    (CondKind::Ifdef, Provenance::ALL, Provenance::EMPTY),
                ]
            );
        } else {
            assert!(rows.iter().all(|&(_, l, a)| l.is_empty() && a.is_empty()));
        }
    }
}

/// WP-5217: `prefix_main_files` survives snapshot round-trips in
/// `Full -> Full`, `Full -> Structure`, and `Structure -> Structure`.
#[test]
fn wp5217_prefix_main_files_survive_snapshot_and_structure_narrowing() {
    use kiln_snap::{Reader, Writer};

    let prefix = "int pre_var;\n";
    let tail = "int tail_var;\n";

    for (prod_scope, cons_scope) in [
        (PpRecordScope::Full, PpRecordScope::Full),
        (PpRecordScope::Full, PpRecordScope::Structure),
        (PpRecordScope::Structure, PpRecordScope::Structure),
    ] {
        let sm = SourceManager::new();
        let interner = Interner::new();
        let pre_f = sm.add_virtual("pre.h", prefix.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.pp_record = true;
        opts.pp_record_scope = prod_scope;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.enter_main_file(pre_f);
        while !pp.next().is_eof() {}
        pp.end_main_file().unwrap();

        let mut w = Writer::new();
        w.put(&sm);
        w.put(&interner);
        pp.snap_put(&mut w).unwrap();
        pp.snap_put_record(&mut w);
        let bytes = w.into_bytes();

        let mut r = Reader::new(&bytes);
        let sm2: SourceManager = r.get().unwrap();
        let interner2: Interner = r.get().unwrap();
        let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
        let mut opts2 = PpOptions::new(Std::Cxx20);
        opts2.pp_record = true;
        opts2.pp_record_scope = cons_scope;
        let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, opts2);
        pp2.snap_restore(&mut r).unwrap();
        assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
        r.finish().unwrap();

        let tail_f = sm2.add_virtual("tail.cpp", tail.to_owned()).unwrap();
        pp2.enter_next_main_file(tail_f).unwrap();
        while !pp2.next().is_eof() {}
        assert_eq!(engine2.error_count(), 0);

        let rec = pp2.record().unwrap();
        assert_eq!(rec.prefix_main_files(), &[pre_f], "{prod_scope:?}->{cons_scope:?}");
    }
}

#[test]
fn preprocessing_error_status_is_independent_of_record_coverage() {
    for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
        for (src, error) in [
            ("#if 0\n#error skipped\n#endif\n", false),
            ("#warning recoverable\n", false),
            ("#error failed\n", true),
            ("#if 1 +\n#endif\n", true),
        ] {
            with_record_scope(src, MemoryResolver::new(), scope, |_, _, rec, _| {
                assert_eq!(rec.has_preprocessing_error(), error, "{scope:?} {src}");
                assert!(rec.is_complete(), "{scope:?} {src}");
            });
        }
    }
}
