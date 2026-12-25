//! Shadow preprocessing (spec/pp.md "Shadow preprocessing"): the
//! divergence of the reads of a conditional or inclusion whose result may
//! differ when the volatile files' directives are removed or rewritten
//! ([cpp.cond], [cpp.include], [cpp.replace], [cpp.pragma],
//! [cpp.predefined], [cpp.line]); the controls whose reads stay `None`;
//! `influenced`; the off-identity of the record and of `-E`.
//!
//! The volatile files are those under `own/`; `t.cpp` (the main file) is
//! stable unless a test says otherwise.

mod common;
#[path = "../../kiln_driver/tests/toolchain/mod.rs"]
mod toolchain;

use common::{PREDEFINES, run_with};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, Std, TokKind};
use kiln_pp::{
    ClangFeatures, CondIx, DirGroup, Divergence, Havoc, HeaderSearch, IncIx, MemoryResolver,
    PpOptions, PpRecord, Preprocessor, PrintOptions, ReadOwner, RealFs, RecordFlags, SearchDirSpec,
    SearchList, Shadow, VolatileFn,
};
use kiln_source::{Loc, SourceManager};
use std::sync::Arc;
use std::time::Instant;

/// The classifier: files under `own/` are volatile, and `t.cpp` too when
/// `main` is.
fn volatile(main: bool) -> Shadow {
    Shadow::new(VolatileFn(Arc::new(move |f| {
        f.name.starts_with("own/") || (main && f.name == "t.cpp")
    })))
}

/// Runs `src` (main file `t.cpp`) with headers `hdrs` and shadow `sh`,
/// then calls `f` with the record and the dump.
fn with_shadow<R>(
    src: &str,
    hdrs: &[(&str, &str)],
    sh: Option<Shadow>,
    f: impl FnOnce(&PpRecord, String) -> R,
) -> R {
    with_shadow_opts(src, hdrs, sh, |_| {}, None, f)
}

/// [`with_shadow`], with `tweak` applied to the options, and the run cut
/// short before the token spelled `stop` (as a fatal error stops the
/// parser before the main file ends).
fn with_shadow_opts<R>(
    src: &str,
    hdrs: &[(&str, &str)],
    sh: Option<Shadow>,
    tweak: impl FnOnce(&mut PpOptions),
    stop: Option<&str>,
    f: impl FnOnce(&PpRecord, String) -> R,
) -> R {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    PREDEFINES.clone_into(&mut opts.predefines);
    opts.reproducible_time = Some(("Jan  1 2000".to_owned(), "00:00:00".to_owned()));
    opts.pp_record = true;
    opts.shadow = sh;
    tweak(&mut opts);
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    let mut r = MemoryResolver::new();
    for (n, t) in hdrs {
        r = r.with_header(n, t);
    }
    pp.set_include_resolver(Box::new(r));
    pp.enter_main_file(main);
    let mut toks: Vec<(Loc, String)> = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        let text = kiln_lex::spelling(&sm, &t, pp.lex_options()).into_owned();
        if stop == Some(text.as_str()) {
            break;
        }
        toks.push((t.span.lo, text));
    }
    let rec = pp.record().expect("recording is on");
    let d = rec.dump(&sm, &interner, &toks);
    f(rec, d)
}

/// The strongest divergence among the reads of `owner`.
fn div_of(rec: &PpRecord, owner: impl Into<ReadOwner>) -> Divergence {
    rec.reads(owner).iter().map(kiln_pp::Read::divergence).max().unwrap_or(Divergence::None)
}

/// The divergence of the reads of the last conditional opener in `src`.
fn last_cond(src: &str, hdrs: &[(&str, &str)], havoc: Havoc) -> Divergence {
    let mut sh = volatile(false);
    sh.havoc = havoc;
    with_shadow(src, hdrs, Some(sh), |rec, d| {
        let c = (0..rec.conds().len())
            .rev()
            .map(CondIx::from_index)
            .find(|&c| rec.cond(c).opener() == Some(c))
            .expect("a conditional");
        assert!(rec.shadow().is_some(), "{d}");
        div_of(rec, c)
    })
}

