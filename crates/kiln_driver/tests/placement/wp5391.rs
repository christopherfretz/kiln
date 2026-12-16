//! WP-5391: Placement Rule E A6-observed sound guard fallback.
//!
//! When a confirmed empty, unused include guard fails strict A4 stability
//! solely because its direct `#define` sits inside live enclosing non-guard
//! conditional(s) whose non-taken sibling arms carry admissible, conflict-free
//! `A6Deps`, Rule E may use that guard as a shield (and `path_entry_a6_waiver`
//! recognizes its opener as a parent guard) when A6 is enabled, charging the
//! enclosing conditional arms into `assumed_observed_arms`. With A6 disabled,
//! behavior is unchanged. Any `#undef`, second `#define`, command-line `-D`/`-U`,
//! extra `#ifdef` test, `push_macro`/`pop_macro`, platform/prefix definition,
//! non-empty/used guard, or live-arm conflict keeps the guard refused even
//! under A6.

use super::{PpRecordScope, before, scratch, with_front_end};
use kiln_driver::{
    AssumedObservedArms, PlacementAssumptions, PlacementHazardRule, PlacementOptions,
    PlacementReason as R, WaivedArmTarget, placement_admissible_with_options, placement_hazards,
};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

const LEAF_H: &str = r"#ifndef SAMPLE_LEAF_H
#define SAMPLE_LEAF_H
namespace demo {
int stay();
int target();
}
#endif
";

const MID_H: &str = r#"#ifndef SAMPLE_MID_H
#define SAMPLE_MID_H
#include "leaf.h"
#endif
"#;

const LATER_H: &str = r#"#ifndef SAMPLE_LATER_H
#define SAMPLE_LATER_H
#include "mid.h"
#include "leaf.h"
#endif
"#;

const UNIX_IMPL_INC: &str = r#"#include "mid.h"
#include "later.h"
"#;

const WIN_IMPL_INC: &str = r#"#include "mid.h"
"#;

fn find_file(sm: &kiln_source::SourceManager, suffix: &str) -> kiln_source::FileId {
    sm.file_ids()
        .find(|&fid| sm.file_name(fid).ends_with(suffix))
        .unwrap_or_else(|| panic!("missing file ending in {suffix}"))
}

fn a6_only_opts() -> PlacementOptions {
    PlacementOptions::off().with_a6_observed_configurations(true)
}

fn a5_a6_opts() -> PlacementOptions {
    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true)
}

fn write_base_fixture(dir: &std::path::Path) {
    std::fs::write(dir.join("leaf.h"), LEAF_H).unwrap();
    std::fs::write(dir.join("mid.h"), MID_H).unwrap();
    std::fs::write(dir.join("later.h"), LATER_H).unwrap();
    std::fs::write(dir.join("unix_impl.inc"), UNIX_IMPL_INC).unwrap();
    std::fs::write(dir.join("win_impl.inc"), WIN_IMPL_INC).unwrap();
}

