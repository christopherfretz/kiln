//! WP-5380: Scoped A6 evidence for body-builtin proofs, export-annotation
//! boundary exits, and explicit A2' platform-system skipped includes in
//! external macro neutrality (spec/ast.md §4.3.1).

use super::{
    AssumedExternalMacros, AssumedObservedArms, ExternalMacroNeutrality, PlacementAssumptions,
    PlacementOptions, PpRecordScope, Unit, UnknownNeutralityReason, WaivedArmTarget, before,
    external_macro_neutrality, external_macro_neutrality_with_options,
    placement_admissible_with_options, scratch,
};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

const REPRO_BODY: &str = r"#define STOP __builtin_unreachable()
#if __has_builtin(__builtin_assume_aligned)
#define ALIGN(p,a) __builtin_assume_aligned(p,a)
#elif defined(STOP)
#define ALIGN(p,a) (STOP,(p))
#else
#define ALIGN(p,a) (p)
#endif
void *fn(void *p) { return ALIGN(p,8); }
namespace n { int first(); int stay(); int moved(); }
";

fn with_resolved_front_end(
    dir: &std::path::Path,
    compat: &str,
    extra_args: &[&str],
    src: &str,
    inspect: impl FnOnce(Unit<'_>) + Send,
) {
    let cpp = dir.join("unit.cpp");
    std::fs::write(&cpp, src).unwrap();
    let mut opts = kiln_driver::front_end::FrontEndOptions::default();
    opts.working_directory = Some(dir.to_path_buf());
    opts.pp_record = true;
    opts.pp_record_scope = PpRecordScope::Full;
    opts.pp_record_resolve_skipped = true;
    opts.decl_extents = true;
    let mut argv: Vec<String> = vec![
        "-std=c++17".into(),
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
        inspect(Unit { ast: fe.ast, sm: fe.sm, pp, main });
    })
    .unwrap();
    assert_eq!(res.errors, 0, "{compat} {extra_args:?} failed on:\n{src}");
    assert_eq!(res.driver_errors, 0, "{compat} {extra_args:?} driver errors on:\n{src}");
    assert!(res.value.is_some(), "{compat} {extra_args:?} did not run callback on:\n{src}");
}

fn assert_only_align_selector_arms(arms: &std::collections::BTreeSet<WaivedArmTarget>, ctx: &str) {
    let conds: Vec<&str> = arms
        .iter()
        .map(|a| match a {
            WaivedArmTarget::ConditionalArm { file, condition_text, .. } => {
                assert!(file.ends_with("unit.cpp"), "{ctx}: unexpected external file arm {a:?}");
                condition_text.as_str()
            }
            other => panic!("{ctx}: unexpected non-selector arm {other:?} in {arms:?}"),
        })
        .collect();
    assert_eq!(conds, vec!["#elif defined(STOP)", "#else"], "{ctx}: arms={arms:?}");
}

