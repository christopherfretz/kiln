//! The macro records through a real `.pch` prefix (WP-5043, spec/pp.md
//! "Fates", "Carried fates", "Written ranges"; spec/pch.md): a PCH built
//! recording carries the prefix's fate logs with its record, so every
//! query a refactoring client makes answers for `-include-pch h.pch` as
//! for `-include h.h`, keyed by `file:offset` (the two compiles number
//! locations apart): KM-1 `fates` / `fates_of_copy` / `fates_of_made`,
//! KM-2 `written_range`, KM-4 `carried` / `carried_at`, KM-5
//! `body_tokens`; and both records are complete with a clean F1 check.

use kiln_lex::{Interner, LexOptions, TokKind};
use kiln_pp::{Carried, DefIx, ExpIx, Fate, NoWritten, Place, PpRecord, Preprocessor, Written};
use kiln_source::{FileId, Loc, SourceManager, Span};

use super::{Capture, open};
use crate::SharedWriter;

/// The prefix: nested expansions, function-like macros whose arguments
/// are copied (twice, or not at all), `#` and `##`, `__VA_OPT__` taken and
/// not, the GNU comma, `#undef` and redefinition, `push_macro` /
/// `pop_macro`, a condition reading macros, and expansions in its last
/// line, the last from an argument (the prefix's last delivered run).
const H: &str = "\
#define ID(x) x
#define TWICE(x) x + x
#define DROP(x) 0
#define STR(x) #x
#define XSTR(x) STR(x)
#define CAT(a, b) a##b
#define OUTER(x) ID(TWICE(x))
#define V(f, ...) f(0 __VA_OPT__(,) __VA_ARGS__)
#define G(f, ...) f(1, ## __VA_ARGS__)
#define K 1
int add(int, int);
int add1(int);
int h1 = OUTER(K) + DROP(K);
const char *h2 = XSTR(CAT(a, b));
int CAT(h, 3) = V(add, ID(2)) + V(add1) + G(add, 4) + G(add1);
#undef K
#define K 2
#pragma push_macro(\"K\")
#undef K
#define K 3
int h4 = K;
#pragma pop_macro(\"K\")
#if K == 2 && defined(TWICE)
int h5 = ID(K) + TWICE(ID(K));
#endif
int h6 = ID(TWICE(K)) ID(;)
";

/// The main file: the prefix's macros expanded again.
const USE: &str = "\
int m1 = OUTER(K) + ID(h5) + DROP(m1);
const char *m2 = STR(K) ;
int m3 = V(add, ID(1)) + CAT(h, 3) + G(add1);
";

/// Stable keys for the answers of one compile.
struct Keys<'a> {
    sm: &'a SourceManager,
    rec: &'a PpRecord,
}

