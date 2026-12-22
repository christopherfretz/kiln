//! Carried fates (spec/pp.md "Carried fates"; KM-4): for a parameter use
//! or the first operand of a `##` chain, what became of the first token
//! it put into each expansion, checked against the tokens the client
//! received (C1-C3) and through every forward chain ([cpp.subst],
//! [cpp.stringize], [cpp.concat], [cpp.rescan], [cpp.cond], [cpp.pragma.op]).

mod common;

use common::PREDEFINES;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, Std, TokKind};
use kiln_pp::{
    Carried, ClangCompat, ClangFeatures, DefIx, DeliveredBefore, ExpIx, Fate, MemoryResolver,
    Origin, PpOptions, PpRecord, PpRecordScope, PredefConfig, Preprocessor, RecordCarry,
    RecordFlags, build_predefines,
};
use kiln_snap::{Reader, Writer, from_bytes, to_bytes};
use kiln_source::{Loc, SourceManager};

struct Run<'a> {
    sm: &'a SourceManager,
    interner: &'a Interner,
    rec: &'a PpRecord,
    seen: &'a [Loc],
}

impl Run<'_> {
    /// The last definition named `name`.
    fn def(&self, name: &str) -> DefIx {
        let i = self
            .rec
            .defs()
            .iter()
            .rposition(|d| self.interner.as_str(d.def.name()) == name)
            .unwrap_or_else(|| panic!("no definition of {name}"));
        DefIx::from_index(i)
    }

    fn carried(&self, name: &str, tok: u32) -> Vec<(ExpIx, Carried)> {
        self.rec.carried(self.sm, self.def(name), tok).collect()
    }

    fn kinds(&self, name: &str, tok: u32) -> Vec<String> {
        self.carried(name, tok).iter().map(|&(_, c)| self.show(c)).collect()
    }

    /// `c` with its expansion's macro name and the spelling of `first`.
    fn show(&self, c: Carried) -> String {
        let name = |e: ExpIx| {
            let d = self.rec.exps()[e.index()].def;
            self.interner.as_str(self.rec.defs()[d.index()].def.name()).to_owned()
        };
        match c {
            Carried::Delivered { first, count } => {
                format!("delivered {} {count}", self.text(first))
            }
            Carried::Empty => "empty".into(),
            Carried::Dropped { exp } => format!("dropped {}", name(exp)),
            Carried::Stringized { .. } => "stringized".into(),
            Carried::Pasted { .. } => "pasted".into(),
            Carried::Forwarded { exp, arg, first } => {
                let first = first.map_or_else(|| "-".to_owned(), |l| self.text(l));
                format!("forwarded {} a{arg} {first}", name(exp))
            }
            Carried::Invoked { exp } => format!("invoked {}", name(exp)),
            Carried::Directive { exp } => format!("directive {}", name(exp)),
            Carried::Unrecorded => "unrecorded".into(),
        }
    }

    /// The spelling of the token at `l` (up to white space or a
    /// punctuator boundary).
    fn text(&self, l: Loc) -> String {
        let at = self.sm.spelling_loc(l);
        let (file, off) = self.sm.offset_of(at).expect("a file location");
        let rest = &self.sm.text(file)[off as usize..];
        let word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let len = if rest.starts_with(word) {
            rest.find(|ch| !word(ch)).unwrap_or(rest.len())
        } else {
            1
        };
        rest[..len].to_owned()
    }

    /// KM-1 `fates` of body token `tok` of the last definition of `name`,
    /// at its written place (`body_tokens`).
    fn body_fates(&self, name: &str, tok: u32) -> Vec<(Option<ExpIx>, Fate)> {
        let w = self.rec.body_tokens(self.sm, self.def(name), tok, tok).expect("written body");
        self.rec.fates(self.sm, self.sm.loc(w.file, w.lo)).collect()
    }

    /// The expansions of the last definition of `name`, in order.
    fn exps_of(&self, name: &str) -> Vec<ExpIx> {
        let d = self.def(name);
        let exps = self.rec.exps().iter().enumerate();
        exps.filter(|(_, e)| e.def == d).map(|(i, _)| ExpIx::from_index(i)).collect()
    }

    /// The spelling of the token received just before the one received
    /// at `at`.
    fn received_before(&self, at: Loc) -> String {
        let i = self.seen.iter().position(|&l| l == at).expect("received");
        self.text(self.seen[i - 1])
    }

    /// C1-C3 and the forward chains hold, nothing is unrecorded.
    fn check(&self, what: &str) {
        let c = self.rec.check_fates(self.sm, self.seen);
        assert!(c.mismatches.is_empty(), "{what}: {c:?}");
        let k = &c.carried;
        assert!(k.mismatches.is_empty(), "{what}: {k:?}");
        assert_eq!(
            (k.unrecorded, k.forward_dangling, k.forward_cycles),
            (0, 0, 0),
            "{what}: {k:?}"
        );
    }
}

