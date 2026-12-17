//! WP-5420: every `UnknownText` refusal carries a witness (spec/ast.md
//! §4.3.1). Each unit is reduced from real code; the verdicts are the ones
//! placement gave before the witness existed.
use std::sync::Arc;

use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::{
    PlacementHazardReport, PlacementHazardRule, PlacementOptions, UnknownTextClass,
    UnknownTextWitness, placement_admissible_with_options, placement_unknown_text_witness,
    placement_unknown_text_witness_in,
};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions};
use kiln_pp::{MemoryResolver, PpOptions, PpRecordScope, Preprocessor};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

use super::{R, Unit, after, before};

/// Like `with_source_unit`, but a unit with errors is still inspected and
/// declaration extents can be switched off.
fn with_any_unit(
    name: &str,
    code: &str,
    scope: PpRecordScope,
    decl_extents: bool,
    inspect: impl FnOnce(Unit<'_>),
) {
    let sm = SourceManager::new();
    let i = Arc::new(Interner::new());
    let main = sm.add_virtual(name, code.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { std: Std::Cxx26, decl_extents, ..Default::default() };
    let mut po = PpOptions::new(Std::Cxx26);
    po.pp_record = true;
    po.pp_record_scope = scope;
    po.parser_pragmas = true;
    po.modules = Some(kiln_pp::ModuleOptions::default());
    let mut pp = Preprocessor::new(&sm, &engine, &i, po);
    pp.set_include_resolver(Box::new(MemoryResolver::new()));
    pp.enter_main_file(main);
    let (tu, pp) = kiln_parse::parse_preprocessed(
        pp,
        Arc::clone(&i),
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
    );
    inspect(Unit { ast: &tu.ast, sm: &sm, pp: pp.record().unwrap(), main });
}

const SCOPES: [PpRecordScope; 2] = [PpRecordScope::Structure, PpRecordScope::Full];

fn off() -> PlacementOptions {
    PlacementOptions::off()
}

fn a8() -> PlacementOptions {
    PlacementOptions::off().with_observed_unit_scope()
}

/// The verdict is `UnknownText` and every carrier agrees on its witness.
fn witness(u: &Unit<'_>, at: usize, opts: &PlacementOptions, ctx: &str) -> UnknownTextWitness {
    let off = u32::try_from(at).unwrap();
    let report = u.hazards(at, opts);
    assert_eq!(report.verdict, Err(R::UnknownText), "{ctx}: {report:?}");
    let plain = placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, off, opts);
    assert_eq!(plain, Err(R::UnknownText), "{ctx}");
    let w = report.unknown_text_witness().unwrap_or_else(|| panic!("{ctx}: {report:?}")).clone();
    let first = report.blocking_hazards().next().unwrap();
    assert_eq!(first.reason, R::UnknownText, "{ctx}");
    assert_eq!(first.unknown_text.as_ref(), Some(&w), "{ctx}");
    assert!(first.to_string().contains(&format!("unknown_text={w}")), "{ctx}: {first}");
    let api = placement_unknown_text_witness(u.ast, u.sm, u.pp, u.main, off, opts);
    assert_eq!(api.as_ref(), Some(&w), "{ctx}");
    w
}

fn assert_hazard_witnesses_complete(report: &PlacementHazardReport, ctx: &str) {
    for h in &report.hazards {
        assert_eq!(h.unknown_text.is_some(), h.reason == R::UnknownText, "{ctx}: {h}");
    }
}

/// Step 6: the first unaccounted live token of the gap, with the gap.
#[test]
fn wp5420_gap_token_witnesses() {
    let cases = [
        (
            "#define SEMI ;\nnamespace legacy { int a; SEMI int moved(); }",
            "SEMI int",
            "SEMI",
            UnknownTextClass::MacroInvocation { name: "SEMI".to_owned() },
            "int moved",
        ),
        (
            "namespace legacy { int a; @ int moved(); }",
            "@ int",
            "@",
            UnknownTextClass::InvalidToken,
            // The parser recovers past `int moved();`, so the gap runs to `}`.
            "}",
        ),
        (
            "namespace legacy { int a; [[maybe_unused]]; int moved(); }",
            "[[",
            "[",
            UnknownTextClass::AttributeDeclaration,
            "int moved",
        ),
    ];
    for (code, token, spelling, class, gap_end) in cases {
        for scope in SCOPES {
            with_any_unit("placements.cpp", code, scope, true, |u| {
                let at = before(code, "int moved");
                let legacy = u.ns("legacy");
                for (label, opts) in [("off", off()), ("a8", a8())] {
                    let ctx = format!("{code:?} {scope:?} {label}");
                    let w = witness(&u, at, &opts, &ctx);
                    assert_eq!(w.rule, PlacementHazardRule::GapOrBoundary, "{ctx}");
                    assert_eq!(w.class, class, "{ctx}");
                    let tok = w.token.as_ref().unwrap();
                    assert_eq!(tok.spelling, spelling, "{ctx}");
                    let lo = u32::try_from(before(code, token)).unwrap();
                    let hi = lo + u32::try_from(spelling.len()).unwrap();
                    assert_eq!(tok.site.byte_range, (lo, hi), "{ctx}");
                    assert!(tok.site.file.ends_with("placements.cpp"), "{ctx}");
                    let gap = w.gap.as_ref().unwrap();
                    let gap_lo = u32::try_from(after(code, "int a;")).unwrap();
                    let gap_hi = u32::try_from(before(code, gap_end)).unwrap();
                    assert_eq!(gap.byte_range, (gap_lo, gap_hi), "{ctx}");
                    let off = u32::try_from(at).unwrap();
                    let scoped = placement_unknown_text_witness_in(
                        u.ast, u.sm, u.pp, u.main, off, legacy, &opts,
                    );
                    assert_eq!(scoped.as_ref(), Some(&w), "{ctx}");
                }
                assert_eq!(u.at(at), Err(R::UnknownText));
                assert_eq!(u.at_in(at, legacy), Err(R::UnknownText));
            });
        }
    }
}

/// A module declaration has no member extent (step 6).
#[test]
fn wp5420_module_declaration_witness() {
    let code = "export module m;\nint x;";
    for scope in SCOPES {
        with_any_unit("placements.cpp", code, scope, true, |u| {
            let w = witness(&u, 0, &off(), &format!("{scope:?}"));
            assert_eq!(w.class, UnknownTextClass::ModuleDeclaration);
            let tok = w.token.unwrap();
            assert_eq!((tok.spelling.as_str(), tok.site.byte_range), ("export", (0, 6)));
            assert_eq!(w.gap.unwrap().byte_range, (0, 17));
        });
    }
}

/// Structural refusals of steps 5 and 6 carry no token.
#[test]
fn wp5420_structural_lexical_witnesses() {
    let splice = "namespace ns { void f(); \\\n}";
    let cases: [(&str, usize, UnknownTextClass); 4] = [
        (splice, splice.find('\\').unwrap() + 1, UnknownTextClass::LineSplice),
        ("\u{feff}int moved();", 0, UnknownTextClass::ByteOrderMark),
        ("// \u{e9}\nint moved();", 4, UnknownTextClass::NotCharBoundary),
        ("int moved();", 40, UnknownTextClass::OffsetPastEnd),
    ];
    for (code, at, class) in cases {
        for scope in SCOPES {
            with_any_unit("placements.cpp", code, scope, true, |u| {
                let ctx = format!("{code:?} {scope:?}");
                let w = witness(&u, at, &off(), &ctx);
                assert_eq!((w.rule, &w.class), (PlacementHazardRule::GapOrBoundary, &class));
                assert!(w.token.is_none(), "{ctx}");
                // Only the splice is found while lexing the gap.
                assert_eq!(w.gap.is_some(), class == UnknownTextClass::LineSplice, "{ctx}");
            });
        }
    }
    with_any_unit(
        "placements.cpp",
        "namespace ns { int a; int b; }",
        PpRecordScope::Full,
        false,
        |u| {
            let w = witness(&u, 22, &off(), "no extents");
            assert_eq!(w.class, UnknownTextClass::NoDeclExtents);
        },
    );
}

/// Step 7: an unstable bracketed macro mention (R2), a `defined` produced
/// by a macro (A1), and a paste product the A7 allowlist does not admit.
#[test]
fn wp5420_step7_witnesses() {
    let r2 = "#define UNPACK_IMPL(...) __VA_ARGS__\n#define UNPACK(A) UNPACK_IMPL A\n\
#define GET(C, F, A) static C *get(UNPACK(F)) { return impl(UNPACK(A)); }\n\
namespace legacy { struct S { static S *impl(int); GET(S, (int x), (x)) }; }\n\
#undef GET\nnamespace legacy { int b; int moved(); }";
    let defined =
        "#define D(x) defined(x)\n#if D(FOO)\n#endif\nnamespace legacy { int a; int moved(); }";
    let paste =
        "#if 1\n#define MK(x) HAVE_##x\n#endif\nnamespace legacy { int MK(W); int moved(); }";
    let deny = PlacementOptions::off().with_a7_allowlist(Vec::<String>::new());
    let cases = [
        (
            r2,
            off(),
            PlacementHazardRule::R2UnstableMacro,
            UnknownTextClass::MacroInvocation { name: "GET".to_owned() },
            Some("GET(S"),
        ),
        (
            defined,
            off(),
            PlacementHazardRule::Step7Precheck,
            UnknownTextClass::DefinedInMacro,
            None,
        ),
        (
            paste,
            deny,
            PlacementHazardRule::R2UnstableMacro,
            UnknownTextClass::PasteProduct,
            Some("MK(W)"),
        ),
    ];
    for (code, opts, rule, class, token) in cases {
        for scope in SCOPES {
            with_any_unit("placements.cpp", code, scope, true, |u| {
                let ctx = format!("{code:?} {scope:?}");
                let at = before(code, "int moved");
                let w = witness(&u, at, &opts, &ctx);
                assert_eq!((w.rule, &w.class), (rule, &class), "{ctx}");
                assert!(w.gap.is_none(), "{ctx}");
                let tok = w.token.as_ref().map(|t| (t.spelling.clone(), t.site.byte_range.0));
                let want = token.map(|t| {
                    let name = &t[..t.find('(').unwrap()];
                    (name.to_owned(), u32::try_from(before(code, t)).unwrap())
                });
                assert_eq!(tok, want, "{ctx}");
                assert_hazard_witnesses_complete(&u.hazards(at, &opts), &ctx);
            });
        }
    }
    // Another verdict carries no witness, though its UnknownText hazards do.
    with_any_unit("placements.cpp", paste, PpRecordScope::Full, true, |u| {
        let at = before(paste, "int moved");
        let report = u.hazards(at, &off());
        assert!(matches!(report.verdict, Err(R::ConditionalArmChangesScope { .. })));
        assert!(report.unknown_text_witness().is_none());
        assert_hazard_witnesses_complete(&report, "paste off");
    });
}

/// A8 observation refusals (spec/ast.md §4.3.1, A8).
#[test]
fn wp5420_observed_unit_witnesses() {
    let ok = "namespace legacy { int a; int moved(); }";
    let error = "#error stop\nnamespace legacy { int a; int moved(); }";
    for (name, code, class) in [
        ("-", ok, UnknownTextClass::UnstableFileName),
        ("placements.cpp", error, UnknownTextClass::PreprocessingError),
    ] {
        with_any_unit(name, code, PpRecordScope::Full, true, |u| {
            let at = before(code, "int moved");
            let w = witness(&u, at, &a8(), name);
            assert_eq!((w.rule, &w.class), (PlacementHazardRule::GapOrBoundary, &class));
            assert!(w.token.is_none() && w.gap.is_none());
            assert_eq!(u.hazards(at, &off()).verdict.err(), None, "{name}: fleet scope admits");
        });
    }
}