fn base(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

impl Keys<'_> {
    /// `file:offset` for a file location; a macro location by its
    /// immediate spelling and its entry's expansion point. Scratch space
    /// is keyed without its offset: each compile fills it in its own order.
    fn loc(&self, l: Loc) -> String {
        if !l.is_valid() {
            return "-".into();
        }
        if l.is_file() {
            return self.sm.offset_of(l).map_or_else(
                || format!("?{}", l.to_raw()),
                |(f, off)| match base(self.sm.file_name(f)) {
                    "<scratch space>" => "<scratch>".into(),
                    name => format!("{name}:{off}"),
                },
            );
        }
        match self.sm.expansion_info(l) {
            Some(x) => format!(
                "({}@{})",
                self.loc(self.sm.immediate_spelling_loc(l)),
                self.loc(x.expansion.lo)
            ),
            None => "?macro".into(),
        }
    }

    fn exp(&self, e: ExpIx) -> String {
        format!("e{}={}", e.index(), self.loc(self.rec.exps()[e.index()].name))
    }

    fn def(&self, d: DefIx) -> String {
        format!("d{}={}", d.index(), self.loc(self.rec.defs()[d.index()].hash))
    }

    fn fate(&self, f: Fate) -> String {
        match f {
            Fate::Delivered { at } => format!("delivered {}", self.loc(at)),
            Fate::Stringized { made } => format!("stringized {}", self.loc(made)),
            Fate::Pasted { made } => format!("pasted {}", self.loc(made)),
            Fate::Dropped { exp, arg } => format!("dropped {} {arg:?}", self.exp(exp)),
            Fate::Invoked { exp } => format!("invoked {}", self.exp(exp)),
            Fate::Directive { exp } => {
                format!("directive {}", exp.map_or_else(|| "-".into(), |e| self.exp(e)))
            }
            Fate::Unrecorded => "unrecorded".into(),
        }
    }

    fn carried(&self, c: Carried) -> String {
        match c {
            Carried::Delivered { first, count } => {
                format!("delivered {} {count}", self.loc(first))
            }
            Carried::Empty => "empty".into(),
            Carried::Dropped { exp } => format!("dropped {}", self.exp(exp)),
            Carried::Stringized { made } => format!("stringized {}", self.loc(made)),
            Carried::Pasted { made } => format!("pasted {}", self.loc(made)),
            Carried::Forwarded { exp, arg, first } => format!(
                "forwarded {} a{arg} {}",
                self.exp(exp),
                first.map_or_else(|| "-".into(), |l| self.loc(l))
            ),
            Carried::Invoked { exp } => format!("invoked {}", self.exp(exp)),
            Carried::Directive { exp } => format!("directive {}", self.exp(exp)),
            Carried::Unrecorded => "unrecorded".into(),
        }
    }

    fn written(&self, w: Result<Written, NoWritten>) -> String {
        match w {
            Ok(w) => {
                let place = match w.place {
                    Place::File => "file".into(),
                    Place::Arg { exp, arg } => format!("arg {} a{arg}", self.exp(exp)),
                    Place::Body { def, toks } => format!("body {} {toks:?}", self.def(def)),
                };
                format!("{}:{}..{} {place}", base(self.sm.file_name(w.file)), w.lo, w.hi)
            }
            Err(e) => format!("{e:?}"),
        }
    }
}

/// The file named `name` and a location of the range its tokens were
/// read in (a recorded expansion's name in it, else a received token).
fn file_anchor(sm: &SourceManager, rec: &PpRecord, got: &[Loc], name: &str) -> (FileId, Loc) {
    let f = sm.file_ids().find(|&f| base(sm.file_name(f)) == name).expect(name);
    let in_f = |l: &Loc| l.is_file() && sm.offset_of(*l).is_some_and(|(g, _)| g == f);
    let anchor = rec.exps().iter().map(|x| x.name).chain(got.iter().copied()).find(in_f);
    (f, anchor.expect("a location in the file"))
}