fn with<R>(src: &str, f: impl FnOnce(&Run<'_>) -> R) -> R {
    with_compat(src, None, f)
}

/// [`with`], with the predefines and feature answers of the clang
/// compatibility level `compat` when given.
fn with_compat<R>(src: &str, compat: Option<ClangCompat>, f: impl FnOnce(&Run<'_>) -> R) -> R {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    if let Some(compat) = compat {
        let mut cfg = PredefConfig::new(true);
        cfg.clang_compat = compat;
        opts.predefines = build_predefines(PREDEFINES, &cfg, &[]);
    } else {
        PREDEFINES.clone_into(&mut opts.predefines);
    }
    opts.pp_record = true;
    opts.pp_record_scope = PpRecordScope::Full;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(MemoryResolver::new()));
    if let Some(compat) = compat {
        let features = ClangFeatures::new("aarch64-unknown-linux-gnu", Std::Cxx26, &[]).unwrap();
        pp.set_feature_queries(Box::new(features.with_compat(compat)));
    }
    pp.enter_main_file(main);
    let seen = drain(&mut pp);
    let rec = pp.record().expect("recording is on");
    f(&Run { sm: &sm, interner: &interner, rec, seen: &seen })
}

fn drain(pp: &mut Preprocessor<'_, '_>) -> Vec<Loc> {
    let mut seen = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        seen.push(t.span.lo);
    }
    seen
}

/// A plain parameter use: the first received token and how many came
/// from the position; a parameter used twice is two positions.
#[test]
fn plain_use_and_twice() {
    let src = "#define P(x) [x]\n#define TWICE(x) x + x\nP(a b) TWICE(c d)\n";
    with(src, |r| {
        r.check("plain");
        assert_eq!(r.kinds("P", 1), ["delivered a 2"]);
        assert_eq!(r.kinds("TWICE", 0), ["delivered c 2"]);
        assert_eq!(r.kinds("TWICE", 2), ["delivered c 2"]);
        let (one, two) = (r.carried("TWICE", 0), r.carried("TWICE", 2));
        assert_ne!(one, two, "each use has its own copy");
        // Not a position: the `[` of `P`'s body, the `+` of TWICE.
        assert!(r.carried("P", 0).is_empty() && r.carried("TWICE", 1).is_empty());
        assert_eq!(r.rec.carried_positions(r.def("TWICE")), [0, 2]);
    });
}

/// A paste chain answers at its first operand only; a many-token
/// argument starts with a copied, unjoined token; an object-like chain.
#[test]
fn paste_first_operand() {
    let src = "#define CAT(a, b) a ## b\n#define PRE(x) pre ## x ## _t\n#define OBJ a ## b\n\
CAT(x, y) CAT(p q, r) PRE(z) OBJ CAT(, y) CAT(m,)\n";
    with(src, |r| {
        r.check("paste");
        assert_eq!(r.kinds("CAT", 0), ["pasted", "delivered p 1", "empty", "delivered m 1"]);
        assert_eq!(r.kinds("CAT", 2), ["pasted", "pasted", "delivered y 1", "empty"]);
        assert_eq!(r.rec.carried_positions(r.def("PRE")), [0, 2]);
        assert_eq!(r.kinds("PRE", 0), ["pasted"]);
        assert_eq!(r.kinds("PRE", 2), ["pasted"]);
        assert!(r.carried("PRE", 4).is_empty(), "only the chain's first operand counts");
        assert_eq!(r.kinds("OBJ", 0), ["pasted"]);
    });
}

