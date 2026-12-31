//! WP-5393: Hosted resource `<stdint.h>` unreachable freestanding `#else`
//! pruning in Step 7 conditional reachability and physical-site rescan
//! deduplication in `numeric_fallback::index_mentions`.

use std::path::Path;
use std::process::Command;

use super::{
    AssumedExternalMacros, AssumedObservedArms, ExternalMacroNeutrality, PlacementAssumptions,
    PlacementHazardRule, PlacementOptions, PpRecordScope, R, Unit, WaivedArmTarget, before,
    compile_with_clang, external_macro_neutrality_with_options, placement_hazards, scratch,
};

const RESOURCE_STDINT: &str = include_str!("../../../../resource/include/stdint.h");
const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

const HOSTED_SYS_STDINT: &str = r"typedef long int64_t;
typedef unsigned long uint64_t;
#define INT64_C(c) c ## L
#define UINT64_C(c) c ## UL
#define UINT32_C(c) c ## U
#define UINT32_MAX (4294967295U)
#define UINT64_MAX (18446744073709551615UL)
#define SIZE_MAX (18446744073709551615UL)
";

const DATA_TYPES_H: &str = r"#ifndef SAMPLE_DATA_TYPES_H
#define SAMPLE_DATA_TYPES_H
#include <stdint.h>
#if !defined(UINT64_MAX)
# define UINT64_MAX 0xffffffffffffffffULL
#endif
#endif
";

const SMALL_VEC_H: &str = r"#ifndef SAMPLE_SMALL_VEC_H
#define SAMPLE_SMALL_VEC_H
#include <stdint.h>
#if SIZE_MAX > UINT32_MAX
#endif
#endif
";

fn discover() -> PlacementOptions {
    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true)
}

