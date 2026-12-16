//! Opt-in A6 (`A6-observed-configurations`) in `RequalSession` split-cut,
//! added-directive, and placement certification, plus move-invariance
//! preservation when a move flips conditional arm liveness (WP-5282).

use std::collections::BTreeSet;

use kiln_ast::decl::DeclKind;
use kiln_driver::exact_path::{
    ExactPathConfig, ExactPathEdit, ExactPathError, FileEdit, InvalidMoveReason, MovedDecl,
    TextReplacement, run_exact_path,
};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::{
    AddedUsingDirective, AssumedExternalMacros, AssumedObservedArms, BoundarySide,
    ExternalMacroNeutrality, OpeningWrapSegment, PlacementAssumptions, PlacementOptions,
    RequalReason, RequalSession, SplitSide, UnknownNeutralityReason, WaivedArmTarget,
    external_macro_neutrality, external_macro_neutrality_with_options,
    placement_admissible_with_options,
};

use super::*;

#[test]
#[allow(clippy::too_many_lines)]
fn wp5282_requal_session_a6_two_config_split_directives_and_a5_combo() {
    // Two-configuration fixture (`-DALT` / `-UALT`) with an enclosing
    // conditional namespace opening: each command waives and lists the other's
    // arm on split cuts, added directives, and combined sessions.
    let source = "\
#ifdef ALT
namespace alt {
#else
int non_alt_marker();
#endif
namespace legacy {
  int move();
  int stay();
}
#ifdef ALT
}
#endif
";
    let sources = Sources::new("", source);
    let a6_on = PlacementOptions::with_a6();
    let a6_off = PlacementOptions::off();
    let ifdef_lo = u32::try_from(source.find("#ifdef ALT").unwrap()).unwrap();
    let ifdef_hi = ifdef_lo + u32::try_from("#ifdef ALT".len()).unwrap();
    let else_lo = u32::try_from(source.find("#else").unwrap()).unwrap();
    let else_hi = else_lo + u32::try_from("#else".len()).unwrap();

    for (flag, expected_arm_idx, expected_range, expected_cond) in [
        ("-UALT", 0u32, (ifdef_lo, ifdef_hi), "#ifdef ALT"),
        ("-DALT", 1u32, (else_lo, else_hi), "#else"),
    ] {
        for compat in ["19", "22"] {
            sources.check_with_args(compat, &["-std=c++17", flag], |fe| {
                let pp = fe.pp.record().unwrap();
                let main = fe.main_file.unwrap();
                let legacy = opening(fe, "main.cpp", "legacy");
                let new_root = fe.ast.symbols().intern("moved_ns");
                let cut_off = u32::try_from(source.find("  int stay();").unwrap()).unwrap();
                let cut_loc = fe.sm.loc(main, cut_off);
                let dir_off = u32::try_from(source.find("  int move();").unwrap()).unwrap();
                let dir_loc = fe.sm.loc(main, dir_off);

                let split_segments = [
                    OpeningWrapSegment {
                        opening: legacy,
                        start: None,
                        end: Some(cut_loc),
                        side: SplitSide::Moved,
                    },
                    OpeningWrapSegment {
                        opening: legacy,
                        start: Some(cut_loc),
                        end: None,
                        side: SplitSide::Retained,
                    },
                ];
                let added_at_cut = [AddedUsingDirective {
                    at: cut_loc,
                    written: &[new_root],
                    rooted: true,
                    target: &[new_root],
                    guard: false,
                    at_boundary: Some(BoundarySide::StartsSegment),
                }];
                let added_at_dir = [AddedUsingDirective {
                    at: dir_loc,
                    written: &[new_root],
                    rooted: true,
                    target: &[new_root],
                    guard: false,
                    at_boundary: None,
                }];

                // A6 OFF refuses on split cuts.
                assert_eq!(
                    RequalSession::with_nested_split_segments_options(
                        fe.ast,
                        fe.sm,
                        pp,
                        legacy,
                        &[legacy],
                        &split_segments,
                        new_root,
                        &[],
                        &a6_off,
                    )
                    .unwrap_err()
                    .reason,
                    RequalReason::UnsupportedForm,
                    "{compat} {flag} split cut must refuse with A6 off"
                );

                // A6 ON certifies split cut and lists the exact non-live arm.
                let sess_cut = RequalSession::with_nested_split_segments_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    legacy,
                    &[legacy],
                    &split_segments,
                    new_root,
                    &[],
                    &a6_on,
                )
                .unwrap_or_else(|e| panic!("{compat} {flag} split A6: {e:?}"));
                assert!(
                    sess_cut
                        .split_cut_placement_assumptions()
                        .contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
                );
                assert_eq!(sess_cut.assumed_external_macros(), AssumedExternalMacros::None);
                assert_eq!(sess_cut.directive_assumed_observed_arms(), &AssumedObservedArms::None);
                let cut_arms = sess_cut
                    .split_cut_assumed_observed_arms()
                    .known()
                    .expect("known split-cut arms");
                assert_eq!(cut_arms.len(), 1);
                assert!(matches!(
                    cut_arms.iter().next().unwrap(),
                    WaivedArmTarget::ConditionalArm {
                        chain_id: 0,
                        arm_index,
                        byte_range,
                        condition_text,
                        ..
                    } if *arm_index == expected_arm_idx
                        && *byte_range == expected_range
                        && condition_text == expected_cond
                ));
                assert_eq!(
                    sess_cut.assumed_observed_arms(),
                    sess_cut.split_cut_assumed_observed_arms().clone()
                );

                // Combined split cut + added directive (at top-level under `-UALT`).
                if flag == "-UALT" {
                    let sess_both = RequalSession::with_split_segments_options(
                        fe.ast,
                        fe.sm,
                        pp,
                        &[legacy],
                        &split_segments,
                        new_root,
                        &added_at_cut,
                        &a6_on,
                    )
                    .unwrap_or_else(|e| panic!("{compat} {flag} combined A6: {e:?}"));
                    assert_eq!(
                        sess_both.split_cut_assumed_observed_arms(),
                        sess_cut.split_cut_assumed_observed_arms()
                    );
                    assert_eq!(
                        sess_both.directive_assumed_observed_arms(),
                        sess_cut.split_cut_assumed_observed_arms()
                    );
                    assert_eq!(
                        sess_both.assumed_observed_arms(),
                        sess_cut.split_cut_assumed_observed_arms().clone()
                    );

                    // `with_retained_openings_options` + added directive.
                    assert_eq!(
                        RequalSession::with_retained_openings_options(
                            fe.ast,
                            fe.sm,
                            pp,
                            &[legacy],
                            new_root,
                            &added_at_dir,
                            &a6_off,
                        )
                        .unwrap_err(),
                        RequalReason::DirectiveSite
                    );
                    let sess_dir = RequalSession::with_retained_openings_options(
                        fe.ast,
                        fe.sm,
                        pp,
                        &[legacy],
                        new_root,
                        &added_at_dir,
                        &a6_on,
                    )
                    .unwrap_or_else(|e| panic!("{compat} {flag} dir A6: {e:?}"));
                    assert_eq!(
                        sess_dir.split_cut_assumed_observed_arms(),
                        &AssumedObservedArms::None
                    );
                    assert_eq!(
                        sess_dir.directive_assumed_observed_arms(),
                        sess_cut.split_cut_assumed_observed_arms()
                    );
                }
            });
        }
    }

    // Combined A5 + A6 in `RequalSession`: A6 alone MUST NOT waive an A5
    // external `-D` macro, A5 alone MUST NOT waive a non-live arm, and A5+A6
    // together certify reporting both assumed sets.
    let combo_src = "\
#ifndef EXT_MAX
#define EXT_MAX 128
#endif
constexpr int kMax = EXT_MAX;
#ifdef ALT
namespace alt {
#else
int non_alt();
#endif
namespace legacy {
  int move();
  int stay();
}
";
    let combo_sources = Sources::new("", combo_src);
    let a5_only = PlacementOptions::with_a5_allowlist(["EXT_MAX"]);
    let a5_and_a6 =
        PlacementOptions::with_a5_allowlist(["EXT_MAX"]).with_a6_observed_configurations(true);
    let expected_macros: BTreeSet<String> = ["EXT_MAX".to_owned()].into_iter().collect();