/// `#x` is stringized, an empty argument too; `#__VA_OPT__( )` stringizes
/// its copies.
#[test]
fn stringized() {
    let src = "#define S(x) #x\n#define SV(...) #__VA_OPT__(<__VA_ARGS__>)\nS(a b) S() SV(c)\n";
    with(src, |r| {
        r.check("stringized");
        assert_eq!(r.kinds("S", 1), ["stringized", "stringized"]);
        assert_eq!(r.kinds("SV", 4), ["stringized"]);
    });
}

/// An empty argument, one that pre-expands to nothing, an omitted
/// variadic argument.
#[test]
fn empty() {
    let src = "#define E\n#define P(x) [x]\n#define V(a, ...) a __VA_ARGS__ ;\nP() P(E) V(1)\n";
    with(src, |r| {
        r.check("empty");
        assert_eq!(r.kinds("P", 1), ["empty", "empty"]);
        assert_eq!(r.kinds("V", 1), ["empty"]);
    });
}

/// Forwarded into a nested invocation in the body, into an outer
/// invocation's pre-expanded argument, and dropped by an unused
/// parameter; re-querying the forwarded argument's uses ends in other
/// answers.
#[test]
fn forwarded() {
    let src = "#define ID(x) x\n#define FWD(x) ID(x)\n#define P(x) [x]\n#define IGN(x)\n\
#define FI(x) IGN(x)\nFWD(k) ID(P(a)) FI(q)\n";
    with(src, |r| {
        r.check("forwarded");
        assert_eq!(r.kinds("FWD", 2), ["forwarded ID a0 k"]);
        assert_eq!(r.kinds("P", 1), ["forwarded ID a0 a"]);
        assert_eq!(r.kinds("FI", 2), ["dropped IGN"]);
        // One level at a time: `FWD`'s `ID` answers for the copy of `k`.
        let Carried::Forwarded { exp, .. } = r.carried("FWD", 2)[0].1 else { unreachable!() };
        let id = r.carried("ID", 0);
        let inner = id.iter().find(|x| x.0 == exp).expect("ID's entry");
        assert_eq!(r.show(inner.1), "delivered k 1");
        // `carried_at` answers the same entry alone, and nothing for an
        // expansion of another definition or a token that is no position.
        assert_eq!(r.rec.carried_at(r.sm, r.def("ID"), 0, exp), Some(inner.1));
        let fwd = r.carried("FWD", 2)[0].0;
        assert_eq!(r.rec.carried_at(r.sm, r.def("ID"), 0, fwd), None);
        assert_eq!(r.rec.carried_at(r.sm, r.def("FWD"), 0, fwd), None);
    });
}