/// Positive twin: headers transitively first-entered through a conditional
/// platform `.inc` (`#ifdef PLATFORM_UNIX`) and later re-included admit under
/// A6 with the exact untaken implicit `#else` arm of `#ifdef PLATFORM_UNIX` in
/// `assumed_observed_arms`, while refusing `ConditionalEntry` when A6 is off.
#[test]
fn wp5391_conditional_inc_sound_guard_admits_under_a6_refuses_without_a6() {
    let dir = scratch::scratch("wp5391-positive");
    write_base_fixture(&dir);

    let src = r#"#ifdef PLATFORM_UNIX
#include "unix_impl.inc"
#endif
#ifdef PLATFORM_WIN
#include "win_impl.inc"
#endif
#include "mid.h"
"#;
    let endif_off = u32::try_from(src.find("#endif").unwrap()).unwrap();
    let endif_end = endif_off + u32::try_from("#endif".len()).unwrap();

    for compat in COMPATS {
        with_front_end(&dir, compat, &["-DPLATFORM_UNIX"], src, PpRecordScope::Full, |u| {
            let leaf = find_file(u.sm, "leaf.h");
            let cut = u32::try_from(before(LEAF_H, "int target")).unwrap();

            // A6 OFF refuses ConditionalEntry (both pure off and A5-only).
            for off_opts in [PlacementOptions::off(), PlacementOptions::with_a5_discover_all()] {
                let err =
                    placement_admissible_with_options(u.ast, u.sm, u.pp, leaf, cut, &off_opts)
                        .expect_err("must refuse without A6");
                assert!(
                    matches!(err, R::ConditionalEntry { .. }),
                    "{compat}: expected ConditionalEntry without A6, got {err:?}"
                );
                let hr = placement_hazards(u.ast, u.sm, u.pp, leaf, cut, &off_opts);
                assert!(hr.verdict.is_err(), "{compat}: hazards must refuse without A6");
                assert!(
                    hr.blocking_hazards()
                        .any(|h| h.rule == PlacementHazardRule::RuleEConditionalEntry),
                    "{compat}: expected blocking RuleEConditionalEntry without A6"
                );
            }

            // A6 ON admits with the exact untaken implicit `#else` of `#ifdef PLATFORM_UNIX`.
            let opts = a6_only_opts();
            let ev = placement_admissible_with_options(u.ast, u.sm, u.pp, leaf, cut, &opts)
                .unwrap_or_else(|e| panic!("{compat}: expected Ok under A6, got {e:?}"));
            assert!(
                ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS),
                "{compat}: expected A6_OBSERVED_CONFIGURATIONS, got {:?}",
                ev.assumptions
            );
            let AssumedObservedArms::Known(arms) = &ev.assumed_observed_arms else {
                panic!("{compat}: expected Known A6 arms, got {:?}", ev.assumed_observed_arms);
            };
            assert_eq!(arms.len(), 1, "{compat}: expected exactly 1 waived arm, got {arms:?}");
            let arm = arms.iter().next().unwrap();
            match arm {
                WaivedArmTarget::ConditionalArm {
                    file,
                    chain_id,
                    arm_index,
                    byte_range,
                    condition_text,
                } => {
                    assert!(
                        file.ends_with("unit.cpp"),
                        "{compat}: expected arm in unit.cpp, got {file}"
                    );
                    assert_eq!(*chain_id, 0, "{compat}: expected chain 0");
                    assert_eq!(*arm_index, 1, "{compat}: expected implicit #else arm index 1");
                    assert_eq!(
                        *byte_range,
                        (endif_off, endif_end),
                        "{compat}: wrong byte range for #endif"
                    );
                    assert_eq!(condition_text, "implicit #else");
                }
                other => panic!("{compat}: unexpected waived arm target {other:?}"),
            }

            let hr = placement_hazards(u.ast, u.sm, u.pp, leaf, cut, &opts);
            assert!(hr.verdict.is_ok(), "{compat}: hazards must agree: {:?}", hr.verdict);
            assert_eq!(
                hr.blocking_hazards().count(),
                0,
                "{compat}: expected zero blocking hazards"
            );
            let re_waived: Vec<_> = hr
                .waived_hazards()
                .filter(|h| h.rule == PlacementHazardRule::RuleEConditionalEntry)
                .collect();
            assert!(!re_waived.is_empty(), "{compat}: expected waived RuleEConditionalEntry");
            for h in re_waived {
                assert_eq!(
                    h.a6_receipt, ev.assumed_observed_arms,
                    "{compat}: diagnostic receipt must match evidence"
                );
            }
        });
    }
}

/// Refused controls: `#undef` of the guard macro in a skipped arm or in a
/// skipped user header must keep Rule E refused even with A6 enabled.
#[test]
fn wp5391_refuses_guard_undef_in_skipped_arm_and_skipped_header() {
    for (label, extra_file, extra_src) in [
        ("skipped-arm", None, "#ifdef NEVER\n#undef SAMPLE_LEAF_H\n#endif\n"),
        (
            "skipped-header",
            Some(("undef_leaf.h", "#undef SAMPLE_LEAF_H\n")),
            "#ifdef NEVER\n#include \"undef_leaf.h\"\n#endif\n",
        ),
    ] {
        let dir = scratch::scratch(&format!("wp5391-undef-{label}"));
        write_base_fixture(&dir);
        if let Some((name, body)) = extra_file {
            std::fs::write(dir.join(name), body).unwrap();
        }
        let src = format!("#ifdef PLATFORM_UNIX\n#include \"unix_impl.inc\"\n#endif\n{extra_src}");
        for compat in COMPATS {
            with_front_end(&dir, compat, &["-DPLATFORM_UNIX"], &src, PpRecordScope::Full, |u| {
                let leaf = find_file(u.sm, "leaf.h");
                let cut = u32::try_from(before(LEAF_H, "int target")).unwrap();
                let opts = a5_a6_opts();
                let err = placement_admissible_with_options(u.ast, u.sm, u.pp, leaf, cut, &opts)
                    .expect_err(&format!("{label} {compat}: must refuse when guard is #undef'd"));
                assert!(
                    matches!(err, R::ConditionalEntry { .. }),
                    "{label} {compat}: expected ConditionalEntry, got {err:?}"
                );
                let hr = placement_hazards(u.ast, u.sm, u.pp, leaf, cut, &opts);
                assert!(hr.verdict.is_err(), "{label} {compat}: hazards must agree");
            });
        }
    }
}

