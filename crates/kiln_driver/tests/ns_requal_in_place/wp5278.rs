//! Per-answer assumed external-macro name sets and allowlist-gated A5 in
//! `RequalSession` split-cut and added-directive certification (WP-5278).

use std::collections::BTreeSet;

use kiln_driver::{
    AddedUsingDirective, AssumedExternalMacros, BoundarySide, OpeningWrapSegment,
    PlacementAssumptions, PlacementOptions, RequalReason, RequalSession, SplitSide,
};

use super::*;

#[test]
#[allow(clippy::too_many_lines)]
fn wp5278_requal_session_a5_allowlist_roundtrip_and_completeness() {
    // Two open external macros relied upon before `namespace legacy`, plus a
    // third unrelated open external macro only mentioned AFTER the cut.
    let source = "\
#ifndef PATH_MAX
#define PATH_MAX 4096
#endif
#if !defined(UINT64_MAX)
#define UINT64_MAX 0xffffffffffffffffULL
#endif
#ifndef UNUSED_OPEN
#define UNUSED_OPEN 7
#endif
constexpr int kBufSize = PATH_MAX;
constexpr unsigned long long kMax = UINT64_MAX;
namespace legacy {
  int move();
  int stay();
}
constexpr int kLater = UNUSED_OPEN;
";
    let sources = Sources::new("", source);
    let discover = PlacementOptions::with_a5_discover_all();
    let expected_names: BTreeSet<String> =
        ["PATH_MAX".to_owned(), "UINT64_MAX".to_owned()].into_iter().collect();
    let expected_assumed = AssumedExternalMacros::Known(expected_names.clone());
    let allow_exact = PlacementOptions::with_a5_allowlist(expected_names.iter().cloned());
    let allow_empty = PlacementOptions::with_a5_allowlist(std::iter::empty::<&str>());

    for compat in ["19", "22"] {
        sources.check_with_args(compat, &["-std=c++17"], |fe| {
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
            let whole_segments = [OpeningWrapSegment {
                opening: legacy,
                start: None,
                end: None,
                side: SplitSide::Moved,
            }];
            let added_at_dir = [AddedUsingDirective {
                at: dir_loc,
                written: &[new_root],
                rooted: true,
                target: &[new_root],
                guard: false,
                at_boundary: None,
            }];
            let added_at_cut = [AddedUsingDirective {
                at: cut_loc,
                written: &[new_root],
                rooted: true,
                target: &[new_root],
                guard: false,
                at_boundary: Some(BoundarySide::StartsSegment),
            }];

            // Verify diagnostic-mode verdict equality across all A5 policies on cut_off.
            let allow_partial = PlacementOptions::with_a5_allowlist(["PATH_MAX"]);
            for opts in
                [&PlacementOptions::off(), &discover, &allow_exact, &allow_partial, &allow_empty]
            {
                let norm = fe.placement_admissible_with_options(main, cut_off, opts);
                let rep = fe.placement_hazards(main, cut_off, opts);
                assert_eq!(rep.verdict, norm, "{compat} wp5278 cut_off verdict mismatch");
                match &norm {
                    Ok(_) => assert_eq!(rep.blocking_hazards().count(), 0),
                    Err(r) => assert_eq!(rep.blocking_hazards().next().unwrap().reason, *r),
                }
            }

            // 1. Split cut: discovery returns exact 2-name set (no UNUSED_OPEN).
            let sess_disc = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                pp,
                &[legacy],
                &split_segments,
                new_root,
                &[],
                &discover,
            )
            .unwrap_or_else(|e| panic!("{compat} split discover: {e:?}"));
            assert!(
                sess_disc
                    .split_cut_placement_assumptions()
                    .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
            );
            assert_eq!(sess_disc.split_cut_assumed_external_macros(), &expected_assumed);
            assert_eq!(sess_disc.assumed_external_macros(), expected_assumed);
            assert_eq!(sess_disc.directive_assumed_external_macros(), &AssumedExternalMacros::None);

            // Exact allowlist reproduces Ok split session.
            let sess_allow = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                pp,
                &[legacy],
                &split_segments,
                new_root,
                &[],
                &allow_exact,
            )
            .unwrap_or_else(|e| panic!("{compat} split exact allowlist: {e:?}"));
            assert_eq!(sess_allow.placement_options(), &allow_exact);
            assert_eq!(sess_allow.split_reopen_chains(), sess_disc.split_reopen_chains());
            assert_eq!(
                sess_allow.split_cut_placement_assumptions(),
                sess_disc.split_cut_placement_assumptions()
            );
            assert_eq!(sess_allow.split_cut_assumed_external_macros(), &expected_assumed);

            // Empty allowlist and dropping ANY single name MUST refuse.
            assert_eq!(
                RequalSession::with_split_segments_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    &[legacy],
                    &split_segments,
                    new_root,
                    &[],
                    &allow_empty,
                )
                .unwrap_err()
                .reason,
                RequalReason::UnsupportedForm
            );
            for drop_name in &expected_names {
                let partial = PlacementOptions::with_a5_allowlist(
                    expected_names.iter().filter(|n| *n != drop_name).cloned(),
                );
                assert_eq!(
                    RequalSession::with_split_segments_options(
                        fe.ast,
                        fe.sm,
                        pp,
                        &[legacy],
                        &split_segments,
                        new_root,
                        &[],
                        &partial,
                    )
                    .unwrap_err()
                    .reason,
                    RequalReason::UnsupportedForm,
                    "{compat} split cut must refuse when dropping {drop_name}"
                );
            }

            // 2. Added directive (whole-opening rename + with_retained_openings_options).
            let dir_disc = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                pp,
                &[legacy],
                &whole_segments,
                new_root,
                &added_at_dir,
                &discover,
            )
            .unwrap_or_else(|e| panic!("{compat} dir discover: {e:?}"));
            assert_eq!(dir_disc.directive_assumed_external_macros(), &expected_assumed);
            assert_eq!(dir_disc.assumed_external_macros(), expected_assumed);
            assert_eq!(dir_disc.split_cut_assumed_external_macros(), &AssumedExternalMacros::None);

            let dir_allow = RequalSession::with_retained_openings_options(
                fe.ast,
                fe.sm,
                pp,
                &[legacy],
                new_root,
                &added_at_dir,
                &allow_exact,
            )
            .unwrap_or_else(|e| panic!("{compat} retained exact allowlist: {e:?}"));
            assert_eq!(dir_allow.directive_assumed_external_macros(), &expected_assumed);

            for drop_name in &expected_names {
                let partial = PlacementOptions::with_a5_allowlist(
                    expected_names.iter().filter(|n| *n != drop_name).cloned(),
                );
                assert_eq!(
                    RequalSession::with_retained_openings_options(
                        fe.ast,
                        fe.sm,
                        pp,
                        &[legacy],
                        new_root,
                        &added_at_dir,
                        &partial,
                    )
                    .unwrap_err(),
                    RequalReason::DirectiveSite,
                    "{compat} directive site must refuse when dropping {drop_name}"
                );
            }

            // 3. Combined split cut + added directive with exact allowlist.
            let both_allow = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                pp,
                &[legacy],
                &split_segments,
                new_root,
                &added_at_cut,
                &allow_exact,
            )
            .unwrap_or_else(|e| panic!("{compat} combined exact allowlist: {e:?}"));
            assert_eq!(both_allow.split_cut_assumed_external_macros(), &expected_assumed);
            assert_eq!(both_allow.directive_assumed_external_macros(), &expected_assumed);
            assert_eq!(both_allow.assumed_external_macros(), expected_assumed);
        });
    }
}