fn run_hosted_unit(
    dir: &Path,
    resource: &str,
    extra_flags: &[&str],
    src: &str,
    scope: PpRecordScope,
    inspect: impl Fn(&Unit<'_>, usize) + Sync,
) {
    let wrapper = dir.join("resource/include");
    let system = dir.join("system");
    std::fs::create_dir_all(&wrapper).unwrap();
    std::fs::create_dir_all(&system).unwrap();
    std::fs::write(wrapper.join("stdint.h"), resource).unwrap();
    std::fs::write(system.join("stdint.h"), HOSTED_SYS_STDINT).unwrap();
    std::fs::write(dir.join("unit.cpp"), src).unwrap();

    let cut = before(src, "int stay");
    for compat in COMPATS {
        let mut opts = kiln_driver::front_end::FrontEndOptions::default();
        opts.working_directory = Some(dir.to_path_buf());
        opts.decl_extents = true;
        opts.pp_record = true;
        opts.pp_record_scope = scope;
        opts.pp_record_resolve_skipped = true;

        let mut argv: Vec<String> = vec![
            "-std=c++20".to_owned(),
            compat.to_owned(),
            "-fsyntax-only".to_owned(),
            "-nostdinc".to_owned(),
            "-isystem".to_owned(),
            wrapper.to_string_lossy().into_owned(),
            "-isystem".to_owned(),
            system.to_string_lossy().into_owned(),
            "-I".to_owned(),
            dir.to_string_lossy().into_owned(),
        ];
        argv.extend(extra_flags.iter().map(|&s| s.to_owned()));
        argv.push("unit.cpp".to_owned());

        let result = kiln_driver::front_end::run_front_end("kiln++", &argv, opts, |fe| {
            super::wp6968::front(fe);
            let u = Unit {
                ast: fe.ast,
                sm: fe.sm,
                pp: fe.pp.record().unwrap(),
                main: fe.main_file.unwrap(),
            };
            inspect(&u, cut);
        })
        .unwrap();
        assert_eq!(result.driver_errors, 0, "{compat} {extra_flags:?}");
        assert_eq!(result.errors, 0, "{compat} {extra_flags:?}: {:?}", result.first_error);
        assert!(result.value.is_some());
    }
}

fn assert_no_r2_hazards(u: &Unit<'_>, cut: usize, po: &PlacementOptions) {
    let report = placement_hazards(u.ast, u.sm, u.pp, u.main, u32::try_from(cut).unwrap(), po);
    assert_eq!(report.blocking_hazards().count(), 0);
    assert_eq!(
        report.hazards.iter().filter(|h| h.rule == PlacementHazardRule::R2UnstableMacro).count(),
        0
    );
}

fn assert_has_resource_stdint_else(arms: &AssumedObservedArms, ctx: &str) {
    let AssumedObservedArms::Known(set) = arms else {
        panic!("{ctx}: expected Known A6 arms containing resource stdint.h #else, got {arms:?}");
    };
    assert!(
        set.iter().any(|t| matches!(
            t,
            WaivedArmTarget::ConditionalArm { file, condition_text, .. }
            if file.ends_with("resource/include/stdint.h") && condition_text == "#else"
        )),
        "{ctx}: expected resource stdint.h #else arm in A6 receipt: {set:?}"
    );
}

/// Positive twin: skipped `#include` before `<stdint.h>` transitively reaches
/// `#if SIZE_MAX > UINT32_MAX` and rescans an already-entered `data_types.h`
/// fallback `#define UINT64_MAX`. Under A6 with hosted resource `<stdint.h>`,
/// `L` stays closed (`INT64_C(1)` has zero `R2UnstableMacro` hazards),
/// `AssumedObservedArms` receipts the resource `<stdint.h>` `#else` arm, and
/// `numeric_fallback::index_mentions` deduplicates the rescanned `data_types.h`
/// fallback site. With A6 off, the cut stays refused.
#[test]
fn wp5393_hosted_skipped_header_limits_and_suffix_admit() {
    let dir = scratch::scratch("wp5393-admit");
    std::fs::write(dir.join("small_vec.h"), SMALL_VEC_H).unwrap();
    std::fs::write(dir.join("data_types.h"), DATA_TYPES_H).unwrap();
    std::fs::write(
        dir.join("skipped_cmd.h"),
        "#include \"small_vec.h\"\n#include \"data_types.h\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("opt_loader.h"),
        "#ifndef SKIP_OPT\n#include \"skipped_cmd.h\"\n#endif\n",
    )
    .unwrap();

    // Case A: hosted reachability pruning under A6 (both Structure and Full).
    let src_a = r#"#define SKIP_OPT
#include "opt_loader.h"
#include "data_types.h"
namespace legacy {
int64_t a() { return INT64_C(1); }
uint64_t b() { return UINT64_MAX; }
int L = 0;
int stay();
}
"#;
    for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
        run_hosted_unit(&dir, RESOURCE_STDINT, &[], src_a, scope, |u, cut| {
            // With A6 OFF, resource stdint `#else` is NOT excluded, so `L` opens and refuses.
            let a6_off = u.at_opts(cut, &PlacementOptions::with_a5_discover_all());
            assert!(
                matches!(a6_off, Err(R::ConditionalArmChangesScope { .. })),
                "Case A {scope:?} A6 off must refuse: {a6_off:?}"
            );

            let po = discover();
            let ev = u.at_opts(cut, &po).unwrap_or_else(|e| panic!("Case A {scope:?}: {e:?}"));
            assert_eq!(ev.placement.opening, u.ns("legacy"));
            assert!(
                ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS),
                "Case A {scope:?}: expected A6 assumption"
            );
            assert_has_resource_stdint_else(&ev.assumed_observed_arms, "Case A");
            if let AssumedExternalMacros::Known(names) = &ev.assumed_external_macros {
                assert!(!names.contains("L"), "L must stay closed: {names:?}");
            }
            assert_no_r2_hazards(u, cut, &po);
        });
    }

    // Case B: `UINT64_C` is also open so `UINT64_MAX` MUST pass
    // `numeric_fallback::index_mentions` despite `data_types.h` being rescanned
    // by `skipped_cmd.h` (exercises both 7a and 7b together).
    let src_b = r#"#define SKIP_OPT
