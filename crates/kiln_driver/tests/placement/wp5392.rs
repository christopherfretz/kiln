//! WP-5392: Standalone `A5 = Unknown` waivers yield to conflict-free pure A6
//! waivers (non-empty `AssumedObservedArms::Known`, zero A5 assumptions) when
//! A6 is enabled, while preserving `Unknown` when A6 is off or lacks an exact
//! conflict-free receipt, preserving all other A5-discovered `Known` macro
//! names, and restricting enclosing-arm pure A6 waivers to chains wholly inside
//! an inactive arm.

use std::collections::BTreeSet;

use super::{PpRecordScope, Unit, before, scratch, with_front_end};
use kiln_driver::{
    AssumedExternalMacros, AssumedObservedArms, ExternalMacroUnknown, PlacementAssumptions,
    PlacementHazardRule, PlacementOptions, PlacementReason, WaivedArmTarget,
};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

fn arm_conditions(arms: &AssumedObservedArms) -> BTreeSet<String> {
    match arms {
        AssumedObservedArms::Known(set) => set
            .iter()
            .filter_map(|t| match t {
                WaivedArmTarget::ConditionalArm { condition_text, .. } => {
                    Some(condition_text.clone())
                }
                WaivedArmTarget::SkippedInclude { .. }
                | WaivedArmTarget::SkippedDefinition { .. } => None,
            })
            .collect(),
        AssumedObservedArms::None | AssumedObservedArms::Unknown => BTreeSet::new(),
    }
}

