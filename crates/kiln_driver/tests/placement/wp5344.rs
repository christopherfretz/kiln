//! WP-5344: preprocessing errors and unterminated conditionals fail closed
//! across placement and per-command external-macro neutrality queries
//! (spec/ast.md §4.3.1).

use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_driver::{RequalReason, RequalSession};

use super::*;

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

fn with_front_end_expect_errors(
    dir: &std::path::Path,
    compat: &str,
    extra_args: &[&str],
    src: &str,
    scope: PpRecordScope,
    inspect: impl FnOnce(Unit<'_>, u32) + Send,
) {
    let cpp = dir.join("unit.cpp");
    std::fs::write(&cpp, src).unwrap();
    let mut opts = kiln_driver::front_end::FrontEndOptions::default();
    opts.working_directory = Some(dir.to_path_buf());
    opts.pp_record = true;
    opts.pp_record_scope = scope;
    opts.decl_extents = true;
    opts.written_refs = true;
    let mut argv: Vec<String> = vec![
        "-std=c++20".into(),
        compat.into(),
        "-I".into(),
        dir.to_string_lossy().into_owned(),
        "-fsyntax-only".into(),
    ];
    argv.extend(extra_args.iter().map(|s| (*s).to_owned()));
    argv.push("unit.cpp".into());
    let res = kiln_driver::front_end::run_front_end("kiln++", &argv, opts, |fe| {
        let main = fe.main_file.unwrap();
        let pp = fe.pp.record().unwrap();
        let errors = fe.diags.error_count();
        inspect(Unit { ast: fe.ast, sm: fe.sm, pp, main }, errors);
    })
    .unwrap();
    assert!(res.errors > 0, "{compat} {extra_args:?} expected error on:\n{src}");
    assert_eq!(res.driver_errors, 0, "{compat} {extra_args:?} driver errors on:\n{src}");
    assert!(res.value.is_some(), "{compat} {extra_args:?} did not run callback on:\n{src}");
}

fn with_requal_front_end_clean(
    dir: &std::path::Path,
    compat: &str,
    src: &str,
    scope: PpRecordScope,
    inspect: impl FnOnce(Unit<'_>) + Send,
) {
    let cpp = dir.join("unit.cpp");
    std::fs::write(&cpp, src).unwrap();
    let mut opts = kiln_driver::front_end::FrontEndOptions::default();
    opts.working_directory = Some(dir.to_path_buf());
    opts.pp_record = true;
    opts.pp_record_scope = scope;
    opts.decl_extents = true;
    opts.written_refs = true;
    let argv: Vec<String> = vec![
        "-std=c++20".into(),
        compat.into(),
        "-I".into(),
        dir.to_string_lossy().into_owned(),
        "-fsyntax-only".into(),
        "unit.cpp".into(),
    ];
    let res = kiln_driver::front_end::run_front_end("kiln++", &argv, opts, |fe| {
        let main = fe.main_file.unwrap();
        let pp = fe.pp.record().unwrap();
        inspect(Unit { ast: fe.ast, sm: fe.sm, pp, main });
    })
    .unwrap();
    assert_eq!(res.errors, 0, "{compat} unexpected errors on:\n{src}");
    assert_eq!(res.driver_errors, 0, "{compat} driver errors on:\n{src}");
    assert!(res.value.is_some(), "{compat} did not run callback on:\n{src}");
}

#[allow(clippy::too_many_lines)]
fn assert_all_modes_refuse_pp_error(
    u: &Unit<'_>,
    file: FileId,
    cut: usize,
    macro_names: &[&str],
    label: &str,
) {
    let off = PlacementOptions::off();
    let a6 = PlacementOptions::with_a6();
    let a5_discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let a5_allow_a6 = PlacementOptions::with_a5_allowlist(macro_names.iter().copied())
        .with_a6_observed_configurations(true);

    assert_eq!(u.check(file, cut), Err(R::PreprocessingError), "{label}: placement_admissible");
    for (mode, opts) in [
        ("off", &off),
        ("with_a6", &a6),
        ("a5_discover+a6", &a5_discover_a6),
        ("a5_allowlist+a6", &a5_allow_a6),
    ] {
        assert_eq!(
            u.check_opts(file, cut, opts),
            Err(R::PreprocessingError),
            "{label}: placement_admissible_with_options({mode})"
        );
        assert_eq!(
            placement_admissible_in_with_options(
                u.ast,
                u.sm,
                u.pp,
                file,
                u32::try_from(cut).unwrap(),
                u.ast.tu,
                opts,
            ),
            Err(R::PreprocessingError),
            "{label}: placement_admissible_in_with_options(tu, {mode})"
        );
    }

    if let Some(legacy) = u.ast.decls.ids().find(|&d| {
        u.ast.decls.get(d).kind() == DeclKind::Namespace && u.name(Some(d)) == Some("legacy")
    }) {
        assert_eq!(
            placement_admissible_in(u.ast, u.sm, u.pp, file, u32::try_from(cut).unwrap(), legacy),
            Err(R::PreprocessingError),
            "{label}: placement_admissible_in(legacy)"
        );
        assert_eq!(
            placement_admissible_in_with_options(
                u.ast,
                u.sm,
                u.pp,
                file,
                u32::try_from(cut).unwrap(),
                legacy,
                &a6,
            ),
            Err(R::PreprocessingError),
            "{label}: placement_admissible_in_with_options(legacy, a6)"
        );
    }

    if u.pp.scope() == PpRecordScope::Full {
        for &name in macro_names {
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, name),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::PreprocessingError),
                "{label}: external_macro_neutrality({name})"
            );
            for (mode, opts) in
                [("off", &off), ("with_a6", &a6), ("a5_discover+a6", &a5_discover_a6)]
            {
                let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, name, opts);
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::PreprocessingError),
                    "{label}: external_macro_neutrality_with_options({name}, {mode})"
                );
                assert_eq!(ev.assumptions, PlacementAssumptions::NONE, "{label}: {name} {mode}");
                assert_eq!(
                    ev.assumed_observed_arms,
                    AssumedObservedArms::None,
                    "{label}: {name} {mode}"
                );
            }
        }
    }
}