/// Refused controls: a second `#define` of the guard macro (in a skipped arm,
/// in a skipped user header, or malformed) must keep Rule E refused under A6.
#[test]
fn wp5391_refuses_guard_second_define_in_skipped_arm_or_header() {
    for (label, extra_file, extra_src) in [
        ("skipped-arm-redef", None, "#ifdef NEVER\n#define SAMPLE_LEAF_H\n#endif\n"),
        (
            "skipped-header-redef",
            Some(("redef_leaf.h", "#define SAMPLE_LEAF_H\n")),
            "#ifdef NEVER\n#include \"redef_leaf.h\"\n#endif\n",
        ),
        ("skipped-arm-malformed", None, "#ifdef NEVER\n#define SAMPLE_LEAF_H(\n#endif\n"),
    ] {
        let dir = scratch::scratch(&format!("wp5391-redef-{label}"));
        write_base_fixture(&dir);
        if let Some((name, body)) = extra_file {
            std::fs::write(dir.join(name), body).unwrap();
        }
        let src = format!("#ifdef PLATFORM_UNIX\n#include \"unix_impl.inc\"\n#endif\n{extra_src}");
        for compat in COMPATS {
            with_front_end(&dir, compat, &["-DPLATFORM_UNIX"], &src, PpRecordScope::Full, |u| {
                let leaf = find_file(u.sm, "leaf.h");
                let cut = u32::try_from(before(LEAF_H, "int target")).unwrap();
                let opts = a5_a6_opts();
                let err = placement_admissible_with_options(u.ast, u.sm, u.pp, leaf, cut, &opts)
                    .expect_err(&format!("{label} {compat}: must refuse on second #define"));
                assert!(
                    matches!(err, R::ConditionalEntry { .. }),
                    "{label} {compat}: expected ConditionalEntry, got {err:?}"
                );
                let hr = placement_hazards(u.ast, u.sm, u.pp, leaf, cut, &opts);
                assert!(hr.verdict.is_err(), "{label} {compat}: hazards must agree");
            });
        }
    }
}

/// Refused controls: guard macro named on the command line via `-U` or `-D`
/// must stay refused even with A6 enabled.
#[test]
fn wp5391_refuses_guard_named_on_cmdline() {
    // Case 1: `-USAMPLE_LEAF_H` directly marks `e.cmdline = true` while still
    // entering `leaf.h` normally through `#ifdef PLATFORM_UNIX`.
    let dir_u = scratch::scratch("wp5391-cmdline-u");
    write_base_fixture(&dir_u);
    let src_u = "#ifdef PLATFORM_UNIX\n#include \"unix_impl.inc\"\n#endif\n";
    for compat in COMPATS {
        with_front_end(
            &dir_u,
            compat,
            &["-DPLATFORM_UNIX", "-USAMPLE_LEAF_H"],
            src_u,
            PpRecordScope::Full,
            |u| {
                let leaf = find_file(u.sm, "leaf.h");
                let cut = u32::try_from(before(LEAF_H, "int target")).unwrap();
                let opts = a5_a6_opts();
                let err = placement_admissible_with_options(u.ast, u.sm, u.pp, leaf, cut, &opts)
                    .expect_err(&format!("{compat}: -U on guard must refuse"));
                assert!(
                    matches!(err, R::ConditionalEntry { .. }),
                    "{compat}: expected ConditionalEntry on -U guard, got {err:?}"
                );
                let hr = placement_hazards(u.ast, u.sm, u.pp, leaf, cut, &opts);
                assert!(hr.verdict.is_err(), "{compat}: hazards must agree");
            },
        );
    }

    // Case 2: `-DSAMPLE_LEAF_H` (with an early `#undef` so `leaf.h` is entered
    // and queryable) must likewise refuse.
    let dir_d = scratch::scratch("wp5391-cmdline-d");
    write_base_fixture(&dir_d);
    let src_d = "#undef SAMPLE_LEAF_H\n#ifdef PLATFORM_UNIX\n#include \"unix_impl.inc\"\n#endif\n";
    for compat in COMPATS {
        with_front_end(
            &dir_d,
            compat,
            &["-DPLATFORM_UNIX", "-DSAMPLE_LEAF_H"],
            src_d,
            PpRecordScope::Full,
            |u| {
                let leaf = find_file(u.sm, "leaf.h");
                let cut = u32::try_from(before(LEAF_H, "int target")).unwrap();
                let opts = a5_a6_opts();
                let err = placement_admissible_with_options(u.ast, u.sm, u.pp, leaf, cut, &opts)
                    .expect_err(&format!("{compat}: -D on guard must refuse"));
                assert!(
                    matches!(err, R::ConditionalEntry { .. }),
                    "{compat}: expected ConditionalEntry on -D guard, got {err:?}"
                );
            },
        );
    }
}