/// Ordering twin 1 (`UndefRedefChain` + `MacroAlias`):
/// Under `DiscoverAll + A6`, a skipped-arm hazard carrying `A5 = Unknown` and
/// a conflict-free pure `waived_by_a6` receipt takes the pure A6 route instead
/// of collapsing `assumed_external_macros` to `Unknown`, while sibling
/// A5-discovered `Known` macro names remain reported and replay cleanly under
/// `Allowlist(Known) + A6`. With A6 OFF, `DiscoverAll` stays `Unknown`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5392_pure_a6_beats_unknown_a5_preserves_known_names() {
    let dir = scratch::scratch("wp5392-pure-a6-beats-unknown");

    // Child header mimics an `#undef`-tainted identifier inside a skipped
    // `#else` arm alongside an independent open macro `FEATURE_FLAG` used in
    // live code.
    std::fs::write(
        dir.join("sync.h"),
        "\
#ifndef SAMPLE_SYNC_H
#define SAMPLE_SYNC_H
#ifdef FENCE_OP
#endif
#ifdef CLEAR_FENCE
#undef FENCE_OP
#endif
#define USE_FAST_SYNC 1
#if USE_FAST_SYNC
inline void sync_step() {}
#else
inline void sync_step() { FENCE_OP(); }
#endif
#endif
",
    )
    .unwrap();

    let undef_src = "\
#include \"sync.h\"
#ifdef FEATURE_FLAG
#endif
static int feature_val = FEATURE_FLAG;
namespace target {
int moved();
}
";

    let alias_src = "\
#ifdef EXT_BASE
#endif
#define EXT_ALIAS EXT_BASE
#ifdef FEATURE_FLAG
#endif
#ifdef UNUSED_PLATFORM
static int dead_use = EXT_ALIAS;
#endif
static int live_use = FEATURE_FLAG;
namespace target {
int moved();
}
";

    let discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let discover_no_a6 = PlacementOptions::with_a5_discover_all();
    let allow_feature_a6 =
        PlacementOptions::with_a5_allowlist(["FEATURE_FLAG"]).with_a6_observed_configurations(true);
    let allow_empty_a6 = PlacementOptions::with_a5_allowlist(std::iter::empty::<&str>())
        .with_a6_observed_configurations(true);

    for compat in COMPATS {
        for (label, src, expected_arm, expected_unk) in [
            ("undef-redef-in-child", undef_src, "#else", ExternalMacroUnknown::UndefRedefChain),
            (
                "macro-alias-in-skipped-arm",
                alias_src,
                "#ifdef UNUSED_PLATFORM",
                ExternalMacroUnknown::MacroAlias,
            ),
        ] {
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", "-DFEATURE_FLAG=7"],
                src,
                PpRecordScope::Full,
                |u| {
                    let cut = before(src, "int moved();");

                    // DiscoverAll + A6: pure A6 handles the skipped-arm Unknown hazard,
                    // keeping FEATURE_FLAG visible as Known.
                    let ev = u
                        .at_opts(cut, &discover_a6)
                        .unwrap_or_else(|e| panic!("{label} {compat} discover+a6: {e:?}"));
                    assert_eq!(
                        ev.assumed_external_macros,
                        AssumedExternalMacros::Known(BTreeSet::from(["FEATURE_FLAG".to_owned()])),
                        "{label} {compat}"
                    );
                    assert_eq!(
                        arm_conditions(&ev.assumed_observed_arms),
                        BTreeSet::from([expected_arm.to_owned()]),
                        "{label} {compat}"
                    );
                    assert!(
                        ev.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
                    );
                    assert!(
                        ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
                    );

                    let rep = u.hazards(cut, &discover_a6);
                    assert!(rep.verdict.is_ok(), "{label} {compat}");
                    assert!(
                        rep.first_unknown_a5.is_none(),
                        "{label} {compat}: unexpected first_unknown_a5 {:?}",
                        rep.first_unknown_a5
                    );
                    assert!(
                        rep.hazards.iter().all(|h| {
                            h.a5_macros != AssumedExternalMacros::Unknown
                                && h.a5_unknown_reason.is_none()
                        }),
                        "{label} {compat}: unexpected Unknown hazard {:?}",
                        rep.hazards
                    );

                    // Replay with the discovered allowlist reproduces exact Ok
                    // and keeps `first_unknown_a5` clear in diagnostic mode too.
                    let ev_allow = u
                        .at_opts(cut, &allow_feature_a6)
                        .unwrap_or_else(|e| panic!("{label} {compat} allow+a6: {e:?}"));
                    assert_eq!(ev_allow.assumed_external_macros, ev.assumed_external_macros);
                    assert_eq!(ev_allow.assumed_observed_arms, ev.assumed_observed_arms);
                    let rep_allow = u.hazards(cut, &allow_feature_a6);
                    assert!(rep_allow.verdict.is_ok(), "{label} {compat} allow+a6 diag");
                    assert!(
                        rep_allow.first_unknown_a5.is_none(),
                        "{label} {compat} allow+a6 diag: {:?}",
                        rep_allow.first_unknown_a5
                    );

                    // Dropping FEATURE_FLAG from the allowlist still refuses.
                    assert!(
                        u.at_opts(cut, &allow_empty_a6).is_err(),
                        "{label} {compat}: omitting FEATURE_FLAG must refuse"
                    );

                    // A6 OFF: DiscoverAll still collapses to Unknown with no A6 receipt.
                    let ev_no_a6 = u
                        .at_opts(cut, &discover_no_a6)
                        .unwrap_or_else(|e| panic!("{label} {compat} discover no-a6: {e:?}"));
                    assert_eq!(
                        ev_no_a6.assumed_external_macros,
                        AssumedExternalMacros::Unknown,
                        "{label} {compat} A6 OFF"
                    );
                    assert_eq!(
                        ev_no_a6.assumed_observed_arms,
                        AssumedObservedArms::None,
                        "{label} {compat} A6 OFF"
                    );
                    let rep_no_a6 = u.hazards(cut, &discover_no_a6);
                    assert_eq!(
                        rep_no_a6.first_unknown_a5.as_ref().map(|c| c.reason),
                        Some(expected_unk),
                        "{label} {compat} A6 OFF"
                    );
                },
            );
        }
    }
}