/// WP-5344: the exact motivating repro (unterminated `#ifdef ALT` at EOF) and
/// other unterminated main-file conditional forms (`#if 1`, `#if 0`,
/// `#ifdef ... #else`, nested `#ifdef` missing outer `#endif`) refuse across
/// every placement and neutrality route at compat 19 and 22.
#[test]
fn wp5344_unterminated_conditional_in_main_file_refuses() {
    let dir = scratch::scratch("wp5344-unterm-main");

    let exact_repro = "\
#define DECL(n) namespace t { extern bool n; }
namespace legacy { DECL(one); int anchor(); int moved(); }
#ifdef ALT
#define DECL(n) namespace changed {
";

    let unterm_if_taken = "\
#define OK_M 1
#if 1
namespace legacy { int anchor(); int moved(); }
";

    let unterm_if_not_taken = "\
#define OK_M 1
namespace legacy { int anchor(); int moved(); }
#if 0
int dead_decl();
";

    let unterm_else = "\
#define OK_M 1
#ifdef ALT
int alt_decl();
#else
namespace legacy { int anchor(); int moved(); }
";

    let unterm_nested = "\
#define OK_M 1
#ifndef OUTER
namespace legacy { int anchor(); int moved(); }
#ifdef INNER
int inner_decl();
#endif
";

    let cases = [
        ("exact_repro", exact_repro, &["DECL", "OK_M", "ABSENT"][..]),
        ("unterm_if_taken", unterm_if_taken, &["OK_M", "ABSENT"]),
        ("unterm_if_not_taken", unterm_if_not_taken, &["OK_M", "ABSENT"]),
        ("unterm_else", unterm_else, &["OK_M", "ABSENT"]),
        ("unterm_nested", unterm_nested, &["OK_M", "ABSENT"]),
    ];

    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            for (label, src, macros) in cases {
                let cut = before(src, "int moved();");
                with_front_end_expect_errors(dir.as_ref(), compat, &[], src, scope, |u, errs| {
                    assert!(errs > 0, "{compat} {scope:?} {label}");
                    assert!(
                        u.pp.has_preprocessing_error() && u.pp.has_unterminated_conditional(),
                        "{compat} {scope:?} {label}: flags must record PP error & unterminated cond"
                    );
                    assert_all_modes_refuse_pp_error(
                        &u,
                        u.main,
                        cut,
                        macros,
                        &format!("{compat} {scope:?} {label}"),
                    );
                });
            }
        }
    }
}

