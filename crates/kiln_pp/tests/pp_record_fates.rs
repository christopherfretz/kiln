//! Fates (spec/pp.md "Preprocessing record", "Fates"; KM-1): what became
//! of every copy of a written token, checked against the tokens the client
//! received (F1, closed world), through forwarded arguments (F2), pastes
//! and placemarkers (F3), made tokens (F4), `__VA_OPT__` and dropped
//! arguments (F5), and determinism and cost (F6) ([cpp.subst],
//! [cpp.stringize], [cpp.concat], [cpp.rescan], [cpp.cond], [cpp.pragma.op]).

mod common;
#[path = "../../kiln_driver/tests/toolchain/mod.rs"]
mod toolchain;

use common::PREDEFINES;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, Std, TokKind};
use kiln_pp::state::PpState;
use kiln_pp::{
    ClangCompat, ClangFeatures, DeliveredBefore, DirGroup, ExpIx, Fate, HeaderSearch, MadeKind,
    MemoryResolver, PpOptions, PpRecord, PpRecordScope, PredefConfig, Preprocessor, RealFs,
    RecordCarry, SearchDirSpec, SearchList, build_predefines,
};
use kiln_snap::{Reader, Writer, from_bytes, to_bytes};
use kiln_source::{FileId, Loc, SourceManager};

/// Runs `src` (main file `t.cpp`) with recording in `scope`, reads every
/// token, and calls `f` with the record and the received locations.
fn with_scope<R>(
    src: &str,
    scope: PpRecordScope,
    f: impl FnOnce(&Sm<'_>, &PpRecord, &[Loc]) -> R,
) -> R {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    PREDEFINES.clone_into(&mut opts.predefines);
    opts.pp_record = true;
    opts.pp_record_scope = scope;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(MemoryResolver::new()));
    pp.enter_main_file(main);
    let mut seen = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        seen.push(t.span.lo);
    }
    f(&Sm { sm: &sm, main }, pp.record().expect("recording is on"), &seen)
}

/// The source manager with the main file.
struct Sm<'a> {
    sm: &'a SourceManager,
    main: FileId,
}

impl std::ops::Deref for Sm<'_> {
    type Target = SourceManager;
    fn deref(&self) -> &SourceManager {
        self.sm
    }
}

fn with<R>(src: &str, f: impl FnOnce(&Sm<'_>, &PpRecord, &[Loc]) -> R) -> R {
    with_scope(src, PpRecordScope::Full, f)
}

/// The location of the `n`th (from 0) occurrence of `needle` in `src`.
fn at(sm: &Sm<'_>, src: &str, needle: &str, n: usize) -> Loc {
    let off = src.match_indices(needle).nth(n).unwrap_or_else(|| panic!("no {needle} #{n}")).0;
    sm.loc(sm.main, u32::try_from(off).unwrap())
}

fn fates(sm: &SourceManager, rec: &PpRecord, l: Loc) -> Vec<(Option<ExpIx>, Fate)> {
    rec.fates(sm, l).collect()
}

fn kinds(v: &[(Option<ExpIx>, Fate)]) -> Vec<&'static str> {
    v.iter()
        .map(|(_, f)| match f {
            Fate::Delivered { .. } => "delivered",
            Fate::Stringized { .. } => "stringized",
            Fate::Pasted { .. } => "pasted",
            Fate::Dropped { .. } => "dropped",
            Fate::Invoked { .. } => "invoked",
            Fate::Directive { .. } => "directive",
            Fate::Unrecorded => "unrecorded",
        })
        .collect()
}

/// A unit that exercises every way a token goes: `__VA_OPT__` taken and
/// not, `#__VA_OPT__`, GNU `, ## __VA_ARGS__` elided and kept, pastes with
/// placemarkers and invalid pastes, a paste result invoked, forwarded and
/// nested arguments, names blocked from re-expansion, `_Pragma`, builtins,
/// conditions, comments and splices inside arguments.
const MIXED: &str = r#"#define F(a, ...) f(a __VA_OPT__(,) __VA_ARGS__)
#define G(a, ...) g(a, ##__VA_ARGS__)
#define S(...) #__VA_OPT__(x __VA_ARGS__ y)
#define P(a, ...) __VA_OPT__(a ## __VA_ARGS__)
#define E
#define ID(x) x
#define CAT(a, b) a ## b
#define CAT3(a, b, c) a ## b ## c
#define FWD(x) ID(x)
#define H G
#define OBJ ID
#define REC REC + 1
#define SELF(x) SELF(x) + x
#define TWICE(x) x x
#define STR(x) #x
#define XSTR(x) STR(x)
F(1) F(1, 2) F(1, E) F(1, ID())
G(1) G(1, 2) G(1, )
S() S(a) S(a, b)
P(q) P(q, r) P(q, r s)
CAT(x, y) CAT(+, -) CAT3(a, b c, d) CAT(, ) CAT(ID, (z)) CAT(I, D)(zz)
FWD(ID(ID(k))) FWD(E l E) TWICE(TWICE(t)) XSTR(TWICE(u)) XSTR(OBJ)
H(1, 2) OBJ(9) OBJ
REC SELF(w) ID(SELF(v))
ID(_Pragma("message(\"hi\")") m)
__LINE__ ID(__LINE__) ID(__FILE_NAME__ __COUNTER__)
ID(/*c*/ a /*d*/ b \
  c) ID(  ) ID(ID) (x)
#define NOT_FN(x) x
NOT_FN ;
ID(NOT_FN)(5)
#if ID(1) && defined(ID)
yes
#endif
#ifdef ID
ID(#) ID(##)
#else
no ID(no)
#endif
"#;

/// F1: every received token with a written place is exactly one
/// `Delivered` of that place, and no list delivers anything else.
#[test]
fn closed_world_on_a_mixed_unit() {
    with(MIXED, |sm, rec, seen| {
        let c = rec.check_fates(sm, seen);
        assert!(c.mismatches.is_empty(), "{c:?}");
        assert_eq!(c.unrecorded, 0, "{c:?}");
        assert!(c.received > 60 && c.written > 40, "{c:?}");
        // KM-4: `carried` on the same unit (C1-C3, forward chains).
        let k = &c.carried;
        assert!(k.mismatches.is_empty(), "{k:?}");
        assert_eq!((k.unrecorded, k.forward_dangling, k.forward_cycles), (0, 0, 0), "{k:?}");
        assert!(k.entries > 60, "{k:?}");
    });
}

/// F1 on the parts of the unit, one by one, so that a doubled or missing
/// token is pinned to its construct.
#[test]
fn closed_world_per_line() {
    let defs: String =
        MIXED.lines().filter(|l| l.starts_with("#define")).fold(String::new(), |mut s, l| {
            s.push_str(l);
            s.push('\n');
            s
        });
    for line in MIXED.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let src = format!("{defs}{line}\n");
        with(&src, |sm, rec, seen| {
            let c = rec.check_fates(sm, seen);
            assert!(c.mismatches.is_empty(), "{line}: {c:?}");
            let k = &c.carried;
            assert!(k.mismatches.is_empty(), "{line}: {k:?}");
            assert_eq!((k.unrecorded, k.forward_dangling, k.forward_cycles), (0, 0, 0), "{line}");
        });
    }
}