/// Ordering twin 2 (conflicting A6 must NEVER hide `Unknown`):
/// When the non-live arm containing the `Unknown` A5 hazard is live in another
/// inclusion instance of the same compile command (`LiveConflict`), pure A6 is
/// conflict-tainted and MUST NOT override `A5 = Unknown`.
#[test]
fn wp5392_conflicting_a6_keeps_unknown_a5() {
    let dir = scratch::scratch("wp5392-conflict-keeps-unknown");
    std::fs::write(
        dir.join("toggle.h"),
        "\
#ifdef ALT_BRANCH
static int toggle_var = EXT_ALIAS;
#endif
",
    )
    .unwrap();

    let src = "\
#ifdef EXT_BASE
#endif
#define EXT_ALIAS EXT_BASE
#include \"toggle.h\"
#define ALT_BRANCH 1
#include \"toggle.h\"
namespace target {
int moved();
}
";

    let discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow_empty_a6 = PlacementOptions::with_a5_allowlist(std::iter::empty::<&str>())
        .with_a6_observed_configurations(true);

    for compat in COMPATS {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-DEXT_BASE=1"],
            src,
            PpRecordScope::Full,
            |u| {
                let cut = before(src, "int moved();");

                let ev = u.at_opts(cut, &discover_a6).expect("DiscoverAll+A6 still Ok(Unknown)");
                assert_eq!(
                    ev.assumed_external_macros,
                    AssumedExternalMacros::Unknown,
                    "{compat}: conflicting A6 must not hide Unknown"
                );
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
                assert!(!ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));

                let rep = u.hazards(cut, &discover_a6);
                assert_eq!(
                    rep.first_unknown_a5.as_ref().map(|c| c.reason),
                    Some(ExternalMacroUnknown::MacroAlias),
                    "{compat}"
                );

                assert!(
                    u.at_opts(cut, &allow_empty_a6).is_err(),
                    "{compat}: conflicting A6 must refuse under Allowlist+A6"
                );
            },
        );
    }
}