/// WP-5344: an unterminated conditional in an included header (whether the
/// arm is taken or skipped) refuses both header cuts and main-file cuts across
/// all placement modes (including A5/A6) and external-macro neutrality.
#[test]
fn wp5344_unterminated_conditional_in_included_header_refuses() {
    let dir = scratch::scratch("wp5344-unterm-header");

    let hdr_skipped = "\
#define HDR_OK 1
namespace legacy { int hdr_anchor(); int moved(); }
#ifdef ALT
#define HDR_OK namespace broken {
";
    let hdr_taken = "\
#define HDR_OK 1
#if 1
namespace legacy { int hdr_anchor(); int moved(); }
";
    std::fs::write(dir.join("unterm_skipped.h"), hdr_skipped).unwrap();
    std::fs::write(dir.join("unterm_taken.h"), hdr_taken).unwrap();

    let src_skipped = "\
#include \"unterm_skipped.h\"
namespace legacy { int main_anchor(); int main_moved(); }
";
    let src_taken = "\
#include \"unterm_taken.h\"
namespace legacy { int main_anchor(); int main_moved(); }
";

    for compat in COMPATS {
        for (label, hdr_name, hdr_src, main_src) in [
            ("header_unterm_skipped", "unterm_skipped.h", hdr_skipped, src_skipped),
            ("header_unterm_taken", "unterm_taken.h", hdr_taken, src_taken),
        ] {
            let hdr_cut = before(hdr_src, "int moved();");
            let main_cut = before(main_src, "int main_moved();");
            with_front_end_expect_errors(
                dir.as_ref(),
                compat,
                &[],
                main_src,
                PpRecordScope::Full,
                |u, errs| {
                    assert!(errs > 0, "{compat} {label}");
                    assert!(
                        u.pp.has_preprocessing_error() && u.pp.has_unterminated_conditional(),
                        "{compat} {label}: header EOF must set PP error & unterminated cond"
                    );
                    let hdr_file = u.file(hdr_name);
                    assert_all_modes_refuse_pp_error(
                        &u,
                        hdr_file,
                        hdr_cut,
                        &["HDR_OK", "ABSENT"],
                        &format!("{compat} {label} hdr_cut"),
                    );
                    assert_all_modes_refuse_pp_error(
                        &u,
                        u.main,
                        main_cut,
                        &["HDR_OK", "ABSENT"],
                        &format!("{compat} {label} main_cut"),
                    );
                },
            );
        }
    }
}

/// WP-5344: unrelated preprocessing errors (with balanced conditionals) —
/// `#error`, malformed `#if`, missing `#include`, stray `#endif`, and a
/// `#warning` promoted via `-Werror` — refuse across all placement and
/// neutrality routes with `PreprocessingError`.
#[test]
fn wp5344_unrelated_preprocessing_errors_refuse() {
    let dir = scratch::scratch("wp5344-pp-errors");

    let pp_error_dir = "\
#define OK_M 1
namespace legacy { int anchor(); int moved(); }
#error forced preprocessing failure
";

    let malformed_if = "\
#define OK_M 1
#if 1 +
int skipped();
#endif
namespace legacy { int anchor(); int moved(); }
";

    let missing_include = "\
#define OK_M 1
namespace legacy { int anchor(); int moved(); }
#include \"nonexistent_wp5344_header.h\"
";

    let stray_endif = "\
#define OK_M 1
namespace legacy { int anchor(); int moved(); }
#endif
";

    let werror_warning = "\
#define OK_M 1
#warning promoted warning
namespace legacy { int anchor(); int moved(); }
";

    let cases: [(&str, &str, &[&str]); 5] = [
        ("#error directive", pp_error_dir, &[]),
        ("malformed #if expression", malformed_if, &[]),
        ("missing #include", missing_include, &[]),
        ("stray #endif", stray_endif, &[]),
        ("#warning under -Werror", werror_warning, &["-Werror"]),
    ];

    for compat in COMPATS {
        for (label, src, extra) in cases {
            let cut = before(src, "int moved();");
            with_front_end_expect_errors(
                dir.as_ref(),
                compat,
                extra,
                src,
                PpRecordScope::Full,
                |u, errs| {
                    assert!(errs > 0, "{compat} {label}");
                    assert!(
                        u.pp.has_preprocessing_error(),
                        "{compat} {label}: PpRecord must record preprocessing error"
                    );
                    assert_all_modes_refuse_pp_error(
                        &u,
                        u.main,
                        cut,
                        &["OK_M", "ABSENT"],
                        &format!("{compat} {label}"),
                    );
                },
            );
        }
    }
}

