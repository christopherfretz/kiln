//! Fates (spec/pp.md "Preprocessing record", "Fates"; KM-1): what became
//! of every copy of a written token, checked against the tokens the client
//! received (F1, closed world), through forwarded arguments (F2), pastes
//! and placemarkers (F3), made tokens (F4), `__VA_OPT__` and dropped
//! arguments (F5), and determinism and cost (F6) ([cpp.subst],
//! [cpp.stringize], [cpp.concat], [cpp.rescan], [cpp.cond], [cpp.pragma.op]).

mod common;

use common::PREDEFINES;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, Std, TokKind};
use kiln_pp::state::PpState;
use kiln_pp::{
    ClangFeatures, DirGroup, ExpIx, Fate, HeaderSearch, MadeKind, MemoryResolver, PpOptions,
    PpRecord, PpRecordScope, Preprocessor, RealFs, SearchDirSpec, SearchList,
};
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
fn host_search() -> Option<(&'static str, Vec<SearchDirSpec>, String)> {
    let triple = match std::env::consts::ARCH {
        "aarch64" => "aarch64-unknown-linux-gnu",
        "x86_64" => "x86_64-unknown-linux-gnu",
        _ => return None,
    };
    let resource = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resource");
    let list =
        std::fs::read_to_string(resource.join(format!("include-paths/{triple}.txt"))).ok()?;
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
    let Some((triple, dirs, pre)) = host_search() else {
        println!("skipped: no libstdc++ headers on this host");
        return;
    };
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
}
