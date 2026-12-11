//! The preprocessing record read from many threads at once (spec/pp.md
//! "Thread safety", WP-4975): `PpRecord` and `SourceManager` are `Sync`,
//! and every answer of `written_range`, `editable_range`, `spelled_in`,
//! `origin`, `cond_at` and `reads` given concurrently equals the
//! single-threaded one, including the first queries, which race to build
//! the record's lazy indexes ([cpp.replace], [cpp.subst], [cpp.stringize],
//! [cpp.concat], [cpp.cond], [cpp.line]).

mod common;

use std::sync::Barrier;

use common::PREDEFINES;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, Std, TokKind};
use kiln_pp::{
    CondIx, MemoryResolver, NoWritten, PpOptions, PpRecord, Preprocessor, ReadOwner, Written,
};
use kiln_source::{Loc, SourceManager, Span};

// What a tooling client holds and shares with its worker threads.
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<PpRecord>();
    assert_send_sync::<SourceManager>();
    assert_send_sync::<&PpRecord>();
    assert_send_sync::<kiln_pp::MacroDef>();
};

/// Every place and every refusal of `written_range` (spec/pp.md "Written
/// ranges"): file text, arguments, replacement lists, made tokens, a
/// command-line body (`NS`, `NotAFile`), directive lines and a skipped
/// group, a regrouped invocation; conditionals and a `#line` whose reads
/// are indexed.
const SRC: &str = "\
#define CHECK(c) ((c) ? 0 : fail(#c))
#define ID(x) x
#define M() a::b::c
#define Q() alpha::be\\
ta + 1
#define CAT(a, b) a ## b
#define S(x) q #x r
#define ONE 1
#define F(x) (x)
#define B() a /*
*/ ::b + 1
#define LN 40
int v = M();
int foo; int y = ID(foo);
CHECK(L::ok(x));
int w = Q();
int z = 2 + ONE + 4;
int m; int u = F(F(m) * 4);
CAT(L, v) S(t) __LINE__
int k = a::
#if 1
w;
#endif
int t = B();
auto r = ID(A{1, 2});
int n = NS::f;
#if F(k) + k
#elif defined(ONE)
int d;
#else
int e;
#endif
#line LN
#ifdef ONE
int g = ONE;
#endif
";

const THREADS: usize = 8;

/// One question to the record, by kind.
#[derive(Clone, Copy, Debug)]
enum Q {
    Written(Span),
    Editable(Span),
    SpelledIn(Loc),
    Origin(Loc),
    CondAt(Loc),
    Reads(ReadOwner),
}

/// Runs `SRC` with recording on and calls `f` with the source manager,
/// the record and the output token spans.
fn with_run<R>(f: impl FnOnce(&SourceManager, &PpRecord, &[Span]) -> R) -> R {
    with_run_probed(|_, _, _| {}, f)
}

/// [`with_run`], calling `probe` with the record and the tokens so far
/// after each token, while the record is still growing.
fn with_run_probed<R>(
    mut probe: impl FnMut(&SourceManager, &PpRecord, &[Span]),
    f: impl FnOnce(&SourceManager, &PpRecord, &[Span]) -> R,
) -> R {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", SRC.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    PREDEFINES.clone_into(&mut opts.predefines);
    opts.pp_record = true;
    opts.defines.push(("NS".to_owned(), Some("L Q".to_owned())));
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(MemoryResolver::new()));
    pp.enter_main_file(main);
    let mut toks = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        toks.push(t.span);
        probe(&sm, pp.record().expect("recording is on"), &toks);
    }
    let rec = pp.record().expect("recording is on");
    f(&sm, rec, &toks)
}

/// The questions: the first ones need every lazy index (the written-range
/// tables, the conditional index, the read index); then every run of up
/// to five output tokens, every single byte of the main file, empty,
/// invalid and reversed spans, and every conditional and `#line` row.
fn questions(sm: &SourceManager, rec: &PpRecord, toks: &[Span]) -> Vec<Q> {
    let main = sm.offset_of(toks[0].lo).unwrap().0;
    let at = |needle: &str| sm.loc(main, SRC.find(needle).unwrap() as u32);
    let mut qs = vec![
        // `a::b::c` from `M()`: a replacement-list range, which must hold
        // no invocation (the name table) and meet no directive (the
        // directive table).
        Q::Written(Span::new(toks[3].lo, toks[7].hi)),
        // The same bytes on the `#define` line.
        Q::Written(Span::new(at("a::b::c"), at("a::b::c").with_offset(7))),
        Q::CondAt(at("w;")),
        Q::Reads(ReadOwner::Line(0)),
    ];
    for i in 0..toks.len() {
        for n in 1..=5.min(toks.len() - i) {
            let span = Span::new(toks[i].lo, toks[i + n - 1].hi);
            qs.push(Q::Written(span));
            qs.push(Q::Editable(span));
        }
        for l in [toks[i].lo, toks[i].hi] {
            qs.extend([Q::SpelledIn(l), Q::Origin(l), Q::CondAt(l)]);
        }
    }
    for off in 0..SRC.len() as u32 {
        let l = sm.loc(main, off);
        qs.extend([
            Q::Written(Span::new(l, l.with_offset(1))),
            Q::SpelledIn(l),
            Q::Origin(l),
            Q::CondAt(l),
        ]);
    }
    let (lo, hi) = (toks[0].lo, toks[3].hi);
    qs.extend([
        Q::Written(Span::empty(lo)),
        Q::Written(Span::new(Loc::INVALID, hi)),
        Q::Written(Span::new(hi, lo)),
        Q::Editable(Span::new(hi, lo)),
        Q::SpelledIn(Loc::INVALID),
        Q::Origin(Loc::INVALID),
    ]);
    qs.extend((0..rec.conds().len()).map(|c| Q::Reads(ReadOwner::Cond(CondIx::from_index(c)))));
    qs.extend((0..rec.line_directives().len() as u32).map(|l| Q::Reads(ReadOwner::Line(l))));
    qs
}