/// Refused controls: guard macro tested by another `#ifdef` (live, in a skipped
/// arm, or in a skipped header) or having a non-empty replacement list must
/// stay refused even with A6 enabled.
#[test]
fn wp5391_refuses_guard_tested_elsewhere_or_non_empty() {
    for (label, custom_leaf, extra_file, extra_src) in [
        ("live-ifdef", None, None, "#ifdef SAMPLE_LEAF_H\n#endif\n"),
        ("skipped-ifdef", None, None, "#ifdef NEVER\n#ifdef SAMPLE_LEAF_H\n#endif\n#endif\n"),
        (
            "skipped-header-ifdef",
            None,
            Some(("test_leaf.h", "#ifdef SAMPLE_LEAF_H\n#endif\n")),
            "#ifdef NEVER\n#include \"test_leaf.h\"\n#endif\n",
        ),
        (
            "non-empty-guard",
            Some(
                "#ifndef SAMPLE_LEAF_H\n#define SAMPLE_LEAF_H 1\nnamespace demo {\nint stay();\nint target();\n}\n#endif\n",
            ),
            None,
            "",
        ),
    ] {
        let dir = scratch::scratch(&format!("wp5391-tested-{label}"));
        write_base_fixture(&dir);
        let leaf_src = custom_leaf.unwrap_or(LEAF_H);
        if custom_leaf.is_some() {
            std::fs::write(dir.join("leaf.h"), leaf_src).unwrap();
        }
        if let Some((name, body)) = extra_file {
            std::fs::write(dir.join(name), body).unwrap();
        }
        let src = format!("#ifdef PLATFORM_UNIX\n#include \"unix_impl.inc\"\n#endif\n{extra_src}");
        for compat in COMPATS {
            with_front_end(&dir, compat, &["-DPLATFORM_UNIX"], &src, PpRecordScope::Full, |u| {
                let leaf = find_file(u.sm, "leaf.h");
                let cut = u32::try_from(before(leaf_src, "int target")).unwrap();
                let opts = a5_a6_opts();
                let err = placement_admissible_with_options(u.ast, u.sm, u.pp, leaf, cut, &opts)
                    .expect_err(&format!("{label} {compat}: must refuse"));
                assert!(
                    matches!(err, R::ConditionalEntry { .. }),
                    "{label} {compat}: expected ConditionalEntry, got {err:?}"
                );
                let hr = placement_hazards(u.ast, u.sm, u.pp, leaf, cut, &opts);
                assert!(hr.verdict.is_err(), "{label} {compat}: hazards must agree");
            });
        }
    }
}