/// F2 (WP-5024 r2): forwarded mid-argument, `F(x)` -> `G(1 + x)`. The
/// forwarded argument's own answer is its first token, the `1`; `first`
/// is the copy of `x`'s token in that argument, and its fates are where an
/// insertion in front of `x` goes: before the `a` the client received.
#[test]
fn forwarded_mid_argument() {
    let src = "#define G(y) (y)\n#define F(x) G(1 + x)\nint a = 2;\nint v = F(a);\n";
    with(src, |r| {
        r.check("mid-argument");
        assert_eq!(r.kinds("F", 4), ["forwarded G a0 a"]);
        let (f, c) = r.carried("F", 4)[0];
        let Carried::Forwarded { exp, arg: 0, first: Some(first) } = c else { panic!("{c:?}") };
        // `first` is the copy of `x`'s token made for `F`, collected as
        // `G`'s argument's third token (not the `1`).
        assert!(first.is_macro());
        assert_eq!(r.text(first), "a");
        let Origin::Arg { exp: of, use_tok: 4, .. } = r.rec.origin(r.sm, first) else {
            panic!("{:?}", r.rec.origin(r.sm, first))
        };
        assert_eq!(of, f);
        let arg = r.rec.args(exp).next().expect("G's argument");
        assert_eq!(arg.toks.iter().position(|&t| t == first), Some(2));
        // Re-querying `G`'s `y` answers for the argument: its first token.
        let Some(Carried::Delivered { first: one, count: 3 }) =
            r.rec.carried_at(r.sm, r.def("G"), 1, exp)
        else {
            panic!("{:?}", r.rec.carried_at(r.sm, r.def("G"), 1, exp))
        };
        assert_eq!(r.text(one), "1");
        // `first`'s fates: delivered as the received `a`, after `1 +`.
        let fates: Vec<Fate> = r.rec.fates_of_copy(r.sm, first).collect();
        let [Fate::Delivered { at }] = fates[..] else { panic!("{fates:?}") };
        assert_eq!(r.text(at), "a");
        let i = r.seen.iter().position(|&l| l == at).expect("received");
        assert_eq!(r.seen.get(i - 2), Some(&one));
        // Not a copy: a file location, a made token.
        assert_eq!(r.rec.fates_of_copy(r.sm, r.seen[0]).len(), 0);
    });
}

/// A parameter used as a function-like macro's name is invoked on rescan;
/// its argument forwarded.
#[test]
fn invoked() {
    let src = "#define ID(x) x\n#define APPLY(f, v) f(v)\nAPPLY(ID, 1)\n";
    with(src, |r| {
        r.check("invoked");
        assert_eq!(r.kinds("APPLY", 0), ["invoked ID"]);
        assert_eq!(r.kinds("APPLY", 2), ["forwarded ID a0 1"]);
    });
}

/// Rescan turns the position's received tokens into a further expansion:
/// the parameter's raw tokens form a function-like macro's name and
/// arguments. The first token named the invocation: `Invoked`, no
/// `first`/`count`. When the first token is received, `count` also counts
/// the copies the rescan's invocation substituted (`2` comes through
/// `ID`'s parameter).
#[test]
fn rescan_expands_the_received_tokens() {
    let src =
        "#define ID(x) x\n#define RAW(x, y) x ## y\nRAW(ID(2),) RAW(p ID(2),) RAW(p ID(2) q,)\n";
    with(src, |r| {
        r.check("rescan");
        assert_eq!(
            r.kinds("RAW", 0),
            ["invoked ID", "delivered p 2", "delivered p 3"],
            "{:?}",
            r.carried("RAW", 0)
        );
    });
}

/// An expansion inside `#if`, and `_Pragma`'s operand.
#[test]
fn directive() {
    let src = "#define P2(x) x\n#define PR(x) _Pragma(x)\n#define PS(x) _Pragma(#x)\n\
#if P2(1)\nok\n#endif\nPR(\"GCC diagnostic push\") PS(GCC diagnostic pop)\n";
    with(src, |r| {
        r.check("directive");
        assert_eq!(r.kinds("P2", 0), ["directive P2"]);
        assert_eq!(r.kinds("PR", 2), ["directive _Pragma"]);
        assert_eq!(r.kinds("PS", 3), ["stringized"]);
    });
}