/// The final conditional's reads diverge (F1 and All).
fn diverges(src: &str, hdrs: &[(&str, &str)]) {
    for h in [Havoc::F1, Havoc::All] {
        let d = last_cond(src, hdrs, h);
        assert_ne!(d, Divergence::None, "{h:?}:\n{src}");
    }
}

/// The final conditional's reads are `None` (F1 and All).
fn same(src: &str, hdrs: &[(&str, &str)]) {
    for h in [Havoc::F1, Havoc::All] {
        assert_eq!(last_cond(src, hdrs, h), Divergence::None, "{h:?}:\n{src}");
    }
}

const OWN_X: (&str, &str) = ("own/x.h", "#define OWN_X 1\n");

// ---- the WP-3906 design's repros (its section 15.1), each diverging -------

/// i01 ([cpp.pragma], [cpp.replace]): a stable macro that pushes, made
/// empty by a volatile header; mentioned in stable text.
#[test]
fn i01_redefined_prologue() {
    diverges(
        "#define PROLOGUE _Pragma(\"push_macro(\\\"M\\\")\")\n#define M 0\n\
         #pragma push_macro(\"M\")\n#define M 1\n#pragma push_macro(\"M\")\n\
         #include \"own/kill.h\"\nPROLOGUE\n#pragma pop_macro(\"M\")\n\
         #pragma pop_macro(\"M\")\n#if M\n#endif\n",
        &[("own/kill.h", "#undef PROLOGUE\n#define PROLOGUE\n")],
    );
}

/// i03: the hook is defined by a volatile header and defaulted by a
/// stable one, which mentions it.
#[test]
fn i03_hook_in_stable_header() {
    diverges(
        "#include \"own/hooks.h\"\n#include \"dep/dep.h\"\n",
        &[
            ("own/hooks.h", "#define OWN_PROLOGUE\n"),
            (
                "dep/dep.h",
                "#define M 0\n#pragma push_macro(\"M\")\n#define M 1\n#ifndef OWN_PROLOGUE\n\
                 #define OWN_PROLOGUE _Pragma(\"push_macro(\\\"M\\\")\")\n#endif\n\
                 OWN_PROLOGUE\n#pragma pop_macro(\"M\")\n#if M\n#endif\n",
            ),
        ],
    );
}

/// i14 ([cpp.pragma]): the operand of a `push_macro` is a macro a
/// volatile header rebinds.
#[test]
fn i14_pragma_operand_macro() {
    diverges(
        "#define S \"M\"\n#include \"own/s.h\"\n#define M 1\n#pragma push_macro(\"M\")\n\
         #define M 2\n#pragma push_macro(S)\n#define M 3\n#pragma pop_macro(\"M\")\n\
         #if M == 2\n#endif\n",
        &[("own/s.h", "#undef S\n#define S \"X\"\n")],
    );
}

/// i14b ([cpp.pragma.op]): the same through `_Pragma` at file scope.
#[test]
fn i14b_pragma_operator_operand() {
    diverges(
        "#define S \"push_macro(\\\"M\\\")\"\n#include \"own/s.h\"\n#define M 1\n\
         #pragma push_macro(\"M\")\n#define M 2\n_Pragma(S)\n#define M 3\n\
         #pragma pop_macro(\"M\")\n#if M == 2\n#endif\n",
        &[("own/s.h", "#undef S\n#define S \"push_macro(\\\"X\\\")\"\n")],
    );
}

/// i02 ([cpp.predefined] `__COUNTER__`): a stable use of a macro a
/// volatile header rebinds away from `__COUNTER__`.
#[test]
fn i02_counter() {
    diverges(
        "#define ID __COUNTER__\n#include \"own/kill.h\"\nenum { e = ID };\n\
         #if __COUNTER__ != 0\n#endif\n",
        &[("own/kill.h", "#undef ID\n#define ID 0\n")],
    );
}

/// i06: a volatile push shifts a stable pop onto a `__COUNTER__`
/// definition.
#[test]
fn i06_shifted_stack() {
    diverges(
        "#define ID 0\n#pragma push_macro(\"ID\")\n#undef ID\n#define ID __COUNTER__\n\
         #pragma push_macro(\"ID\")\n#include \"own/shift.h\"\n#pragma pop_macro(\"ID\")\n\
         #pragma pop_macro(\"ID\")\nenum { e = ID };\n#if __COUNTER__ == 0\n#endif\n",
        &[("own/shift.h", "#pragma push_macro(\"ID\")\n")],
    );
}

