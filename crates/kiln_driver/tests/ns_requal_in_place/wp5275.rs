//! Threading `PlacementOptions` (A5 opt-in) and exposing
//! `PlacementAssumptions` through `RequalSession` split-cut and
//! added-directive placement checks (WP-5275).

use std::collections::BTreeSet;

use kiln_driver::{
    AddedUsingDirective, AssumedExternalMacros, BoundarySide, OpeningWrapSegment,
    PlacementAssumptions, PlacementOptions, RequalReason, RequalSession, SplitSide,
};

use super::*;

#[test]
#[allow(clippy::too_many_lines)]
fn wp5275_requal_session_placement_options_a5_threading() {
    let source = "\
#ifndef PATH_MAX
#define PATH_MAX 4096
#endif
constexpr int kBufSize = PATH_MAX;
namespace legacy {
  int move();
  int stay();
}
";
    let sources = Sources::new("", source);
    let a5_on = PlacementOptions::with_a5_discover_all();
    let expected_path_max = AssumedExternalMacros::Known(BTreeSet::from(["PATH_MAX".to_owned()]));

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

            // 1. Split-cut check: A5 OFF (default) MUST refuse; A5 ON MUST pass
            //    and tag `A5_EXTERNAL_DEFS_NEUTRAL`.
            let err_cut = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                pp,
                &[legacy],
                &split_segments,
                new_root,
                &[],
            )
            .unwrap_err();
            assert_eq!(
                err_cut.reason,
                RequalReason::UnsupportedForm,
                "{compat} default cut must refuse"
            );

            let sess_cut = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                pp,
                &[legacy],
                &split_segments,
                new_root,
                &[],
                &a5_on,
            )
            .unwrap_or_else(|e| panic!("{compat} A5-ON split cut failed: {e:?}"));
            assert_eq!(sess_cut.placement_options(), &a5_on);
            assert_eq!(sess_cut.split_cut_assumed_external_macros(), &expected_path_max);
            assert_eq!(sess_cut.assumed_external_macros(), expected_path_max);
            assert_eq!(sess_cut.directive_assumed_external_macros(), &AssumedExternalMacros::None);
            assert!(
                sess_cut
                    .split_cut_placement_assumptions()
                    .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL),
                "{compat} missing A5 tag on split cut: {:?}",
                sess_cut.split_cut_placement_assumptions().tags()
            );
            assert!(
                sess_cut
                    .placement_assumptions()
                    .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
            );
            assert!(sess_cut.directive_placement_assumptions().is_empty());

            // 2. Added-directive check (whole-opening rename, no split cut):
            //    A5 OFF (default) MUST refuse with `DirectiveSite`; A5 ON MUST
            //    pass and tag `A5_EXTERNAL_DEFS_NEUTRAL`.
            let err_dir = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                pp,
                &[legacy],
                &whole_segments,
                new_root,
                &added_at_dir,
            )
            .unwrap_err();
            assert_eq!(
                err_dir.reason,
                RequalReason::DirectiveSite,
                "{compat} default directive site must refuse"
            );

            let sess_dir = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                pp,
                &[legacy],
                &whole_segments,
                new_root,
                &added_at_dir,
                &a5_on,
            )
            .unwrap_or_else(|e| panic!("{compat} A5-ON added directive failed: {e:?}"));
            assert_eq!(sess_dir.directive_assumed_external_macros(), &expected_path_max);
            assert_eq!(sess_dir.assumed_external_macros(), expected_path_max);
            assert_eq!(sess_dir.split_cut_assumed_external_macros(), &AssumedExternalMacros::None);
            assert!(
                sess_dir
                    .directive_placement_assumptions()
                    .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL),
                "{compat} missing A5 tag on directive: {:?}",
                sess_dir.directive_placement_assumptions().tags()
            );
            assert!(
                sess_dir
                    .placement_assumptions()
                    .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
            );
            assert!(sess_dir.split_cut_placement_assumptions().is_empty());

            // 3. Both split-cut AND added-directive together via `with_split_segments_options`,
            //    plus `with_retained_openings_options`.
            let sess_both = RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                pp,
                &[legacy],
                &split_segments,
                new_root,
                &added_at_cut,
                &a5_on,
            )
            .unwrap_or_else(|e| panic!("{compat} A5-ON split+directive failed: {e:?}"));
            assert_eq!(sess_both.split_cut_assumed_external_macros(), &expected_path_max);
            assert_eq!(sess_both.directive_assumed_external_macros(), &expected_path_max);
            assert_eq!(sess_both.assumed_external_macros(), expected_path_max);
            assert!(
                sess_both
                    .split_cut_placement_assumptions()
                    .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
            );
            assert!(
                sess_both
                    .directive_placement_assumptions()
                    .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
            );
            assert!(
                sess_both
                    .placement_assumptions()
                    .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
            );

            assert_eq!(
                RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    pp,
                    &[legacy],
                    new_root,
                    &added_at_dir,
                )
                .unwrap_err(),
                RequalReason::DirectiveSite
            );
            let sess_ret = RequalSession::with_retained_openings_options(
                fe.ast,
                fe.sm,
                pp,
                &[legacy],
                new_root,
                &added_at_dir,
                &a5_on,
            )
            .unwrap_or_else(|e| panic!("{compat} A5-ON with_retained_openings_options: {e:?}"));
            assert_eq!(sess_ret.directive_assumed_external_macros(), &expected_path_max);
            assert!(
                sess_ret
                    .directive_placement_assumptions()
                    .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
            );
        });
    }

    // Soundness negative control with A5 ON: an in-TU non-head-neutral `#define`
    // containing a scope keyword MUST STILL REFUSE in `RequalSession` even with
    // A5 enabled!
    let bad_source = "\
#ifndef BAD_EXT
#define BAD_EXT namespace hidden {
#endif
BAD_EXT
void f();
namespace legacy {
  int move();
  int stay();
}
";
    let bad_sources = Sources::new("", bad_source);
    for compat in ["19", "22"] {
        bad_sources.check_with_args(compat, &["-std=c++17", "-DBAD_EXT="], |fe| {
            let pp = fe.pp.record().unwrap();
            let main = fe.main_file.unwrap();
            let legacy = opening(fe, "main.cpp", "legacy");
            let new_root = fe.ast.symbols().intern("moved_ns");
            let cut_off = u32::try_from(bad_source.find("  int stay();").unwrap()).unwrap();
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
                    &a5_on,
                )
                .is_err(),
                "{compat} A5-ON must still refuse non-head-neutral in-TU macro"
            );
        });
    }
}