/// Including `<stdlib.h>` and `<stdio.h>` must not inject `cdefs.h`, `stdarg.h`,
/// `stddef.h`, `stdio.h`, or `stdlib.h` arms into the cut's A6 set or into
/// `STOP`'s A6 neutrality receipts; `STOP` must explicitly record `A2_PLATFORM`.
#[test]
fn wp5380_acceptance_repro_with_std_headers() {
    let dir = scratch::scratch("wp5380-std-headers");
    let with_std = format!("#include <stdlib.h>\n#include <stdio.h>\n{REPRO_BODY}");
    let allow = PlacementOptions::with_a5_allowlist(["STOP"]).with_a6_observed_configurations(true);
    let discover = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &[], &with_std, |u| {
            for marker in ["int first();", "int stay();", "int moved();"] {
                let cut = u32::try_from(before(&with_std, marker)).unwrap();
                let ev = placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &allow)
                    .expect("allowlist([STOP]) + A6 must certify");
                assert_eq!(
                    ev.assumed_external_macros,
                    AssumedExternalMacros::Known(["STOP".to_owned()].into())
                );
                let arms = ev.assumed_observed_arms.known().expect("expected 2 selector arms");
                assert_only_align_selector_arms(arms, &format!("with_std {compat} {marker}"));
                let disc =
                    placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &discover)
                        .expect("discover + A6 must certify");
                assert_eq!(disc, ev);

                // Without A6, the selector pair is still required: allowlist refuses
                // and DiscoverAll downgrades A5 to Unknown.
                assert!(
                    placement_admissible_with_options(
                        u.ast,
                        u.sm,
                        u.pp,
                        u.main,
                        cut,
                        &PlacementOptions::with_a5_allowlist(["STOP"]),
                    )
                    .is_err()
                );
                assert_eq!(
                    placement_admissible_with_options(
                        u.ast,
                        u.sm,
                        u.pp,
                        u.main,
                        cut,
                        &PlacementOptions::with_a5_discover_all(),
                    )
                    .unwrap()
                    .assumed_external_macros,
                    AssumedExternalMacros::Unknown
                );
            }

            // Plain A6-off neutrality never silently assumes A2':
            // `STOP` stays `Unknown(MacroAlias)` and an absent user macro stays
            // `Unknown(NeverEnteredHeader)`.
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "STOP"),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::MacroAlias)
            );
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "ABSENT_USER_MACRO"),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::NeverEnteredHeader)
            );

            // A6-on neutrality for user macro `STOP` has 0 A6 arms and records A2'.
            let stop_ev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "STOP",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(stop_ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{stop_ev:?}");
            assert_eq!(stop_ev.assumed_observed_arms, AssumedObservedArms::None, "{stop_ev:?}");
            assert_eq!(stop_ev.assumptions, PlacementAssumptions::A2_PLATFORM, "{stop_ev:?}");

            // A6-on neutrality for `ALIGN` charges ONLY the 2 selector arms + A2'.
            let align_ev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "ALIGN",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(align_ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{align_ev:?}");
            let align_arms = align_ev.assumed_observed_arms.known().unwrap();
            assert_only_align_selector_arms(align_arms, &format!("neut ALIGN {compat}"));
            assert_eq!(
                align_ev.assumptions,
                PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS
                    .union(PlacementAssumptions::A2_PLATFORM),
                "{align_ev:?}"
            );
        });

        // Baseline without system headers has the exact same 2 selector arms.
        with_resolved_front_end(&dir, compat, &[], REPRO_BODY, |u| {
            let cut = u32::try_from(before(REPRO_BODY, "int moved();")).unwrap();
            let ev =
                placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &allow).unwrap();
            let arms = ev.assumed_observed_arms.known().unwrap();
            assert_only_align_selector_arms(arms, &format!("no_std {compat}"));
        });
    }
}

/// A skipped angled `#include` of a platform system header inside a user header
/// (like `#ifdef HAVE_SYS_STAT_H / #include <sys/stat.h> / #endif`) is covered
/// by A2' in both placement and non-system neutrality, explicitly recording
/// `A2_PLATFORM` with zero `SkippedInclude` receipts.
#[test]
fn wp5380_user_header_skipped_platform_include_records_a2() {
    let dir = scratch::scratch("wp5380-user-hdr-sys-inc");
    let sys_dir = dir.join("sys");
    std::fs::create_dir(&sys_dir).unwrap();
    std::fs::write(sys_dir.join("plat_stat.h"), "struct plat_stat { int x; };\n").unwrap();
    std::fs::write(
        dir.join("fs_hdr.h"),
        "#ifdef HAVE_PLAT_STAT_H\n#include <plat_stat.h>\n#endif\nnamespace fs { int ok(); }\n",
    )
    .unwrap();
    let src = format!("#include \"fs_hdr.h\"\n{REPRO_BODY}");
    let allow = PlacementOptions::with_a5_allowlist(["STOP"]).with_a6_observed_configurations(true);
    let isys = ["-isystem", sys_dir.to_str().unwrap()];

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &isys, &src, |u| {
            let cut = u32::try_from(before(&src, "int moved();")).unwrap();
            let ev =
                placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &allow).unwrap();
            let arms = ev.assumed_observed_arms.known().unwrap();
            assert_only_align_selector_arms(arms, &format!("fs_hdr {compat}"));
            assert!(ev.assumptions.contains(PlacementAssumptions::A2_PLATFORM));

            for mac in ["STOP", "ABSENT_USER_MACRO"] {
                let nev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    mac,
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{mac}: {nev:?}");
                assert_eq!(nev.assumed_observed_arms, AssumedObservedArms::None, "{mac}: {nev:?}");
                assert_eq!(nev.assumptions, PlacementAssumptions::A2_PLATFORM, "{mac}: {nev:?}");
            }
        });
    }
}