/// Nested-chain twins:
/// 1. A nested chain wholly inside a skipped arm (including a skipped fallback
///    alias chain like `#if !defined(LIMIT) / #if defined(A) #define LIMIT 4096
///    #elif defined(B) #define LIMIT OTHER_LIMIT #endif / #endif` plus a nested
///    skipped chain referencing `LIMIT`) receives the enclosing arm's pure A6
///    waiver under A6 while refusing under A6 OFF.
/// 2. A chain only partly inside a non-live arm (live arm using an unguarded
///    alias alongside a skipped sibling) does NOT receive a pure enclosing-arm
///    waiver.
/// 3. A nested chain inside an enclosing non-live arm that hits `LiveConflict`
///    (live in a second inclusion) does NOT receive a pure enclosing-arm
///    waiver.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5392_wholly_skipped_nested_chain_and_negatives() {
    let dir = scratch::scratch("wp5392-nested-chains");
    std::fs::create_dir_all(dir.join("sys")).unwrap();
    std::fs::write(dir.join("sys/sys_limits.h"), "#define MAX_BUF 4096\n").unwrap();
    let isystem = format!("-isystem{}", dir.join("sys").display());

    // 1. Positive twin: nested skipped fallback alias chain + nested skipped
    //    OS chain referencing MAX_BUF, plus live use of MAX_BUF and sibling
    //    open macro EXTRA_OPT.
    let wholly_skipped_src = "\
#include <sys_limits.h>
#if !defined(MAX_BUF)
#if defined(OS_A)
#define MAX_BUF 4096
#elif defined(OS_B)
#define MAX_BUF FALLBACK_MAX_BUF
#endif
#endif
#ifdef EXTRA_OPT
#endif
#if defined(ALT_OS)
#if ALT_OS_VER >= 2
static char alt_buf[MAX_BUF];
#endif
#endif
static char live_buf[MAX_BUF];
static int opt_val = EXTRA_OPT;
namespace target {
int moved();
}
";

    // 2. Negative twin: chain partly live (live arm uses an unguarded alias
    //    alongside a non-inert skipped sibling arm whose A6 receipt alone must
    //    NOT waive the live arm's `Unknown` A5 hazard).
    let partly_live_src = "\
#ifdef EXT_BASE
#endif
#define UNGUARDED_ALIAS EXT_BASE
#if defined(HOST_LIVE)
static int live_in_chain = UNGUARDED_ALIAS;
#elif defined(OTHER_SKIPPED)
static int dead_in_chain = UNGUARDED_ALIAS;
#endif
int after_chain = 0;
namespace target {
int moved();
}
";

    // 3. Negative twin: enclosing non-live arm is live in another inclusion.
    std::fs::write(
        dir.join("nested_conflict.h"),
        "\
#ifdef OUTER_GATE
#ifdef INNER_GATE
static int nested_dead = EXT_ALIAS;
#endif
#endif
",
    )
    .unwrap();
    let enclosing_conflict_src = "\
#ifdef EXT_BASE
#endif
#define EXT_ALIAS EXT_BASE
#include \"nested_conflict.h\"
#define OUTER_GATE 1
#include \"nested_conflict.h\"
namespace target {
int moved();
}
";

    let discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let discover_no_a6 = PlacementOptions::with_a5_discover_all();
    let allow_both_a6 = PlacementOptions::with_a5_allowlist(["MAX_BUF", "EXTRA_OPT"])
        .with_a6_observed_configurations(true);
    let allow_both_no_a6 = PlacementOptions::with_a5_allowlist(["MAX_BUF", "EXTRA_OPT"]);
    let allow_only_extra_a6 =
        PlacementOptions::with_a5_allowlist(["EXTRA_OPT"]).with_a6_observed_configurations(true);
    let allow_empty_a6 = PlacementOptions::with_a5_allowlist(std::iter::empty::<&str>())
        .with_a6_observed_configurations(true);

    for compat in COMPATS {
        // 1. Positive wholly-skipped nested chain + guarded fallback alias.
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", &isystem, "-DEXTRA_OPT=1"],
            wholly_skipped_src,
            PpRecordScope::Full,
            |u| {
                let cut = before(wholly_skipped_src, "int moved();");

                // DiscoverAll + A6 discovers both MAX_BUF and EXTRA_OPT cleanly (no Unknown).
                let ev = u
                    .at_opts(cut, &discover_a6)
                    .unwrap_or_else(|e| panic!("wholly_skipped {compat} discover+a6: {e:?}"));
                let expected_a5 = AssumedExternalMacros::Known(BTreeSet::from([
                    "EXTRA_OPT".to_owned(),
                    "MAX_BUF".to_owned(),
                ]));
                assert_eq!(ev.assumed_external_macros, expected_a5, "{compat}");
                assert_eq!(
                    arm_conditions(&ev.assumed_observed_arms),
                    BTreeSet::from([
                        "#if !defined(MAX_BUF)".to_owned(),
                        "#if defined(ALT_OS)".to_owned()
                    ]),
                    "{compat}"
                );
                let rep = u.hazards(cut, &discover_a6);
                assert!(rep.verdict.is_ok(), "{compat}");
                assert!(rep.first_unknown_a5.is_none(), "{compat}: {:?}", rep.first_unknown_a5);

                // Replay with Allowlist(["MAX_BUF", "EXTRA_OPT"]) + A6 succeeds identically.
                let ev_allow = u
                    .at_opts(cut, &allow_both_a6)
                    .unwrap_or_else(|e| panic!("wholly_skipped {compat} allow+a6: {e:?}"));
                assert_eq!(ev_allow.assumed_external_macros, expected_a5, "{compat}");
                assert_eq!(ev_allow.assumed_observed_arms, ev.assumed_observed_arms, "{compat}");

                // Under Allowlist(["EXTRA_OPT"]) + A6 (omitting MAX_BUF), refusal reports
                // Known({"MAX_BUF"}) (not Unknown macro-alias) on the live MAX_BUF hazard.
                let rep_missing = u.hazards(cut, &allow_only_extra_a6);
                assert!(rep_missing.verdict.is_err(), "{compat}: missing MAX_BUF must refuse");
                assert!(
                    rep_missing.hazards.iter().any(|h| {
                        h.waived_by.is_empty()
                            && h.rule == PlacementHazardRule::A5ExternalMacro
                            && h.a5_macros
                                == AssumedExternalMacros::Known(BTreeSet::from([
                                    "MAX_BUF".to_owned()
                                ]))
                    }),
                    "{compat}: missing MAX_BUF should report Known(MAX_BUF): {:?}",
                    rep_missing.hazards
                );

                // Without A6: Allowlist refuses and DiscoverAll collapses to Unknown(MacroAlias).
                assert!(
                    u.at_opts(cut, &allow_both_no_a6).is_err(),
                    "{compat}: A6 OFF must refuse under Allowlist"
                );
                let ev_no_a6 = u.at_opts(cut, &discover_no_a6).expect("DiscoverAll no-a6 Ok");
                assert_eq!(ev_no_a6.assumed_external_macros, AssumedExternalMacros::Unknown);
            },
        );

        // 2. Negative: chain partly live with unguarded alias -> never gets pure A6 waiver.
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-DHOST_LIVE=1", "-DEXT_BASE=1"],
            partly_live_src,
            PpRecordScope::Full,
            |u| {
                let cut = before(partly_live_src, "int moved();");
                let ev = u.at_opts(cut, &discover_a6).expect("DiscoverAll+A6 Ok(Unknown)");
                assert_eq!(
                    ev.assumed_external_macros,
                    AssumedExternalMacros::Unknown,
                    "{compat}: partly live chain with unguarded alias must stay Unknown"
                );
                assert_eq!(
                    ev.assumed_observed_arms,
                    AssumedObservedArms::None,
                    "{compat}: partly live chain must not receive pure A6 waiver"
                );
                assert!(
                    u.at_opts(cut, &allow_empty_a6).is_err(),
                    "{compat}: partly live chain must refuse under Allowlist+A6"
                );
            },
        );

        // 3. Negative: enclosing non-live arm has LiveConflict -> stays refused / Unknown.
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            enclosing_conflict_src,
            PpRecordScope::Full,
            |u| {
                let cut = before(enclosing_conflict_src, "int moved();");
                let ev = u.at_opts(cut, &discover_a6).expect("DiscoverAll+A6 Ok(Unknown)");
                assert_eq!(
                    ev.assumed_external_macros,
                    AssumedExternalMacros::Unknown,
                    "{compat}: enclosing LiveConflict must stay Unknown"
                );
                assert!(
                    !arm_conditions(&ev.assumed_observed_arms).contains("#ifdef OUTER_GATE"),
                    "{compat}: conflicting enclosing arm must never appear in A6 receipt: {:?}",
                    ev.assumed_observed_arms
                );
                let rep = u.hazards(cut, &allow_empty_a6);
                assert!(
                    rep.verdict.is_err(),
                    "{compat}: enclosing LiveConflict must refuse under Allowlist+A6"
                );
                assert!(
                    rep.hazards.iter().any(|h| h.rule == PlacementHazardRule::A6LiveConflict),
                    "{compat}: expected A6LiveConflict on conflicting enclosing arm: {:?}",
                    rep.hazards
                );
            },
        );
    }
}