/// Refused controls: `push_macro`/`pop_macro` targeting the guard macro (or
/// triggering `all_unstable`) must keep Rule E refused even with A6 enabled.
#[test]
fn wp5391_refuses_guard_push_pop_macro() {
    for (label, extra_src) in [
        (
            "pragma-push-pop",
            "#pragma push_macro(\"SAMPLE_LEAF_H\")\n#pragma pop_macro(\"SAMPLE_LEAF_H\")\n",
        ),
        (
            "all-unstable",
            "#ifdef NEVER\nvoid helper() { int push_macro = 0; (void)push_macro; }\n#endif\n",
        ),
    ] {
        let dir = scratch::scratch(&format!("wp5391-pragma-{label}"));
        write_base_fixture(&dir);
        let src = format!("#ifdef PLATFORM_UNIX\n#include \"unix_impl.inc\"\n#endif\n{extra_src}");
        for compat in COMPATS {
            with_front_end(&dir, compat, &["-DPLATFORM_UNIX"], &src, PpRecordScope::Full, |u| {
                let leaf = find_file(u.sm, "leaf.h");
                let cut = u32::try_from(before(LEAF_H, "int target")).unwrap();
                let opts = a5_a6_opts();
                let err = placement_admissible_with_options(u.ast, u.sm, u.pp, leaf, cut, &opts)
                    .expect_err(&format!("{label} {compat}: push/pop macro must refuse"));
                assert!(
                    matches!(err, R::ConditionalEntry { .. }),
                    "{label} {compat}: expected ConditionalEntry, got {err:?}"
                );
                let hr = placement_hazards(u.ast, u.sm, u.pp, leaf, cut, &opts);
                assert!(hr.verdict.is_err(), "{label} {compat}: hazards must agree");
            });
        }
    }
}