/// Variadic and `__VA_OPT__`: taken, taken but expanding to nothing, not
/// taken (`Dropped`), and the GNU comma kept or removed.
#[test]
fn variadic_and_va_opt() {
    let src = "#define E\n#define V(a, ...) a __VA_OPT__(: __VA_ARGS__)\n\
#define W(a, ...) <__VA_OPT__(a)>\n#define G(a, ...) g(a, ##__VA_ARGS__)\n\
V(1, 2) V(1) V(1, E) W(, x) W(y, z) W(y) G(1) G(1, 2)\n";
    with(src, |r| {
        r.check("variadic");
        // `V`: `__VA_ARGS__` at body index 4.
        assert_eq!(r.kinds("V", 4), ["delivered 2 1", "dropped V", "dropped V"]);
        // `W`: `a` inside `__VA_OPT__` (index 3), taken with an empty `a`.
        assert_eq!(r.kinds("W", 3), ["empty", "delivered y 1", "dropped W"]);
        // `G`: the `,` of `, ## __VA_ARGS__` (index 3), `__VA_ARGS__` (5).
        assert_eq!(r.rec.carried_positions(r.def("G")), [2, 3, 5]);
        assert_eq!(r.kinds("G", 3), ["dropped G", "delivered , 1"]);
        assert_eq!(r.kinds("G", 5), ["empty", "delivered 2 1"]);
    });
}

/// Two expansions of one definition with different fates.
#[test]
fn per_expansion() {
    let src = "#define ID(x) x\n#define T(x) x\nT(a) T(ID)(1) ID(T(b))\n";
    with(src, |r| {
        r.check("per expansion");
        assert_eq!(r.kinds("T", 0), ["delivered a 1", "invoked ID", "forwarded ID a0 b"]);
    });
}

/// Recursion and names painted blue are plain tokens.
#[test]
fn painted() {
    let src = "#define SELF(x) SELF(x) + x\n#define ID(x) x\nSELF(w) ID(ID)(v)\n";
    with(src, |r| {
        r.check("painted");
        assert_eq!(r.kinds("SELF", 2), ["delivered w 1"]);
        assert_eq!(r.kinds("SELF", 5), ["delivered w 1"]);
    });
}

/// A directive inside the arguments is not part of them.
#[test]
fn directive_inside_arguments() {
    let src = "#define P(x) [x]\nP(a\n#define B b\nB)\n";
    with(src, |r| {
        r.check("directive in arguments");
        assert_eq!(r.kinds("P", 1), ["delivered a 2"]);
    });
}

/// A record off answers nothing, and a `Structure` record too.
#[test]
fn structure_scope_is_empty() {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", "#define P(x) x\nP(a)\n".to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    opts.pp_record = true;
    opts.pp_record_scope = PpRecordScope::Structure;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.enter_main_file(main);
    drain(&mut pp);
    let rec = pp.record().unwrap();
    assert!(rec.carried_positions(DefIx::from_index(0)).is_empty());
    assert_eq!(rec.carried(&sm, DefIx::from_index(0), 0).len(), 0);
}