/// A6-OFF `Allowlist` witness pin:
/// Because `summarize_uncancelled_hazards` partitions entered child-header
/// `Either` hazards into `Known` A5 vs `Unknown` A5 buckets, with A6 OFF and
/// an `Allowlist` that waives the earlier `Known`-A5 chain (`child.h:3`), the
/// first refusal witness names the earliest `Unknown`-A5 chain (`child.h:9`,
/// `#ifdef PLAT_B`) that actually refuses rather than the waived `child.h:3`
/// (`#ifdef PLAT_A`) chain.
#[test]
fn wp5392_a6_off_allowlist_witness_names_refusing_unknown_chain() {
    let dir = scratch::scratch("wp5392-a6-off-allowlist-witness");
    let child_h = "\
#ifdef KNOWN_M
#endif
#ifdef PLAT_A
static int a_use = KNOWN_M;
#endif
#ifdef EXT_BASE
#endif
#define EXT_ALIAS EXT_BASE
#ifdef PLAT_B
static int b_use = EXT_ALIAS;
#endif
";
    std::fs::write(dir.join("child.h"), child_h).unwrap();

    let unit_cpp = "\
#include \"child.h\"
namespace target {
int moved();
}
";

    let allow_known_no_a6 = PlacementOptions::with_a5_allowlist(["KNOWN_M"]);
    let waived_chain_off = u32::try_from(before(child_h, "#ifdef PLAT_A")).unwrap();
    let refusing_chain_off = u32::try_from(before(child_h, "#ifdef PLAT_B")).unwrap();
    let line_of = |off: u32| child_h[..off as usize].bytes().filter(|&b| b == b'\n').count() + 1;
    assert_eq!(line_of(waived_chain_off), 3);
    assert_eq!(line_of(refusing_chain_off), 9);

    for compat in COMPATS {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-I.", "-DKNOWN_M=1", "-DEXT_BASE=2"],
            unit_cpp,
            PpRecordScope::Full,
            |u| {
                let cut = before(unit_cpp, "int moved();");
                let child_file = u.file("child.h");
                let res = u.at_opts(cut, &allow_known_no_a6);
                let Err(PlacementReason::ConditionalArmChangesScope { chain, .. }) = res else {
                    panic!(
                        "{compat}: expected ConditionalArmChangesScope on child.h:9, got {res:?}"
                    );
                };
                let witness = u.sm.offset_of(u.pp.cond(chain).hash);
                assert_ne!(
                    witness,
                    Some((child_file, waived_chain_off)),
                    "{compat}: witness must not name waived child.h:3 (#ifdef PLAT_A)"
                );
                assert_eq!(
                    witness,
                    Some((child_file, refusing_chain_off)),
                    "{compat}: witness must name refusing child.h:9 (#ifdef PLAT_B)"
                );
            },
        );
    }
}