/// The answer to `q`, printed.
fn answer(sm: &SourceManager, rec: &PpRecord, q: Q) -> String {
    match q {
        Q::Written(s) => format!("{:?}", rec.written_range(sm, s)),
        Q::Editable(s) => format!("{:?}", sm.editable_range(s)),
        Q::SpelledIn(l) => format!("{:?}", rec.spelled_in(sm, l)),
        Q::Origin(l) => format!("{:?}", rec.origin(sm, l)),
        Q::CondAt(l) => format!("{:?}", rec.cond_at(sm, l)),
        Q::Reads(o) => format!("{:?}", rec.reads(o)),
    }
}

/// The single-threaded answers on a fresh record, with its `audit_reads`
/// delta and its `bytes()` after.
fn reference() -> (Vec<String>, u64, usize) {
    with_run(|sm, rec, toks| {
        let qs = questions(sm, rec, toks);
        let before = rec.audit_reads();
        let answers: Vec<String> = qs.iter().map(|&q| answer(sm, rec, q)).collect();
        (answers, rec.audit_reads() - before, rec.bytes())
    })
}

/// [cpp.replace] and the rest: `THREADS` threads ask every question of a
/// fresh record at once, each starting at a different question (the
/// first ones racing to build the indexes, `OnceLock::get_or_init`
/// publishing exactly one build); every answer equals the single-threaded
/// one. The read counter counts every call, and `bytes()` (which counts
/// the indexes built) is the single-threaded record's.
#[test]
fn concurrent_answers_equal_single_threaded() {
    let (want, reads_one, bytes_one) = reference();
    // Every place and every refusal is among the answers.
    for k in ["File", "Arg {", "Body {"] {
        assert!(want.iter().any(|a| a.contains(&format!("place: {k}"))), "no {k}");
    }
    for e in [
        NoWritten::Mixed,
        NoWritten::Made,
        NoWritten::NotAFile,
        NoWritten::Directive,
        NoWritten::Regrouped,
        NoWritten::Unknown,
    ] {
        assert!(want.contains(&format!("{:?}", Err::<Written, _>(e))), "no {e:?}");
    }
    // Several fresh records: the first queries race each time.
    for round in 0..4 {
        with_run(|sm, rec, toks| {
            let qs = questions(sm, rec, toks);
            assert_eq!(qs.len(), want.len());
            let before = rec.audit_reads();
            let start = Barrier::new(THREADS);
            let got: Vec<Vec<(usize, String)>> = std::thread::scope(|s| {
                let handles: Vec<_> = (0..THREADS)
                    .map(|t| {
                        let (qs, start) = (&qs, &start);
                        s.spawn(move || {
                            start.wait();
                            // Thread 0..3 start at the first questions (the
                            // index builds); the others start further in.
                            let first = if t < THREADS / 2 { 0 } else { t * qs.len() / THREADS };
                            (0..qs.len())
                                .map(|k| (first + k) % qs.len())
                                .map(|i| (i, answer(sm, rec, qs[i])))
                                .collect()
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });
            for (t, answers) in got.iter().enumerate() {
                assert_eq!(answers.len(), want.len());
                for (i, a) in answers {
                    assert_eq!(a, &want[*i], "round {round}, thread {t}, {:?}", qs[*i]);
                }
            }
            assert_eq!(rec.audit_reads() - before, reads_one * THREADS as u64);
            assert_eq!(rec.bytes(), bytes_one);
        });
    }
}

/// Queries made while the record grows build its indexes early; recording
/// drops an index when its tables grow, so the answers after the run are
/// the ones of a record never queried before its end.
#[test]
fn queries_while_recording() {
    let (want, _, _) = reference();
    let probe = |sm: &SourceManager, rec: &PpRecord, toks: &[Span]| {
        let n = toks.len();
        let last = toks[n - 1];
        let _ = rec.written_range(sm, last);
        let _ = rec.written_range(sm, Span::new(toks[n.saturating_sub(3)].lo, last.hi));
        let _ = rec.cond_at(sm, last.lo);
        for c in 0..rec.conds().len() {
            let _ = rec.reads(CondIx::from_index(c));
        }
        for l in 0..rec.line_directives().len() as u32 {
            let _ = rec.reads(ReadOwner::Line(l));
        }
    };
    with_run_probed(probe, |sm, rec, toks| {
        let qs = questions(sm, rec, toks);
        for (q, w) in qs.iter().zip(&want) {
            assert_eq!(&answer(sm, rec, *q), w, "{q:?}");
        }
    });
}
