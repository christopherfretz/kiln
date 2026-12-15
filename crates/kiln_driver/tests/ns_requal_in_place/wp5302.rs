//! Diagnostic-only multi-hazard reporting for `RequalSession`'s split/reopen
//! validator with exact opener/closer macro exemptions and 1:1 verdict
//! equality (spec/ast.md §4.3.1, WP-5302).

use kiln_ast::decl::DeclKind;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    AddedUsingDirective, AssumedExternalMacros, AssumedObservedArms, OpeningWrapSegment,
    PlacementAssumptions, PlacementHazardRule, PlacementOptions, RequalReason, RequalSession,
    SplitDirectivePair, SplitGuardedImport, SplitPlacementEvidence, SplitPlacementHazardReport,
    SplitPlacementSiteKind, SplitSegmentRefusal, SplitSide, placement_hazards,
    placement_hazards_in,
};
use kiln_pp::PpRecordScope;
use kiln_source::Loc;

use super::*;

fn check_full_pp(
    sources: &Sources,
    compat: &str,
    std_args: &[&str],
    check: impl FnOnce(&FrontEnd<'_, '_>) + Send,
) {
    let path = sources.0.join("main.cpp");
    let mut args: Vec<String> = std_args.iter().map(|s| (*s).to_owned()).collect();
    args.push("-fsyntax-only".to_owned());
    args.push(format!("-fclang-compat={compat}"));
    args.push(path.to_string_lossy().into_owned());
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts.pp_record_scope = PpRecordScope::Full;
    opts.token_table = true;
    opts.record_lookups = true;
    let report = run_front_end("kiln++", &args, opts, |fe| check(fe)).unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    assert!(report.value.is_some());
}

fn seg(
    opening: DeclId,
    start: Option<Loc>,
    end: Option<Loc>,
    side: SplitSide,
) -> OpeningWrapSegment {
    OpeningWrapSegment { opening, start, end, side }
}

fn find_loc(fe: &FrontEnd<'_, '_>, src: &str, needle: &str) -> Loc {
    let off = src.find(needle).unwrap_or_else(|| panic!("missing {needle:?}"));
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap())
}

fn find_opening_by_name(fe: &FrontEnd<'_, '_>, name: &str, nth: usize) -> DeclId {
    let sym = fe.ast.symbols().intern(name);
    fe.ast
        .namespace_defs()
        .filter(|n| fe.ast.decls.get(n.decl).name().as_ident() == Some(sym))
        .nth(nth)
        .unwrap_or_else(|| panic!("missing opening #{nth} of {name}"))
        .decl
}

fn session_evidence(session: &RequalSession<'_, '_>) -> SplitPlacementEvidence {
    SplitPlacementEvidence {
        split_cut_assumptions: session.split_cut_placement_assumptions(),
        directive_assumptions: session.directive_placement_assumptions(),
        split_cut_assumed_external_macros: session.split_cut_assumed_external_macros().clone(),
        directive_assumed_external_macros: session.directive_assumed_external_macros().clone(),
        split_cut_assumed_observed_arms: session.split_cut_assumed_observed_arms().clone(),
        directive_assumed_observed_arms: session.directive_assumed_observed_arms().clone(),
    }
}

fn assert_split_verdict_eq<'a, 'c>(
    label: &str,
    normal: Result<RequalSession<'a, 'c>, SplitSegmentRefusal>,
    report: &SplitPlacementHazardReport,
) -> Option<RequalSession<'a, 'c>> {
    match (normal, &report.verdict) {
        (Ok(session), Ok(ev)) => {
            assert_eq!(
                ev,
                &session_evidence(&session),
                "{label}: SplitPlacementEvidence must match normal session 1:1"
            );
            assert_eq!(
                report.blocking_hazards().count(),
                0,
                "{label}: Ok split verdict must have 0 blocking hazards:\n{report}"
            );
            assert!(
                report.sites.iter().all(|s| s.refusal.is_none()),
                "{label}: Ok split verdict must have 0 site refusals:\n{report}"
            );
            Some(session)
        }
        (Err(norm_err), Err(diag_err)) => {
            assert_eq!(
                diag_err, &norm_err,
                "{label}: SplitSegmentRefusal must match normal validator 1:1\n{report}"
            );
            None
        }
        (Ok(_), Err(diag_err)) => {
            panic!(
                "{label}: normal validator succeeded but diagnostic refused with {diag_err:?}\n{report}"
            );
        }
        (Err(norm_err), Ok(_)) => {
            panic!(
                "{label}: normal validator refused with {norm_err:?} but diagnostic succeeded\n{report}"
            );
        }
    }
}