/// WP-5344 positive controls: closing the `#ifdef ALT` with `#endif` (and zero
/// PP errors) restores A6 placement certification with its exact waived arm,
/// and a non-error `#warning` (without `-Werror`) still certifies cleanly.
#[test]
fn wp5344_positive_controls_still_certify() {
    let dir = scratch::scratch("wp5344-positive-controls");

    let closed_repro = "\
#define DECL(n) namespace t { extern bool n; }
#define OK_M 1
namespace legacy { DECL(one); int anchor(); int moved(); }
#ifdef ALT
#define DECL(n) namespace changed {
#endif
";
    let cut_repro = before(closed_repro, "int moved();");

    let benign_warning = "\
#define OK_M 1
#warning benign warning without werror
namespace legacy { int anchor(); int moved(); }
";
    let cut_warn = before(benign_warning, "int moved();");

    let a6 = PlacementOptions::with_a6();
    for compat in COMPATS {
        with_front_end(dir.as_ref(), compat, &[], closed_repro, PpRecordScope::Full, |u| {
            assert!(!u.pp.has_preprocessing_error(), "{compat} closed_repro");
            assert!(!u.pp.has_unterminated_conditional(), "{compat} closed_repro");
            let ev = u.at_opts(cut_repro, &a6).unwrap();
            assert_eq!(ev.placement.opening, u.ns("legacy"), "{compat} closed_repro");
            assert!(
                ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS),
                "{compat} closed_repro should rely on A6"
            );
            let arms = ev.assumed_observed_arms.known().expect("known waived arms");
            assert!(
                arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::ConditionalArm { condition_text, .. }
                        if condition_text == "#ifdef ALT"
                )),
                "{compat} closed_repro arms: {arms:?}"
            );
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "OK_M"),
                ExternalMacroNeutrality::HeadNeutral,
                "{compat} closed_repro OK_M neutrality"
            );
        });

        with_front_end(dir.as_ref(), compat, &[], benign_warning, PpRecordScope::Full, |u| {
            assert!(!u.pp.has_preprocessing_error(), "{compat} benign_warning");
            assert!(!u.pp.has_unterminated_conditional(), "{compat} benign_warning");
            let ev = u.at_ev(cut_warn).unwrap();
            assert_eq!(ev.placement.opening, u.ns("legacy"), "{compat} benign_warning");
            assert_eq!(ev.assumptions, PlacementAssumptions::NONE, "{compat} benign_warning");
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "OK_M"),
                ExternalMacroNeutrality::HeadNeutral,
                "{compat} benign_warning OK_M neutrality"
            );
        });
    }
}