/// i07 ([cpp.line]): a `#line` in a group of a diverging conditional.
#[test]
fn i07_line_in_diverged_group() {
    diverges(
        "#include \"own/x.h\"\n#if OWN_X\n#line 100\n#endif\n#if __LINE__ < 50\n#endif\n",
        &[OWN_X],
    );
}

/// i07b ([cpp.line]): a `#line` whose operand is a volatile macro.
#[test]
fn i07b_line_operand() {
    diverges(
        "#include \"own/ln.h\"\n#ifndef OWN_LN\n#define OWN_LN 10\n#endif\n#line OWN_LN\n\
         #if __LINE__ < 50\n#endif\n",
        &[("own/ln.h", "#define OWN_LN 100\n")],
    );
}

/// i08b ([cpp.include]): a volatile push shifts the pop that restores a
/// guard macro; the second inclusion's guard read diverges.
#[test]
fn i08b_guard_restored_by_pop() {
    let src = "#include \"dep/g.h\"\n#undef DEP_G\n#pragma push_macro(\"DEP_G\")\n\
               #define DEP_G\n#pragma push_macro(\"DEP_G\")\n#include \"own/shift.h\"\n\
               #pragma pop_macro(\"DEP_G\")\n#pragma pop_macro(\"DEP_G\")\n\
               #include \"dep/g.h\"\n#if PASS == 2\n#endif\n";
    let hdrs = [
        ("dep/g.h", "#ifndef DEP_G\n#define DEP_G\n#define PASS 1\n#endif\n"),
        ("own/shift.h", "#pragma push_macro(\"DEP_G\")\n"),
    ];
    // The guard decision has no read of its own before step 2 (K2): the
    // diverging skip is a world-unknown, so the later read diverges.
    with_shadow(src, &hdrs, Some(volatile(false)), |rec, d| {
        assert!(rec.shadow().unwrap().stats.world_unknowns > 0, "{d}");
    });
    diverges(src, &hdrs);
}

/// i10 ([cpp.cond]): a push in the skipped group of a diverging
/// conditional.
#[test]
fn i10_push_in_skipped_group() {
    diverges(
        "#include \"own/x.h\"\n#define M 0\n#pragma push_macro(\"M\")\n#define M 1\n\
         #if !OWN_X\n#pragma push_macro(\"M\")\n#endif\n#pragma pop_macro(\"M\")\n\
         #if M\n#endif\n",
        &[OWN_X],
    );
}

/// j2: a stable macro a volatile header undefines, mentioned as a plain
/// identifier.
#[test]
fn j2_owned_undef() {
    diverges(
        "#define M 0\n#define PROLOGUE _Pragma(\"push_macro(\\\"M\\\")\")\n\
         #include \"own/kill.h\"\nPROLOGUE\n#undef M\n#define M 1\n\
         #pragma pop_macro(\"M\")\n#if M\n#endif\n",
        &[("own/kill.h", "#undef PROLOGUE\n")],
    );
}

/// j3: a volatile macro mentioned in an `#if` operand, then a stacked
/// name.
#[test]
fn j3_mention_in_if() {
    diverges(
        "#include \"own/f.h\"\n#define M 0\n#pragma push_macro(\"M\")\n#define M 1\n\
         #if OWN_F\n#endif\n#pragma pop_macro(\"M\")\n#if M\n#endif\n",
        &[("own/f.h", "#define OWN_F _Pragma(\"push_macro(\\\"M\\\")\") 1\n")],
    );
}

/// j5 ([cpp.include]): an include operand that is a volatile macro.
#[test]
fn j5_include_operand() {
    diverges(
        "#include \"own/h.h\"\n#ifndef OWN_HDR\n#define OWN_HDR \"dep/b.h\"\n#endif\n\
         #include OWN_HDR\n#if M == 1\n#endif\n",
        &[
            ("own/h.h", "#define OWN_HDR \"dep/a.h\"\n"),
            ("dep/a.h", "#define M 1\n"),
            ("dep/b.h", "#define M 2\n"),
        ],
    );
}