/// F2: an argument forwarded into a nested invocation is followed to its
/// copies there; `TWICE(TWICE(t))` delivers `t` four times.
#[test]
fn forwarded_copies_are_followed() {
    let src = "#define TWICE(x) x x\n#define ID(x) x\n#define FWD(x) ID(x)\n\
TWICE(TWICE(t)) FWD(ID(ID(k)))\n";
    with(src, |sm, rec, _| {
        let t = fates(sm, rec, at(sm, src, "t)", 0));
        assert_eq!(kinds(&t), ["delivered"; 4]);
        let k = fates(sm, rec, at(sm, src, "k)", 0));
        assert_eq!(kinds(&k), ["delivered"]);
        let Fate::Delivered { at } = k[0].1 else { unreachable!() };
        assert!(at.is_macro());
    });
}

/// F3: a paste with a placemarker joins nothing; only the first token of
/// an argument after `##` is an operand.
#[test]
fn placemarkers_and_interior_tokens() {
    let src = "#define CAT(a, b) a ## b\n#define TAIL(x) k_ ## x\nCAT(L, ) CAT(, R) TAIL(a + v)\n";
    with(src, |sm, rec, _| {
        assert_eq!(kinds(&fates(sm, rec, at(sm, src, "L,", 0))), ["delivered"]);
        assert_eq!(kinds(&fates(sm, rec, at(sm, src, "R)", 0))), ["delivered"]);
        assert_eq!(kinds(&fates(sm, rec, at(sm, src, "a +", 0))), ["pasted"]);
        assert_eq!(kinds(&fates(sm, rec, at(sm, src, "+ v", 0))), ["delivered"]);
        assert_eq!(kinds(&fates(sm, rec, at(sm, src, "v)", 0))), ["delivered"]);
    });
}

/// F4: a written operand's walk ends at the made token, and
/// `fates_of_made` continues from there: a pasted name invoked, a valid
/// paste delivered, an invalid paste's rejected operand followed on.
#[test]
fn made_tokens_end_the_walk() {
    let src = "#define ID(x) x\n#define CAT(a, b) a ## b\n#define STR(x) #x\n\
CAT(I, D)(z) CAT(p, q) CAT(+, -) STR(s)\n";
    with(src, |sm, rec, seen| {
        let i = fates(sm, rec, at(sm, src, "I,", 0));
        let Fate::Pasted { made } = i[0].1 else { panic!("{i:?}") };
        assert_eq!(rec.made(sm, made).unwrap().kind, MadeKind::Paste);
        let after: Vec<Fate> = rec.fates_of_made(sm, made).collect();
        assert!(matches!(after[..], [Fate::Invoked { .. }]), "{after:?}");
        let p = fates(sm, rec, at(sm, src, "p,", 0));
        let Fate::Pasted { made } = p[0].1 else { panic!("{p:?}") };
        let after: Vec<Fate> = rec.fates_of_made(sm, made).collect();
        assert_eq!(after, [Fate::Delivered { at: made }]);
        assert!(seen.contains(&made));
        // `+-` is invalid: `+` is joined (into nothing more), `-` is not.
        assert_eq!(kinds(&fates(sm, rec, at(sm, src, "+,", 0))), ["pasted"]);
        assert_eq!(kinds(&fates(sm, rec, at(sm, src, "-)", 0))), ["delivered"]);
        let s = fates(sm, rec, at(sm, src, "s)", 0));
        let Fate::Stringized { made } = s[0].1 else { panic!("{s:?}") };
        let after: Vec<Fate> = rec.fates_of_made(sm, made).collect();
        assert_eq!(after, [Fate::Delivered { at: made }]);
        // Not a made token: nothing.
        assert_eq!(rec.fates_of_made(sm, at(sm, src, "I,", 0)).len(), 0);
    });
}

/// F5: per expansion, a replacement token inside a `__VA_OPT__` not taken
/// is dropped, and so is the GNU comma with an omitted variadic argument;
/// every expansion gives at least one fate, a definition never expanded
/// none.
#[test]
fn va_opt_and_dropped_per_expansion() {
    let src = "#define F(a, ...) f(a __VA_OPT__(, mid) __VA_ARGS__)\n\
#define G(a, ...) g(a, ##__VA_ARGS__)\n#define NEVER(x) never x\n#define E\n\
F(1) F(1, 2) F(1, E) G(1) G(1, 2)\n";
    with(src, |sm, rec, _| {
        let mid = fates(sm, rec, at(sm, src, "mid", 0));
        assert_eq!(kinds(&mid), ["dropped", "delivered", "dropped"]);
        for (e, f) in &mid {
            if let Fate::Dropped { exp, arg } = f {
                assert_eq!(Some(*exp), *e);
                assert_eq!(*arg, None);
            }
        }
        let comma = fates(sm, rec, at(sm, src, ", ##", 0));
        assert_eq!(kinds(&comma), ["dropped", "delivered"]);
        assert!(fates(sm, rec, at(sm, src, "never", 0)).is_empty());
        // The argument of a parameter used only inside the dropped
        // `__VA_OPT__`... is still used plainly: `E` is invoked.
        let e = fates(sm, rec, at(sm, src, "E)", 0));
        assert_eq!(kinds(&e), ["invoked"]);
        // Every expansion of `F` and `G` has a fate for `f`/`g`.
        assert_eq!(fates(sm, rec, at(sm, src, "f(", 0)).len(), 3);
        assert_eq!(fates(sm, rec, at(sm, src, "g(", 0)).len(), 2);
    });
}

/// F5 on the mixed unit: each replacement-list token with fates has at
/// least one for every expansion of its definition, in expansion order, and
/// none for another definition's expansions.
#[test]
fn every_expansion_has_a_fate() {
    with(MIXED, |sm, rec, _| {
        let mut bodies = 0;
        for o in 0..u32::try_from(MIXED.len()).unwrap() {
            let v = fates(sm, rec, sm.loc(sm.main, o));
            let tagged: Vec<ExpIx> = v.iter().filter_map(|x| x.0).collect();
            if tagged.is_empty() {
                continue;
            }
            assert_eq!(tagged.len(), v.len(), "all or none tagged at {o}: {v:?}");
            bodies += 1;
            let d = rec.exp(tagged[0]).def;
            let mut seen = tagged.clone();
            seen.dedup();
            let all: Vec<ExpIx> = rec.expansions_of(d).collect();
            assert_eq!(seen, all, "at {o}");
        }
        assert!(bodies > 20, "{bodies}");
    });
}

/// Unused parameters drop their arguments, with the argument's index.
#[test]
fn dropped_arguments() {
    let src = "#define SECOND(a, b) b\nSECOND(x y, z)\n";
    with(src, |sm, rec, _| {
        let x = fates(sm, rec, at(sm, src, "x", 0));
        assert!(matches!(x[..], [(None, Fate::Dropped { arg: Some(0), .. })]), "{x:?}");
        assert_eq!(kinds(&fates(sm, rec, at(sm, src, "z", 0))), ["delivered"]);
    });
}