#include "opt_loader.h"
#include "data_types.h"
#if !defined(UINT64_C)
#error missing helper
#endif
namespace legacy {
int64_t a() { return INT64_C(1); }
uint64_t b() { return UINT64_MAX; }
int L = 0;
int stay();
}
"#;
    run_hosted_unit(&dir, RESOURCE_STDINT, &[], src_b, PpRecordScope::Full, |u, cut| {
        let po = discover();
        let ev = u.at_opts(cut, &po).unwrap_or_else(|e| panic!("Case B failed: {e:?}"));
        assert_eq!(ev.placement.opening, u.ns("legacy"));
        let AssumedExternalMacros::Known(names) = &ev.assumed_external_macros else {
            panic!("expected known A5 names: {:?}", ev.assumed_external_macros);
        };
        assert!(!names.contains("L"), "L must stay closed: {names:?}");
        assert!(names.contains("UINT64_MAX"), "expected UINT64_MAX in A5: {names:?}");
        let AssumedObservedArms::Known(arms) = &ev.assumed_observed_arms else {
            panic!("expected known A6 arms: {:?}", ev.assumed_observed_arms);
        };
        assert!(
            arms.iter().any(|t| matches!(
                t,
                WaivedArmTarget::ConditionalArm { file, condition_text, .. }
                if file.ends_with("data_types.h") && condition_text == "#if !defined(UINT64_MAX)"
            )),
            "expected data_types.h fallback arm in A6 receipt: {arms:?}"
        );
        assert!(
            arms.iter().any(|t| matches!(
                t,
                WaivedArmTarget::ConditionalArm { file, condition_text, .. }
                if file.ends_with("resource/include/stdint.h") && condition_text == "#else"
            )),
            "expected resource stdint.h #else arm in A6 receipt: {arms:?}"
        );
        assert_no_r2_hazards(u, cut, &po);
    });
}

/// Refused controls for (7a): skipped `#if L`, skipped `#define L 1`,
/// skipped `#undef L`, a real conditional dependency on a pasted/expanded
/// user macro reaching `L`, and a placemarker paste `INT64_C()` leaving `L` to
/// rescan must all still open/affect `L` (refusing without A5 for `L`, and
/// refusing or requiring `"L"` in A5 even under `DiscoverAll`).
#[test]
fn wp5393_skipped_l_tests_and_macro_ops_stay_refused() {
    let dir = scratch::scratch("wp5393-l-controls");
    // Baseline positive control with `PlacementOptions::with_a6()` (A5 OFF):
    // hosted `SMALL_VEC_H` (`#if SIZE_MAX > UINT32_MAX`) does NOT open `L`, so
    // `INT64_C(1)` and `int L = 0;` admit even without A5 for `L`.
    std::fs::write(dir.join("small_vec.h"), SMALL_VEC_H).unwrap();
    let baseline = r#"#define SKIP_OPT
#ifndef SKIP_OPT
#include "small_vec.h"
#endif
#include <stdint.h>
namespace legacy {
int64_t a() { return INT64_C(1); }
int L = 0;
int stay();
}
"#;
    run_hosted_unit(&dir, RESOURCE_STDINT, &[], baseline, PpRecordScope::Full, |u, cut| {
        let ev = u
            .at_opts(cut, &PlacementOptions::with_a6())
            .unwrap_or_else(|e| panic!("baseline hosted control must admit without A5: {e:?}"));
        assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::None);
    });

    let cases = [
        ("skipped_if_l", "#if L\n#endif\n"),
        ("skipped_define_l_non_neutral", "#define L namespace shifted {\n"),
        ("skipped_define_l_does_not_bind_if", "#define L 1\n#if L\n#endif\n"),
        (
            "skipped_expanded_paste_dep",
            "#define MY_JOIN(a, b) a ## b\n#define MY_WRAP(v, s) MY_JOIN(v, s)\n#define MY_SFX L\n#if MY_WRAP(1, MY_SFX)\n#endif\n",
        ),
        ("skipped_placemarker_int64_c", "#if INT64_C() > 0\n#endif\n"),
    ];
    for (label, hdr_body) in cases {
        let hdr_name = format!("{label}.h");
        std::fs::write(dir.join(&hdr_name), hdr_body).unwrap();
        let src = format!(
            r#"#define SKIP_OPT
#ifndef SKIP_OPT
#include "{hdr_name}"
#endif
#include <stdint.h>
namespace legacy {{
int64_t a() {{ return INT64_C(1); }}
int L = 0;
int stay();
}}
"#
        );
        run_hosted_unit(&dir, RESOURCE_STDINT, &[], &src, PpRecordScope::Full, |u, cut| {
            let no_a5 = u.at_opts(cut, &PlacementOptions::with_a6());
            assert!(
                no_a5.is_err(),
                "{label}: expected refusal without A5 when skipped header tests/modifies L, got {no_a5:?}"
            );
            let with_discover = u.at_opts(cut, &discover());
            match &with_discover {
                Err(_) => {}
                Ok(ev) => {
                    let has_l = matches!(
                        &ev.assumed_external_macros,
                        AssumedExternalMacros::Known(names) if names.contains("L")
                    );
                    assert!(has_l, "{label}: expected refusal or A5 dependency on L, got {ev:?}");
                }
            }
        });
    }

    // Skipped `#undef L` invalidates a dominating `#define L 1` so a following
    // `#if L` still opens `L` and refuses without A5.
    std::fs::write(dir.join("skipped_undef_l.h"), "#undef L\n").unwrap();
    let undef_src = r#"#define SKIP_OPT