    for compat in ["19", "22"] {
        combo_sources.check_with_args(compat, &["-std=c++17", "-UALT"], |fe| {
            let pp = fe.pp.record().unwrap();
            let main = fe.main_file.unwrap();
            let legacy = opening(fe, "main.cpp", "legacy");
            let new_root = fe.ast.symbols().intern("moved_ns");
            let cut_off = u32::try_from(combo_src.find("  int stay();").unwrap()).unwrap();
            let cut_loc = fe.sm.loc(main, cut_off);
            let split_segments = [
                OpeningWrapSegment {
                    opening: legacy,
                    start: None,
                    end: Some(cut_loc),
                    side: SplitSide::Moved,
                },
                OpeningWrapSegment {
                    opening: legacy,
                    start: Some(cut_loc),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            assert!(
                RequalSession::with_split_segments_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    &[legacy],
                    &split_segments,
                    new_root,
                    &[],
                    &a6_on,
                )
                .is_err(),
                "{compat} A6 alone must refuse A5 external macro"
            );
            assert!(
                RequalSession::with_split_segments_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    &[legacy],
                    &split_segments,
                    new_root,
                    &[],
                    &a5_only,
                )
                .is_err(),
                "{compat} A5 alone must refuse non-live unbalanced arm"
            );
            let sess = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                pp,
                &[legacy],
                &split_segments,
                new_root,
                &[],
                &a5_and_a6,
            )
            .unwrap_or_else(|e| panic!("{compat} A5+A6 split: {e:?}"));
            assert!(
                sess.split_cut_placement_assumptions()
                    .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
            );
            assert!(
                sess.split_cut_placement_assumptions()
                    .contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
            );
            assert_eq!(
                sess.assumed_external_macros(),
                AssumedExternalMacros::Known(expected_macros.clone())
            );
            assert_eq!(sess.assumed_observed_arms().known().map(BTreeSet::len), Some(1));
        });
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp5282_move_flipping_arm_liveness_still_refuses_with_a6_on() {
    let a6_on = PlacementOptions::with_a6();
    let a6_off = PlacementOptions::off();

    // 1. `RequalSession` split cut across `#undef` of a paired opener macro
    //    (macro state changes between opening and cut) MUST STILL REFUSE with A6 ON.
    let undef_cut_src = "\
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
    let undef_sources = Sources::new("", undef_cut_src);
    for compat in ["19", "22"] {
        undef_sources.check_with_args(compat, &["-std=c++17"], |fe| {
            let pp = fe.pp.record().unwrap();
            let main = fe.main_file.unwrap();
            let legacy = opening(fe, "main.cpp", "legacy");
            let new_root = fe.ast.symbols().intern("moved_ns");
            let cut_off = u32::try_from(undef_cut_src.find("int keep_me();").unwrap()).unwrap();
            let cut_loc = fe.sm.loc(main, cut_off);
            let rep_fe_off = fe.placement_hazards(main, cut_off, &a6_off);
            let norm_off =
                placement_admissible_with_options(fe.ast, fe.sm, pp, main, cut_off, &a6_off);
            assert_eq!(rep_fe_off.verdict, norm_off);
            let rep_fe_on = fe.placement_hazards(main, cut_off, &a6_on);
            let norm_on =
                placement_admissible_with_options(fe.ast, fe.sm, pp, main, cut_off, &a6_on);
            assert_eq!(rep_fe_on.verdict, norm_on);
            let cf = NsCounterfactual::NONE;
            let session =
                RequalSession::new(fe.ast, fe.sm, pp, &cf).with_placement_options(a6_on.clone());
            assert_eq!(session.placement_hazards(main, cut_off), rep_fe_on);
            assert_eq!(
                session.placement_hazards_in(main, cut_off, legacy).verdict,
                fe.placement_admissible_in_with_options(main, cut_off, legacy, &a6_on)
            );
            let split_segments = [
                OpeningWrapSegment {
                    opening: legacy,
                    start: None,
                    end: Some(cut_loc),
                    side: SplitSide::Moved,
                },
                OpeningWrapSegment {
                    opening: legacy,
                    start: Some(cut_loc),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            assert!(
                RequalSession::with_split_segments_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    &[legacy],
                    &split_segments,
                    new_root,
                    &[],
                    &a6_off,
                )
                .is_err()
            );
            assert!(
                RequalSession::with_split_segments_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    &[legacy],
                    &split_segments,
                    new_root,
                    &[],
                    &a6_on,
                )
                .is_err(),
                "{compat} split cut across #undef must still refuse with A6 on"
            );
        });
    }

    // 2. Declaration move across `#define OTHER_OS` / `#undef OTHER_OS` that
    //    flips whether `#ifdef OTHER_OS / #include "never_entered.h" / #endif`
    //    is live in THIS compile command:
    //    - A6 OFF `external_macro_neutrality` returns `Unknown(NeverEnteredHeader)`;
    //    - A6 ON `external_macro_neutrality_with_options` returns `HeadNeutral`
    //      with `A6_OBSERVED_CONFIGURATIONS` and `SkippedInclude` for
    //      `#include "never_entered.h"`;
    //    - `placement_admissible_with_options(..., &a6_on)` certifies the paste
    //      position inside `namespace dest`;
    //    - Yet moving the declaration containing `#ifdef OTHER_OS` across
    //      `#define OTHER_OS` flips arm liveness in P', so move-invariance
    //      (`run_exact_path`) MUST STILL REFUSE!
    let sources = Sources::new("", "");
    std::fs::write(sources.0.join("never_entered.h"), "int from_other_os = 99;\n").unwrap();
    let move_src = "\
#define OTHER_OS 1
namespace dest {
}
#undef OTHER_OS
namespace src {
int moved_fn() {
#ifdef OTHER_OS
#include \"never_entered.h\"
  return from_other_os;
#else
  return 0;
#endif
}
}
";
    let main_path = sources.0.join("main.cpp");
    std::fs::write(&main_path, move_src).unwrap();

    for compat in ["19", "22"] {
        let cl: Vec<String> = vec![
            "-fsyntax-only".to_owned(),
            "-std=c++17".to_owned(),
            format!("-fclang-compat={compat}"),
            "-I".to_owned(),
            sources.0.to_string_lossy().into_owned(),
            main_path.to_string_lossy().into_owned(),
        ];
        let mut fe_opts = FrontEndOptions::default();
        fe_opts.decl_extents = true;
        fe_opts.pp_record = true;
        fe_opts.pp_record_scope = kiln_pp::PpRecordScope::Full;
        fe_opts.written_refs = true;
        fe_opts.record_lookups = true;

        let report = run_front_end("kiln++", &cl, fe_opts.clone(), |fe| {
            let pp = fe.pp.record().unwrap();
            let main_fid = fe.main_file.unwrap();
            // A6 OFF: `external_macro_neutrality` stays `Unknown(NeverEnteredHeader)`.
            assert_eq!(
                external_macro_neutrality(fe.ast, fe.sm, pp, "TOTALLY_ABSENT"),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::NeverEnteredHeader),
                "{compat} A6 OFF absent macro with skipped-arm include must be Unknown(NeverEnteredHeader)"
            );
            // A6 ON: `external_macro_neutrality_with_options` returns `HeadNeutral`
            // with `A6_OBSERVED_CONFIGURATIONS` and lists `#include "never_entered.h"`.
            let on_ev = external_macro_neutrality_with_options(
                fe.ast,
                fe.sm,
                pp,
                "TOTALLY_ABSENT",
                &a6_on,
            );
            assert_eq!(on_ev.verdict, ExternalMacroNeutrality::HeadNeutral);
            assert_eq!(on_ev.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
            let waived = on_ev.assumed_observed_arms.known().expect("known skipped include");
            assert!(waived.iter().any(|t| matches!(
                t,
                WaivedArmTarget::SkippedInclude { include_text, .. }
                    if include_text == "#include \"never_entered.h\""
            )));
            // Destination paste position inside `namespace dest {` is admissible
            // under both A6 OFF and A6 ON (before `#undef OTHER_OS`).
            let paste_off = u32::try_from(move_src.find("}\n#undef OTHER_OS").unwrap()).unwrap();
            for opts in [&a6_off, &a6_on] {
                let norm =
                    placement_admissible_with_options(fe.ast, fe.sm, pp, main_fid, paste_off, opts);
                let rep = fe.placement_hazards(main_fid, paste_off, opts);
                assert_eq!(rep.verdict, norm);
                assert_eq!(rep.blocking_hazards().count(), 0);
                assert!(norm.is_ok());
            }

            // Moving `moved_fn` into `namespace dest` crosses `#undef OTHER_OS`,
            // flipping `#ifdef OTHER_OS` from NotTaken to Taken (and entering
            // `never_entered.h`!): move-invariance MUST refuse!
            let moved_fn = fe
                .ast
                .decls
                .ids()
                .find(|&d| {
                    let decl = fe.ast.decls.get(d);
                    decl.kind() == DeclKind::Function
                        && decl
                            .name()
                            .as_ident()
                            .is_some_and(|s| fe.ast.symbols().as_str(s) == "moved_fn")
                })
                .expect("moved_fn decl");
            let orig_fr = fe.ast.decl_extents.decl_file_range(moved_fn, fe.sm).unwrap();
            let orig_start = orig_fr.start;
            let orig_end = orig_fr.end;
            let moved_text = format!("\n{}\n", &move_src[orig_start as usize..orig_end as usize]);
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main_path.clone(),
                    replacements: vec![
                        TextReplacement {
                            start: paste_off,
                            end: paste_off,
                            text: moved_text.clone(),
                        },
                        TextReplacement { start: orig_start, end: orig_end, text: String::new() },
                    ],
                }],
                moves: vec![MovedDecl {
                    decl: moved_fn,
                    target_file: main_path.clone(),
                    target_start: paste_off + 1,
                    target_end: paste_off + 1 + (orig_end - orig_start),
                }],
                paste_floor: None,
            };
            let cfg = ExactPathConfig::from_front_end(fe);
            let err =
                run_exact_path(fe.ast, fe.sm, &cfg, "kiln++", &cl, fe_opts.clone(), &edit, |_| ())
                    .expect_err("move flipping #ifdef OTHER_OS arm liveness MUST refuse");
            assert!(
                matches!(
                    err,
                    ExactPathError::InvalidMove {
                        reason: InvalidMoveReason::DirectiveConflict
                            | InvalidMoveReason::MacroBindingMismatch(_),
                        ..
                    }
                ),
                "{compat} expected DirectiveConflict or MacroBindingMismatch, got {err:?}"
            );
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert!(report.value.is_some());
    }
}