/// Every answer of the record of one compile, keyed: `got` are the tokens
/// the client received in this run, `tail` how many of them (the last)
/// were read after the prefix.
#[allow(clippy::too_many_lines)]
fn answers(sm: &SourceManager, interner: &Interner, rec: &PpRecord, got: &[Loc]) -> Vec<String> {
    let k = Keys { sm, rec };
    let mut out = vec![format!("gaps {:?} why {:?}", rec.gaps(), rec.restored_why())];
    let lex = LexOptions::default();
    let end = |l: Loc| kiln_lex::token_end(sm, interner, l, lex).unwrap_or(l);
    let mut copies: Vec<Loc> = Vec::new();
    for name in ["h.h", "use.cpp"] {
        let (f, anchor) = file_anchor(sm, rec, got, name);
        let text = sm.text(f).to_owned();
        let at = |o: usize| sm.loc_in_range_of(anchor, u32::try_from(o).unwrap()).unwrap();
        let (mut pos, mut prev) = (0usize, None::<Loc>);
        while pos < text.len() {
            if text.as_bytes()[pos].is_ascii_whitespace() {
                pos += 1;
                continue;
            }
            let lo = at(pos);
            let Some(hi) = kiln_lex::token_end(sm, interner, lo, lex) else {
                pos += 1;
                continue;
            };
            let fates: Vec<_> = rec.fates(sm, lo).collect();
            for (e, f) in &fates {
                if let Fate::Delivered { at } = f
                    && at.is_macro()
                {
                    copies.push(*at);
                }
                let e = e.map_or_else(|| "-".into(), |e| k.exp(e));
                out.push(format!("fate {} {e} {}", k.loc(lo), k.fate(*f)));
            }
            let one = rec.written_range(sm, Span::new(lo, hi));
            out.push(format!("written {} {}", k.loc(lo), k.written(one)));
            if let Some(p) = prev {
                let two = rec.written_range(sm, Span::new(p, hi));
                out.push(format!("written {}..{} {}", k.loc(p), k.loc(hi), k.written(two)));
            }
            prev = Some(lo);
            pos += sm.same_entry_distance(lo, hi).unwrap() as usize;
        }
    }
    // The copies: every delivered one (prefix and main), and what the
    // main file's expansions gave (a made token is no file token's
    // delivery; the prefix's were received when the PCH was built).
    let in_use = |l: &Loc| {
        sm.offset_of(sm.expansion_loc(*l)).is_some_and(|(f, _)| base(sm.file_name(f)) == "use.cpp")
    };
    copies.extend(got.iter().copied().filter(|l| l.is_macro() && in_use(l)));
    let mut keyed: Vec<(String, Loc)> = copies.iter().map(|&l| (k.loc(l), l)).collect();
    keyed.sort();
    keyed.dedup_by(|a, b| a.0 == b.0);
    for (key, l) in &keyed {
        let copy: Vec<_> = rec.fates_of_copy(sm, *l).map(|f| k.fate(f)).collect();
        let made: Vec<_> = rec.fates_of_made(sm, *l).map(|f| k.fate(f)).collect();
        let w = k.written(rec.written_range(sm, Span::new(*l, end(*l))));
        out.push(format!("copy {key} {copy:?} made {made:?} written {w}"));
    }
    for (i, d) in rec.defs().iter().enumerate() {
        let di = DefIx::from_index(i);
        let name = interner.as_str(d.def.name());
        for tok in rec.carried_positions(di) {
            for (e, c) in rec.carried(sm, di, tok) {
                assert_eq!(rec.carried_at(sm, di, tok, e), Some(c));
                out.push(format!(
                    "carried {name} {} t{tok} {} {}",
                    k.def(di),
                    k.exp(e),
                    k.carried(c)
                ));
            }
        }
        let n = u32::try_from(d.def.body().len()).unwrap();
        if n > 0 && rec.body_tokens(sm, di, 0, 0).is_some() {
            for t in 0..n {
                let w = rec.body_tokens(sm, di, t, t).map(|w| k.written(Ok(w)));
                out.push(format!("body {name} {} t{t} {w:?}", k.def(di)));
            }
            let w = rec.body_tokens(sm, di, 0, n - 1).map(|w| k.written(Ok(w)));
            out.push(format!("body {name} {} all {w:?}", k.def(di)));
        }
    }
    let c = rec.check_fates(sm, got);
    assert!(c.mismatches.is_empty() && c.carried.mismatches.is_empty(), "{c:?}");
    assert_eq!((c.unrecorded, c.carried.unrecorded), (0, 0), "{c:?}");
    assert!(c.carried.forward_dangling == 0 && c.carried.forward_cycles == 0, "{c:?}");
    out.push(format!("carried-check entries {}", c.carried.entries));
    out
}

/// The tokens a client receives (the parser's stream, without parsing).
fn received(pp: &mut Preprocessor<'_, '_>) -> Vec<Loc> {
    let mut v = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            return v;
        }
        v.push(t.span.lo);
    }
}