#define L 1
#ifndef SKIP_OPT
#include "skipped_undef_l.h"
#endif
#if L
#endif
#include <stdint.h>
namespace legacy {
int64_t a() { return INT64_C(1); }
int x = L;
int stay();
}
"#;
    run_hosted_unit(&dir, RESOURCE_STDINT, &[], undef_src, PpRecordScope::Full, |u, cut| {
        let no_a5 = u.at_opts(cut, &PlacementOptions::with_a6());
        assert!(no_a5.is_err(), "skipped_undef_l must break binding of L and refuse: {no_a5:?}");
    });
}

/// Refused controls for every guard of `hosted_resource_stdint_else_ranges`:
/// user-tested/cmdline/defined/undef'd/stack-tainted `__STDC_HOSTED__`,
/// user-tested/defined `__has_include_next`, non-verbatim `resource/stdint.h`,
/// and freestanding mode (`-ffreestanding`) must all fail closed.
#[test]
fn wp5393_hosted_stdint_guards_fail_closed() {
    let dir = scratch::scratch("wp5393-hosted-guards");
    std::fs::write(dir.join("small_vec.h"), SMALL_VEC_H).unwrap();
    std::fs::write(
        dir.join("opt_loader.h"),
        "#ifndef SKIP_OPT\n#include \"small_vec.h\"\n#endif\n",
    )
    .unwrap();

    let base_src = |extra_prefix: &str| {
        format!(
            r#"#define SKIP_OPT
{extra_prefix}#include "opt_loader.h"
#include <stdint.h>
namespace legacy {{
int64_t a() {{ return INT64_C(1); }}
int stay();
}}
"#
        )
    };

    let guard_cases: &[(&str, &str, &[&str], &str)] = &[
        ("tested_stdc_hosted", RESOURCE_STDINT, &[], "#ifdef __STDC_HOSTED__\n#endif\n"),
        ("cmdline_stdc_hosted", RESOURCE_STDINT, &["-D__STDC_HOSTED__=1"], ""),
        (
            "user_define_stdc_hosted",
            RESOURCE_STDINT,
            &[],
            "#if 0\n#define __STDC_HOSTED__ 0\n#endif\n",
        ),
        ("user_undef_stdc_hosted", RESOURCE_STDINT, &[], "#if 0\n#undef __STDC_HOSTED__\n#endif\n"),
        (
            "stack_stdc_hosted",
            RESOURCE_STDINT,
            &[],
            "#if 0\n#pragma push_macro(\"__STDC_HOSTED__\")\n#endif\n",
        ),
        ("tested_has_include_next", RESOURCE_STDINT, &[], "#ifdef __has_include_next\n#endif\n"),
        (
            "user_define_has_include_next",
            RESOURCE_STDINT,
            &[],
            "#if 0\n#define __has_include_next(x) 1\n#endif\n",
        ),
    ];
    for &(label, resource, flags, prefix) in guard_cases {
        let src = base_src(prefix);
        run_hosted_unit(&dir, resource, flags, &src, PpRecordScope::Full, |u, cut| {
            let verdict = u.at_opts(cut, &discover());
            assert!(verdict.is_err(), "{label}: must fail closed, got {verdict:?}");
        });
    }

    // Non-verbatim resource wrapper (1-character comment tweak) must fail closed.
    let modified_resource = format!("{RESOURCE_STDINT}\n/* modified */\n");
    let src = base_src("");
    run_hosted_unit(&dir, &modified_resource, &[], &src, PpRecordScope::Full, |u, cut| {
        let verdict = u.at_opts(cut, &discover());
        assert!(verdict.is_err(), "non-verbatim resource stdint.h must fail closed: {verdict:?}");
    });

    // Freestanding mode (`-ffreestanding`): `#else` arm is taken, so
    // `resource/include/stdint.h`'s freestanding `#else` definitions are live
    // and genuinely sensitive to `-DL=...`; must refuse.
    let freestanding_src = r#"#define SKIP_OPT
#include "opt_loader.h"
#include <stdint.h>
namespace legacy {
int64_t a() { return INT64_C(1); }
int stay();
}
"#;
    run_hosted_unit(
        &dir,
        RESOURCE_STDINT,
        &["-ffreestanding"],
        freestanding_src,
        PpRecordScope::Full,
        |u, cut| {
            let verdict = u.at_opts(cut, &discover());
            assert!(verdict.is_err(), "freestanding mode must refuse: {verdict:?}");
        },
    );

    // Native compiler soundness witness: under freestanding two-level paste
    // (`__int_c(v, __int64_c_suffix)`), `-DL=999` genuinely flips `#if INT64_C(1) > 100`.
    let clangs: Vec<_> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|clang| Command::new(clang).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");
    let witness_src = r"#define __int_c_join(a, b) a ## b
#define __int_c(v, suffix) __int_c_join(v, suffix)
#define __int64_c_suffix L
#define INT64_C(v) __int_c(v, __int64_c_suffix)
#if INT64_C(1) > 100
namespace shifted { int moved(); }
#else
namespace legacy { int moved(); }
#endif
";
    for clang in &clangs {
        compile_with_clang(clang, &dir, &format!("{witness_src}auto w = &legacy::moved;\n"), &[]);
        compile_with_clang(
            clang,
            &dir,
            &format!("{witness_src}auto w = &shifted::moved;\n"),
            &["-DL=999"],
        );
    }
}