/// WP-5344: preprocessing-error status survives PCH snapshot record carry
/// without disturbing `PpRecord::gaps()` / `is_complete()`.
#[test]
fn wp5344_preprocessing_error_survives_pch_record_carry() {
    let prefix = "#error pch prefix error\nint from_prefix();\n";
    let tail = "namespace legacy { int anchor(); int moved(); }\n";

    let sm = SourceManager::new();
    let interner = Arc::new(Interner::new());
    let pre_f = sm.add_virtual("pre.h", prefix.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut po = PpOptions::new(Std::Cxx20);
    po.pp_record = true;
    po.pp_record_scope = PpRecordScope::Full;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, po);
    pp.enter_main_file(pre_f);
    while !pp.next().is_eof() {}
    pp.end_main_file().unwrap();
    assert!(engine.error_count() > 0);
    let pre_rec = pp.record().unwrap();
    assert!(pre_rec.has_preprocessing_error());
    assert!(pre_rec.is_complete(), "gaps must stay empty: {:?}", pre_rec.gaps());

    let mut w = kiln_snap::Writer::new();
    w.put(&sm);
    w.put(&interner);
    pp.snap_put(&mut w).unwrap();
    pp.snap_put_record(&mut w);
    let bytes = w.into_bytes();

    let mut r = kiln_snap::Reader::new(&bytes);
    let sm2: SourceManager = r.get().unwrap();
    let interner2: Arc<Interner> = r.get().unwrap();
    let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
    let mut po2 = PpOptions::new(Std::Cxx20);
    po2.pp_record = true;
    po2.pp_record_scope = PpRecordScope::Full;
    let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, po2);
    pp2.snap_restore(&mut r).unwrap();
    assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), kiln_pp::RecordCarry::Restored);
    r.finish().unwrap();

    let tail_f = sm2.add_virtual("tail.cpp", tail.to_owned()).unwrap();
    pp2.enter_next_main_file(tail_f).unwrap();
    let parse_opts = ParseOptions { std: Std::Cxx20, decl_extents: true, ..Default::default() };
    let (tu, pp2) = kiln_parse::parse_preprocessed(
        pp2,
        Arc::clone(&interner2),
        &engine2,
        Target::for_arch(Arch::X86_64),
        &parse_opts,
        ConstexprLimits::default(),
    );
    let rec = pp2.record().unwrap();
    assert!(rec.has_preprocessing_error(), "carried PCH record must preserve PP error flag");
    assert!(rec.is_complete(), "carried PCH record gaps must stay empty: {:?}", rec.gaps());
    let cut = u32::try_from(before(tail, "int moved();")).unwrap();
    assert_eq!(placement_admissible(&tu.ast, &sm2, rec, tail_f, cut), Err(R::PreprocessingError));
    assert_eq!(
        placement_admissible_with_options(
            &tu.ast,
            &sm2,
            rec,
            tail_f,
            cut,
            &PlacementOptions::with_a6(),
        ),
        Err(R::PreprocessingError)
    );
    assert_eq!(
        external_macro_neutrality(&tu.ast, &sm2, rec, "ABSENT"),
        ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::PreprocessingError)
    );
}

/// WP-5344: non-vacuous `RequalSession` placement certification twin: a real
/// `origin -> dest` move certifies `Ok` on the clean unit and refuses with
/// `RequalReason::NoEvidence` (under both `with_placements` and
/// `with_placements_options(..., with_a6())`) once an unterminated main-file
/// conditional, `#error`, or unterminated included-header conditional is added.
#[test]
fn wp5344_requal_session_with_placements_certifies_clean_and_refuses_errors() {
    let dir = scratch::scratch("wp5344-requal-session");
    std::fs::write(dir.join("h.h"), "#ifdef ALT\nnamespace broken {\n").unwrap();

    let base = "\
namespace target { int f(); }
namespace origin { using namespace ::target; int moved() { return f(); } }
namespace dest { }
";
    let a6 = PlacementOptions::with_a6();

    let run_requal = |u: &Unit<'_>, src: &str| {
        let origin = u.ns("origin");
        let dest = u.ns("dest");
        let moved =
            u.ast.decls.ids().find(|&d| u.name(Some(d)) == Some("moved")).expect("moved decl");
        let cut = after(src, "namespace dest {");
        let loc = u.sm.loc(u.main, u32::try_from(cut).unwrap());
        let add = [(NsRef::Real(dest), moved)];
        let remove = [(NsRef::Real(origin), moved)];
        let cf = NsCounterfactual { add: &add, remove: &remove, ..NsCounterfactual::NONE };
        let placements = [(moved, loc)];
        let plain = RequalSession::with_placements(u.ast, u.sm, u.pp, &cf, &placements).map(|_| ());
        let with_a6 =
            RequalSession::with_placements_options(u.ast, u.sm, u.pp, &cf, &placements, &a6)
                .map(|_| ());
        (plain, with_a6)
    };

    for compat in COMPATS {
        with_requal_front_end_clean(dir.as_ref(), compat, base, PpRecordScope::Full, |u| {
            let (plain, with_a6) = run_requal(&u, base);
            assert_eq!(plain, Ok(()), "{compat} clean RequalSession::with_placements");
            assert_eq!(
                with_a6,
                Ok(()),
                "{compat} clean RequalSession::with_placements_options(a6)"
            );
        });

        for (label, tail) in [
            ("unterm_main", "#ifdef ALT\nnamespace q {\n"),
            ("pp_error", "#error x\n"),
            ("unterm_header", "#include \"h.h\"\n"),
        ] {
            let src = format!("{base}{tail}");
            with_front_end_expect_errors(
                dir.as_ref(),
                compat,
                &[],
                &src,
                PpRecordScope::Full,
                |u, errs| {
                    assert!(errs > 0, "{compat} {label}");
                    let (plain, with_a6) = run_requal(&u, &src);
                    assert_eq!(
                        plain,
                        Err(RequalReason::NoEvidence),
                        "{compat} {label} RequalSession::with_placements"
                    );
                    assert_eq!(
                        with_a6,
                        Err(RequalReason::NoEvidence),
                        "{compat} {label} RequalSession::with_placements_options(a6)"
                    );
                },
            );
        }
    }
}