/// `args` parsed as `kiln++`'s, and the syntax job of `path` built from
/// them, handed to `f`.
fn with_job<R>(
    words: &[&str],
    path: &str,
    f: impl FnOnce(&crate::syntax_cmd::SyntaxJob<'_>, &crate::args::Args, &Capture) -> R,
) -> R {
    let parsed =
        crate::args::Args::parse_as("kiln++", &words.iter().map(|&s| s.into()).collect::<Vec<_>>());
    let drv_sm = SourceManager::new();
    let diag_opts = crate::diag_options(&parsed);
    let err = Capture::default();
    let drv = crate::make_engine(&drv_sm, &diag_opts, SharedWriter::new(err.clone()), None);
    let tc = crate::toolchain_of(&parsed, &drv);
    let std = crate::input_std(&parsed, crate::args::Lang::Cxx).unwrap();
    let in_refs: Vec<&crate::args::Input> = parsed.inputs.iter().collect();
    let args = if words.contains(&"-include-pch") {
        crate::pch::consumer(&parsed, &tc, &in_refs, &diag_opts, &SharedWriter::new(err.clone()))
            .expect("pch consumer")
            .expect("pch args")
    } else {
        parsed
    };
    let sjob = crate::syntax_cmd::SyntaxJob(crate::pp_cmd::Job {
        args: &args,
        toolchain: &tc,
        std,
        path,
        stdin_text: None,
        diag_opts: &diag_opts,
        stderr: SharedWriter::new(err.clone()),
        asm: false,
    });
    f(&sjob, &args, &err)
}

/// The answers of `-include h.h use.cpp`.
fn include_answers(h: &str, use_s: &str) -> (Vec<String>, usize) {
    let argv = ["-std=c++20", "-fkiln-pp-record", "-fsyntax-only", "-include", h, use_s];
    with_job(&argv, use_s, |sjob, _, err| {
        let sm = SourceManager::new();
        let interner = Interner::new();
        let diag_opts = crate::diag_options(sjob.0.args);
        let engine = crate::make_engine(&sm, &diag_opts, SharedWriter::new(err.clone()), None);
        let inputs = sjob.0.pp_inputs(&sm, &engine).expect("pp inputs");
        let (mut pp, _deps) =
            sjob.0.build_preprocessor(&sm, &engine, &interner, inputs, true).expect("pp");
        let got = received(&mut pp);
        assert_eq!(engine.error_count(), 0, "{}", err.text());
        (answers(&sm, &interner, pp.record().expect("recording"), &got), got.len())
    })
}

/// The answers of `-include-pch h.pch use.cpp`, the snapshot restored.
fn pch_answers(pch: &str, use_s: &str) -> (Vec<String>, usize) {
    let argv = ["-std=c++20", "-fkiln-pp-record", "-fsyntax-only", "-include-pch", pch, use_s];
    with_job(&argv, use_s, |sjob, args, err| {
        let snap = args.pch.snapshot_use.as_ref().expect("snapshot must match consumer flags");
        let (sm, interner, mut restore) = open(snap).expect("open snapshot");
        let diag_opts = crate::diag_options(args);
        let mut engine = crate::make_engine(&sm, &diag_opts, SharedWriter::new(err.clone()), None);
        engine.snap_restore(&mut restore.reader).expect("restore diag engine");
        let inputs = sjob.0.pp_inputs(&sm, &engine).expect("pp inputs");
        let target = sjob.target(&engine).expect("target");
        let (_sema, mut pp, _deps, _popts) = sjob
            .0
            .restore_front(&sm, &engine, &interner, inputs, &mut restore, &target, || {
                sjob.parse_options()
            })
            .expect("restore_front");
        let got = received(&mut pp);
        assert_eq!(engine.error_count(), 0, "{}", err.text());
        (answers(&sm, &interner, pp.record().expect("recording"), &got), got.len())
    })
}

#[test]
fn macro_records_through_a_real_pch_prefix_answer_as_include() {
    let d = std::env::temp_dir().join(format!("kiln-wp5043-pch-records-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let (h_path, pch_path, use_path) = (d.join("h.h"), d.join("h.pch"), d.join("use.cpp"));
    std::fs::write(&h_path, H).unwrap();
    std::fs::write(&use_path, USE).unwrap();
    let (h_s, pch_s, use_s) = (
        h_path.to_str().unwrap().to_owned(),
        pch_path.to_str().unwrap().to_owned(),
        use_path.to_str().unwrap().to_owned(),
    );
    let (live, all) = include_answers(&h_s, &use_s);

    let prod_err = Capture::default();
    let prod_rc = crate::run_as(
        "kiln++",
        &["-std=c++20", "-fkiln-pp-record", "-x", "c++-header", &h_s, "-o", &pch_s]
            .map(String::from),
        crate::Io {
            stdout: Box::new(Capture::default()),
            stderr: SharedWriter::new(prod_err.clone()),
            stdin: Box::new(std::io::empty()),
        },
    );
    assert_eq!(prod_rc, 0, "{}", prod_err.text());
    let (restored, tail) = pch_answers(&pch_s, &use_s);
    assert!(tail > 20 && all > tail + 60, "{tail} of {all}");

    assert_eq!(live[0], "gaps RecordFlags(0) why RestoredWhy(0)");
    // Every kind of answer is exercised, through the prefix and after it.
    for what in [
        "fate h.h:",
        " delivered (",
        " stringized ",
        " pasted ",
        " dropped ",
        " invoked ",
        " directive ",
        "written h.h:",
        "written use.cpp:",
        "copy (",
        "carried TWICE ",
        "carried CAT ",
        "carried V ",
        "carried G ",
        "body OUTER ",
        "forwarded ",
        " empty",
    ] {
        assert!(live.iter().any(|l| l.contains(what)), "{what}:\n{}", live.join("\n"));
    }
    for (i, (a, b)) in live.iter().zip(&restored).enumerate() {
        assert_eq!(a, b, "answer {i} differs: -include vs -include-pch");
    }
    assert_eq!(live.len(), restored.len());
    let _ = std::fs::remove_dir_all(&d);
}

fn extract_invalid_paste_operands(sm: &SourceManager, rec: &PpRecord) -> (String, String, String) {
    use kiln_pp::{MadeKind, Origin};

    let invs: Vec<Loc> = rec
        .mades()
        .filter(|&b| rec.made(sm, b).is_some_and(|m| m.kind == MadeKind::InvalidPaste))
        .collect();
    assert_eq!(invs.len(), 1, "expected exactly 1 InvalidPaste entry");
    let row = rec.invalid_paste_row(sm, invs[0]).expect("paired invalid Paste row");
    assert_eq!(row.kind, MadeKind::Paste);
    assert!(row.invalid);
    assert_eq!(row.operands.len(), 2);
    assert!(matches!(rec.origin(sm, row.operands[0]), Origin::Body { .. }));
    let left_text = rec.made_text(sm, row.base).unwrap().to_owned();
    let Origin::Arg { exp, arg: 0, .. } = rec.origin(sm, row.operands[1]) else {
        panic!("expected right operand Origin::Arg");
    };
    let a = rec.args(exp).next().expect("arg 0");
    let (f, lo) = sm.offset_of(sm.spelling_loc(a.span.lo)).unwrap();
    let (_, hi) = sm.offset_of(sm.spelling_loc(a.span.hi)).unwrap();
    let arg_slice = sm.text(f)[lo as usize..hi as usize].to_owned();
    let (rf, ro) = sm.offset_of(sm.spelling_loc(row.operands[1])).unwrap();
    let rhs_tok = sm.text(rf)[ro as usize..ro as usize + 2].to_owned();
    (left_text, rhs_tok, arg_slice)
}

/// WP-5496 (10): `PpRecord::invalid_paste_row` through a real PCH snapshot
/// whose prefix defines the pasting macro and whose main file triggers the
/// failing paste matches `-include`.
#[test]
fn invalid_paste_row_through_real_pch_snapshot_matches_include() {
    let d =
        std::env::temp_dir().join(format!("kiln-wp5496-pch-invalid-paste-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let (h_path, pch_path, use_path) = (d.join("h.h"), d.join("h.pch"), d.join("use.cpp"));
    std::fs::write(
        &h_path,
        "#define DROP(...)\n\
         #define USE(x) DROP(prefix_ ## x) x\n",
    )
    .unwrap();
    std::fs::write(
        &use_path,
        "namespace n { struct X {}; }\n\
         using T = USE(::n::X);\n",
    )
    .unwrap();
    let (h_s, pch_s, use_s) = (
        h_path.to_str().unwrap().to_owned(),
        pch_path.to_str().unwrap().to_owned(),
        use_path.to_str().unwrap().to_owned(),
    );

    let prod_err = Capture::default();
    let prod_rc = crate::run_as(
        "kiln++",
        &[
            "-std=c++20",
            "--target=aarch64-unknown-linux-gnu",
            "-fkiln-pp-record",
            "-fkiln-pch-snapshot=write",
            "-x",
            "c++-header",
            &h_s,
            "-o",
            &pch_s,
        ]
        .map(String::from),
        crate::Io {
            stdout: Box::new(Capture::default()),
            stderr: SharedWriter::new(prod_err.clone()),
            stdin: Box::new(std::io::empty()),
        },
    );
    assert_eq!(prod_rc, 0, "{}", prod_err.text());

    // Fresh `-include h.h use.cpp`.
    let inc_argv = [
        "-std=c++20",
        "--target=aarch64-unknown-linux-gnu",
        "-fkiln-pp-record",
        "-fsyntax-only",
        "-include",
        &h_s,
        &use_s,
    ];
    let live = with_job(&inc_argv, &use_s, |sjob, _, err| {
        let sm = SourceManager::new();
        let interner = Interner::new();
        let diag_opts = crate::diag_options(sjob.0.args);
        let engine = crate::make_engine(&sm, &diag_opts, SharedWriter::new(err.clone()), None);
        let inputs = sjob.0.pp_inputs(&sm, &engine).expect("pp inputs");
        let (mut pp, _deps) =
            sjob.0.build_preprocessor(&sm, &engine, &interner, inputs, true).expect("pp");
        let _ = received(&mut pp);
        assert_eq!(engine.error_count(), 1, "{}", err.text());
        extract_invalid_paste_operands(&sm, pp.record().expect("recording"))
    });

    // Restored `-include-pch h.pch use.cpp`.
    let pch_argv = [
        "-std=c++20",
        "--target=aarch64-unknown-linux-gnu",
        "-fkiln-pp-record",
        "-fkiln-pch-snapshot=load",
        "-fsyntax-only",
        "-include-pch",
        &pch_s,
        &use_s,
    ];
    let restored = with_job(&pch_argv, &use_s, |sjob, args, err| {
        let snap = args.pch.snapshot_use.as_ref().expect("snapshot must match consumer flags");
        let (sm, interner, mut restore) = open(snap).expect("open snapshot");
        let diag_opts = crate::diag_options(args);
        let mut engine = crate::make_engine(&sm, &diag_opts, SharedWriter::new(err.clone()), None);
        engine.snap_restore(&mut restore.reader).expect("restore diag engine");
        let inputs = sjob.0.pp_inputs(&sm, &engine).expect("pp inputs");
        let target = sjob.target(&engine).expect("target");
        let (_sema, mut pp, _deps, _popts) = sjob
            .0
            .restore_front(&sm, &engine, &interner, inputs, &mut restore, &target, || {
                sjob.parse_options()
            })
            .expect("restore_front");
        let _ = received(&mut pp);
        assert_eq!(engine.error_count(), 1, "{}", err.text());
        extract_invalid_paste_operands(&sm, pp.record().expect("recording"))
    });

    assert_eq!(live, ("prefix_".to_owned(), "::".to_owned(), "::n::X".to_owned()));
    assert_eq!(restored, live);
    let _ = std::fs::remove_dir_all(&d);
}