/// Refused controls for (7b) `numeric_fallback::index_mentions` rescan dedup:
/// only an exact physical `(FileId, byte_offset)` rescan of an already-entered
/// file with identical object-like `#define` body deduplicates. A never-entered
/// header, differing offset/file, `#undef`, function-like shape, or differing
/// replacement body must all stay refused.
#[test]
fn wp5393_numeric_fallback_rescan_dedup_controls() {
    let dir = scratch::scratch("wp5393-7b-controls");
    std::fs::write(dir.join("data_types.h"), DATA_TYPES_H).unwrap();
    std::fs::write(dir.join("never_entered.h"), DATA_TYPES_H).unwrap();
    std::fs::write(dir.join("shifted_types.h"), format!(" {DATA_TYPES_H}")).unwrap();
    std::fs::write(dir.join("undef_types.h"), "#undef UINT64_MAX\n").unwrap();
    std::fs::write(
        dir.join("func_types.h"),
        "#if !defined(UINT64_MAX)\n#define UINT64_MAX(x) 0xffffffffffffffffULL\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("diff_body_types.h"),
        "#if !defined(UINT64_MAX)\n#define UINT64_MAX 0\n#endif\n",
    )
    .unwrap();

    let run = |skipped_inc: &str, expect_ok: bool, label: &str| {
        let src = format!(
            r#"#define SKIP_OPT
#ifndef SKIP_OPT
#include "{skipped_inc}"
#endif
#include "data_types.h"
#if !defined(UINT64_C)
#error missing helper
#endif
namespace legacy {{
uint64_t b() {{ return UINT64_MAX; }}
int stay();
}}
"#
        );
        run_hosted_unit(&dir, RESOURCE_STDINT, &[], &src, PpRecordScope::Full, |u, cut| {
            let verdict = u.at_opts(cut, &discover());
            if expect_ok {
                assert!(verdict.is_ok(), "{label}: expected Ok, got {verdict:?}");
            } else {
                assert!(verdict.is_err(), "{label}: expected refusal, got {verdict:?}");
            }
        });
    };

    run("data_types.h", true, "same_entered_file_rescan");
    run("never_entered.h", false, "never_entered_identical_copy");
    run("shifted_types.h", false, "different_file_and_offset");
    run("undef_types.h", false, "skipped_undef");
    run("func_types.h", false, "function_like_shape");
    run("diff_body_types.h", false, "different_body");
}