/// Unidentifiable enclosing-arm twin:
/// A nested conditional chain wholly enclosed inside an unidentifiable non-live
/// arm (`<stdin>` -> `ArmTargetLookup::Unidentifiable`) turns its enclosing-arm
/// `A6Deps` into `A6Deps::Unknown`, so it does NOT receive an exact (`Known`)
/// enclosing-arm waiver:
/// - Under `DiscoverAll + A6`, it cannot override `A5Deps::Unknown` and stays
///   `AssumedExternalMacros::Unknown` (with `AssumedObservedArms::None`).
/// - Under `Allowlist + A6`, `try_waive_hazard` still accepts `is_admissible()`
///   and records `AssumedObservedArms::Unknown`.
/// - Under `Allowlist` with A6 OFF, it refuses.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5392_unidentifiable_enclosing_arm_keeps_unknown_a5_and_records_unknown_a6() {
    let dir = scratch::scratch("wp5392-unidentifiable-enclosing-arm");
    let src = "\
#ifdef EXT_BASE
#endif
#define EXT_ALIAS EXT_BASE
#ifdef OUTER_GATE
#ifdef INNER_GATE
static int nested_dead = EXT_ALIAS;
#endif
#endif
namespace target {
int moved();
}
";
    // A real file named `<stdin>` exercises the exact unstable identity check
    // (`ArmTargetLookup::Unidentifiable`) through `FrontEnd` without reading
    // the test process's stdin.
    std::fs::write(dir.join("<stdin>"), src).unwrap();

    let discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow_empty_a6 = PlacementOptions::with_a5_allowlist(std::iter::empty::<&str>())
        .with_a6_observed_configurations(true);
    let allow_empty_no_a6 = PlacementOptions::with_a5_allowlist(std::iter::empty::<&str>());

    let inner_off = u32::try_from(before(src, "#ifdef INNER_GATE")).unwrap();

    for compat in COMPATS {
        let mut opts = kiln_driver::front_end::FrontEndOptions::default();
        opts.working_directory = Some(dir.to_path_buf());
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        opts.decl_extents = true;
        let argv: Vec<String> =
            ["-std=c++17", compat, "-DEXT_BASE=1", "-fsyntax-only", "-x", "c++", "<stdin>"]
                .into_iter()
                .map(str::to_owned)
                .collect();
        let res = kiln_driver::front_end::run_front_end("kiln++", &argv, opts, |fe| {
            super::wp6968::front(fe);
            let u = Unit {
                ast: fe.ast,
                sm: fe.sm,
                pp: fe.pp.record().unwrap(),
                main: fe.main_file.unwrap(),
            };
            assert_eq!(u.sm.file_name(u.main), "<stdin>", "{compat}");
            let cut = before(src, "int moved();");

            // DiscoverAll + A6: unidentifiable enclosing arm yields A6Deps::Unknown
            // (not exact Known), so it must NOT override A5Deps::Unknown.
            let ev = u
                .at_opts(cut, &discover_a6)
                .unwrap_or_else(|e| panic!("{compat} discover+a6: {e:?}"));
            assert_eq!(
                ev.assumed_external_macros,
                AssumedExternalMacros::Unknown,
                "{compat}: unidentifiable enclosing arm must not override A5Deps::Unknown"
            );
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
            assert!(
                !ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS),
                "{compat}"
            );
            let rep = u.hazards(cut, &discover_a6);
            assert_eq!(
                rep.first_unknown_a5.as_ref().map(|c| c.reason),
                Some(ExternalMacroUnknown::MacroAlias),
                "{compat}"
            );
            assert!(
                rep.waived_hazards().any(|h| {
                    h.rule == PlacementHazardRule::A6UnidentifiableArm
                        && h.a6_receipt == AssumedObservedArms::Unknown
                        && h.waived_by == PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL
                        && matches!(
                            h.reason,
                            PlacementReason::ConditionalArmChangesScope { chain, .. }
                                if u.sm.offset_of(u.pp.cond(chain).hash)
                                    == Some((u.main, inner_off))
                        )
                }),
                "{compat}: expected A6UnidentifiableArm waived by A5 on inner skipped chain: {:?}",
                rep.hazards
            );

            // Allowlist([]) + A6: try_waive_hazard accepts A6Deps::Unknown
            // (`is_admissible()`) and records `AssumedObservedArms::Unknown`.
            let ev_allow = u
                .at_opts(cut, &allow_empty_a6)
                .unwrap_or_else(|e| panic!("{compat} allow+a6: {e:?}"));
            assert_eq!(ev_allow.assumed_external_macros, AssumedExternalMacros::None, "{compat}");
            assert_eq!(ev_allow.assumed_observed_arms, AssumedObservedArms::Unknown, "{compat}");
            assert!(
                ev_allow.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS),
                "{compat}"
            );
            let rep_allow = u.hazards(cut, &allow_empty_a6);
            assert!(rep_allow.verdict.is_ok(), "{compat}");
            assert!(
                rep_allow.waived_hazards().any(|h| {
                    h.rule == PlacementHazardRule::A6UnidentifiableArm
                        && h.a6_receipt == AssumedObservedArms::Unknown
                        && h.waived_by.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
                        && matches!(
                            h.reason,
                            PlacementReason::ConditionalArmChangesScope { chain, .. }
                                if u.sm.offset_of(u.pp.cond(chain).hash)
                                    == Some((u.main, inner_off))
                        )
                }),
                "{compat}: expected A6UnidentifiableArm waived by A6 on inner skipped chain: {:?}",
                rep_allow.hazards
            );

            // A6 OFF: Allowlist([]) still refuses.
            assert!(
                u.at_opts(cut, &allow_empty_no_a6).is_err(),
                "{compat}: A6 OFF must refuse under empty Allowlist"
            );
        })
        .unwrap();
        assert_eq!(res.errors, 0, "{compat}");
        assert_eq!(res.driver_errors, 0, "{compat}");
        assert!(res.value.is_some(), "{compat}");
    }
}