/// Soundness twins:
/// 1. A skipped arm redefining `STOP` non-neutrally stays refused.
/// 2. A skipped user header defining or mentioning `ALIGN` is caught by the
///    scratch-header scan and stays refused.
/// 3. A system-defined macro (and any user wrapper referencing it) keeps its
///    `SkippedInclude` charge rather than taking the A2' user-macro exemption.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5380_soundness_twins_refuse_and_retain_charges() {
    let dir = scratch::scratch("wp5380-soundness");
    let sys_dir = dir.join("sys");
    std::fs::create_dir(&sys_dir).unwrap();
    std::fs::write(sys_dir.join("sys_defs.h"), "#define SYS_VAL 42\n").unwrap();
    std::fs::write(sys_dir.join("sys_opt.h"), "#define SYS_OPT 1\n").unwrap();
    let isys = ["-isystem", sys_dir.to_str().unwrap()];
    let allow = PlacementOptions::with_a5_allowlist(["STOP"]).with_a6_observed_configurations(true);

    // Twin 1: skipped non-neutral definition of `STOP` is refused by neutrality
    // (and refuses placement whenever `STOP` is also used in live text).
    let bad_stop = format!("#ifdef ALT_STOP\n#define STOP namespace evil {{\n#endif\n{REPRO_BODY}");
    let bad_stop_used = format!(
        "#ifdef ALT_STOP\n#define STOP namespace evil {{\n#endif\n{REPRO_BODY}void call_stop() {{ STOP; }}\nnamespace n2 {{ int moved2(); }}\n"
    );
    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &[], &bad_stop, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "STOP",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(
                nev.verdict,
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::MacroAlias)
            );
            assert_eq!(nev.assumed_observed_arms, AssumedObservedArms::None);
        });
        with_resolved_front_end(&dir, compat, &[], &bad_stop_used, |u| {
            let cut = u32::try_from(before(&bad_stop_used, "int moved2();")).unwrap();
            // Without A6, the skipped non-neutral definition of `STOP` refuses.
            assert!(
                placement_admissible_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    u.main,
                    cut,
                    &PlacementOptions::with_a5_allowlist(["STOP"]),
                )
                .is_err()
            );
            // With A6 ON, `#ifdef ALT_STOP` must stay explicitly charged!
            let ev =
                placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &allow).unwrap();
            let arms = ev.assumed_observed_arms.known().unwrap();
            assert!(
                arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::ConditionalArm { condition_text, .. }
                        if condition_text == "#ifdef ALT_STOP"
                )),
                "skipped non-neutral STOP arm must stay charged: {arms:?}"
            );
        });
    }

    // Twin 2: skipped user header defining or mentioning `ALIGN` is caught by
    // the scratch-header scan in `body_builtin_call::prove` — it must NEVER
    // certify with only the 2 selector arms (it must refuse or explicitly
    // charge `SkippedInclude` for the bad header).
    for (hdr_name, hdr_body) in [
        ("bad_def.h", "#define ALIGN(p,a) namespace evil {\n"),
        ("bad_use.h", "void *x = ALIGN(nullptr, 8);\n"),
    ] {
        std::fs::write(dir.join(hdr_name), hdr_body).unwrap();
        let src = format!("#if 0\n#include \"{hdr_name}\"\n#endif\n{REPRO_BODY}");
        for compat in COMPATS {
            with_resolved_front_end(&dir, compat, &[], &src, |u| {
                let cut = u32::try_from(before(&src, "int moved();")).unwrap();
                match placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &allow) {
                    Err(_) => {}
                    Ok(ev) => {
                        let arms = ev.assumed_observed_arms.known().unwrap();
                        assert!(
                            arms.iter().any(|a| matches!(
                                a,
                                WaivedArmTarget::SkippedInclude { include_text, .. }
                                    if include_text.contains(hdr_name)
                            )),
                            "{hdr_name} {compat} certified without charging SkippedInclude: {arms:?}"
                        );
                    }
                }
            });
        }
    }

    // Twin 3: system-defined macro `SYS_VAL` and user wrapper `WRAP_SYS` must
    // NOT take the A2' exemption for skipped `<sys_opt.h>` — they retain the
    // `SkippedInclude` charge with no `A2_PLATFORM` tag.
    let sys_src = r"#include <sys_defs.h>
#define WRAP_SYS SYS_VAL
#if 0
#include <sys_opt.h>
#endif
int v = WRAP_SYS;
";
    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &isys, sys_src, |u| {
            for mac in ["SYS_VAL", "WRAP_SYS"] {
                let nev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    mac,
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{mac}: {nev:?}");
                assert_eq!(
                    nev.assumptions,
                    PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                    "{mac} must not assume A2_PLATFORM: {nev:?}"
                );
                let arms = nev.assumed_observed_arms.known().unwrap();
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text == "#include <sys_opt.h>"
                    )),
                    "{mac} must retain SkippedInclude(<sys_opt.h>), got {arms:?}"
                );
            }
        });
    }
}