/// Minimal A6-off vs A6-on twin: hostedness (`-ffreestanding`) is not pinned
/// by A2'/A3', so with `PlacementOptions::default()` (A6 off) the skipped
/// `#if SIZE_MAX > UINT32_MAX` before `<stdint.h>` still opens `L` and refuses
/// `INT64_C(1)` with `ConditionalArmChangesScope` / `R2UnstableMacro`, whereas
/// with `PlacementOptions::with_a6()` (and `discover()`) it admits `Ok` and
/// receipts the resource `<stdint.h>` `#else` arm in `AssumedObservedArms`.
#[test]
fn wp5393_a6_gate_and_resource_stdint_else_receipt() {
    let dir = scratch::scratch("wp5393-a6-gate");
    std::fs::write(
        dir.join("small_vec.h"),
        "#ifndef SV_H\n#define SV_H\n#include <stdint.h>\n#if SIZE_MAX > UINT32_MAX\n#endif\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("opt_loader.h"),
        "#ifndef SKIP_OPT\n#include \"small_vec.h\"\n#endif\n",
    )
    .unwrap();
    let src = r#"#define SKIP_OPT
#include "opt_loader.h"
#include <stdint.h>
namespace legacy {
int64_t a() { return INT64_C(1); }
int stay();
}
"#;

    for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
        run_hosted_unit(&dir, RESOURCE_STDINT, &[], src, scope, |u, cut| {
            // A6 OFF: must refuse with ConditionalArmChangesScope + R2UnstableMacro.
            let off_opts = PlacementOptions::default();
            let off_res = u.at_opts(cut, &off_opts);
            assert!(
                matches!(off_res, Err(R::ConditionalArmChangesScope { .. })),
                "{scope:?} A6 off must refuse with ConditionalArmChangesScope, got {off_res:?}"
            );
            let off_report = placement_hazards(
                u.ast,
                u.sm,
                u.pp,
                u.main,
                u32::try_from(cut).unwrap(),
                &off_opts,
            );
            assert!(
                off_report
                    .blocking_hazards()
                    .any(|h| h.rule == PlacementHazardRule::R2UnstableMacro),
                "{scope:?} A6 off must report blocking R2UnstableMacro: {:?}",
                off_report.hazards
            );

            // A6 ON (both standalone `with_a6()` and `discover()`): must admit
            // and receipt the resource `<stdint.h>` `#else` arm.
            for (label, po) in [("with_a6", PlacementOptions::with_a6()), ("discover", discover())]
            {
                let ev = u
                    .at_opts(cut, &po)
                    .unwrap_or_else(|e| panic!("{scope:?} {label} must admit: {e:?}"));
                assert_eq!(ev.placement.opening, u.ns("legacy"));
                assert!(
                    ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS),
                    "{scope:?} {label}: missing A6 assumption"
                );
                assert_has_resource_stdint_else(&ev.assumed_observed_arms, label);
                let report =
                    placement_hazards(u.ast, u.sm, u.pp, u.main, u32::try_from(cut).unwrap(), &po);
                assert_eq!(report.blocking_hazards().count(), 0);
                assert_eq!(
                    report
                        .hazards
                        .iter()
                        .filter(|h| h.rule == PlacementHazardRule::R2UnstableMacro)
                        .count(),
                    0
                );
            }
        });
    }
}

/// Per-command neutrality twin: when `observed::neutrality` certifies a user
/// macro under A6 on a TU whose `cond_reach` excluded the resource `<stdint.h>`
/// `#else` arm, `external_macro_neutrality_with_options` refuses with A6 off
/// and charges the resource `<stdint.h>` `#else` arm in `AssumedObservedArms`
/// with A6 on.
#[test]
fn wp5393_observed_neutrality_charges_resource_stdint_else_arm() {
    let dir = scratch::scratch("wp5393-neutrality");
    std::fs::write(dir.join("small_vec.h"), SMALL_VEC_H).unwrap();
    std::fs::write(
        dir.join("opt_loader.h"),
        "#ifndef SKIP_OPT\n#include \"small_vec.h\"\n#endif\n",
    )
    .unwrap();
    let src = r#"#define SKIP_OPT
#include "opt_loader.h"
#include <stdint.h>
#if 1
#define USER_TAG 1
#else
#define USER_TAG namespace evil {
#endif
namespace legacy {
int64_t a() { return INT64_C(1); }
int v = USER_TAG;
int stay();
}
"#;
    run_hosted_unit(&dir, RESOURCE_STDINT, &[], src, PpRecordScope::Full, |u, _cut| {
        let off = external_macro_neutrality_with_options(
            u.ast,
            u.sm,
            u.pp,
            "USER_TAG",
            &PlacementOptions::default(),
        );
        assert!(
            matches!(off.verdict, ExternalMacroNeutrality::Unknown(_)),
            "USER_TAG with A6 off must be Unknown, got {off:?}"
        );
        let on = external_macro_neutrality_with_options(
            u.ast,
            u.sm,
            u.pp,
            "USER_TAG",
            &PlacementOptions::with_a6(),
        );
        assert_eq!(
            on.verdict,
            ExternalMacroNeutrality::HeadNeutral,
            "USER_TAG with A6 on must be HeadNeutral: {on:?}"
        );
        assert!(on.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
        assert_has_resource_stdint_else(&on.assumed_observed_arms, "observed::neutrality USER_TAG");
    });
}