/// Directives: a condition's macro body is consumed by the directive, the
/// directive's own tokens too; `_Pragma`'s operand likewise.
#[test]
fn directives_consume() {
    let src = "#define V 1\n#if V\nint x;\n#endif\n_Pragma(\"once\")\n";
    with(src, |sm, rec, _| {
        let one = fates(sm, rec, at(sm, src, "1", 0));
        assert!(matches!(one[..], [(Some(_), Fate::Directive { exp: Some(_) })]), "{one:?}");
        assert_eq!(kinds(&fates(sm, rec, at(sm, src, "V\nint", 0))), ["invoked"]);
        assert_eq!(kinds(&fates(sm, rec, at(sm, src, "if", 0))), ["directive"]);
        assert_eq!(kinds(&fates(sm, rec, at(sm, src, "\"once\"", 0))), ["directive"]);
        assert_eq!(kinds(&fates(sm, rec, at(sm, src, "int", 0))), ["delivered"]);
    });
}

/// A builtin's name and parentheses are its invocation's: `_Pragma`'s too.
/// Only `_Pragma`'s string operand is consumed by the directive; another
/// builtin's operand is part of the invocation. Direct and through a macro.
#[test]
fn builtin_names_parens_and_operands() {
    let src = "_Pragma(\"once\") int a;\nint b = __has_cpp_attribute(nodiscard);\n\
               #define P _Pragma(\"once\") pp\nP\n\
               #define H __has_cpp_attribute(nodiscard)\nint c = H;\n";
    with(src, |sm, rec, _| {
        let one = |needle: &str, n: usize| fates(sm, rec, at(sm, src, needle, n));
        let invoked = |v: &[(Option<ExpIx>, Fate)]| match v {
            [(_, Fate::Invoked { exp })] => *exp,
            _ => panic!("not one invoked: {v:?}"),
        };
        // Direct.
        let e = invoked(&one("_Pragma", 0));
        assert_eq!(invoked(&one("(\"once", 0)), e);
        assert_eq!(invoked(&one(") int a", 0)), e);
        assert_eq!(one("\"once\"", 0), [(None, Fate::Directive { exp: Some(e) })]);
        let h = invoked(&one("__has_cpp_attribute", 0));
        assert_eq!(invoked(&one("(nodiscard", 0)), h);
        assert_eq!(invoked(&one("nodiscard", 0)), h);
        assert_eq!(invoked(&one(");\n#", 0)), h);
        assert_ne!(e, h);
        // Through a macro: each body token's fate in the one expansion.
        let body = |needle: &str, n: usize| {
            let v = one(needle, n);
            assert!(v.iter().all(|x| x.0.is_some()), "{needle}: {v:?}");
            v
        };
        let e = invoked(&body("_Pragma", 1));
        assert_eq!(invoked(&body("(\"once", 1)), e);
        assert_eq!(invoked(&body(") pp", 0)), e);
        assert!(
            matches!(body("\"once\"", 1)[..], [(Some(_), Fate::Directive { exp: Some(x) })] if x == e),
            "{:?}",
            body("\"once\"", 1)
        );
        assert_eq!(kinds(&body("pp\nP", 0)), ["delivered"]);
        let h = invoked(&body("__has_cpp_attribute", 1));
        assert_eq!(invoked(&body("(nodiscard", 1)), h);
        assert_eq!(invoked(&body("nodiscard", 1)), h);
        assert_eq!(invoked(&body(")\nint c", 0)), h);
    });
}