/// Second inclusion outside the conditional with different macro state:
/// - Included BEFORE the conditional in a live path (or with an unguarded/broken
///   entry): refuses.
/// - Included BEFORE the conditional inside a skipped arm: admits under A6 ONLY
///   by receipting BOTH the skipped arm/include before `sigma` AND the enclosing
///   `#ifdef PLATFORM_UNIX` untaken arm.
/// - Included AFTER the conditional outside `#ifdef PLATFORM_UNIX` with different
///   macro state: refuses when A6 is off; admits under A6 with `#ifdef PLATFORM_UNIX`
///   untaken arm in receipts (so every covered configuration enters first inside
///   `#ifdef PLATFORM_UNIX` and skips the later include).
/// - Enclosing conditional live in both arms across a multiply-included wrapper:
///   refuses fail-closed even under A6.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5391_second_include_outside_conditional_and_live_conflict() {
    // 1. Live `#include "leaf.h"` AFTER `#ifdef PLATFORM_UNIX` with different
    //    macro state (`#define EXTRA_FLAG 1`): refuses A6 OFF, admits A6 ON
    //    with `#ifdef PLATFORM_UNIX` implicit #else in receipts.
    {
        let dir = scratch::scratch("wp5391-after-diff-state");
        write_base_fixture(&dir);
        let src = r#"#ifdef PLATFORM_UNIX
#include "unix_impl.inc"
#endif
#define EXTRA_FLAG 1
#include "leaf.h"
"#;
        for compat in COMPATS {
            with_front_end(&dir, compat, &["-DPLATFORM_UNIX"], src, PpRecordScope::Full, |u| {
                let leaf = find_file(u.sm, "leaf.h");
                let cut = u32::try_from(before(LEAF_H, "int target")).unwrap();

                let err = placement_admissible_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    leaf,
                    cut,
                    &PlacementOptions::off(),
                )
                .expect_err("A6 OFF must refuse");
                assert!(matches!(err, R::ConditionalEntry { .. }));

                let ev = placement_admissible_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    leaf,
                    cut,
                    &a6_only_opts(),
                )
                .unwrap_or_else(|e| panic!("{compat}: expected Ok under A6, got {e:?}"));
                let AssumedObservedArms::Known(arms) = &ev.assumed_observed_arms else {
                    panic!("{compat}: expected Known arms");
                };
                assert_eq!(arms.len(), 1, "{compat}: expected 1 arm, got {arms:?}");
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::ConditionalArm { file, chain_id: 0, arm_index: 1, condition_text, .. }
                            if file.ends_with("unit.cpp") && condition_text == "implicit #else"
                    )),
                    "{compat}: missing PLATFORM_UNIX implicit #else receipt: {arms:?}"
                );
            });
        }
    }

    // 2. Skipped `#include "leaf.h"` BEFORE `#ifdef PLATFORM_UNIX` under
    //    `#ifdef ALT_BRANCH`: under A6, MUST receipt BOTH `#ifdef ALT_BRANCH`
    //    (and its skipped `#include`) AND `#ifdef PLATFORM_UNIX`'s implicit #else.
    {
        let dir = scratch::scratch("wp5391-before-skipped-alt");
        write_base_fixture(&dir);
        let src = r#"#ifdef ALT_BRANCH
#define EXTRA_FLAG 1
#include "leaf.h"
#endif
#ifdef PLATFORM_UNIX
#include "unix_impl.inc"
#endif
"#;
        for compat in COMPATS {
            with_front_end(&dir, compat, &["-DPLATFORM_UNIX"], src, PpRecordScope::Full, |u| {
                let leaf = find_file(u.sm, "leaf.h");
                let cut = u32::try_from(before(LEAF_H, "int target")).unwrap();
                let ev = placement_admissible_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    leaf,
                    cut,
                    &a6_only_opts(),
                )
                .unwrap_or_else(|e| panic!("{compat}: expected Ok under A6, got {e:?}"));
                let AssumedObservedArms::Known(arms) = &ev.assumed_observed_arms else {
                    panic!("{compat}: expected Known arms");
                };
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::ConditionalArm { file, chain_id: 0, arm_index: 0, .. }
                            if file.ends_with("unit.cpp")
                    )),
                    "{compat}: missing prior #ifdef ALT_BRANCH arm receipt: {arms:?}"
                );
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::ConditionalArm { file, chain_id: 1, arm_index: 1, condition_text, .. }
                            if file.ends_with("unit.cpp") && condition_text == "implicit #else"
                    )),
                    "{compat}: missing PLATFORM_UNIX implicit #else receipt: {arms:?}"
                );
            });
        }
    }

    // 3. Live inclusion BEFORE `#ifdef PLATFORM_UNIX` with different macro state
    //    (earlier live inclusion of `mid_diff.h` takes the implicit `#else` of
    //    `#ifdef WANT_LEAF`, then `WANT_LEAF` flips before `#ifdef PLATFORM_UNIX`
    //    so `leaf.h` is entered inside the conditional): MUST refuse
    //    `ConditionalEntry` even under A6.
    {
        let dir = scratch::scratch("wp5391-before-live-diff");
        write_base_fixture(&dir);
        std::fs::write(dir.join("mid_diff.h"), "#ifdef WANT_LEAF\n#include \"leaf.h\"\n#endif\n")
            .unwrap();
        let src = r#"#include "mid_diff.h"
#define WANT_LEAF 1
#ifdef PLATFORM_UNIX
#include "mid_diff.h"
#endif
#include "leaf.h"
"#;
        for compat in COMPATS {
            with_front_end(&dir, compat, &["-DPLATFORM_UNIX"], src, PpRecordScope::Full, |u| {
                let leaf = find_file(u.sm, "leaf.h");
                let cut = u32::try_from(before(LEAF_H, "int target")).unwrap();
                let err =
                    placement_admissible_with_options(u.ast, u.sm, u.pp, leaf, cut, &a5_a6_opts())
                        .expect_err("live earlier include with different macro state must refuse");
                assert!(
                    matches!(err, R::ConditionalEntry { .. }),
                    "{compat}: expected ConditionalEntry on earlier live include, got {err:?}"
                );
            });
        }
    }

    // 3b. Live inclusion BEFORE `#ifdef PLATFORM_UNIX` suppressed by pre-defining
    //     and then `#undef`ing the guard macro so Instance 2 enters inside
    //     `#ifdef PLATFORM_UNIX`: MUST refuse `ConditionalEntry` even under A6.
    {
        let dir = scratch::scratch("wp5391-before-live-guard-flip");
        write_base_fixture(&dir);
        let src = r#"#define SAMPLE_LEAF_H
#include "leaf.h"
#undef SAMPLE_LEAF_H
#ifdef PLATFORM_UNIX
#include "unix_impl.inc"
#endif
"#;
        for compat in COMPATS {
            with_front_end(&dir, compat, &["-DPLATFORM_UNIX"], src, PpRecordScope::Full, |u| {
                let leaf = find_file(u.sm, "leaf.h");
                let cut = u32::try_from(before(LEAF_H, "int target")).unwrap();
                let err =
                    placement_admissible_with_options(u.ast, u.sm, u.pp, leaf, cut, &a5_a6_opts())
                        .expect_err("earlier live include with flipped guard must refuse");
                assert!(
                    matches!(err, R::ConditionalEntry { .. }),
                    "{compat}: expected ConditionalEntry on flipped guard, got {err:?}"
                );
            });
        }
    }

    // 4. Multiply-included wrapper where enclosing `#ifdef FLAG` is Taken in
    //    the first inclusion and NotTaken (live implicit `#else`) in the second:
    //    must refuse fail-closed under A6 (`A6Deps::Conflict`).
    {
        let dir = scratch::scratch("wp5391-live-conflict");
        write_base_fixture(&dir);
        std::fs::write(dir.join("wrap.inc"), "#ifdef FLAG\n#include \"unix_impl.inc\"\n#endif\n")
            .unwrap();
        let src = r#"#define FLAG 1
#include "wrap.inc"
#undef FLAG
#include "wrap.inc"
"#;
        for compat in COMPATS {
            with_front_end(&dir, compat, &[], src, PpRecordScope::Full, |u| {
                let leaf = find_file(u.sm, "leaf.h");
                let cut = u32::try_from(before(LEAF_H, "int target")).unwrap();
                let err =
                    placement_admissible_with_options(u.ast, u.sm, u.pp, leaf, cut, &a5_a6_opts())
                        .expect_err("live conflict on enclosing conditional must refuse");
                assert!(
                    matches!(err, R::ConditionalEntry { .. }),
                    "{compat}: expected ConditionalEntry on live conflict, got {err:?}"
                );
            });
        }
    }
}