/// j1-like: volatile macros that push and pop around a stable rebinding.
/// Here `OWN_PUSH`/`OWN_POP` are defined, so this is a real divergence,
/// not the client's j1 (whose push and pop come from two rebindings and
/// which is `None` under `F1`, `Indirect` under `All`); that shape is
/// pinned with the havoc of step 2.
#[test]
fn j1_owned_push_pop() {
    diverges(
        "#include \"own/pp.h\"\n#define M 0\nOWN_PUSH\n#undef M\n#define M 1\nOWN_POP\n\
         #if M\n#endif\n",
        &[(
            "own/pp.h",
            "#define OWN_PUSH _Pragma(\"push_macro(\\\"M\\\")\")\n\
             #define OWN_POP _Pragma(\"pop_macro(\\\"M\\\")\")\n",
        )],
    );
}

/// [cpp.include] (`#import`): a stable file entered under a diverging
/// conditional, then `#import`ed: whether the `#import` enters it may
/// differ, so the binding it would make diverges.
#[test]
fn import_after_influenced_entry() {
    diverges(
        "#include \"own/x.h\"\n#if OWN_X\n#include \"dep/a.h\"\n#endif\n#undef M\n\
         #define M 1\n#import \"dep/a.h\"\n#if M == 1\n#endif\n",
        &[OWN_X, ("dep/a.h", "#undef M\n#define M 2\n")],
    );
}

// ---- direct ----------------------------------------------------------------

/// A read of a name a volatile `#define` bound is `Direct`
/// ([cpp.cond]/1, `defined`).
#[test]
fn direct_reads() {
    let src = "#include \"own/x.h\"\n#if defined(OWN_X)\n#endif\n#ifdef OWN_X\n#endif\n";
    with_shadow(src, &[OWN_X], Some(volatile(false)), |rec, d| {
        let opens: Vec<_> = (0..rec.conds().len())
            .map(CondIx::from_index)
            .filter(|&c| rec.cond(c).opener() == Some(c))
            .collect();
        assert_eq!(opens.len(), 2, "{d}");
        for c in opens {
            assert_eq!(div_of(rec, c), Divergence::Direct, "{d}");
        }
        assert!(d.contains(" div=direct"), "{d}");
        assert!(d.starts_with("shadow havoc=f1\n") || d.contains("\nshadow havoc=f1\n"), "{d}");
    });
}

// ---- controls: None ----------------------------------------------------------

const STACKED: &str = "#define M 1\n#pragma push_macro(\"M\")\n#define M 2\n\
                       #pragma pop_macro(\"M\")\nFOO M __LINE__ __COUNTER__\n\
                       #ifdef UNTOUCHED\n#endif\n#if M == 1 && __LINE__ > 2\n#endif\n";

/// No volatile file: every read is `None` and no row is influenced.
#[test]
fn control_no_volatile_file() {
    same(STACKED, &[]);
    with_shadow(STACKED, &[], Some(volatile(false)), |rec, d| {
        for c in 0..rec.conds().len() {
            assert!(!rec.influenced(CondIx::from_index(c)), "{d}");
        }
        assert!(!d.contains(" div="), "{d}");
        assert!(!d.contains(" influenced"), "{d}");
        assert!(!rec.gaps().contains(RecordFlags::SHADOW_INCOMPLETE), "{d}");
    });
}

/// Volatile files that define and stack names the stable text never
/// mentions change nothing.
#[test]
fn control_unmentioned_volatile_names() {
    let src = format!("#include \"own/n.h\"\n{STACKED}");
    let hdrs = [(
        "own/n.h",
        "#define OWN_UNUSED 1\n#pragma push_macro(\"OWN_UNUSED\")\n#undef OWN_UNUSED\n\
         #define OWN_OTHER(x) x\n",
    )];
    same(&src, &hdrs);
    with_shadow(&src, &hdrs, Some(volatile(false)), |rec, d| {
        for c in 0..rec.conds().len() {
            assert!(!rec.influenced(CondIx::from_index(c)), "{d}");
        }
        assert_eq!(rec.shadow().unwrap().stats.world_unknowns, 0, "{d}");
    });
}