/// WP-4972 ([cpp.pragma.op]): `_Pragma` operands and parentheses carried
/// across macro arguments, nested wrappers, stringization (`#x`,
/// `#__VA_OPT__`), macro-expanded operands, multi-use parameters, and
/// dropped arguments yield exact `Directive { exp }` / `Invoked { exp }` /
/// `Dropped` fates with zero `Unrecorded` entries and zero F1 mismatches.
#[test]
fn pragma_wrapper_nested_and_stringized_fates() {
    let src = "\
#define DO(s) _Pragma(s)
#define W(a) a
#define STR(x) #x
#define PRAG(x) _Pragma(#x)
#define VPRAG(...) _Pragma(#__VA_OPT__(__VA_ARGS__))
#define DO2(s) _Pragma(s) const char *p = s;
#define S_PUSH \"GCC diagnostic push\"
#define S_POP \"GCC diagnostic pop\"
#define DROP(x)
DO(\"GCC diagnostic push\")
W(DO(\"GCC diagnostic pop\"))
PRAG(GCC diagnostic push)
W(DO(STR(GCC diagnostic pop)))
VPRAG(GCC diagnostic push)
DO(S_POP)
DO2(\"GCC diagnostic push\")
DROP(_Pragma(\"GCC diagnostic pop\"))
int ok;
";
    with(src, |sm, rec, seen| {
        let c = rec.check_fates(sm, seen);
        assert!(c.mismatches.is_empty(), "{c:?}");
        assert_eq!(c.unrecorded, 0, "{c:?}");

        let one = |needle: &str, n: usize| fates(sm, rec, at(sm, src, needle, n));
        let single_directive = |v: &[(Option<ExpIx>, Fate)]| match v {
            [(_, Fate::Directive { exp: Some(e) })] => *e,
            _ => panic!("expected one Directive {{ exp: Some(_) }}, got {v:?}"),
        };
        let single_stringized = |v: &[(Option<ExpIx>, Fate)]| match v {
            [(_, Fate::Stringized { made })] => *made,
            _ => panic!("expected one Stringized, got {v:?}"),
        };

        // `DO("GCC diagnostic push")`: argument string is `Directive { exp }`.
        let e_do1 = single_directive(&one("\"GCC diagnostic push\")\nW(", 0));
        // `W(DO("GCC diagnostic pop"))`: argument string is `Directive { exp }`.
        let e_wdo = single_directive(&one("\"GCC diagnostic pop\"))\nPRAG", 0));
        assert_ne!(e_do1, e_wdo);

        // `DO`'s body `_Pragma`, `(`, and `)` are `Invoked` for EVERY expansion
        // of `DO` (direct `DO`, nested `W(DO(...))`, `W(DO(STR(...)))`, `DO(S_POP)`).
        let do_pragma = one("_Pragma(s)\n#define W", 0);
        let do_open = one("(s)\n#define W", 0);
        let do_close = one(")\n#define W", 0);
        assert_eq!(do_pragma.len(), 4, "{do_pragma:?}");
        assert_eq!(do_open, do_pragma, "DO '(' must match '_Pragma' across all expansions");
        assert_eq!(do_close, do_pragma, "DO ')' must match '_Pragma' across all expansions");
        assert_eq!(kinds(&do_pragma), ["invoked"; 4]);
        assert!(matches!(do_pragma[0].1, Fate::Invoked { exp } if exp == e_do1));
        assert!(matches!(do_pragma[1].1, Fate::Invoked { exp } if exp == e_wdo));

        // `PRAG(GCC diagnostic push)`: written tokens stringized, made token is
        // `Directive { exp }`, body `(`, `)` `Invoked { exp }`.
        let made_prag = single_stringized(&one("GCC diagnostic push)\nW(DO", 0));
        assert_eq!(single_stringized(&one("diagnostic push)\nW(DO", 0)), made_prag);
        assert_eq!(single_stringized(&one("push)\nW(DO", 0)), made_prag);
        let after_prag: Vec<Fate> = rec.fates_of_made(sm, made_prag).collect();
        let [Fate::Directive { exp: Some(e_prag) }] = after_prag[..] else {
            panic!("expected Directive for PRAG made token: {after_prag:?}");
        };
        assert_eq!(one("_Pragma(#x)", 0)[0].1, Fate::Invoked { exp: e_prag });
        assert_eq!(one("(#x)", 0)[0].1, Fate::Invoked { exp: e_prag });
        assert_eq!(one(")\n#define VPRAG", 0)[0].1, Fate::Invoked { exp: e_prag });

        // `W(DO(STR(GCC diagnostic pop)))`: written tokens stringized, made
        // token followed through `DO` and `W` to `Directive { exp }`.
        let made_str = single_stringized(&one("GCC diagnostic pop)))\nVPRAG", 0));
        let after_str: Vec<Fate> = rec.fates_of_made(sm, made_str).collect();
        let [Fate::Directive { exp: Some(e_str) }] = after_str[..] else {
            panic!("expected Directive for W(DO(STR(...))) made token: {after_str:?}");
        };
        assert!(matches!(do_pragma[2].1, Fate::Invoked { exp } if exp == e_str));

        // `VPRAG(GCC diagnostic push)` (`#__VA_OPT__`): made token is `Directive`.
        let made_va = single_stringized(&one("GCC diagnostic push)\nDO(S_POP)", 0));
        let after_va: Vec<Fate> = rec.fates_of_made(sm, made_va).collect();
        assert!(matches!(after_va[..], [Fate::Directive { exp: Some(_) }]), "{after_va:?}");

        // `DO(S_POP)`: macro-expanded operand string is `Directive { exp }`.
        let e_spop = single_directive(&one("\"GCC diagnostic pop\"\n#define DROP", 0));
        assert!(matches!(do_pragma[3].1, Fate::Invoked { exp } if exp == e_spop));

        // `DO2("GCC diagnostic push")`: parameter used in `_Pragma(s)` AND
        // delivered in `const char *p = s;`.
        let do2_arg = one("\"GCC diagnostic push\")\nDROP", 0);
        assert_eq!(kinds(&do2_arg), ["directive", "delivered"], "{do2_arg:?}");

        // `DROP(_Pragma("GCC diagnostic pop"))`: never executed, all dropped.
        assert_eq!(kinds(&one("_Pragma(\"GCC diagnostic pop\")", 0)), ["dropped"]);
        assert_eq!(kinds(&one("\"GCC diagnostic pop\"))\nint ok", 0)), ["dropped"]);
    });
}

/// WP-5024 + WP-4972: a `_Pragma` operand substituted from a parameter
/// (`#define PR(x) _Pragma(x)`) is consumed by the pragma (`Directive { exp }`),
/// and for `PS(x) _Pragma(#x)` the written token is `Stringized` while the
/// made literal's `fates_of_made` is `Directive { exp }` (WP-4972 logs
/// `_Pragma` operands in `FateLog::pragma_ops`, closing the made-operand gap).
#[test]
fn pragma_operand_from_a_parameter() {
    let src = "#define PR(x) _Pragma(x)\n#define PS(x) _Pragma(#x)\n\
               PR(\"once\") int a;\nPS(GCC diagnostic push) int b;\n";
    with(src, |sm, rec, seen| {
        let one = |needle: &str, n: usize| fates(sm, rec, at(sm, src, needle, n));
        let invoked = |v: &[(Option<ExpIx>, Fate)]| match v {
            [(_, Fate::Invoked { exp })] => *exp,
            _ => panic!("not one invoked: {v:?}"),
        };
        // `PR`: the body's `_Pragma` is the invocation; the argument's
        // written `"once"` is consumed by it.
        let pr = invoked(&one("_Pragma", 0));
        let v = one("\"once\"", 0);
        assert_eq!(v, [(None, Fate::Directive { exp: Some(pr) })]);
        // `PS`: `#x` makes the literal, which the pragma consumes; the made
        // token's own fate is `Directive { exp: Some(ps) }` (WP-4972).
        let ps = invoked(&one("_Pragma", 1));
        assert_ne!(pr, ps);
        let v = one("GCC", 0);
        let [(None, Fate::Stringized { made })] = v[..] else { panic!("{v:?}") };
        let m: Vec<Fate> = rec.fates_of_made(sm, made).collect();
        assert_eq!(m, [Fate::Directive { exp: Some(ps) }]);
        // Nothing is unrecorded, and the closed world holds.
        for needle in ["\"once\"", "GCC", "diagnostic", "push", "_Pragma"] {
            for n in 0..src.matches(needle).count() {
                let v = one(needle, n);
                assert!(!v.iter().any(|f| f.1 == Fate::Unrecorded), "{needle} #{n}: {v:?}");
            }
        }
        let c = rec.check_fates(sm, seen);
        assert!(c.mismatches.is_empty(), "{c:?}");
        assert_eq!(c.unrecorded, 0, "{c:?}");
    });
}

/// Skipped groups hold no tokens: no fates.
#[test]
fn skipped_group_has_none() {
    let src = "#if 0\nhidden\n#endif\nshown\n";
    with(src, |sm, rec, _| {
        assert!(fates(sm, rec, at(sm, src, "hidden", 0)).is_empty());
        assert_eq!(kinds(&fates(sm, rec, at(sm, src, "shown", 0))), ["delivered"]);
    });
}

/// Where the walk is not exact the list says so: a regrouped invocation
/// and a restored state.
#[test]
fn unrecorded_where_inexact() {
    let src = "#define M(x) x\nM(S{1, 2})\n";
    with(src, |sm, rec, seen| {
        let one = fates(sm, rec, at(sm, src, "1", 0));
        assert!(one.iter().any(|x| x.1 == Fate::Unrecorded), "{one:?}");
        assert!(rec.check_fates(sm, seen).mismatches.is_empty());
    });
    let interner = Interner::new();
    let sm = SourceManager::new();
    let src = "#define ID(x) x\nID(a)\n";
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.enter_main_file(main);
    pp.install_state(&PpState::default(), Loc::INVALID);
    while pp.next().kind != TokKind::Eof {}
    let rec = pp.record().unwrap();
    let a = fates(&sm, rec, at(&Sm { sm: &sm, main }, src, "a)", 0));
    assert_eq!(a.last().map(|x| x.1), Some(Fate::Unrecorded), "{a:?}");
}

/// A structure-scope record keeps no fates.
#[test]
fn structure_scope_has_none() {
    let src = "#define ID(x) x\nID(a)\n";
    with_scope(src, PpRecordScope::Structure, |sm, rec, seen| {
        assert!(fates(sm, rec, at(sm, src, "a)", 0)).is_empty());
        assert_eq!(rec.check_fates(sm, seen).received, 0);
    });
}

/// F6: the same lists on two runs, in preprocessing order (body order of
/// each use), and the cost counted in `bytes()`.
#[test]
fn deterministic_and_counted() {
    let run = || {
        with(MIXED, |sm, rec, _| {
            let before = rec.bytes();
            let all: Vec<_> = (0..u32::try_from(MIXED.len()).unwrap())
                .map(|o| fates(sm, rec, sm.loc(sm.main, o)))
                .collect();
            assert!(rec.bytes() > before, "the index is counted");
            (all, before)
        })
    };
    let (a, b0) = run();
    let (b, b1) = run();
    assert_eq!(a, b);
    assert_eq!(b0, b1);
    // `#c` after `(c)`: delivered first, then stringized, in body order.
    let src = "#define CHECK(c) ((c) ? 0 : fail(#c))\nCHECK(L::ok(x))\n";
    with(src, |sm, rec, _| {
        let l = fates(sm, rec, at(sm, src, "L::", 0));
        assert_eq!(kinds(&l), ["delivered", "stringized"]);
        let off = with_scope(src, PpRecordScope::Structure, |_, r, _| r.bytes());
        assert!(rec.bytes() > off);
    });
}

/// The libstdc++ search list and predefines of the host, as
/// `pp_record.rs` reads them; `None` without libstdc++ headers.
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

/// F1 on a real translation unit, `<bits/stdc++.h>` (skipped without
/// libstdc++ headers): no mismatch, and the tokens are the same with
/// recording on and off (fates change no token).
#[test]
fn closed_world_on_a_real_tu() {
    let Some((triple, dirs, pre)) = host_search("closed_world_on_a_real_tu") else { return };
    let run = |on: bool| {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("t.cpp", "#include <bits/stdc++.h>\n".to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.predefines.clone_from(&pre);
        opts.pp_record = on;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        let mut fs = RealFs::new();
        let list = SearchList::build(&dirs, true, &mut fs);
        pp.set_include_resolver(Box::new(HeaderSearch::new(fs, list)));
        pp.set_feature_queries(Box::new(ClangFeatures::new(triple, Std::Cxx26, &[]).unwrap()));
        pp.enter_main_file(main);
        let mut seen = Vec::new();
        let mut kinds = Vec::new();
        loop {
            let t = pp.next();
            if t.kind == TokKind::Eof {
                break;
            }
            seen.push(t.span.lo);
            kinds.push(t.kind);
        }
        let check = pp.record().map(|rec| {
            let b0 = rec.bytes();
            let c = rec.check_fates(&sm, &seen);
            (c, b0, rec.bytes())
        });
        (seen, kinds, check)
    };
    let (seen_on, kinds_on, check) = run(true);
    let (seen_off, kinds_off, _) = run(false);
    assert!(seen_on == seen_off && kinds_on == kinds_off, "tokens differ with recording");
    let (c, b0, b1) = check.unwrap();
    println!(
        "received {} written {} unrecorded {} mismatches {}; record {b0} B, {b1} B with the index",
        c.received,
        c.written,
        c.unrecorded,
        c.mismatches.len()
    );
    assert!(c.mismatches.is_empty(), "{:?}", &c.mismatches[..c.mismatches.len().min(20)]);
    assert!(c.received > 100_000, "{c:?}");
    let k = &c.carried;
    println!(
        "carried entries {} unrecorded {} mismatches {} forward dangling {} cycles {}",
        k.entries,
        k.unrecorded,
        k.mismatches.len(),
        k.forward_dangling,
        k.forward_cycles
    );
    assert!(k.mismatches.is_empty(), "{:?}", &k.mismatches[..k.mismatches.len().min(20)]);
    assert_eq!((k.unrecorded, k.forward_dangling, k.forward_cycles), (0, 0, 0), "{k:?}");
}

/// Parameters next to `##` (or `%:%:`) inside `#__VA_OPT__(...)` are
/// substituted unexpanded before pasting and stringizing, even when the
/// argument was also pre-expanded (by `__VA_OPT__` itself for `__VA_ARGS__`
/// or by another plain use of the parameter) ([cpp.subst]/3, [cpp.concat],
/// [cpp.stringize]).
#[test]
fn hash_va_opt_paste_operands() {
    let src = "\
#define X 1
#define Y 2
#define Z 3
#define ID(v) v
#define E
#define M_RIGHT(...) #__VA_OPT__(__VA_ARGS__ ## _s)
#define M_LEFT(...) #__VA_OPT__(p_ ## __VA_ARGS__)
#define M_BOTH(a, ...) a #__VA_OPT__(a ## __VA_ARGS__)
#define M_REV(a, ...) #__VA_OPT__(a ## b) a
#define M_CHAIN(a, b, ...) #__VA_OPT__(a ## b ## __VA_ARGS__)
#define M_PM(a, ...) #__VA_OPT__(a ## __VA_ARGS__)
#define M_HASH_PASTE(...) #__VA_OPT__(# __VA_ARGS__ ## _s)
#define M_DIG(...) %:__VA_OPT__(__VA_ARGS__ %:%: _s)
M_RIGHT() M_RIGHT(E) M_RIGHT(X) M_RIGHT(ID(q)) M_RIGHT(X Y)
M_LEFT(X) M_LEFT(X Y) M_LEFT(ID(q))
M_BOTH(X, 2) M_REV(X, 1)
M_CHAIN(X, Y, Z)
M_PM(, X) M_PM(X,) M_PM(ID(q), ID(r))
M_HASH_PASTE(X)
M_DIG() M_DIG(X)
";
    with(src, |sm, rec, seen| {
        let c = rec.check_fates(sm, seen);
        assert!(c.mismatches.is_empty(), "{c:?}");
        assert_eq!(c.unrecorded, 0, "{c:?}");

        // M_RIGHT(X): `X` is pasted with `_s` (raw) and invoked during
        // `__VA_OPT__`'s pre-expansion; its body token `1` is dropped.
        let rx = fates(sm, rec, at(sm, src, "M_RIGHT(X)", 0).with_offset(8));
        assert_eq!(kinds(&rx), ["pasted", "invoked"], "{rx:?}");
        let Fate::Pasted { made } = rx[0].1 else { unreachable!() };
        let after_paste: Vec<Fate> = rec.fates_of_made(sm, made).collect();
        assert!(matches!(after_paste[..], [Fate::Stringized { .. }]), "{after_paste:?}");
        let Fate::Stringized { made: str_made } = after_paste[0] else { unreachable!() };
        let after_str: Vec<Fate> = rec.fates_of_made(sm, str_made).collect();
        assert_eq!(after_str, [Fate::Delivered { at: str_made }]);
        assert!(seen.contains(&str_made));

        // M_RIGHT(X Y): `X` stringized + invoked, `Y` pasted + invoked.
        let rxy_base = at(sm, src, "M_RIGHT(X Y)", 0);
        assert_eq!(kinds(&fates(sm, rec, rxy_base.with_offset(8))), ["stringized", "invoked"]);
        assert_eq!(kinds(&fates(sm, rec, rxy_base.with_offset(10))), ["pasted", "invoked"]);

        // M_LEFT(X Y): `X` pasted + invoked, `Y` stringized + invoked.
        let lxy_base = at(sm, src, "M_LEFT(X Y)", 0);
        assert_eq!(kinds(&fates(sm, rec, lxy_base.with_offset(7))), ["pasted", "invoked"]);
        assert_eq!(kinds(&fates(sm, rec, lxy_base.with_offset(9))), ["stringized", "invoked"]);

        // M_BOTH(X, 2): plain `a` invokes `X` first, then paste in `#__VA_OPT__`.
        let bx = fates(sm, rec, at(sm, src, "M_BOTH(X, 2)", 0).with_offset(7));
        assert_eq!(kinds(&bx), ["invoked", "pasted"], "{bx:?}");

        // M_REV(X, 1): paste in `#__VA_OPT__` first, then plain `a` invokes `X`.
        let revx = fates(sm, rec, at(sm, src, "M_REV(X, 1)", 0).with_offset(6));
        assert_eq!(kinds(&revx), ["pasted", "invoked"], "{revx:?}");

        // M_CHAIN(X, Y, Z): `X` and `Y` pasted, `Z` pasted + invoked.
        let ch = at(sm, src, "M_CHAIN(X, Y, Z)", 0);
        assert_eq!(kinds(&fates(sm, rec, ch.with_offset(8))), ["pasted"]);
        assert_eq!(kinds(&fates(sm, rec, ch.with_offset(11))), ["pasted"]);
        assert_eq!(kinds(&fates(sm, rec, ch.with_offset(14))), ["pasted", "invoked"]);

        // M_PM(, X): placemarker before `##`, raw `X` stringized + invoked.
        let pmx = fates(sm, rec, at(sm, src, "M_PM(, X)", 0).with_offset(7));
        assert_eq!(kinds(&pmx), ["stringized", "invoked"], "{pmx:?}");

        // M_PM(X,): present-but-empty `__VA_ARGS__`, `X` dropped.
        let pm_drop = fates(sm, rec, at(sm, src, "M_PM(X,)", 0).with_offset(5));
        assert!(matches!(pm_drop[..], [(None, Fate::Dropped { arg: Some(0), .. })]), "{pm_drop:?}");

        // M_PM(ID(q), ID(r)): `ID(r)` is both raw-substituted into the invalid
        // paste / stringize and pre-expanded for `__VA_OPT__`.
        let pm_id = at(sm, src, "M_PM(ID(q), ID(r))", 0);
        assert_eq!(kinds(&fates(sm, rec, pm_id.with_offset(12))), ["stringized", "invoked"]);
        assert_eq!(kinds(&fates(sm, rec, pm_id.with_offset(15))), ["stringized", "dropped"]);

        // M_HASH_PASTE(X): `#__VA_ARGS__` before `##` still stringizes raw `X`.
        let hp = fates(sm, rec, at(sm, src, "M_HASH_PASTE(X)", 0).with_offset(13));
        assert_eq!(kinds(&hp), ["stringized", "invoked"], "{hp:?}");

        // Digraphs: `%:__VA_OPT__(__VA_ARGS__ %:%: _s)`.
        let dx = fates(sm, rec, at(sm, src, "M_DIG(X)", 0).with_offset(6));
        assert_eq!(kinds(&dx), ["pasted", "invoked"], "{dx:?}");
        let Fate::Pasted { made } = dx[0].1 else { unreachable!() };
        let d_after: Vec<Fate> = rec.fates_of_made(sm, made).collect();
        assert!(matches!(d_after[..], [Fate::Stringized { .. }]), "{d_after:?}");
    });
}

/// Comprehensive `__VA_OPT__` shapes (kept, dropped, present-but-empty
/// `__VA_ARGS__`, `#`, `##`, nested macros, argument tokens) at both
/// `-fclang-compat=19` and `-fclang-compat=22`.
#[test]
fn va_opt_shapes_both_clang_compat_levels() {
    let src = "\
#define E
#define X 1
#define ID(v) v
#define F(x, ...) f(x __VA_OPT__(,) __VA_ARGS__)
#define ONLY(a, ...) __VA_OPT__(a)
#define S(...) #__VA_OPT__(x __VA_ARGS__ y)
#define SP(...) #__VA_OPT__(__VA_ARGS__ ## _s)
#define P(a, ...) __VA_OPT__(a ## __VA_ARGS__)
#define PL(a, ...) a ## __VA_OPT__(b)
#define PR(a, ...) __VA_OPT__(a) ## b
#define INNER(x, ...) g(x __VA_OPT__(,) __VA_ARGS__)
#define OUTER(x, ...) INNER(x __VA_OPT__(,) __VA_ARGS__)
#define WRAP(z) w(z)
F(a) F(a,) F(a, ns::b) F(a, E) F(a, ID(ns::b))
ONLY(a) ONLY(a,) ONLY(a, 1) ONLY(ID(a)) ONLY(ID(a), 1)
S() S(X) SP() SP(X)
P(q) P(q,) P(q, r) PL(p) PL(p,) PL(p, r) PR(p) PR(p,) PR(p, r)
OUTER(a) OUTER(a,) OUTER(a, ns::b) WRAP(F(a)) WRAP(F(a, b))
";
    let triple = "x86_64-unknown-linux-gnu";
    for compat in ClangCompat::ALL {
        let mut cfg = PredefConfig::new(true);
        cfg.clang_compat = compat;
        let predefs = build_predefines(PREDEFINES, &cfg, &[]);

        let interner = Interner::new();
        let sm = SourceManager::new();
        let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.predefines = predefs;
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(MemoryResolver::new()));
        pp.set_feature_queries(Box::new(
            ClangFeatures::new(triple, Std::Cxx26, &[]).unwrap().with_compat(compat),
        ));
        pp.enter_main_file(main);
        let mut seen = Vec::new();
        loop {
            let t = pp.next();
            if t.kind == TokKind::Eof {
                break;
            }
            seen.push(t.span.lo);
        }
        let rec = pp.record().expect("recording is on");
        let c = rec.check_fates(&sm, &seen);
        assert!(c.mismatches.is_empty(), "{compat:?}: {c:?}");
        assert_eq!(c.unrecorded, 0, "{compat:?}: {c:?}");

        let sm_wrap = Sm { sm: &sm, main };
        // `,` inside `F`'s `__VA_OPT__(,)`: 7 expansions (`F(a)`, `F(a,)`,
        // `F(a, ns::b)`, `F(a, E)`, `F(a, ID(ns::b))`, `WRAP(F(a))`,
        // `WRAP(F(a, b))`).
        let comma = fates(&sm, rec, at(&sm_wrap, src, ",) __VA_ARGS__)", 0));
        assert_eq!(
            kinds(&comma),
            ["dropped", "dropped", "delivered", "dropped", "delivered", "dropped", "delivered"],
            "{compat:?}: {comma:?}"
        );

        // `ns`, `::`, `b` in `F(a, ns::b)` are delivered.
        let call = at(&sm_wrap, src, "F(a, ns::b)", 0);
        assert_eq!(kinds(&fates(&sm, rec, call.with_offset(5))), ["delivered"]);
        assert_eq!(kinds(&fates(&sm, rec, call.with_offset(7))), ["delivered"]);
        assert_eq!(kinds(&fates(&sm, rec, call.with_offset(9))), ["delivered"]);

        // `SP(X)` paste inside `#__VA_OPT__`.
        let spx = fates(&sm, rec, at(&sm_wrap, src, "SP(X)", 0).with_offset(3));
        assert_eq!(kinds(&spx), ["pasted", "invoked"], "{compat:?}: {spx:?}");

        // `OUTER` -> `INNER`: `,` in `OUTER` is dropped, dropped, invoked.
        let outer_comma = fates(&sm, rec, at(&sm_wrap, src, ",) __VA_ARGS__)", 2));
        assert_eq!(
            kinds(&outer_comma),
            ["dropped", "dropped", "invoked"],
            "{compat:?}: {outer_comma:?}"
        );
    }
}

/// PCH snapshot round-trip with `__VA_OPT__` and `#__VA_OPT__(... ## ...)`:
/// macros defined in the prefix keep exact fates for every expansion, the
/// prefix's included (0 mismatches, 0 unrecorded: a prefix expansion's
/// `__VA_OPT__` outcome is carried with the fate logs, WP-5043).
#[test]
fn va_opt_pch_snapshot_round_trip() {
    let prefix = "\
#define X 1
#define F(x, ...) f(x __VA_OPT__(,) __VA_ARGS__)
#define SP(...) #__VA_OPT__(__VA_ARGS__ ## _s)
F(p)
";
    let main_src = "F(a) F(a,) F(a, ns::b) SP(X)\n";

    let drain = |pp: &mut Preprocessor<'_, '_>| {
        let mut seen = Vec::new();
        loop {
            let t = pp.next();
            if t.kind == TokKind::Eof {
                break;
            }
            seen.push(t.span.lo);
        }
        seen
    };

    // Producer: preprocess prefix and snapshot.
    let interner1 = Interner::new();
    let sm1 = SourceManager::new();
    let engine1 = DiagEngine::new(&sm1, &DiagOptions::default(), MemorySink::new());
    let mut opts1 = PpOptions::new(Std::Cxx26);
    PREDEFINES.clone_into(&mut opts1.predefines);
    opts1.pp_record = true;
    let mut pp1 = Preprocessor::new(&sm1, &engine1, &interner1, opts1);
    let pf1 = sm1.add_virtual("prefix.h", prefix.to_owned()).unwrap();
    pp1.enter_main_file(pf1);
    let _ = drain(&mut pp1);
    pp1.end_main_file().unwrap();

    let mut w = Writer::new();
    pp1.snap_put(&mut w).unwrap();
    pp1.snap_put_record(&mut w);
    let snap_pp = w.into_bytes();
    let snap_interner = to_bytes(&interner1);
    let snap_sm = to_bytes(&sm1);

    // Consumer: restore snapshot and preprocess `t.cpp`.
    let interner2: Interner = from_bytes(&snap_interner).unwrap();
    let sm2: SourceManager = from_bytes(&snap_sm).unwrap();
    let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
    let mut opts2 = PpOptions::new(Std::Cxx26);
    PREDEFINES.clone_into(&mut opts2.predefines);
    opts2.pp_record = true;
    let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, opts2);
    let mut r = Reader::new(&snap_pp);
    pp2.snap_restore(&mut r).unwrap();
    assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
    r.finish().unwrap();

    let mf2 = sm2.add_virtual("t.cpp", main_src.to_owned()).unwrap();
    pp2.enter_next_main_file(mf2).unwrap();
    let seen2 = drain(&mut pp2);
    let rec2 = pp2.record().unwrap();

    let c = rec2.check_fates(&sm2, &seen2);
    assert!(c.mismatches.is_empty() && c.unrecorded == 0, "{c:?}");

    let pf_sm = Sm { sm: &sm2, main: pf1 };
    let mf_sm = Sm { sm: &sm2, main: mf2 };

    // `F`'s `,` has 1 prefix expansion (exact: the `FateLog` is carried with
    // the record, WP-5043) followed by 3 exact consumer expansions.
    let comma = fates(&sm2, rec2, at(&pf_sm, prefix, ",)", 0));
    assert_eq!(kinds(&comma), ["dropped", "dropped", "dropped", "delivered"], "{comma:?}");

    // `SP` was not expanded in the prefix: its consumer expansion `SP(X)` is
    // completely exact (0 `Unrecorded`).
    let sp_s = fates(&sm2, rec2, at(&pf_sm, prefix, "_s)", 0));
    assert_eq!(kinds(&sp_s), ["pasted"], "{sp_s:?}");
    let sp_x = fates(&sm2, rec2, at(&mf_sm, main_src, "SP(X)", 0).with_offset(3));
    assert_eq!(kinds(&sp_x), ["pasted", "invoked"], "{sp_x:?}");
    let x_one = fates(&sm2, rec2, at(&pf_sm, prefix, "1\n", 0));
    assert!(matches!(x_one[..], [(Some(_), Fate::Dropped { arg: Some(0), .. })]), "{x_one:?}");

    // Consumer argument tokens of `F(a, ns::b)`.
    let call = at(&mf_sm, main_src, "F(a, ns::b)", 0);
    assert_eq!(kinds(&fates(&sm2, rec2, call.with_offset(5))), ["delivered"]);
    assert_eq!(kinds(&fates(&sm2, rec2, call.with_offset(7))), ["delivered"]);
    assert_eq!(kinds(&fates(&sm2, rec2, call.with_offset(9))), ["delivered"]);
}

const WP5022_DEF: &str = "\
#ifndef X86_FEATURE_COMPAT
#define X86_FEATURE_COMPAT(E) X86_FEATURE(E)
#endif
X86_FEATURE_COMPAT(AVX),
X86_FEATURE(SSE),
#undef X86_FEATURE_COMPAT
#undef X86_FEATURE
";

const WP5022_MAIN: &str = "\
#define F(E) lib::X86::FEATURE_##E
#define G(ID) case Intrinsic::ID:
#define INTRINSIC_CASE(ID) G(ID)
#define WRAP(X) (X)
int direct = F(AVX);
int wrapped = WRAP(F(SSE));
switch (id) {
  G(add) break;
  INTRINSIC_CASE(sub) break;
}
#define X86_FEATURE(E) F(E)
const int table1[] = {
#include \"features.def\"
};
#define X86_FEATURE(E) F(E)
#define X86_FEATURE_COMPAT(E) X86_FEATURE(E)
const int table2[] = {
#include \"features.def\"
};
";

/// WP-5022 ([cpp.concat], [cpp.subst], [cpp.rescan], spec/pp.md "Fates"):
/// qualifier body tokens (`lib`, `X86`, `Intrinsic`) in token-pasting
/// (`lib::X86::FEATURE_##E`), argument-terminated (`case Intrinsic::ID:`),
/// and forwarding `.def`-include macros (`X86_FEATURE_COMPAT(E) ->
/// X86_FEATURE(E) -> F(E)`) each yield exactly one `Delivered` fate per
/// expansion, with zero `Unrecorded` and zero F1 mismatches across both
/// `ClangCompat` levels.
#[test]
fn qualifiers_in_paste_and_forwarding_macros() {
    for compat in ClangCompat::ALL {
        check_qualifiers_in_paste_and_forwarding(compat);
    }
}

fn check_qualifiers_in_paste_and_forwarding(compat: ClangCompat) {
    let triple = "x86_64-unknown-linux-gnu";
    let mut cfg = PredefConfig::new(true);
    cfg.clang_compat = compat;
    let predefs = build_predefines(PREDEFINES, &cfg, &[]);

    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", WP5022_MAIN.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    opts.predefines = predefs;
    opts.pp_record = true;
    opts.pp_record_scope = PpRecordScope::Full;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(
        MemoryResolver::new().with_header("features.def", WP5022_DEF),
    ));
    pp.set_feature_queries(Box::new(
        ClangFeatures::new(triple, Std::Cxx26, &[]).unwrap().with_compat(compat),
    ));
    pp.enter_main_file(main);
    let mut seen = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        seen.push(t.span.lo);
    }
    let rec = pp.record().expect("recording is on");
    let c = rec.check_fates(&sm, &seen);
    assert!(c.mismatches.is_empty(), "{compat:?}: {c:?}");
    assert_eq!(c.unrecorded, 0, "{compat:?}: {c:?}");

    let sm_wrap = Sm { sm: &sm, main };
    let lib_fates = fates(&sm, rec, at(&sm_wrap, WP5022_MAIN, "lib::X86", 0));
    let x86_fates = fates(&sm, rec, at(&sm_wrap, WP5022_MAIN, "X86::FEATURE_", 0));
    let feat_fates = fates(&sm, rec, at(&sm_wrap, WP5022_MAIN, "FEATURE_##E", 0));
    assert_eq!(kinds(&lib_fates), ["delivered"; 6], "{compat:?}: {lib_fates:?}");
    assert_eq!(kinds(&x86_fates), ["delivered"; 6], "{compat:?}: {x86_fates:?}");
    assert_eq!(kinds(&feat_fates), ["pasted"; 6], "{compat:?}: {feat_fates:?}");

    let exps =
        |v: &[(Option<ExpIx>, Fate)]| -> Vec<Option<ExpIx>> { v.iter().map(|&(e, _)| e).collect() };
    let lib_exps = exps(&lib_fates);
    assert_eq!(lib_exps, exps(&x86_fates), "{compat:?}");
    assert_eq!(lib_exps, exps(&feat_fates), "{compat:?}");
    assert!(lib_exps.iter().all(Option::is_some), "{compat:?}: {lib_exps:?}");
    let mut uniq = lib_exps;
    uniq.sort();
    uniq.dedup();
    assert_eq!(uniq.len(), 6, "{compat:?}: one fate per expansion");

    for &(_, f) in &feat_fates {
        let Fate::Pasted { made } = f else { unreachable!() };
        assert_eq!(rec.made(&sm, made).unwrap().kind, MadeKind::Paste);
        let after: Vec<Fate> = rec.fates_of_made(&sm, made).collect();
        assert!(matches!(after[..], [Fate::Delivered { .. }]), "{compat:?}: {after:?}");
    }

    let intr_fates = fates(&sm, rec, at(&sm_wrap, WP5022_MAIN, "Intrinsic::ID", 0));
    assert_eq!(kinds(&intr_fates), ["delivered"; 2], "{compat:?}: {intr_fates:?}");
    assert!(intr_fates[0].0.is_some() && intr_fates[1].0.is_some());
    assert_ne!(intr_fates[0].0, intr_fates[1].0);

    assert_eq!(kinds(&fates(&sm, rec, at(&sm_wrap, WP5022_MAIN, "AVX)", 0))), ["pasted"]);
    assert_eq!(kinds(&fates(&sm, rec, at(&sm_wrap, WP5022_MAIN, "SSE))", 0))), ["pasted"]);
    assert_eq!(kinds(&fates(&sm, rec, at(&sm_wrap, WP5022_MAIN, "add)", 0))), ["delivered"]);
    assert_eq!(kinds(&fates(&sm, rec, at(&sm_wrap, WP5022_MAIN, "sub)", 0))), ["delivered"]);

    let mut def_arg_checked = 0usize;
    for (i, exp) in rec.exps().iter().enumerate() {
        let e = ExpIx::from_index(i);
        let name = interner.as_str(rec.def(exp.def).def.name());
        if matches!(name, "X86_FEATURE_COMPAT" | "X86_FEATURE") && exp.name.is_file() {
            let arg0 = rec.args(e).next().expect("arg 0");
            assert_eq!(arg0.toks.len(), 1);
            let af = fates(&sm, rec, arg0.toks[0]);
            assert_eq!(kinds(&af), ["pasted"], "{compat:?}: {name} arg {af:?}");
            let Fate::Pasted { made } = af[0].1 else { unreachable!() };
            let after: Vec<Fate> = rec.fates_of_made(&sm, made).collect();
            assert!(matches!(after[..], [Fate::Delivered { .. }]), "{compat:?}");
            def_arg_checked += 1;
        }
    }
    assert_eq!(def_arg_checked, 4, "{compat:?}: 2 calls per .def inclusion");
}

/// The location the client received the only delivered copy of the token
/// written at `l`.
fn delivered(sm: &SourceManager, rec: &PpRecord, l: Loc) -> Loc {
    let got: Vec<Loc> = rec
        .fates(sm, l)
        .filter_map(|(_, f)| match f {
            Fate::Delivered { at } => Some(at),
            _ => None,
        })
        .collect();
    let [at] = got[..] else { panic!("{got:?}") };
    at
}

/// KM-3 (spec/pp.md "Fates", `delivered_before`): what the client received
/// just before a delivered token. Inside one run (a buffer range or an
/// expansion entry, white space only between its tokens, a line end
/// included) it is `Run`; at a run's start it is the previous run's last
/// token in delivery order (`run_prev`): past an empty argument, and past
/// a directive line, which delivers nothing; the unit's first token is
/// `Start`. An undelivered location has no answer.
#[test]
fn delivered_before_runs_starts_and_gaps() {
    let src = concat!(
        "first a b\nc;\n",
        "#define M(x, y, z) x y z\n",
        "#define B int u v;\n",
        "M(p, , r) B\n",
        "#define D 1\n",
        "after;\n",
        "#define ID(x) x\n",
        "ID(\nq)\n",
    );
    with(src, |sm, rec, seen| {
        let before = |l: Loc| rec.delivered_before(sm, l);
        // The unit's first delivered token.
        assert_eq!(seen[0], at(sm, src, "first", 0));
        assert_eq!(before(seen[0]), Some(DeliveredBefore::Start));
        // Mid-run in a file, and at a file line start inside the run.
        assert_eq!(before(at(sm, src, "a b", 0)), Some(DeliveredBefore::Run));
        assert_eq!(before(at(sm, src, "c;", 0)), Some(DeliveredBefore::Run));
        // `M(p, , r)`: `r`'s copy starts a run; the empty argument put no
        // token there, so the previous run's last token is `p`'s copy.
        let p = delivered(sm, rec, at(sm, src, "p,", 0));
        let r = delivered(sm, rec, at(sm, src, "r)", 0));
        assert_eq!(
            before(p),
            Some(DeliveredBefore::Token(at(
                sm, src, ";
", 0
            )))
        );
        assert_eq!(before(r), Some(DeliveredBefore::Token(p)));
        // Mid-run in an object-like expansion entry.
        let int = delivered(sm, rec, at(sm, src, "int u", 0));
        let u = delivered(sm, rec, at(sm, src, "u v", 0));
        assert_eq!(before(int), Some(DeliveredBefore::Token(r)));
        assert_eq!(before(u), Some(DeliveredBefore::Run));
        // A directive line between two runs is no token: `after` follows
        // `B`'s last token.
        let semi = delivered(sm, rec, at(sm, src, "v;", 0).with_offset(1));
        assert_eq!(before(at(sm, src, "after", 0)), Some(DeliveredBefore::Token(semi)));
        // A landing written at a file line start (`q` in `ID(\nq)`) follows
        // the last token delivered before the invocation.
        let q = delivered(sm, rec, at(sm, src, "q)", 0));
        assert_eq!(
            before(q),
            Some(DeliveredBefore::Token(at(sm, src, "after;", 0).with_offset(5)))
        );
        // Not delivered: an invocation's name, a parameter, a directive's
        // token.
        assert_eq!(before(at(sm, src, "M(p", 0)), None);
        assert_eq!(before(at(sm, src, "ID(\n", 0)), None);
        assert_eq!(before(at(sm, src, "1\n", 0)), None);
    });
}

/// No answer without a full record.
#[test]
fn delivered_before_needs_a_full_record() {
    let src = "int a;\n";
    with_scope(src, PpRecordScope::Structure, |sm, rec, seen| {
        assert_eq!(rec.delivered_before(sm, seen[0]), None);
    });
}