/// Refused controls for prefix and platform definitions of the guard macro,
/// plus parent `a6_sound_guard` recognition in `path_entry_a6_waiver`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5391_refuses_platform_or_prefix_guard_and_recognizes_parent_a6_guard() {
    // 1. Guard macro also defined in a TU-scope system header (`-isystem`):
    //    `e.platform_def == true` -> refuses even under A6.
    {
        let dir = scratch::scratch("wp5391-platform-guard");
        write_base_fixture(&dir);
        let sys_dir = dir.join("sys");
        std::fs::create_dir_all(&sys_dir).unwrap();
        std::fs::write(
            sys_dir.join("sys_touch.h"),
            "#ifdef NEVER_SYS\n#define SAMPLE_LEAF_H\n#endif\n",
        )
        .unwrap();
        let src =
            "#include <sys_touch.h>\n#ifdef PLATFORM_UNIX\n#include \"unix_impl.inc\"\n#endif\n";
        let isys = sys_dir.to_string_lossy().into_owned();
        for compat in COMPATS {
            with_front_end(
                &dir,
                compat,
                &["-DPLATFORM_UNIX", "-isystem", &isys],
                src,
                PpRecordScope::Full,
                |u| {
                    let leaf = find_file(u.sm, "leaf.h");
                    let cut = u32::try_from(before(LEAF_H, "int target")).unwrap();
                    let err = placement_admissible_with_options(
                        u.ast,
                        u.sm,
                        u.pp,
                        leaf,
                        cut,
                        &a5_a6_opts(),
                    )
                    .expect_err("platform def of guard macro must refuse");
                    assert!(
                        matches!(err, R::ConditionalEntry { .. }),
                        "{compat}: expected ConditionalEntry, got {err:?}"
                    );
                },
            );
        }
    }

    // 2. Guard macro defined in a `-include` prefix file (inside a skipped arm
    //    so `leaf.h` is still entered live): `e.defined_in_prefix == true` -> refuses.
    {
        let dir = scratch::scratch("wp5391-prefix-guard");
        write_base_fixture(&dir);
        let pfx = dir.join("prefix_hdr.h");
        std::fs::write(&pfx, "#ifdef NEVER_PFX\n#define SAMPLE_LEAF_H\n#endif\n").unwrap();
        let src = "#ifdef PLATFORM_UNIX\n#include \"unix_impl.inc\"\n#endif\n";
        let pfx_arg = pfx.to_string_lossy().into_owned();
        for compat in COMPATS {
            with_front_end(
                &dir,
                compat,
                &["-DPLATFORM_UNIX", "-include", &pfx_arg],
                src,
                PpRecordScope::Full,
                |u| {
                    let leaf = find_file(u.sm, "leaf.h");
                    let cut = u32::try_from(before(LEAF_H, "int target")).unwrap();
                    let err = placement_admissible_with_options(
                        u.ast,
                        u.sm,
                        u.pp,
                        leaf,
                        cut,
                        &a5_a6_opts(),
                    )
                    .expect_err("prefix def of guard macro must refuse");
                    assert!(
                        matches!(err, R::ConditionalEntry { .. }),
                        "{compat}: expected ConditionalEntry, got {err:?}"
                    );
                },
            );
        }
    }

    // 3. Parent header `mid.h` has only an `a6_sound_guard` (no `#pragma once`),
    //    while `leaf.h` uses `#pragma once`: `path_entry_a6_waiver` MUST
    //    recognize `mid.h`'s `a6_sound_guard` as `parent_guard` (not emitting a
    //    spurious arm for `mid.h`'s guard `#endif`), while charging `#ifdef PLATFORM_UNIX`.
    {
        let dir = scratch::scratch("wp5391-parent-a6-guard");
        let once_leaf = "#pragma once\nnamespace demo {\nint stay();\nint target();\n}\n";
        std::fs::write(dir.join("leaf.h"), once_leaf).unwrap();
        std::fs::write(dir.join("mid.h"), MID_H).unwrap();
        std::fs::write(dir.join("unix_impl.inc"), "#include \"mid.h\"\n#include \"leaf.h\"\n")
            .unwrap();
        let src = "#ifdef PLATFORM_UNIX\n#include \"unix_impl.inc\"\n#endif\n";
        for compat in COMPATS {
            with_front_end(&dir, compat, &["-DPLATFORM_UNIX"], src, PpRecordScope::Full, |u| {
                let leaf = find_file(u.sm, "leaf.h");
                let cut = u32::try_from(before(once_leaf, "int target")).unwrap();
                let ev = placement_admissible_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    leaf,
                    cut,
                    &a6_only_opts(),
                )
                .unwrap_or_else(|e| panic!("{compat}: expected Ok under A6, got {e:?}"));
                let AssumedObservedArms::Known(arms) = &ev.assumed_observed_arms else {
                    panic!("{compat}: expected Known arms");
                };
                assert_eq!(
                    arms.len(),
                    1,
                    "{compat}: parent a6_sound_guard must not leak mid.h guard arm: {arms:?}"
                );
                assert!(
                    arms.iter().all(|a| matches!(
                        a,
                        WaivedArmTarget::ConditionalArm { file, condition_text, .. }
                            if file.ends_with("unit.cpp") && condition_text == "implicit #else"
                    )),
                    "{compat}: expected only PLATFORM_UNIX implicit #else, got {arms:?}"
                );
            });
        }
    }
}