/// A stable `#ifdef` of a name no volatile file touches.
#[test]
fn control_untouched_ifdef() {
    same("#include \"own/x.h\"\n#ifdef UNTOUCHED\n#endif\n", &[OWN_X]);
}

/// r6: a volatile header's balanced push/rebind/pop leaves the stable
/// binding provably the same.
#[test]
fn r6_balanced_volatile_stack() {
    same(
        "#define M 1\n#include \"own/r.h\"\n#if M\n#endif\n",
        &[(
            "own/r.h",
            "#pragma push_macro(\"M\")\n#undef M\n#define M 9\n#pragma pop_macro(\"M\")\n",
        )],
    );
}

/// r11: `defined` is not a mention: a stacked name read later stays
/// `None`, while the group between is influenced.
#[test]
fn r11_defined_is_not_a_mention() {
    let src = "#include \"own/x.h\"\n#define M 0\n#pragma push_macro(\"M\")\n#define M 1\n\
               #pragma pop_macro(\"M\")\n#if defined(OWN_X)\n#if 1\n#endif\n#endif\n\
               #if M\n#endif\n";
    with_shadow(src, &[OWN_X], Some(volatile(false)), |rec, d| {
        let opens: Vec<_> = (0..rec.conds().len())
            .map(CondIx::from_index)
            .filter(|&c| rec.cond(c).opener() == Some(c))
            .collect();
        assert_eq!(opens.len(), 3, "{d}");
        assert_eq!(div_of(rec, opens[0]), Divergence::Direct, "{d}");
        assert!(!rec.influenced(opens[0]), "{d}");
        assert!(rec.influenced(opens[1]), "{d}");
        assert_eq!(div_of(rec, opens[2]), Divergence::None, "{d}");
        assert!(!rec.influenced(opens[2]), "{d}");
        assert!(d.contains(" influenced"), "{d}");
    });
}

/// A stable header entered from a volatile main file: `__INCLUDE_LEVEL__`
/// and `__FILE__` may differ; the same header from a stable main file
/// does not ([cpp.predefined]).
#[test]
fn r10_chain_builtins() {
    let hdrs = [("dep/d.h", "#if __INCLUDE_LEVEL__ == 1\n#endif\n")];
    let src = "#include \"dep/d.h\"\n";
    for (main, want) in [(true, true), (false, false)] {
        with_shadow(src, &hdrs, Some(volatile(main)), |rec, d| {
            let c = CondIx::from_index(0);
            assert_eq!(div_of(rec, c) != Divergence::None, want, "main {main}:\n{d}");
        });
    }
}

// ---- off-identity ------------------------------------------------------------

/// The sources the identity tests run.
const SAMPLES: &[&str] = &[
    STACKED,
    "#include \"own/x.h\"\n#if OWN_X\n#line 100\n#endif\n#if __LINE__ < 50\n#endif\nint a;\n",
    "#include \"own/pp.h\"\n#define M 0\nOWN_PUSH\n#undef M\n#define M 1\nOWN_POP\n#if M\nint m;\n#endif\n",
    "#include \"dep/g.h\"\n#include \"dep/g.h\"\n#ifndef PASS\n#error no\n#endif\n",
    "#define F(x, ...) x __VA_OPT__(+) __VA_ARGS__\nF(1) F(1,) F(1, 2, 3)\n#undef F\nF(1)\n",
];

fn sample_headers() -> [(&'static str, &'static str); 3] {
    [
        OWN_X,
        (
            "own/pp.h",
            "#define OWN_PUSH _Pragma(\"push_macro(\\\"M\\\")\")\n\
             #define OWN_POP _Pragma(\"pop_macro(\\\"M\\\")\")\n",
        ),
        ("dep/g.h", "#ifndef DEP_G\n#define DEP_G\n#define PASS 1\n#endif\n"),
    ]
}