#[test]
fn wp5278_requal_session_alias_unknown() {
    // Macro alias (`#define ALIAS EXT_OPEN`): discovery MUST report `Unknown`
    // (never a partial set), and an allowlist naming both macros MUST refuse.
    let alias_src = "\
#ifndef EXT_OPEN
#define EXT_OPEN 42
#endif
#define ALIAS EXT_OPEN
constexpr int kVal = ALIAS;
namespace legacy {
  int move();
  int stay();
}
";
    let alias_sources = Sources::new("", alias_src);
    let discover = PlacementOptions::with_a5_discover_all();
    let allow_both = PlacementOptions::with_a5_allowlist(["EXT_OPEN", "ALIAS"]);

    for compat in ["19", "22"] {
        alias_sources.check_with_args(compat, &["-std=c++17"], |fe| {
            let pp = fe.pp.record().unwrap();
            let main = fe.main_file.unwrap();
            let legacy = opening(fe, "main.cpp", "legacy");
            let new_root = fe.ast.symbols().intern("moved_ns");
            let cut_off = u32::try_from(alias_src.find("  int stay();").unwrap()).unwrap();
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

            let sess_disc = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                pp,
                &[legacy],
                &split_segments,
                new_root,
                &[],
                &discover,
            )
            .unwrap_or_else(|e| panic!("{compat} alias discover: {e:?}"));
            assert!(
                sess_disc
                    .split_cut_placement_assumptions()
                    .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
            );
            assert_eq!(
                sess_disc.split_cut_assumed_external_macros(),
                &AssumedExternalMacros::Unknown
            );
            assert_eq!(sess_disc.assumed_external_macros(), AssumedExternalMacros::Unknown);

            assert_eq!(
                RequalSession::with_split_segments_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    &[legacy],
                    &split_segments,
                    new_root,
                    &[],
                    &allow_both,
                )
                .unwrap_err()
                .reason,
                RequalReason::UnsupportedForm,
                "{compat} allowlist must fail closed on unclosable alias macro"
            );
        });
    }
}

#[test]
fn wp5278_requal_session_active_non_neutral_cmdline() {
    // Active `-D` non-neutral definition (`-DATTR=inline`): MUST still refuse
    // even when `"ATTR"` is explicitly in the allowlist.
    let bad_cmdline_src = "\
#ifndef ATTR
#define ATTR
#endif
ATTR
namespace legacy {
  int move();
  int stay();
}
";
    let bad_sources = Sources::new("", bad_cmdline_src);
    let allow_attr = PlacementOptions::with_a5_allowlist(["ATTR"]);
    for compat in ["19", "22"] {
        bad_sources.check_with_args(compat, &["-std=c++17", "-DATTR=inline"], |fe| {
            let pp = fe.pp.record().unwrap();
            let main = fe.main_file.unwrap();
            let legacy = opening(fe, "main.cpp", "legacy");
            let new_root = fe.ast.symbols().intern("moved_ns");
            let cut_off = u32::try_from(bad_cmdline_src.find("  int stay();").unwrap()).unwrap();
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
                    &allow_attr,
                )
                .is_err(),
                "{compat} active non-neutral -D must refuse even when allowlisted"
            );
        });
    }
}