#[test]
fn wp5302_exempted_opener_closer_macro_zero_applied_hazards() {
    const SRC: &str = "\
#ifdef USE_INLINE
#define VER_BEGIN inline namespace v1 {
#define VER_END }
#else
#define VER_BEGIN
#define VER_END
#endif
namespace legacy {
VER_BEGIN
int move_me() { return 5; }
int keep_me() { return 6; }
VER_END
}
";
    let sources = Sources::new("", SRC);
    let opts = PlacementOptions::off();
    for compat in ["19", "22"] {
        check_full_pp(&sources, compat, &["-std=c++20", "-DUSE_INLINE"], |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let main = fe.main_file.unwrap();
            let root = find_opening_by_name(fe, "legacy", 0);
            let v1 = find_opening_by_name(fe, "v1", 0);
            let cut_off = u32::try_from(SRC.find("int keep_me()").unwrap()).unwrap();
            let cut = fe.sm.loc(main, cut_off);
            let new_root = ast.symbols().intern("acme");
            let edited = [root, v1];
            let segments = [
                seg(root, None, Some(cut), SplitSide::Moved),
                seg(root, Some(cut), None, SplitSide::Retained),
                seg(v1, None, Some(cut), SplitSide::Moved),
                seg(v1, Some(cut), None, SplitSide::Retained),
            ];

            // Plain placement diagnostics do NOT know about the split
            // validator's opener/closer exemption and therefore report a
            // blocking hazard for `VER_BEGIN`.
            let plain_tu = placement_hazards(ast, fe.sm, pp, main, cut_off, &opts);
            assert!(
                plain_tu.verdict.is_err() && plain_tu.blocking_hazards().count() >= 1,
                "c{compat}: plain placement_hazards must still refuse VER_BEGIN:\n{plain_tu}"
            );
            let plain_scoped = placement_hazards_in(ast, fe.sm, pp, main, cut_off, root, &opts);
            assert!(
                plain_scoped.verdict.is_err() && plain_scoped.blocking_hazards().count() >= 1,
                "c{compat}: plain placement_hazards_in must still refuse VER_BEGIN:\n{plain_scoped}"
            );

            // Split validator exempts `VER_BEGIN / VER_END` and succeeds.
            let normal = RequalSession::with_split_segments_options(
                ast,
                fe.sm,
                pp,
                &edited,
                &segments,
                new_root,
                &[],
                &opts,
            );
            let report = RequalSession::split_segments_hazards(
                ast,
                fe.sm,
                pp,
                &edited,
                &segments,
                new_root,
                &[],
                &opts,
            );
            let session = assert_split_verdict_eq(&format!("exempt c{compat}"), normal, &report)
                .expect("exempted split must succeed");

            // Applied hazards are empty; the exempted opener/closer pair and
            // its removed hazard(s) are exposed separately.
            assert_eq!(
                report.applied_hazards().count(),
                0,
                "c{compat}: exempted macro must not appear as an applied hazard:\n{report}"
            );
            assert!(
                !report.sites.is_empty(),
                "c{compat}: split cut site must be present in report"
            );
            for site in &report.sites {
                assert!(matches!(site.kind, SplitPlacementSiteKind::SplitCut { .. }));
                assert_eq!(site.exempt_macros.len(), 1, "c{compat}: {site}");
                assert_eq!(site.exempt_macros[0].opener_macro, "VER_BEGIN");
                assert_eq!(site.exempt_macros[0].closer_macro, "VER_END");
                assert!(site.exempt_macros[0].site.is_some());
                assert!(
                    !site.exempted_hazards.is_empty(),
                    "c{compat}: removed VER_BEGIN hazard must be recorded in exempted_hazards"
                );
                assert_eq!(site.blocking_hazards().count(), 0);
            }

            // Constructed session replay agrees on the validated cut chain.
            let cut_reports = session.split_cut_hazards();
            assert_eq!(cut_reports.len(), 1);
            assert!(cut_reports[0].refusal.is_none());
            assert_eq!(cut_reports[0].blocking_hazards().count(), 0);
            assert_eq!(cut_reports[0].exempt_macros.len(), 1);
            assert_eq!(cut_reports[0].exempt_macros[0].opener_macro, "VER_BEGIN");
            assert_eq!(cut_reports[0].exempt_macros[0].closer_macro, "VER_END");
            assert!(!cut_reports[0].exempted_hazards.is_empty());

            let rendered = format!("{report}");
            assert!(rendered.contains("split verdict: OK"), "{rendered}");
            assert!(rendered.contains("VER_BEGIN / VER_END"), "{rendered}");
        });
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp5302_exempted_macro_plus_unexempted_multi_hazards_single_pass() {
    // Combines in ONE cut:
    //  1. Validated pure opener/closer macro (`VER_BEGIN / VER_END`) -> exempted!
    //  2. Open external macro (`EXT_VIS`) -> A5 hazard (NOT exempted!).
    //  3. Non-live conditional arm (`#ifdef NON_LIVE`) -> A6 hazard (NOT exempted!).
    //  4. Skipped `#include` inside a non-live arm (`#ifdef SKIP_HDR`) -> A6 skipped include!
    // Plus an `AddedUsingDirective` at a separate site in the same plan.
    const HEADER: &str = "namespace never_entered_ns {\n";
    const SRC: &str = "\
#ifdef USE_INLINE
#define VER_BEGIN inline namespace v1 {
#define VER_END }
#else
#define VER_BEGIN
#define VER_END
#endif
#ifndef EXT_VIS
#define EXT_VIS
#endif
#ifdef NON_LIVE
namespace hidden_ns {
#else
int live_marker();
#endif
#ifdef SKIP_HDR
#include \"lookup.h\"
#endif
namespace legacy {
VER_BEGIN
EXT_VIS int move_me() { return 5; }
int keep_me() { return 6; }
VER_END
}
#ifdef NON_LIVE
}
#endif
";
    let sources = Sources::new(HEADER, SRC);
    let option_matrix = [
        ("off", PlacementOptions::off(), false, false),
        ("a5_all", PlacementOptions::with_a5_discover_all(), true, false),
        ("a5_allow_ext_vis", PlacementOptions::with_a5_allowlist(["EXT_VIS"]), true, false),
        ("a6_only", PlacementOptions::with_a6(), false, true),
        (
            "a5_and_a6",
            PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
            true,
            true,
        ),
    ];

    for compat in ["19", "22"] {
        check_full_pp(
            &sources,
            compat,
            &["-std=c++20", "-DUSE_INLINE", "-UNON_LIVE", "-USKIP_HDR"],
            |fe| {
                let ast = fe.ast;
                let pp = fe.pp.record().unwrap();
                let root = find_opening_by_name(fe, "legacy", 0);
                let v1 = find_opening_by_name(fe, "v1", 0);
                let cut = find_loc(fe, SRC, "int keep_me()");
                let dir_loc = find_loc(fe, SRC, "EXT_VIS int move_me()");
                let new_root = ast.symbols().intern("acme");
                let edited = [root, v1];
                let segments = [
                    seg(root, None, Some(cut), SplitSide::Moved),
                    seg(root, Some(cut), None, SplitSide::Retained),
                    seg(v1, None, Some(cut), SplitSide::Moved),
                    seg(v1, Some(cut), None, SplitSide::Retained),
                ];
                let added = [AddedUsingDirective {
                    at: dir_loc,
                    written: &[new_root],
                    rooted: true,
                    target: &[new_root],
                    at_boundary: None,
                }];

                for (opt_name, opts, expect_a5_waived, expect_a6_waived) in &option_matrix {
                    let label = format!("multi-hazard c{compat} {opt_name}");
                    let normal = RequalSession::with_split_segments_options(
                        ast, fe.sm, pp, &edited, &segments, new_root, &added, opts,
                    );
                    let report = RequalSession::split_segments_hazards(
                        ast, fe.sm, pp, &edited, &segments, new_root, &added, opts,
                    );
                    let maybe_sess = assert_split_verdict_eq(&label, normal, &report);

                    // Both cut sites AND the added directive site are visited
                    // in a single pass even when earlier cuts refuse.
                    let cut_site = report
                        .sites
                        .iter()
                        .find(|s| matches!(s.kind, SplitPlacementSiteKind::SplitCut { .. }))
                        .expect("expected split cut site");
                    assert!(
                        report.sites.iter().any(|s| matches!(
                            s.kind,
                            SplitPlacementSiteKind::AddedDirective { index: 0 }
                        )),
                        "{label}: added directive site must still be collected in single pass:\n{report}"
                    );

                    // `VER_BEGIN / VER_END` is ALWAYS exempted and NEVER listed
                    // as an applied hazard on the cut.
                    assert_eq!(cut_site.exempt_macros.len(), 1, "{label}: {cut_site}");
                    assert_eq!(cut_site.exempt_macros[0].opener_macro, "VER_BEGIN");
                    assert_eq!(cut_site.exempt_macros[0].closer_macro, "VER_END");
                    assert!(!cut_site.exempted_hazards.is_empty(), "{label}: {cut_site}");

                    let cut_report = cut_site.placement.as_ref().expect("placement report on cut");
                    let has_a5_ext = cut_report.hazards.iter().any(|h| {
                        matches!(&h.a5_macros, AssumedExternalMacros::Known(s) if s.contains("EXT_VIS"))
                    });
                    let has_non_live = cut_report.hazards.iter().any(|h| {
                        h.rule == PlacementHazardRule::R1InactiveBranch
                            && matches!(&h.a6_receipt, AssumedObservedArms::Known(arms) if !arms.is_empty())
                    });
                    let has_skipped_inc = cut_report.hazards.iter().any(|h| {
                        h.rule == PlacementHazardRule::R1SkippedInclude
                            && matches!(&h.a6_receipt, AssumedObservedArms::Known(arms) if !arms.is_empty())
                    });
                    assert!(
                        has_a5_ext && has_non_live && has_skipped_inc,
                        "{label}: all three un-exempted hazards must be collected together:\n{cut_site}"
                    );

                    // Verify selective waiving under A5 / A6.
                    for h in &cut_report.hazards {
                        if matches!(&h.a5_macros, AssumedExternalMacros::Known(s) if s.contains("EXT_VIS"))
                            && h.a6_receipt.is_none()
                        {
                            assert_eq!(
                                h.waived_by
                                    .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL),
                                *expect_a5_waived,
                                "{label}: unexpected A5 waive state on {h}"
                            );
                        }
                        if h.a5_macros.is_none() && !h.a6_receipt.is_none() {
                            assert_eq!(
                                h.waived_by
                                    .contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS),
                                *expect_a6_waived,
                                "{label}: unexpected A6 waive state on {h}"
                            );
                        }
                    }

                    if *expect_a5_waived && *expect_a6_waived {
                        let sess = maybe_sess.expect("A5+A6 must certify split");
                        let replay = sess.split_cut_hazards();
                        assert_eq!(replay.len(), 1);
                        assert!(replay[0].refusal.is_none());
                        assert_eq!(replay[0].blocking_hazards().count(), 0);
                        assert_eq!(replay[0].exempt_macros.len(), 1);
                        assert!(!replay[0].exempted_hazards.is_empty());
                    } else {
                        assert!(
                            maybe_sess.is_none(),
                            "{label}: must refuse when not all applied hazards are waived"
                        );
                    }
                }
            },
        );
    }
}