/// Scoped `TextShape` boundary-exit exclusions for export annotations:
/// - When an annotation sits directly after a header whose clean exit relies on
///   an `object_endpoint` definition path (or a skipped `#include`), that arm /
///   skipped include stays charged.
/// - When an unrelated header (or a `;` boundary reset) intervenes before the
///   annotation, those unrelated header exclusions are NOT charged.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5380_export_annotation_boundary_exclusions_are_scoped() {
    let dir = scratch::scratch("wp5380-export-scope");
    let sys_dir = dir.join("sys_inc");
    std::fs::create_dir(&sys_dir).unwrap();
    std::fs::write(
        sys_dir.join("defs.h"),
        "#ifdef __cplusplus\n#define BEGIN extern \"C\" {\n#define END }\n#else\n#define BEGIN\n#define END\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("select.h"),
        "BEGIN\n#ifdef REDIRECT\n#define sel sel64\n#else\nint sel();\n#endif\nEND\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("port.h"),
        "#ifndef API\n#ifdef _MSC_VER\n#define API __declspec(dllexport)\n#else\n#define API __attribute__((visibility(\"default\")))\n#endif\n#endif\n",
    )
    .unwrap();
    let isys = ["-isystem", sys_dir.to_str().unwrap()];

    // Case 1: `API` directly after `#include <select.h>` -> MUST charge `defs.h #else`.
    // Check both a function declaration (`API int visible();`) and a class head
    // (`class API VisibleClass {};`).
    let adjacent_fn = r#"#include "port.h"
#ifdef __cplusplus
#include <defs.h>
#else
#endif
#include <select.h>
API int visible();
namespace n { int moved(); }
"#;
    let adjacent_class = r#"#include "port.h"
#ifdef __cplusplus
#include <defs.h>
#else
#endif
#include <select.h>
class API VisibleClass {};
namespace n { int moved(); }
"#;
    // Case 2: literal `;` resets the boundary before `API` -> MUST NOT charge `defs.h #else`.
    let separated = r#"#include "port.h"
#ifdef __cplusplus
#include <defs.h>
#else
#endif
#include <select.h>
int sep;
API int visible();
namespace n { int moved(); }
"#;
    // Case 3: `<stdlib.h>` included before `port.h` + `int sep;` -> MUST NOT charge `cdefs.h`!
    let with_stdlib = r#"#include <stdlib.h>
#include "port.h"
int sep;
API int visible();
namespace n { int moved(); }
"#;

    let allow = PlacementOptions::with_a5_allowlist(["API"]).with_a6_observed_configurations(true);
    for compat in COMPATS {
        for adjacent in [adjacent_fn, adjacent_class] {
            with_resolved_front_end(&dir, compat, &isys, adjacent, |u| {
                let cut = u32::try_from(before(adjacent, "int moved();")).unwrap();
                let ev = placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &allow)
                    .unwrap();
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::ConditionalArm { file, condition_text, .. }
                            if file.ends_with("defs.h") && condition_text == "#else"
                    )),
                    "adjacent {compat} must charge defs.h #else: {arms:?}"
                );
            });
        }

        with_resolved_front_end(&dir, compat, &isys, separated, |u| {
            let cut = u32::try_from(before(separated, "int moved();")).unwrap();
            let ev =
                placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &allow).unwrap();
            let arms = ev.assumed_observed_arms.known().unwrap();
            assert!(
                !arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::ConditionalArm { file, .. } if file.ends_with("defs.h")
                )),
                "separated {compat} must not charge defs.h: {arms:?}"
            );
        });

        with_resolved_front_end(&dir, compat, &[], with_stdlib, |u| {
            let cut = u32::try_from(before(with_stdlib, "int moved();")).unwrap();
            let ev =
                placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &allow).unwrap();
            let arms = ev.assumed_observed_arms.known().unwrap();
            // `port.h`'s `#ifdef _MSC_VER` and `cdefs.h`'s legacy
            // `#define __attribute__(xyz)` shim arm are real dependencies of
            // `__attribute__((visibility("default")))`; `cdefs.h:142 #else`
            // (`__END_DECLS`), `features.h`, `c++config.h`, `stdarg.h`, and all
            // `SkippedInclude`s must be absent.
            assert!(
                !arms.iter().any(|a| matches!(a, WaivedArmTarget::SkippedInclude { .. })),
                "with_stdlib {compat} must not charge SkippedInclude: {arms:?}"
            );
            assert!(
                !arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::ConditionalArm { file, condition_text, .. }
                        if (file.ends_with("cdefs.h") && condition_text == "#else")
                            || file.ends_with("features.h")
                            || file.ends_with("c++config.h")
                )),
                "with_stdlib {compat} must not charge cdefs.h #else / features.h / c++config.h: {arms:?}"
            );
        });
    }
}