/// WP-5344: `non_neutral_external_macros` continues to enumerate proven
/// `NonNeutral` macros on units with preprocessing errors or unterminated
/// conditionals (safe refusing direction for block-list callers), while
/// per-macro neutrality queries return `Unknown(PreprocessingError)`.
#[test]
fn wp5344_non_neutral_external_macros_still_enumerates_on_erroring_units() {
    let dir = scratch::scratch("wp5344-non-neutral-enum");
    let unterm_src = "\
#define BAD_OPEN namespace bad {
#define OK_M 1
namespace legacy { int anchor(); int moved(); }
#ifdef ALT
namespace q {
";
    let error_src = "\
#define BAD_OPEN namespace bad {
#define OK_M 1
namespace legacy { int anchor(); int moved(); }
#error forced failure
";
    let off = PlacementOptions::off();
    let a6 = PlacementOptions::with_a6();

    for compat in COMPATS {
        for (label, src) in [("unterminated_arm", unterm_src), ("pp_error", error_src)] {
            with_front_end_expect_errors(
                dir.as_ref(),
                compat,
                &[],
                src,
                PpRecordScope::Full,
                |u, errs| {
                    assert!(errs > 0, "{compat} {label}");
                    let non_neutral = non_neutral_external_macros(u.ast, u.sm, u.pp);
                    assert!(
                        non_neutral.contains_key("BAD_OPEN"),
                        "{compat} {label}: non_neutral_external_macros must retain proven NonNeutral macro: {non_neutral:?}"
                    );
                    assert!(
                        !non_neutral.contains_key("OK_M"),
                        "{compat} {label}: head-neutral macro must not be reported NonNeutral: {non_neutral:?}"
                    );
                    for name in ["BAD_OPEN", "OK_M", "ABSENT"] {
                        assert_eq!(
                            external_macro_neutrality(u.ast, u.sm, u.pp, name),
                            ExternalMacroNeutrality::Unknown(
                                UnknownNeutralityReason::PreprocessingError
                            ),
                            "{compat} {label}: external_macro_neutrality({name})"
                        );
                        for opts in [&off, &a6] {
                            assert_eq!(
                                external_macro_neutrality_with_options(
                                    u.ast, u.sm, u.pp, name, opts
                                )
                                .verdict,
                                ExternalMacroNeutrality::Unknown(
                                    UnknownNeutralityReason::PreprocessingError
                                ),
                                "{compat} {label}: external_macro_neutrality_with_options({name})"
                            );
                        }
                    }
                },
            );
        }
    }
}

/// WP-5344: non-preprocessing front-end errors (unterminated character literal
/// parse error, `export module` after declarations, and semantic undeclared
/// identifier error) refuse all placement routes with `FrontEndError`, refuse
/// per-macro neutrality with `Unknown(FrontEndError)`, refuse certifying
/// `RequalSession` moves with `NoEvidence`, and keep
/// `non_neutral_external_macros` enumerating proven `NonNeutral` names at
/// compat 19 and 22.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5344_front_end_errors_refuse_placement_neutrality_and_requal() {
    let dir = scratch::scratch("wp5344-front-end-errors");
    let base = "\
#define BAD_OPEN namespace bad {
#define OK_M 1
namespace target { int f(); }
namespace origin { using namespace ::target; int moved() { return f(); } }
namespace dest { }
";

    let off = PlacementOptions::off();
    let a6 = PlacementOptions::with_a6();
    let a5_discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let a5_allow_a6 = PlacementOptions::with_a5_allowlist(["OK_M", "ABSENT"])
        .with_a6_observed_configurations(true);

    let cases = [
        ("unterminated_char_literal", "int c = 'a;\n"),
        ("export_module_after_decls", "export module m;\n"),
        ("sema_undeclared_ident", "int bad = unknown_ident;\n"),
    ];

    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            for (label, tail) in cases {
                let src = format!("{base}{tail}");
                let cut = after(&src, "namespace dest {");
                with_front_end_expect_errors(dir.as_ref(), compat, &[], &src, scope, |u, errs| {
                    let ctx = format!("{compat} {scope:?} {label}");
                    assert!(errs > 0, "{ctx}");
                    assert!(
                        !u.pp.has_preprocessing_error() && !u.pp.has_unterminated_conditional(),
                        "{ctx}: non-PP front-end error should not set PP error bits"
                    );
                    assert!(
                        u.ast.written_refs.unit_errors() && u.pp.has_front_end_error(),
                        "{ctx}: front-end error must be visible on Ast and PpRecord"
                    );

                    assert_eq!(u.at(cut), Err(R::FrontEndError), "{ctx}: placement_admissible");
                    for (mode, opts) in [
                        ("off", &off),
                        ("with_a6", &a6),
                        ("a5_discover+a6", &a5_discover_a6),
                        ("a5_allowlist+a6", &a5_allow_a6),
                    ] {
                        assert_eq!(
                            u.at_opts(cut, opts),
                            Err(R::FrontEndError),
                            "{ctx}: placement_admissible_with_options({mode})"
                        );
                        assert_eq!(
                            placement_admissible_in_with_options(
                                u.ast,
                                u.sm,
                                u.pp,
                                u.main,
                                u32::try_from(cut).unwrap(),
                                u.ast.tu,
                                opts,
                            ),
                            Err(R::FrontEndError),
                            "{ctx}: placement_admissible_in_with_options(tu, {mode})"
                        );
                    }

                    let dest = u.ns("dest");
                    let origin = u.ns("origin");
                    let moved = u
                        .ast
                        .decls
                        .ids()
                        .find(|&d| u.name(Some(d)) == Some("moved"))
                        .expect("moved decl");
                    assert_eq!(
                        placement_admissible_in(
                            u.ast,
                            u.sm,
                            u.pp,
                            u.main,
                            u32::try_from(cut).unwrap(),
                            dest,
                        ),
                        Err(R::FrontEndError),
                        "{ctx}: placement_admissible_in(dest)"
                    );
                    assert_eq!(
                        placement_admissible_in_with_options(
                            u.ast,
                            u.sm,
                            u.pp,
                            u.main,
                            u32::try_from(cut).unwrap(),
                            dest,
                            &a6,
                        ),
                        Err(R::FrontEndError),
                        "{ctx}: placement_admissible_in_with_options(dest, a6)"
                    );

                    let loc = u.sm.loc(u.main, u32::try_from(cut).unwrap());
                    let add = [(NsRef::Real(dest), moved)];
                    let remove = [(NsRef::Real(origin), moved)];
                    let cf =
                        NsCounterfactual { add: &add, remove: &remove, ..NsCounterfactual::NONE };
                    let placements = [(moved, loc)];
                    assert_eq!(
                        RequalSession::with_placements(u.ast, u.sm, u.pp, &cf, &placements).err(),
                        Some(RequalReason::NoEvidence),
                        "{ctx}: RequalSession::with_placements"
                    );
                    assert_eq!(
                        RequalSession::with_placements_options(
                            u.ast,
                            u.sm,
                            u.pp,
                            &cf,
                            &placements,
                            &a6,
                        )
                        .err(),
                        Some(RequalReason::NoEvidence),
                        "{ctx}: RequalSession::with_placements_options(a6)"
                    );

                    if scope == PpRecordScope::Full {
                        let non_neutral = non_neutral_external_macros(u.ast, u.sm, u.pp);
                        assert!(
                            non_neutral.contains_key("BAD_OPEN"),
                            "{ctx}: non_neutral_external_macros must retain BAD_OPEN: {non_neutral:?}"
                        );
                        assert!(
                            !non_neutral.contains_key("OK_M"),
                            "{ctx}: OK_M must not be reported NonNeutral: {non_neutral:?}"
                        );
                        for name in ["BAD_OPEN", "OK_M", "ABSENT"] {
                            assert_eq!(
                                external_macro_neutrality(u.ast, u.sm, u.pp, name),
                                ExternalMacroNeutrality::Unknown(
                                    UnknownNeutralityReason::FrontEndError
                                ),
                                "{ctx}: external_macro_neutrality({name})"
                            );
                            for (mode, opts) in [
                                ("off", &off),
                                ("with_a6", &a6),
                                ("a5_discover+a6", &a5_discover_a6),
                            ] {
                                let ev = external_macro_neutrality_with_options(
                                    u.ast, u.sm, u.pp, name, opts,
                                );
                                assert_eq!(
                                    ev.verdict,
                                    ExternalMacroNeutrality::Unknown(
                                        UnknownNeutralityReason::FrontEndError
                                    ),
                                    "{ctx}: external_macro_neutrality_with_options({name}, {mode})"
                                );
                                assert_eq!(
                                    ev.assumptions,
                                    PlacementAssumptions::NONE,
                                    "{ctx}: {name} {mode}"
                                );
                                assert_eq!(
                                    ev.assumed_observed_arms,
                                    AssumedObservedArms::None,
                                    "{ctx}: {name} {mode}"
                                );
                            }
                        }
                    }
                });
            }
        }
    }
}