#[test]
fn wp5302_tainted_opener_macro_is_not_exempted_and_refuses() {
    // Impure skipped arm (`extern "C" {`) disqualifies `VER_BEGIN / VER_END`
    // from the split validator's opener/closer exemption.
    const SRC: &str = "\
#ifdef USE_INLINE
#define VER_BEGIN inline namespace v1 {
#define VER_END }
#else
#define VER_BEGIN extern \"C\" {
#define VER_END }
#endif
namespace legacy {
VER_BEGIN
int move_me() { return 5; }
int keep_me() { return 6; }
VER_END
}
";
    let sources = Sources::new("", SRC);
    let opts = PlacementOptions::off();
    for compat in ["19", "22"] {
        check_full_pp(&sources, compat, &["-std=c++20", "-DUSE_INLINE"], |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let root = find_opening_by_name(fe, "legacy", 0);
            let v1 = find_opening_by_name(fe, "v1", 0);
            let cut = find_loc(fe, SRC, "int keep_me()");
            let new_root = ast.symbols().intern("acme");
            let edited = [root, v1];
            let segments = [
                seg(root, None, Some(cut), SplitSide::Moved),
                seg(root, Some(cut), None, SplitSide::Retained),
                seg(v1, None, Some(cut), SplitSide::Moved),
                seg(v1, Some(cut), None, SplitSide::Retained),
            ];

            let normal = RequalSession::with_split_segments_options(
                ast,
                fe.sm,
                pp,
                &edited,
                &segments,
                new_root,
                &[],
                &opts,
            );
            let report = RequalSession::split_segments_hazards(
                ast,
                fe.sm,
                pp,
                &edited,
                &segments,
                new_root,
                &[],
                &opts,
            );
            assert!(
                assert_split_verdict_eq(&format!("tainted c{compat}"), normal, &report).is_none()
            );
            assert_eq!(report.verdict.as_ref().unwrap_err().reason, RequalReason::UnsupportedForm);
            assert_eq!(report.exempted_hazards().count(), 0);
            assert!(report.sites.iter().all(|s| s.exempt_macros.is_empty()));
            assert!(
                report.blocking_hazards().count() >= 1,
                "c{compat}: un-exempted tainted opener macro must appear as a blocking hazard:\n{report}"
            );
        });
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp5302_verdict_equality_nested_directive_pair_and_prechecks() {
    // 1. Nested split with invalid root + valid nested split under A6 off/on.
    const NESTED_SRC: &str = "\
#ifdef ALT
namespace alt_outer {
#else
int plain_marker();
#endif
namespace wrap {
  namespace inner {
    int a();
    int b();
    int c();
  }
}
#ifdef ALT
}
#endif
";
    let nested_sources = Sources::new("", NESTED_SRC);
    for compat in ["19", "22"] {
        nested_sources.check_with_args(compat, &["-std=c++20", "-UALT"], |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let inner = find_opening_by_name(fe, "inner", 0);
            let fn_decl =
                ast.decls.ids().find(|&d| ast.decls.get(d).kind() == DeclKind::Function).unwrap();
            let cut1 = find_loc(fe, NESTED_SRC, "int b();");
            let cut2 = find_loc(fe, NESTED_SRC, "int c();");
            let new_name = ast.symbols().intern("inner_v2");
            let segments = [
                seg(inner, None, Some(cut1), SplitSide::Moved),
                seg(inner, Some(cut1), Some(cut2), SplitSide::Retained),
                seg(inner, Some(cut2), None, SplitSide::Moved),
            ];

            // Invalid root (function decl instead of namespace) matches 1:1.
            let invalid_normal = RequalSession::with_nested_split_segments_options(
                ast,
                fe.sm,
                pp,
                fn_decl,
                &[inner],
                &segments,
                new_name,
                &[],
                &PlacementOptions::off(),
            );
            let invalid_report = RequalSession::nested_split_segments_hazards(
                ast,
                fe.sm,
                pp,
                fn_decl,
                &[inner],
                &segments,
                new_name,
                &[],
                &PlacementOptions::off(),
            );
            assert!(
                assert_split_verdict_eq(
                    &format!("invalid root c{compat}"),
                    invalid_normal,
                    &invalid_report
                )
                .is_none()
            );

            // Multi-cut nested split collects BOTH cuts in one pass even when
            // cut 1 refuses under A6 off, and certifies both under A6 on.
            for (tag, opts, expect_ok) in
                [("off", PlacementOptions::off(), false), ("a6", PlacementOptions::with_a6(), true)]
            {
                let normal = RequalSession::with_nested_split_segments_options(
                    ast,
                    fe.sm,
                    pp,
                    inner,
                    &[inner],
                    &segments,
                    new_name,
                    &[],
                    &opts,
                );
                let report = RequalSession::nested_split_segments_hazards(
                    ast,
                    fe.sm,
                    pp,
                    inner,
                    &[inner],
                    &segments,
                    new_name,
                    &[],
                    &opts,
                );
                let sess =
                    assert_split_verdict_eq(&format!("nested c{compat} {tag}"), normal, &report);
                assert_eq!(sess.is_some(), expect_ok, "nested c{compat} {tag}");
                assert_eq!(
                    report.sites.len(),
                    2,
                    "c{compat} {tag}: both cut boundaries must be reported in one pass:\n{report}"
                );
            }
        });
    }

    // 2. Reopen-chain pre-check refusal (`#undef VER_BEGIN` before cut).
    let undef_src: &str = "\
#define VER_BEGIN inline namespace v1 {
#define VER_END }
namespace legacy {
VER_BEGIN
int move_me();
#undef VER_BEGIN
int keep_me();
VER_END
}
";
    let undef_sources = Sources::new("", undef_src);
    for compat in ["19", "22"] {
        check_full_pp(&undef_sources, compat, &["-std=c++20"], |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let root = find_opening_by_name(fe, "legacy", 0);
            let v1 = find_opening_by_name(fe, "v1", 0);
            let cut = find_loc(fe, undef_src, "int keep_me();");
            let new_root = ast.symbols().intern("acme");
            let edited = [root, v1];
            let segments = [
                seg(root, None, Some(cut), SplitSide::Moved),
                seg(root, Some(cut), None, SplitSide::Retained),
                seg(v1, None, Some(cut), SplitSide::Moved),
                seg(v1, Some(cut), None, SplitSide::Retained),
            ];
            let opts = PlacementOptions::off();
            let normal = RequalSession::with_split_segments_options(
                ast,
                fe.sm,
                pp,
                &edited,
                &segments,
                new_root,
                &[],
                &opts,
            );
            let report = RequalSession::split_segments_hazards(
                ast,
                fe.sm,
                pp,
                &edited,
                &segments,
                new_root,
                &[],
                &opts,
            );
            assert!(
                assert_split_verdict_eq(&format!("undef precheck c{compat}"), normal, &report)
                    .is_none()
            );
            assert_eq!(report.verdict.as_ref().unwrap_err().reason, RequalReason::UnsupportedForm);
            assert!(report.sites.iter().any(|s| s.placement.is_none() && s.refusal.is_some()));
        });
    }

    // 3. `split_directive_pair_hazards` with a guarded import under A6 off/on.
    let pair_src: &str = "\
#ifdef ALT
namespace alt_wrap {
#else
int marker();
#endif
namespace legacy {
  namespace cl {
    int keep();
  }
}
namespace legacy {
  namespace cl {
    int moved();
  }
}
using namespace legacy;
using namespace cl;
int tail();
#ifdef ALT
}
#endif
";
    let pair_sources = Sources::new("", pair_src);
    for compat in ["19", "22"] {
        pair_sources.check_with_args(compat, &["-std=c++20", "-UALT"], |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let legacy = find_opening_by_name(fe, "legacy", 1);
            let legacy_sym = ast.symbols().intern("legacy");
            let cl_sym = ast.symbols().intern("cl");
            let acme_sym = ast.symbols().intern("acme");
            let ret_dir = ast
                .decls
                .ids()
                .filter(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                .nth(1)
                .unwrap();
            let dir_loc = find_loc(fe, pair_src, "using namespace cl;");
            let guard_loc = find_loc(fe, pair_src, "int tail();");
            let edited = [legacy];
            let segments = [seg(legacy, None, None, SplitSide::Moved)];
            let added = [AddedUsingDirective {
                at: dir_loc,
                written: &[acme_sym],
                rooted: true,
                target: &[acme_sym],
                at_boundary: None,
            }];
            let retained = [legacy_sym, cl_sym];
            let guard_target = [acme_sym, cl_sym];
            let pair = SplitDirectivePair {
                retained_directive: ret_dir,
                retained: &retained,
                guard: Some(SplitGuardedImport {
                    at: guard_loc,
                    target: &guard_target,
                    id: 0x5302,
                }),
            };

            for (tag, opts, expect_ok) in
                [("off", PlacementOptions::off(), false), ("a6", PlacementOptions::with_a6(), true)]
            {
                let normal = RequalSession::with_split_directive_pair_options(
                    ast,
                    fe.sm,
                    pp,
                    (&edited, &segments),
                    acme_sym,
                    &added,
                    pair,
                    &opts,
                );
                let report = RequalSession::split_directive_pair_hazards(
                    ast,
                    fe.sm,
                    pp,
                    (&edited, &segments),
                    acme_sym,
                    &added,
                    pair,
                    &opts,
                );
                let sess = assert_split_verdict_eq(
                    &format!("directive pair c{compat} {tag}"),
                    normal,
                    &report,
                );
                assert_eq!(sess.is_some(), expect_ok, "directive pair c{compat} {tag}");
                assert!(
                    report.sites.iter().any(|s| matches!(
                        s.kind,
                        SplitPlacementSiteKind::AddedDirective { index: 0 }
                    )),
                    "c{compat} {tag}: AddedDirective site missing"
                );
                assert!(
                    report
                        .sites
                        .iter()
                        .any(|s| matches!(s.kind, SplitPlacementSiteKind::GuardDirective)),
                    "c{compat} {tag}: GuardDirective site missing"
                );
            }
        });
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp5302_a5_allowlist_mismatch_and_a6_live_conflict_verdict_equality() {
    // 1. Header included twice taking both arms -> A6 live-elsewhere conflict
    //    must refuse even with A6 ON, matching the validator 1:1.
    const DUAL_HDR: &str = "\
#ifdef OPEN_IT
namespace hh {
#else
}
#endif
";
    const DUAL_SRC: &str = "\
int head0;
#define OPEN_IT
#include \"lookup.h\"
int x;
#undef OPEN_IT
#include \"lookup.h\"
namespace legacy {
  int move_me();
  int keep_me();
}
";
    let dual_sources = Sources::new(DUAL_HDR, DUAL_SRC);
    for compat in ["19", "22"] {
        dual_sources.check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let legacy = find_opening_by_name(fe, "legacy", 0);
            let cut = find_loc(fe, DUAL_SRC, "  int keep_me();");
            let new_root = ast.symbols().intern("acme");
            let edited = [legacy];
            let segments = [
                seg(legacy, None, Some(cut), SplitSide::Moved),
                seg(legacy, Some(cut), None, SplitSide::Retained),
            ];
            for (tag, opts) in [
                ("off", PlacementOptions::off()),
                ("a6", PlacementOptions::with_a6()),
                (
                    "a5_a6",
                    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
                ),
            ] {
                let normal = RequalSession::with_split_segments_options(
                    ast,
                    fe.sm,
                    pp,
                    &edited,
                    &segments,
                    new_root,
                    &[],
                    &opts,
                );
                let report = RequalSession::split_segments_hazards(
                    ast,
                    fe.sm,
                    pp,
                    &edited,
                    &segments,
                    new_root,
                    &[],
                    &opts,
                );
                assert!(
                    assert_split_verdict_eq(&format!("dual-inc c{compat} {tag}"), normal, &report)
                        .is_none()
                );
                assert!(
                    report
                        .blocking_hazards()
                        .any(|(_, h)| h.rule == PlacementHazardRule::A6LiveConflict),
                    "dual-inc c{compat} {tag}: expected A6LiveConflict blocking hazard:\n{report}"
                );
            }
        });
    }

    // 2. A5 allowlist mismatch (wrong name) refuses while exact name certifies.
    let a5_src: &str = "\
#ifndef MY_API
#define MY_API
#endif
namespace legacy {
  MY_API int move_me();
  int keep_me();
}
";
    let a5_sources = Sources::new("", a5_src);
    for compat in ["19", "22"] {
        a5_sources.check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let legacy = find_opening_by_name(fe, "legacy", 0);
            let cut = find_loc(fe, a5_src, "  int keep_me();");
            let new_root = ast.symbols().intern("acme");
            let edited = [legacy];
            let segments = [
                seg(legacy, None, Some(cut), SplitSide::Moved),
                seg(legacy, Some(cut), None, SplitSide::Retained),
            ];
            for (tag, opts, expect_ok) in [
                ("off", PlacementOptions::off(), false),
                ("wrong_allowlist", PlacementOptions::with_a5_allowlist(["OTHER_API"]), false),
                ("exact_allowlist", PlacementOptions::with_a5_allowlist(["MY_API"]), true),
                ("discover_all", PlacementOptions::with_a5_discover_all(), true),
            ] {
                let normal = RequalSession::with_split_segments_options(
                    ast,
                    fe.sm,
                    pp,
                    &edited,
                    &segments,
                    new_root,
                    &[],
                    &opts,
                );
                let report = RequalSession::split_segments_hazards(
                    ast,
                    fe.sm,
                    pp,
                    &edited,
                    &segments,
                    new_root,
                    &[],
                    &opts,
                );
                let sess =
                    assert_split_verdict_eq(&format!("a5-allow c{compat} {tag}"), normal, &report);
                assert_eq!(sess.is_some(), expect_ok, "a5-allow c{compat} {tag}");
            }
        });
    }
}