/// Refused control for Rule E3 ordering with an A6-sound guard: a live open
/// `#include` site occurring BEFORE the A6-sound guard's `#define` shield must
/// stay refused even with A6 enabled.
#[test]
fn wp5391_refuses_live_site_before_a6_guard_shield() {
    let dir = scratch::scratch("wp5391-e3-before-shield");
    write_base_fixture(&dir);
    std::fs::write(dir.join("other.h"), "int other_decl;\n").unwrap();
    let src = r#"#include OPEN_HDR
#ifdef PLATFORM_UNIX
#include "unix_impl.inc"
#endif
"#;
    for compat in COMPATS {
        with_front_end(
            &dir,
            compat,
            &["-DPLATFORM_UNIX", r#"-DOPEN_HDR="other.h""#],
            src,
            PpRecordScope::Full,
            |u| {
                let leaf = find_file(u.sm, "leaf.h");
                let cut = u32::try_from(before(LEAF_H, "int target")).unwrap();
                let err =
                    placement_admissible_with_options(u.ast, u.sm, u.pp, leaf, cut, &a5_a6_opts())
                        .expect_err("live open include before A6 guard shield must refuse");
                assert!(
                    matches!(err, R::ConditionalEntry { .. }),
                    "{compat}: expected ConditionalEntry on earlier open include, got {err:?}"
                );
                let hr = placement_hazards(u.ast, u.sm, u.pp, leaf, cut, &a5_a6_opts());
                assert!(hr.verdict.is_err(), "{compat}: hazards must agree");
            },
        );
    }
}