/// WP-5344: front-end error status survives PCH snapshot record carry without
/// disturbing `PpRecord::gaps()` / `is_complete()`.
#[test]
fn wp5344_front_end_error_survives_pch_record_carry() {
    let prefix = "int bad = unknown_ident;\n";
    let tail = "namespace legacy { int anchor(); int moved(); }\n";

    let sm = SourceManager::new();
    let interner = Arc::new(Interner::new());
    let pre_f = sm.add_virtual("pre_fe.h", prefix.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut po = PpOptions::new(Std::Cxx20);
    po.pp_record = true;
    po.pp_record_scope = PpRecordScope::Full;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, po);
    pp.enter_main_file(pre_f);
    let parse_opts = ParseOptions { std: Std::Cxx20, decl_extents: true, ..Default::default() };
    let (_pre_tu, mut pp) = kiln_parse::parse_preprocessed(
        pp,
        Arc::clone(&interner),
        &engine,
        Target::for_arch(Arch::X86_64),
        &parse_opts,
        ConstexprLimits::default(),
    );
    pp.end_main_file().unwrap();
    assert!(engine.error_count() > 0);
    let pre_rec = pp.record().unwrap();
    assert!(!pre_rec.has_preprocessing_error());
    assert!(pre_rec.has_front_end_error());
    assert!(pre_rec.is_complete(), "gaps must stay empty: {:?}", pre_rec.gaps());

    let mut w = kiln_snap::Writer::new();
    w.put(&sm);
    w.put(&interner);
    pp.snap_put(&mut w).unwrap();
    pp.snap_put_record(&mut w);
    let bytes = w.into_bytes();

    let mut r = kiln_snap::Reader::new(&bytes);
    let sm2: SourceManager = r.get().unwrap();
    let interner2: Arc<Interner> = r.get().unwrap();
    let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
    let mut po2 = PpOptions::new(Std::Cxx20);
    po2.pp_record = true;
    po2.pp_record_scope = PpRecordScope::Full;
    let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, po2);
    pp2.snap_restore(&mut r).unwrap();
    assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), kiln_pp::RecordCarry::Restored);
    r.finish().unwrap();

    let tail_f = sm2.add_virtual("tail_fe.cpp", tail.to_owned()).unwrap();
    pp2.enter_next_main_file(tail_f).unwrap();
    let (tu, pp2) = kiln_parse::parse_preprocessed(
        pp2,
        Arc::clone(&interner2),
        &engine2,
        Target::for_arch(Arch::X86_64),
        &parse_opts,
        ConstexprLimits::default(),
    );
    assert_eq!(engine2.error_count(), 0);
    let rec = pp2.record().unwrap();
    assert!(!rec.has_preprocessing_error());
    assert!(rec.has_front_end_error(), "carried PCH record must preserve front-end error flag");
    assert!(rec.is_complete(), "carried PCH record gaps must stay empty: {:?}", rec.gaps());
    let cut = u32::try_from(before(tail, "int moved();")).unwrap();
    assert_eq!(placement_admissible(&tu.ast, &sm2, rec, tail_f, cut), Err(R::FrontEndError));
    assert_eq!(
        placement_admissible_with_options(
            &tu.ast,
            &sm2,
            rec,
            tail_f,
            cut,
            &PlacementOptions::with_a6(),
        ),
        Err(R::FrontEndError)
    );
    assert_eq!(
        external_macro_neutrality(&tu.ast, &sm2, rec, "ABSENT"),
        ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::FrontEndError)
    );
}