/// The dump without its shadow additions.
fn strip_shadow(d: &str) -> String {
    d.lines()
        .filter(|l| !l.starts_with("shadow havoc="))
        .map(|l| {
            l.replace(" div=direct", "").replace(" div=indirect", "").replace(" influenced", "")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// With shadow preprocessing off the dump has none of its additions; on,
/// the record is otherwise the same.
#[test]
fn record_identity_off_and_on() {
    let hdrs = sample_headers();
    for src in SAMPLES {
        let off = with_shadow(src, &hdrs, None, |rec, d| {
            assert!(rec.shadow().is_none());
            assert!(!d.contains("shadow") && !d.contains(" div=") && !d.contains(" influenced"));
            for c in 0..rec.conds().len() {
                assert!(rec.influenced(CondIx::from_index(c)), "off fails closed");
            }
            for c in 0..rec.conds().len() {
                assert_eq!(div_of(rec, CondIx::from_index(c)), Divergence::None);
            }
            for i in 0..rec.incs().len() {
                assert_eq!(div_of(rec, IncIx::from_index(i)), Divergence::None);
            }
            d
        });
        let on = with_shadow(src, &hdrs, Some(volatile(false)), |_, d| d);
        assert_eq!(strip_shadow(&on), strip_shadow(&off), "{src}");
    }
}

/// `-E` is the same with shadow preprocessing on and off.
#[test]
fn e_identical_on_and_off() {
    for print in
        [PrintOptions::default(), PrintOptions { line_markers: true, ..PrintOptions::default() }]
    {
        for src in SAMPLES {
            let r = || {
                let mut r = MemoryResolver::new();
                for (n, t) in sample_headers() {
                    r = r.with_header(n, t);
                }
                r
            };
            let off = run_with(src, r(), print, |o| o.pp_record = true);
            let on = run_with(src, r(), print, |o| o.shadow = Some(volatile(true)));
            assert_eq!(on.text, off.text, "-E of:\n{src}");
            assert_eq!(on.diags, off.diags, "diagnostics of:\n{src}");
        }
    }
}

// ---- a real translation unit ---------------------------------------------------

/// libstdc++'s search list and the predefines for this host (`None`
/// without libstdc++ headers).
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

/// What a run of `<bits/stdc++.h>` checks.
struct HostRun {
    toks: Vec<String>,
    reads: usize,
    diverging: usize,
    influenced: usize,
    rows: usize,
    world: u32,
    bytes: usize,
}

/// `<bits/stdc++.h>` with recording `rec` and shadow preprocessing `sh`
/// (`None` without libstdc++ headers).
fn host_run(test: &str, rec: bool, sh: Option<Shadow>) -> Option<HostRun> {
    let (triple, dirs, pre) = host_search(test)?;
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", "#include <bits/stdc++.h>\n".to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    opts.predefines = pre;
    opts.reproducible_time = Some(("Jan  1 2000".to_owned(), "00:00:00".to_owned()));
    opts.pp_record = rec;
    opts.shadow = sh;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    let mut fs = RealFs::new();
    let list = SearchList::build(&dirs, true, &mut fs);
    pp.set_include_resolver(Box::new(HeaderSearch::new(fs, list)));
    pp.set_feature_queries(Box::new(ClangFeatures::new(triple, Std::Cxx26, &[]).unwrap()));
    pp.enter_main_file(main);
    let mut toks = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        toks.push(format!("{} {:?}", t.span.lo.to_raw(), t.kind));
    }
    let mut run =
        HostRun { toks, reads: 0, diverging: 0, influenced: 0, rows: 0, world: 0, bytes: 0 };
    if let Some(rec) = pp.record() {
        run.rows = rec.conds().len();
        run.bytes = rec.bytes();
        for c in 0..rec.conds().len() {
            let c = CondIx::from_index(c);
            let r = rec.reads(c);
            run.reads += r.len();
            run.diverging += r.iter().filter(|r| r.divergence() != Divergence::None).count();
            run.influenced += usize::from(rec.influenced(c));
        }
        run.world = rec.shadow().map_or(0, |s| s.stats.world_unknowns);
    }
    Some(run)
}

/// `<bits/stdc++.h>` with nothing volatile: the same tokens as with
/// shadow preprocessing off, every read `None`, no row influenced
/// (skipped without libstdc++ headers).
#[test]
fn real_tu_nothing_volatile() {
    let none = || Shadow::new(VolatileFn(Arc::new(|_| false)));
    let Some(on) = host_run("real_tu_nothing_volatile", true, Some(none())) else { return };
    let off = host_run("real_tu_nothing_volatile", true, None).unwrap();
    assert!(on.toks == off.toks, "tokens differ with shadow preprocessing on and off");
    assert!(on.reads > 1000, "{} reads", on.reads);
    assert_eq!((on.diverging, on.influenced, on.world), (0, 0, 0));
    assert_eq!(off.influenced, off.rows, "off fails closed");
    println!("record {} B off, {} B on, {} rows", off.bytes, on.bytes, on.rows);
}

/// The cost of shadow preprocessing on `<bits/stdc++.h>` with nothing
/// volatile. `KILN_PP_SHADOW_COST=<n>` runs `n` interleaved triples
/// (plain `-E`, recording, recording with shadow preprocessing) and
/// prints each mode's median and the median ratio of shadow to recording
/// within a triple; `KILN_PP_SHADOW_COST=plain|record|shadow` runs one
/// mode 5 times (for a peak-RSS measurement per process). No-op when
/// unset (spec/pp.md "Shadow preprocessing", cost).
#[test]
fn shadow_cost() {
    let Ok(mode) = std::env::var("KILN_PP_SHADOW_COST") else { return };
    let none = || Shadow::new(VolatileFn(Arc::new(|_| false)));
    let time = |m: &str| {
        let sh = (m == "shadow").then(none);
        let s = Instant::now();
        let r = host_run("shadow_cost", m != "plain", sh)?;
        let t = s.elapsed().as_secs_f64() * 1000.0;
        std::hint::black_box(r.toks.len());
        Some(t)
    };
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let modes = ["plain", "record", "shadow"];
    if let Ok(n) = mode.parse::<usize>() {
        let mut t = [Vec::new(), Vec::new(), Vec::new()];
        let mut ratio = Vec::new();
        for _ in 0..n {
            for (i, m) in modes.iter().enumerate() {
                let Some(x) = time(m) else { return };
                t[i].push(x);
            }
            ratio.push(t[2].last().unwrap() / t[1].last().unwrap());
        }
        for (i, m) in modes.iter().enumerate() {
            println!("shadow-cost {m}: median {:.1} ms of {n}", median(&mut t[i]));
        }
        println!("shadow-cost shadow/record: median ratio {:.4}", median(&mut ratio));
    } else {
        let mut t = Vec::new();
        for _ in 0..5 {
            let Some(x) = time(&mode) else { return };
            t.push(x);
        }
        println!("shadow-cost {mode}: median {:.1} ms of 5", median(&mut t));
    }
}

/// `SHADOW_INCOMPLETE` fails closed on the read side too: once the run
/// could not be followed (here the include depth limit, [cpp.include]),
/// every read is `Indirect`, both those made before the gap and after it,
/// through `Read::divergence` and `PpRecord::divergence` alike, also when
/// the run is cut short before the main file ends ([cpp.cond]).
#[test]
fn incomplete_reads_fail_closed() {
    let src =
        "#define FOO 1\n#ifdef FOO\n#endif\n#include \"r.h\"\nint stopper;\n#if FOO\n#endif\n";
    let hdrs = [("r.h", "#include \"r.h\"\n")];
    // To the end, and cut short after the flag turned on (only the read
    // made before it is in the record).
    for (stop, want) in [(None, 2), (Some("stopper"), 1)] {
        let sh = Some(volatile(false));
        with_shadow_opts(
            src,
            &hdrs,
            sh,
            |o| o.max_include_depth = 4,
            stop,
            |rec, d| {
                assert!(rec.gaps().contains(RecordFlags::SHADOW_INCOMPLETE), "{d}");
                let mut n = 0;
                for c in (0..rec.conds().len()).map(CondIx::from_index) {
                    for rd in rec.reads(c) {
                        n += 1;
                        assert_eq!(rd.divergence(), Divergence::Indirect, "{stop:?}: {d}");
                        assert_eq!(rec.divergence(rd), Divergence::Indirect, "{stop:?}: {d}");
                    }
                }
                assert_eq!(n, want, "{stop:?}: {d}");
                let bare = d.lines().any(|l| l.starts_with("read ") && !l.contains(" div="));
                assert!(!bare, "{stop:?}: {d}");
            },
        );
    }
}

/// The reads of a `push_macro` / `pop_macro` event made inside a macro
/// expansion ([cpp.pragma.op]) are not followed by shadow preprocessing
/// yet: with it on, each is `Indirect` (fails closed); with it off, `None`.
#[test]
fn stack_event_reads_fail_closed() {
    let src = "#define A 1\n#define M 1\n#define PUSH_IF_1 _Pragma(\"push_macro(\\\"M\\\")\")\n\
               #define XCAT(a,b) CAT(a,b)\n#define CAT(a,b) a##b\nXCAT(PUSH_IF_, A)\n\
               #pragma pop_macro(\"M\")\n";
    for (sh, want) in [(Some(volatile(false)), Divergence::Indirect), (None, Divergence::None)] {
        with_shadow(src, &[], sh, |rec, d| {
            let mut n = 0;
            for i in 0..rec.stack_events().len() {
                for rd in rec.reads(ReadOwner::Stack(i as u32)) {
                    n += 1;
                    assert_eq!(rd.divergence(), want, "{d}");
                }
            }
            assert!(n >= 5, "{d}");
        });
    }
}

/// The record of a PCH prefix with stack-event reads ([cpp.pragma.op]: a
/// `_Pragma` push inside a nested expansion), restored into a consumer
/// ([cpp.include]/2): every restored read, the stack events' included,
/// follows the consumer's shadow setting. Producer off and consumer on:
/// the record is `SHADOW_INCOMPLETE` and each read is `Indirect`. Producer
/// on and consumer off: each read is `None` again.
#[test]
fn restored_stack_reads_follow_the_consumer() {
    use kiln_pp::RecordCarry;
    use kiln_snap::{Reader, Writer, from_bytes, to_bytes};
    const PREFIX: &str = "#define A 1\n#define M 1\n\
        #define PUSH_IF_1 _Pragma(\"push_macro(\\\"M\\\")\")\n\
        #define XCAT(a,b) CAT(a,b)\n#define CAT(a,b) a##b\nXCAT(PUSH_IF_, A)\n#if A\n#endif\n";
    let opts = |on: bool| {
        let mut o = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut o.predefines);
        o.pp_record = true;
        o.shadow = on.then(|| volatile(false));
        o
    };
    for (prod, cons, want) in [(false, true, Divergence::Indirect), (true, false, Divergence::None)]
    {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts(prod));
        let pf = sm.add_virtual("prefix.h", PREFIX.to_owned()).unwrap();
        pp.enter_main_file(pf);
        while pp.next().kind != TokKind::Eof {}
        pp.end_main_file().unwrap();
        let mut we = Writer::new();
        engine.snap_put(&mut we).unwrap();
        let mut w = Writer::new();
        pp.snap_put(&mut w).unwrap();
        pp.snap_put_record(&mut w);
        let bytes = w.into_bytes();

        let interner2: Interner = from_bytes(&to_bytes(&interner)).unwrap();
        let sm2: SourceManager = from_bytes(&to_bytes(&sm)).unwrap();
        let mut engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
        engine2.snap_restore(&mut Reader::new(&we.into_bytes())).unwrap();
        let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, opts(cons));
        let mut r = Reader::new(&bytes);
        pp2.snap_restore(&mut r).unwrap();
        assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
        let main = "#pragma pop_macro(\"M\")\n#if M\n#endif\n";
        let m = sm2.add_virtual("t.cpp", main.to_owned()).unwrap();
        pp2.enter_next_main_file(m).unwrap();
        while pp2.next().kind != TokKind::Eof {}
        let rec = pp2.record().unwrap();
        let what = format!("producer {prod}, consumer {cons}");
        assert_eq!(rec.gaps().contains(RecordFlags::SHADOW_INCOMPLETE), cons, "{what}");
        let mut n = 0;
        for i in 0..rec.stack_events().len() {
            for rd in rec.reads(ReadOwner::Stack(i as u32)) {
                n += 1;
                assert_eq!(rd.divergence(), want, "{what}: stack event {i}");
                assert_eq!(rec.divergence(rd), want, "{what}: stack event {i}");
            }
        }
        assert!(n >= 5, "{what}: {n} stack reads");
        for c in (0..rec.conds().len()).map(CondIx::from_index) {
            for rd in rec.reads(c) {
                assert_eq!(rd.divergence(), want, "{what}: condition {}", c.index());
            }
        }
    }
}