/// PCH round trip: the prefix's fate logs are carried (WP-5043), so the
/// record is complete and a prefix expansion whose first token was
/// delivered when the PCH was built answers `Delivered` as in the producer;
/// `check_fates`, given the consumer's tokens only, counts the deliveries in
/// the carried runs as received and is clean, with nothing unrecorded.
#[test]
fn pch_prefix_round_trip() {
    let prefix = "#define P(x) [x]\n#define CAT(a, b) a ## b\nP(h) CAT(u, v) P()\n";
    let main_src = "P(m) CAT(s, t)\n";
    let interner1 = Interner::new();
    let sm1 = SourceManager::new();
    let engine1 = DiagEngine::new(&sm1, &DiagOptions::default(), MemorySink::new());
    let mut opts1 = PpOptions::new(Std::Cxx26);
    PREDEFINES.clone_into(&mut opts1.predefines);
    opts1.pp_record = true;
    let mut pp1 = Preprocessor::new(&sm1, &engine1, &interner1, opts1);
    let pf = sm1.add_virtual("prefix.h", prefix.to_owned()).unwrap();
    pp1.enter_main_file(pf);
    drain(&mut pp1);
    pp1.end_main_file().unwrap();
    assert!(!pp1.record().unwrap().gaps().contains(RecordFlags::RESTORED));
    let mut w = Writer::new();
    pp1.snap_put(&mut w).unwrap();
    pp1.snap_put_record(&mut w);
    let (snap_pp, snap_i, snap_sm) = (w.into_bytes(), to_bytes(&interner1), to_bytes(&sm1));

    let interner: Interner = from_bytes(&snap_i).unwrap();
    let sm: SourceManager = from_bytes(&snap_sm).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    PREDEFINES.clone_into(&mut opts.predefines);
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    let mut r = Reader::new(&snap_pp);
    pp.snap_restore(&mut r).unwrap();
    assert_eq!(pp.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
    r.finish().unwrap();
    let mf = sm.add_virtual("t.cpp", main_src.to_owned()).unwrap();
    pp.enter_next_main_file(mf).unwrap();
    let seen = drain(&mut pp);
    let rec = pp.record().unwrap();
    assert!(rec.is_complete(), "{:?}", rec.gaps());
    let run = Run { sm: &sm, interner: &interner, rec, seen: &seen };
    assert_eq!(run.kinds("P", 1), ["delivered h 1", "empty", "delivered m 1"]);
    assert_eq!(run.kinds("CAT", 0), ["pasted", "pasted"]);
    let c = rec.check_fates(&sm, &seen);
    assert!(c.mismatches.is_empty() && c.carried.mismatches.is_empty(), "{c:?}");
    assert_eq!((c.unrecorded, c.carried.unrecorded), (0, 0), "{c:?}");
}

/// K-6 (a refactoring client asked): a replacement-list name that becomes
/// a namespace-opening name. `NS_BEGIN` is object-like with no `##`
/// chain, so it has no carried position and `carried` is empty for `llvm`
/// and `d`. Their fates are KM-1 `fates` of the written body token: one
/// `Delivered` per expansion of `NS_BEGIN`, in expansion order, each at
/// its own received location, mid-run after the body's `namespace`. The
/// record has no syntactic roles: "opens a namespace" is not a fate, and
/// an object-like name used once after `namespace` and once after `int`
/// has two `Delivered` fates like any other. A function-like `OPEN(n)`
/// has the parameter use as a carried position: one `Delivered` per
/// invocation, each the invocation's own argument token. `check_fates`
/// is clean at both clang compatibility levels.
#[test]
fn namespace_opening_body_names() {
    let begin = "#define NS_BEGIN namespace llvm { namespace d {\n#define NS_END } }\n";
    let one = format!("{begin}NS_BEGIN int a; NS_END\n");
    let three =
        format!("{begin}NS_BEGIN int a; NS_END\nNS_BEGIN int b; NS_END\nNS_BEGIN int c; NS_END\n");
    let mixed = "#define NAME d\n#define OPEN(n) namespace n {\nnamespace NAME { int e; }\n\
struct Q { int NAME; };\nOPEN(d) int f; }\nOPEN(llvm) int g; }\n";
    for compat in ClangCompat::ALL {
        for (src, n) in [(&one, 1), (&three, 3)] {
            with_compat(src, Some(compat), |r| {
                r.check("NS_BEGIN");
                let exps: Vec<_> = r.exps_of("NS_BEGIN").into_iter().map(Some).collect();
                assert_eq!(exps.len(), n);
                assert!(r.rec.carried_positions(r.def("NS_BEGIN")).is_empty());
                for (tok, name) in [(1, "llvm"), (4, "d")] {
                    assert!(r.carried("NS_BEGIN", tok).is_empty(), "{name}: not a position");
                    let fates = r.body_fates("NS_BEGIN", tok);
                    assert_eq!(fates.iter().map(|&(e, _)| e).collect::<Vec<_>>(), exps);
                    let mut ats: Vec<Loc> = fates
                        .iter()
                        .map(|&(_, f)| match f {
                            Fate::Delivered { at } => at,
                            other => panic!("{name}: {other:?}"),
                        })
                        .collect();
                    for &at in &ats {
                        assert_eq!(r.text(at), name);
                        assert_eq!(r.received_before(at), "namespace", "{name}");
                        assert_eq!(r.rec.delivered_before(r.sm, at), Some(DeliveredBefore::Run));
                    }
                    ats.dedup();
                    assert_eq!(ats.len(), n, "{name}: one received copy per expansion");
                }
            });
        }
        with_compat(mixed, Some(compat), |r| {
            r.check("mixed roles");
            assert!(r.rec.carried_positions(r.def("NAME")).is_empty());
            let roles: Vec<_> = r
                .body_fates("NAME", 0)
                .into_iter()
                .map(|(_, f)| match f {
                    Fate::Delivered { at } => (r.text(at), r.received_before(at)),
                    other => panic!("NAME: {other:?}"),
                })
                .collect();
            let want =
                [("d", "namespace"), ("d", "int")].map(|(a, b)| (a.to_owned(), b.to_owned()));
            assert_eq!(roles, want);
            assert_eq!(r.rec.carried_positions(r.def("OPEN")), [1]);
            assert_eq!(r.kinds("OPEN", 1), ["delivered d 1", "delivered llvm 1"]);
            for (_, c) in r.carried("OPEN", 1) {
                let Carried::Delivered { first, .. } = c else { panic!("{c:?}") };
                assert_eq!(r.received_before(first), "namespace");
                let w = r.sm.spelling_loc(first);
                let fates: Vec<_> = r.rec.fates(r.sm, w).collect();
                assert_eq!(fates, [(None, Fate::Delivered { at: first })], "argument text");
            }
        });
    }
}

/// WP-5535: `Carried::Dropped` speaks of the position's FIRST token only.
/// When `__VA_ARGS__` forwards `v, 1` to `SECOND(a, b) b`, its first token `v`
/// goes into unused parameter `a` (so `carried_at` answers `Dropped { exp }`),
/// while its later tokens `,` (separator) and `1` (delivered) still count.
#[test]
fn vfwd_dropped_first_token_with_delivered_later_token() {
    let src = "\
#define SECOND(a, b) b
#define VFWD(...) SECOND(__VA_ARGS__)
int m(int v) { return VFWD(v, 1); }
";
    with(src, |r| {
        r.check("vfwd");
        let vfwd_def = r.def("VFWD");
        let second_def = r.def("SECOND");
        assert_eq!(r.rec.carried_positions(vfwd_def), [2]);
        assert_eq!(r.rec.carried_positions(second_def), [0]);
        let vfwd_carried = r.carried("VFWD", 2);
        assert_eq!(vfwd_carried.len(), 1);
        assert!(
            matches!(vfwd_carried[0].1, Carried::Dropped { .. }),
            "VFWD __VA_ARGS__ first token goes into unused param `a`: {:?}",
            vfwd_carried[0].1
        );
        let second_carried = r.carried("SECOND", 0);
        assert_eq!(second_carried.len(), 1);
        assert!(
            matches!(second_carried[0].1, Carried::Delivered { count: 1, .. }),
            "SECOND param `b` delivers `1`: {:?}",
            second_carried[0].1
        );
        // Per-token `fates` on the written argument tokens `v`, `,`, `1`:
        let call = src.find("VFWD(v, 1)").unwrap();
        let main = r.rec.main_file().unwrap();
        let v_loc = r.sm.loc(main, (call + 5) as u32);
        let comma_loc = r.sm.loc(main, (call + 6) as u32);
        let one_loc = r.sm.loc(main, (call + 8) as u32);
        let v_fates: Vec<_> = r.rec.fates(r.sm, v_loc).map(|(_, f)| f).collect();
        let comma_fates: Vec<_> = r.rec.fates(r.sm, comma_loc).map(|(_, f)| f).collect();
        let one_fates: Vec<_> = r.rec.fates(r.sm, one_loc).map(|(_, f)| f).collect();
        assert!(matches!(v_fates.as_slice(), [Fate::Dropped { arg: Some(0), .. }]), "{v_fates:?}");
        assert!(matches!(comma_fates.as_slice(), [Fate::Invoked { .. }]), "{comma_fates:?}");
        assert!(matches!(one_fates.as_slice(), [Fate::Delivered { .. }]), "{one_fates:?}");
    });
}
