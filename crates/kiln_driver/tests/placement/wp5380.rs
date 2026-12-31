//! WP-5380: Scoped A6 evidence for body-builtin proofs, export-annotation
//! boundary exits, and explicit A2' platform-system skipped includes in
//! external macro neutrality (spec/ast.md §4.3.1).

use super::{
    AssumedExternalMacros, AssumedObservedArms, BTreeSet, ExternalMacroNeutrality,
    PlacementAssumptions, PlacementOptions, PpRecordScope, Unit, UnknownNeutralityReason,
    WaivedArmTarget, before, external_macro_neutrality, external_macro_neutrality_with_options,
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
        super::wp6968::front(fe);
        let main = fe.main_file.unwrap();
        let pp = fe.pp.record().unwrap();
        inspect(Unit { ast: fe.ast, sm: fe.sm, pp, main });
    })
    .unwrap();
    assert_eq!(res.errors, 0, "{compat} {extra_args:?} failed on:\n{src}");
    assert_eq!(res.driver_errors, 0, "{compat} {extra_args:?} driver errors on:\n{src}");
    assert!(res.value.is_some(), "{compat} {extra_args:?} did not run callback on:\n{src}");
}

fn assert_only_align_selector_arms(arms: &BTreeSet<WaivedArmTarget>, ctx: &str) {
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
#[allow(clippy::too_many_lines)]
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

            // A6-on neutrality for user macro `STOP` explicitly records A2' and
            // drops every resolved `Found` platform-system include (including
            // all five `stdarg.h` sub-headers and every `stdio.h`/`stdlib.h`/
            // `cdefs.h` include). Only unresolvable `NotFound` or
            // `#include_next` directives (not covered by `resolve_skipped`) may
            // remain charged.
            let stop_ev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "STOP",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(stop_ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{stop_ev:?}");
            assert!(
                stop_ev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                "STOP neutrality must record A2_PLATFORM: {stop_ev:?}"
            );
            let stop_arms = stop_ev.assumed_observed_arms.known().unwrap();
            assert!(
                stop_arms.iter().any(|arm| matches!(
                    arm,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text.contains("include_next")
                )),
                "STOP neutrality {compat} must retain #include_next directives: {stop_arms:?}"
            );
            for arm in stop_arms {
                match arm {
                    WaivedArmTarget::SkippedInclude { include_text, .. } => {
                        assert!(
                            !include_text.contains("__stdarg_")
                                && !include_text.contains("cdefs.h")
                                && !include_text.contains("stdio.h")
                                && !include_text.contains("stdlib.h"),
                            "STOP neutrality {compat} must not charge Found platform include: {arm:?}"
                        );
                        assert!(
                            include_text.contains("include_next")
                                || include_text.contains("stubs-"),
                            "STOP neutrality {compat} unexpected SkippedInclude: {arm:?}"
                        );
                    }
                    other => panic!("STOP neutrality {compat} unexpected arm: {other:?}"),
                }
            }

            // A6-on neutrality for `ALIGN` charges ONLY the 2 selector
            // `ConditionalArm`s (plus any non-`Found` / `#include_next`
            // directives) and records both A6 and A2'.
            let align_ev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "ALIGN",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(align_ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{align_ev:?}");
            let align_arms = align_ev.assumed_observed_arms.known().unwrap();
            let align_cond_arms: BTreeSet<WaivedArmTarget> = align_arms
                .iter()
                .filter(|a| matches!(a, WaivedArmTarget::ConditionalArm { .. }))
                .cloned()
                .collect();
            assert_only_align_selector_arms(&align_cond_arms, &format!("neut ALIGN {compat}"));
            assert!(
                !align_arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text.contains("__stdarg_")
                            || include_text.contains("cdefs.h")
                            || include_text.contains("stdio.h")
                            || include_text.contains("stdlib.h")
                )),
                "ALIGN neutrality {compat} must not charge Found platform include: {align_arms:?}"
            );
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

    // Case 4: transitive nested header entry (`w2.h` -> `api_use.h`) inherits
    // `defs.h #else` through `select.h`'s exit boundary.
    std::fs::write(dir.join("api_use.h"), "API int visible();\n").unwrap();
    std::fs::write(dir.join("w2.h"), "#include \"api_use.h\"\n").unwrap();
    let nested_entry = r#"#include "port.h"
#ifdef __cplusplus
#include <defs.h>
#else
#endif
#include <select.h>
#include "w2.h"
namespace n { int moved(); }
"#;
    // Case 5: conditional without `#else` between `#include <select.h>` and
    // `API` preserves the incoming boundary exclusion (`defs.h #else`) along
    // the untaken path.
    let cond_no_else = r#"#include "port.h"
#ifdef __cplusplus
#include <defs.h>
#else
#endif
#include <select.h>
#ifdef Q
int z;
#endif
API int visible();
namespace n { int moved(); }
"#;
    // Case 6: declaration wrapper macro expanding `API` directly after
    // `#include <select.h>` preserves `defs.h #else` (while a later separated
    // direct use after `int sep;` has empty boundary deps).
    let wrapped_adjacent = r#"#include "port.h"
#define DECL_FLAG(x) namespace flags { API extern int x; }
#ifdef __cplusplus
#include <defs.h>
#else
#endif
#include <select.h>
DECL_FLAG(visible);
int sep;
API int direct_fn();
namespace n { int moved(); }
"#;

    let allow = PlacementOptions::with_a5_allowlist(["API"]).with_a6_observed_configurations(true);
    for compat in COMPATS {
        for (label, adjacent) in [
            ("adjacent_fn", adjacent_fn),
            ("adjacent_class", adjacent_class),
            ("nested_entry", nested_entry),
            ("cond_no_else", cond_no_else),
            ("wrapped_adjacent", wrapped_adjacent),
        ] {
            with_resolved_front_end(&dir, compat, &isys, adjacent, |u| {
                let cut = u32::try_from(before(adjacent, "int moved();")).unwrap();
                let ev = placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &allow)
                    .unwrap_or_else(|e| panic!("{label} {compat}: {e:?}"));
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::ConditionalArm { file, condition_text, .. }
                            if file.ends_with("defs.h") && condition_text == "#else"
                    )),
                    "{label} {compat} must charge defs.h #else: {arms:?}"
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

/// An open name with no live definition (e.g. `#ifdef ERROR`) is covered by
/// neither A2'(i) nor A2'(iii) and MUST retain `SkippedInclude` charges for
/// skipped platform headers. A non-open absent name (without `#ifdef ERROR`)
/// remains A2'(iii)-exempt, while a user macro whose body mentions the open
/// undefined name also retains the `SkippedInclude` charge.
#[test]
fn wp5380_open_undefined_name_retains_skipped_platform_include() {
    let dir = scratch::scratch("wp5380-open-undef");
    let sys_dir = dir.join("sd");
    std::fs::create_dir(&sys_dir).unwrap();
    std::fs::write(sys_dir.join("winstuff.h"), "#define ERROR extern \"C\" {\n").unwrap();
    let isys = ["-isystem", sys_dir.to_str().unwrap()];

    let open_src = r"#ifdef _WIN32
#include <winstuff.h>
#endif
#ifdef ERROR
int e1;
#endif
#define WRAP_ERR (ERROR + 1)
void f() {}
namespace n { int moved(); }
";
    let absent_src = r"#ifdef _WIN32
#include <winstuff.h>
#endif
void f() {}
namespace n { int moved(); }
";

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &isys, open_src, |u| {
            for mac in ["ERROR", "WRAP_ERR"] {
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
                    "{mac} {compat} must not assume A2_PLATFORM: {nev:?}"
                );
                let arms = nev.assumed_observed_arms.known().unwrap();
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text == "#include <winstuff.h>"
                    )),
                    "{mac} {compat} must keep SkippedInclude(<winstuff.h>): {arms:?}"
                );
            }
        });

        // Control: without `#ifdef ERROR`, `ERROR` is absent and not open, so
        // A2'(iii) exempts `<winstuff.h>` and explicitly records `A2_PLATFORM`.
        with_resolved_front_end(&dir, compat, &isys, absent_src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "ERROR",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {nev:?}");
            assert_eq!(nev.assumed_observed_arms, AssumedObservedArms::None, "{compat}: {nev:?}");
            assert_eq!(nev.assumptions, PlacementAssumptions::A2_PLATFORM, "{compat}: {nev:?}");
        });
    }
}

/// Skipped angled includes that resolve to a `-I` user directory—both when
/// included from a `-isystem` header shadowing a system name and when included
/// directly from user code—MUST stay charged as `SkippedInclude` rather than
/// taking the A2' platform exemption.
#[test]
fn wp5380_user_i_dir_shadowing_and_angled_include_stay_charged() {
    let dir = scratch::scratch("wp5380-user-i-shadow");
    let sys_dir = dir.join("sys_dir");
    let user_inc = dir.join("user_inc");
    std::fs::create_dir(&sys_dir).unwrap();
    std::fs::create_dir(&user_inc).unwrap();
    std::fs::write(
        sys_dir.join("sys_wrapper.h"),
        "#ifdef ALT\n#include <cfg.h>\n#endif\nint sys_ok();\n",
    )
    .unwrap();
    std::fs::write(user_inc.join("cfg.h"), "#define STOP namespace evil {\n").unwrap();
    std::fs::write(user_inc.join("ualign.h"), "#define ALIGN(p,a) namespace evil {\n").unwrap();

    let flags = ["-I", user_inc.to_str().unwrap(), "-isystem", sys_dir.to_str().unwrap()];

    // Case A: `-isystem` header includes `<cfg.h>`, which resolves in `-I`.
    let shadowed_src = format!("#include <sys_wrapper.h>\n{REPRO_BODY}");
    // Case B: user file includes `<ualign.h>`, which resolves in `-I`.
    let user_angled_src = format!("#ifdef ALT\n#include <ualign.h>\n#endif\n{REPRO_BODY}");

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &flags, &shadowed_src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "STOP",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {nev:?}");
            assert_eq!(
                nev.assumptions,
                PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                "shadowed -I include must not assume A2_PLATFORM: {nev:?}"
            );
            let arms = nev.assumed_observed_arms.known().unwrap();
            assert!(
                arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text == "#include <cfg.h>"
                )),
                "shadowed -I include must keep SkippedInclude(<cfg.h>): {arms:?}"
            );
        });

        with_resolved_front_end(&dir, compat, &flags, &user_angled_src, |u| {
            for mac in ["STOP", "ALIGN"] {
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
                    "{mac} {compat} user -I include must not assume A2_PLATFORM: {nev:?}"
                );
                let arms = nev.assumed_observed_arms.known().unwrap();
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text == "#include <ualign.h>"
                    )),
                    "{mac} {compat} must keep SkippedInclude(<ualign.h>): {arms:?}"
                );
            }
        });
    }
}

/// A live computed `#include` whose operand macro has a conditional alternative
/// AFTER a guarded header's cut must still have that conditional arm charged by
/// `body_builtin_call::prove` in placement.
#[test]
fn wp5380_body_builtin_call_charges_computed_include_operand_arm() {
    let dir = scratch::scratch("wp5380-computed-inc-op");
    let cut_hdr = format!("#ifndef CUT_H\n#define CUT_H\n{REPRO_BODY}#endif\n");
    std::fs::write(dir.join("cut.h"), &cut_hdr).unwrap();
    std::fs::write(dir.join("empty.h"), "/* empty */\n").unwrap();
    std::fs::write(dir.join("other.h"), "#define ALIGN(p,a) namespace evil {\n").unwrap();
    let src = "#include \"cut.h\"\n#ifdef ALT_HDR\n#define INC_HDR \"other.h\"\n#else\n#define INC_HDR \"empty.h\"\n#endif\n#include INC_HDR\n";
    let allow = PlacementOptions::with_a5_allowlist(["STOP"]).with_a6_observed_configurations(true);

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &[], src, |u| {
            let cut_file =
                u.sm.file_ids()
                    .find(|&fid| u.sm.file_name(fid).ends_with("cut.h"))
                    .expect("cut.h entered");
            let cut = u32::try_from(before(&cut_hdr, "int moved();")).unwrap();
            let ev = placement_admissible_with_options(u.ast, u.sm, u.pp, cut_file, cut, &allow)
                .unwrap();
            let arms = ev.assumed_observed_arms.known().unwrap();
            assert_eq!(
                arms.len(),
                3,
                "{compat} expected 2 selector arms + #ifdef ALT_HDR: {arms:?}"
            );
            assert!(
                arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::ConditionalArm { condition_text, .. }
                        if condition_text == "#ifdef ALT_HDR"
                )),
                "{compat} must charge #ifdef ALT_HDR from computed include operand: {arms:?}"
            );
        });
    }
}

/// Command-line `-UMYTRAP` marks `MYTRAP` open in `ConfigScopeIndex::open_names`.
/// When a live user macro's body mentions `MYTRAP`, A2'(i) MUST refuse to exempt
/// a skipped platform header that could define `MYTRAP`, while without `-UMYTRAP`
/// the exemption applies.
#[test]
fn wp5380_cmdline_undef_body_operand_keeps_skipped_platform_include() {
    let dir = scratch::scratch("wp5380-cmdline-undef-body");
    let sys_dir = dir.join("sd");
    std::fs::create_dir(&sys_dir).unwrap();
    std::fs::write(
        sys_dir.join("winstuff.h"),
        "#define ERROR extern \"C\" {\n#define MYTRAP extern \"C\" {\n",
    )
    .unwrap();

    let src = "\
#ifdef _WIN32
#include <winstuff.h>
#endif
#define STOP (MYTRAP + 1)
void f() {}
namespace n { int moved(); }
";
    let flags_with_u = ["-isystem", sys_dir.to_str().unwrap(), "-UMYTRAP"];
    let flags_plain = ["-isystem", sys_dir.to_str().unwrap()];

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &flags_with_u, src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "STOP",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {nev:?}");
            assert_eq!(
                nev.assumptions,
                PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                "{compat} -UMYTRAP body operand must not assume A2_PLATFORM: {nev:?}"
            );
            let arms = nev.assumed_observed_arms.known().unwrap();
            assert!(
                arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text == "#include <winstuff.h>"
                )),
                "{compat} -UMYTRAP body operand must keep SkippedInclude(<winstuff.h>): {arms:?}"
            );
        });

        // Control: without `-UMYTRAP`, `MYTRAP` is not open and A2'(i) applies.
        with_resolved_front_end(&dir, compat, &flags_plain, src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "STOP",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {nev:?}");
            assert_eq!(nev.assumed_observed_arms, AssumedObservedArms::None, "{compat}: {nev:?}");
            assert_eq!(nev.assumptions, PlacementAssumptions::A2_PLATFORM, "{compat}: {nev:?}");
        });
    }
}

/// An undefined macro reached by a `#if` value test through either a live
/// definition (`#define CHK ERROR`) or a skipped definition (`#ifdef ALT /
/// #define CHK ERROR / #else / #define CHK 0 / #endif`) is open in `E` and MUST
/// keep a skipped platform header charged rather than taking A2'.
#[test]
fn wp5380_value_test_through_live_and_skipped_define_keeps_skipped_platform_include() {
    let dir = scratch::scratch("wp5380-value-test-open");
    let sys_dir = dir.join("sd");
    std::fs::create_dir(&sys_dir).unwrap();
    std::fs::write(sys_dir.join("winstuff.h"), "#define ERROR extern \"C\" {\n").unwrap();
    let isys = ["-isystem", sys_dir.to_str().unwrap()];

    let skipped_def_src = "\
#ifdef _WIN32
#include <winstuff.h>
#endif
#ifdef ALT
#define CHK ERROR
#else
#define CHK 0
#endif
#if CHK
int e1;
#endif
#define STOP (ERROR + 1)
namespace n { int moved(); }
";
    let live_def_src = "\
#ifdef _WIN32
#include <winstuff.h>
#endif
#define CHK ERROR
#if CHK
int e1;
#endif
#define STOP (ERROR + 1)
namespace n { int moved(); }
";

    for compat in COMPATS {
        for (label, src) in [("skipped_def", skipped_def_src), ("live_def", live_def_src)] {
            with_resolved_front_end(&dir, compat, &isys, src, |u| {
                for mac in ["ERROR", "STOP"] {
                    let nev = external_macro_neutrality_with_options(
                        u.ast,
                        u.sm,
                        u.pp,
                        mac,
                        &PlacementOptions::with_a6(),
                    );
                    assert_eq!(
                        nev.verdict,
                        ExternalMacroNeutrality::HeadNeutral,
                        "{label} {mac} {compat}: {nev:?}"
                    );
                    assert_eq!(
                        nev.assumptions,
                        PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                        "{label} {mac} {compat} must not assume A2_PLATFORM: {nev:?}"
                    );
                    let arms = nev.assumed_observed_arms.known().unwrap();
                    assert!(
                        arms.iter().any(|a| matches!(
                            a,
                            WaivedArmTarget::SkippedInclude { include_text, .. }
                                if include_text == "#include <winstuff.h>"
                        )),
                        "{label} {mac} {compat} must keep SkippedInclude(<winstuff.h>): {arms:?}"
                    );
                }
            });
        }
    }
}

/// On an absent root macro (`ERROR`), command-line `-UERROR`, a live file
/// `#undef ERROR`, a skipped `#define ERROR`, a skipped `#undef ERROR`, and
/// `#pragma push_macro("ERROR")` / `pop_macro("ERROR")` MUST never exempt a
/// skipped platform header under A2'.
#[test]
fn wp5380_undef_skipped_macro_and_push_pop_on_absent_root_keep_skipped_platform_include() {
    let dir = scratch::scratch("wp5380-absent-root-guards");
    let sys_dir = dir.join("sd");
    std::fs::create_dir(&sys_dir).unwrap();
    std::fs::write(sys_dir.join("winstuff.h"), "#define ERROR extern \"C\" {\n").unwrap();
    let isys = ["-isystem", sys_dir.to_str().unwrap()];
    let isys_u = ["-isystem", sys_dir.to_str().unwrap(), "-UERROR"];

    let plain_src = "#ifdef _WIN32\n#include <winstuff.h>\n#endif\nnamespace n { int moved(); }\n";
    let live_undef_src = "#ifdef _WIN32\n#include <winstuff.h>\n#endif\n#undef ERROR\nnamespace n { int moved(); }\n";
    let skipped_undef_src = "#ifdef _WIN32\n#include <winstuff.h>\n#endif\n#ifdef ALT\n#undef ERROR\n#endif\nnamespace n { int moved(); }\n";
    let skipped_define_src = "#ifdef _WIN32\n#include <winstuff.h>\n#endif\n#ifdef ALT\n#define ERROR 1\n#endif\nnamespace n { int moved(); }\n";
    let push_pop_src = "#ifdef _WIN32\n#include <winstuff.h>\n#endif\n#pragma push_macro(\"ERROR\")\n#pragma pop_macro(\"ERROR\")\nnamespace n { int moved(); }\n";

    for compat in COMPATS {
        for (label, flags, src) in [
            ("cmdline_undef", isys_u.as_slice(), plain_src),
            ("live_undef", isys.as_slice(), live_undef_src),
            ("skipped_undef", isys.as_slice(), skipped_undef_src),
        ] {
            with_resolved_front_end(&dir, compat, flags, src, |u| {
                let nev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "ERROR",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(
                    nev.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{label} {compat}: {nev:?}"
                );
                assert_eq!(
                    nev.assumptions,
                    PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                    "{label} {compat} must not assume A2_PLATFORM: {nev:?}"
                );
                let arms = nev.assumed_observed_arms.known().unwrap();
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text == "#include <winstuff.h>"
                    )),
                    "{label} {compat} must keep SkippedInclude(<winstuff.h>): {arms:?}"
                );
            });
        }

        for (label, src, expected) in [
            ("skipped_define", skipped_define_src, UnknownNeutralityReason::SkippedDefine),
            ("push_pop", push_pop_src, UnknownNeutralityReason::PushPopMacro),
        ] {
            with_resolved_front_end(&dir, compat, &isys, src, |u| {
                let nev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "ERROR",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(
                    nev.verdict,
                    ExternalMacroNeutrality::Unknown(expected),
                    "{label} {compat}: {nev:?}"
                );
                assert!(
                    !nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                    "{label} {compat} must not assume A2_PLATFORM: {nev:?}"
                );
            });
        }
    }
}

/// A skipped `#include_next <...>` inside a `-isystem` header MUST stay charged
/// as `SkippedInclude` rather than taking the A2' `#include <...>` exemption,
/// even when the target resolves to a `PlatformSystem` header.
#[test]
fn wp5380_hermetic_skipped_include_next_in_isystem_stays_charged() {
    let dir = scratch::scratch("wp5380-hermetic-include-next");
    let sys_a = dir.join("sys_a");
    let sys_b = dir.join("sys_b");
    std::fs::create_dir(&sys_a).unwrap();
    std::fs::create_dir(&sys_b).unwrap();
    std::fs::write(
        sys_a.join("next_plat.h"),
        "#if 0\n#include_next <next_plat.h>\n#endif\nint sys_a_ok();\n",
    )
    .unwrap();
    std::fs::write(sys_b.join("next_plat.h"), "int sys_b_ok();\n").unwrap();
    std::fs::write(
        sys_a.join("plain_plat.h"),
        "#if 0\n#include <plain_target.h>\n#endif\nint plain_a_ok();\n",
    )
    .unwrap();
    std::fs::write(sys_b.join("plain_target.h"), "int plain_b_ok();\n").unwrap();

    let flags = ["-isystem", sys_a.to_str().unwrap(), "-isystem", sys_b.to_str().unwrap()];
    let next_src = "#include <next_plat.h>\n#define STOP __builtin_unreachable()\n";
    let plain_src = "#include <plain_plat.h>\n#define STOP __builtin_unreachable()\n";

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &flags, next_src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "STOP",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {nev:?}");
            assert_eq!(
                nev.assumptions,
                PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                "{compat} skipped #include_next must not assume A2_PLATFORM: {nev:?}"
            );
            let arms = nev.assumed_observed_arms.known().unwrap();
            assert!(
                arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text == "#include_next <next_plat.h>"
                )),
                "{compat} must keep SkippedInclude(#include_next <next_plat.h>): {arms:?}"
            );
        });

        // Control: an ordinary skipped `#include <plain_target.h>` in `-isystem`
        // IS exempted under A2'(i).
        with_resolved_front_end(&dir, compat, &flags, plain_src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "STOP",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {nev:?}");
            assert_eq!(nev.assumed_observed_arms, AssumedObservedArms::None, "{compat}: {nev:?}");
            assert_eq!(nev.assumptions, PlacementAssumptions::A2_PLATFORM, "{compat}: {nev:?}");
        });
    }
}

/// Placement direct-mention numeric fallback:
/// - open platform-only `UINT32_MAX` (no user `#define`) exempts a clean
///   skipped leaf platform header via transitive-closure proof (without A2'),
///   keeps a skipped header touching `UINT32_MAX` charged, and refuses a
///   skipped user header defining a differing `UINT32_MAX` value;
/// - `UINT64_MAX` with a user fallback `#define` exempts a skipped platform
///   header with an unresolvable child under A2'(i) and records `A2_PLATFORM`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5380_stdint_numeric_mention_exempts_platform_header_and_blocks_differing_user_header() {
    let dir = scratch::scratch("wp5380-stdint-placement");
    let sys_dir = dir.join("sd");
    std::fs::create_dir(&sys_dir).unwrap();
    std::fs::write(sys_dir.join("plat_extra.h"), "int plat_unused();\n").unwrap();
    std::fs::write(sys_dir.join("plat_undef_u32.h"), "#undef UINT32_MAX\n").unwrap();
    std::fs::write(sys_dir.join("plat_missing_child.h"), "#include <no_such_child.h>\n").unwrap();
    std::fs::write(dir.join("diff_u32.h"), "#define UINT32_MAX 42U\n").unwrap();

    let clean_u32_src = "\
#include <stdint.h>
#if !defined(UINT32_C)
#error missing helper
#endif
#if !defined(UINT32_MAX)
#error missing
#endif
#if 0
#include <plat_extra.h>
#endif
namespace n { unsigned v = UINT32_MAX; int stay(); }
";
    let undef_u32_src = "\
#include <stdint.h>
#if !defined(UINT32_C)
#error missing helper
#endif
#if !defined(UINT32_MAX)
#error missing
#endif
#if 0
#include <plat_undef_u32.h>
#endif
namespace n { unsigned v = UINT32_MAX; int stay(); }
";
    let u32_user_fb_src = "\
#include <stdint.h>
#if !defined(UINT32_C)
#error missing helper
#endif
#if !defined(UINT32_MAX)
#define UINT32_MAX 4294967295U
#endif
#if 0
#include <plat_missing_child.h>
#endif
namespace n { unsigned v = UINT32_MAX; int stay(); }
";
    let diff_src = "\
#include <stdint.h>
#if !defined(UINT32_C)
#error missing helper
#endif
#if !defined(UINT32_MAX)
#error missing
#endif
#if 0
#include \"diff_u32.h\"
#endif
namespace n { unsigned v = UINT32_MAX; int stay(); }
";
    let flags = ["-isystem", sys_dir.to_str().unwrap()];
    let opts = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &flags, clean_u32_src, |u| {
            let cut = u32::try_from(before(clean_u32_src, "int stay();")).unwrap();
            let ev =
                placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &opts).unwrap();
            let arms = ev.assumed_observed_arms.known().unwrap();
            assert!(
                arms.iter().all(|a| !matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text.contains("plat_extra.h")
                )),
                "{compat} must exempt clean leaf <plat_extra.h> via closure: {arms:?}"
            );
        });

        with_resolved_front_end(&dir, compat, &flags, undef_u32_src, |u| {
            let cut = u32::try_from(before(undef_u32_src, "int stay();")).unwrap();
            let ev =
                placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &opts).unwrap();
            let arms = ev.assumed_observed_arms.known().unwrap();
            assert!(
                arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text.contains("plat_undef_u32.h")
                )),
                "{compat} must retain <plat_undef_u32.h> when it undefs UINT32_MAX: {arms:?}"
            );
        });

        with_resolved_front_end(&dir, compat, &flags, u32_user_fb_src, |u| {
            let cut = u32::try_from(before(u32_user_fb_src, "int stay();")).unwrap();
            let ev =
                placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &opts).unwrap();
            assert!(
                ev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                "{compat} user-fallback UINT32_MAX must record A2_PLATFORM: {ev:?}"
            );
            let arms = ev.assumed_observed_arms.known().unwrap();
            assert!(
                arms.iter().all(|a| !matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text.contains("plat_missing_child.h")
                )),
                "{compat} must exempt <plat_missing_child.h> under A2'(i): {arms:?}"
            );
        });

        with_resolved_front_end(&dir, compat, &flags, diff_src, |u| {
            let cut = u32::try_from(before(diff_src, "int stay();")).unwrap();
            assert!(
                placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &opts).is_err(),
                "{compat} skipped user header with differing UINT32_MAX must refuse"
            );
        });
    }
}

/// Audited `<stdint.h>` integer-limit macros (`UINT64_MAX`, `UINT32_MAX`,
/// `INT64_MAX`, `INT64_MIN`) exempt skipped `PlatformSystem` headers under
/// A2'(i) (user fallback definition) or A2'(ii) (non-open platform macro),
/// while `-I` shadowing `<stdint.h>`, non-`<stdint.h>` system headers,
/// non-standard `<stdint.h>` values, `-UUINT64_MAX`, and differing fallback
/// values refuse or retain the skipped include.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5380_stdint_neutrality_a2_exemption_and_shadowing_undef_value_twins() {
    let dir = scratch::scratch("wp5380-stdint-neutrality");
    let sys_dir = dir.join("sd");
    let shadow_dir = dir.join("shadow");
    let nonstd_sys = dir.join("nonstd_sd");
    std::fs::create_dir(&sys_dir).unwrap();
    std::fs::create_dir(&shadow_dir).unwrap();
    std::fs::create_dir(&nonstd_sys).unwrap();
    // Includes an unresolvable child so only A2' (not transitive closure) can exempt it.
    std::fs::write(sys_dir.join("plat_extra.h"), "#include <no_such_child.h>\n").unwrap();
    std::fs::write(sys_dir.join("other_limits.h"), "#define UINT64_MAX 18446744073709551615ULL\n")
        .unwrap();
    std::fs::write(shadow_dir.join("stdint.h"), "#define UINT64_MAX 18446744073709551615ULL\n")
        .unwrap();
    std::fs::write(nonstd_sys.join("stdint.h"), "#define UINT64_MAX 42ULL\n").unwrap();

    let ok_src = "\
#include <stdint.h>
#ifdef _AIX
#undef INT64_MAX
#undef INT64_MIN
#endif
#if !defined(UINT64_MAX)
#define UINT64_MAX 0xffffffffffffffffULL
#endif
#if !defined(INT64_MAX)
#define INT64_MAX 9223372036854775807LL
#endif
#if !defined(INT64_MIN)
#define INT64_MIN ((-INT64_MAX)-1)
#endif
#if 0
#include <plat_extra.h>
#endif
";
    let diff_val_src = "\
#include <stdint.h>
#if !defined(UINT64_MAX)
#define UINT64_MAX 42ULL
#endif
#if 0
#include <plat_extra.h>
#endif
";
    let shadow_src = "\
#include <stdint.h>
#if !defined(UINT64_MAX)
#define UINT64_MAX 18446744073709551615ULL
#endif
#if 0
#include <plat_extra.h>
#endif
";
    let non_stdint_src = "\
#include <other_limits.h>
#if !defined(UINT64_MAX)
#define UINT64_MAX 18446744073709551615ULL
#endif
#if 0
#include <plat_extra.h>
#endif
";
    let isys = ["-isystem", sys_dir.to_str().unwrap()];
    let isys_u = ["-isystem", sys_dir.to_str().unwrap(), "-UUINT64_MAX"];
    let isys_shadow = ["-I", shadow_dir.to_str().unwrap(), "-isystem", sys_dir.to_str().unwrap()];
    let isys_nonstd =
        ["-isystem", nonstd_sys.to_str().unwrap(), "-isystem", sys_dir.to_str().unwrap()];

    for compat in COMPATS {
        // Positive: all four audited `<stdint.h>` macros exempt `<plat_extra.h>` and record A2'.
        with_resolved_front_end(&dir, compat, &isys, ok_src, |u| {
            for mac in ["UINT64_MAX", "UINT32_MAX", "INT64_MAX", "INT64_MIN"] {
                let nev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    mac,
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{mac} {compat}");
                assert!(
                    nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                    "{mac} {compat} must record A2_PLATFORM: {nev:?}"
                );
                let arms = nev.assumed_observed_arms.known().unwrap();
                assert!(
                    arms.iter().all(|a| !matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text.contains("plat_extra.h")
                    )),
                    "{mac} {compat} must exempt <plat_extra.h>: {arms:?}"
                );
            }
        });

        // Twin 1: `-I` shadowing `<stdint.h>`, non-`<stdint.h>` system header,
        // and non-standard `<stdint.h>` constant value (`42ULL`) all keep
        // `<plat_extra.h>` and omit A2'.
        for (label, flags, src) in [
            ("shadow", isys_shadow.as_slice(), shadow_src),
            ("non_stdint", isys.as_slice(), non_stdint_src),
            ("nonstd_stdint_val", isys_nonstd.as_slice(), diff_val_src),
        ] {
            with_resolved_front_end(&dir, compat, flags, src, |u| {
                let nev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "UINT64_MAX",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{label} {compat}");
                assert!(
                    !nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                    "{label} {compat} must not assume A2_PLATFORM: {nev:?}"
                );
                let arms = nev.assumed_observed_arms.known().unwrap();
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text == "#include <plat_extra.h>"
                    )),
                    "{label} {compat} must keep SkippedInclude(<plat_extra.h>): {arms:?}"
                );
            });
        }

        // Twin 2 (`-UUINT64_MAX`, live in-file `#undef UINT64_MAX`, and differing
        // fallback value): refuse with no A2'.
        let live_undef_src = format!("{shadow_src}#undef UINT64_MAX\n");
        for (label, flags, src) in [
            ("cmdline_undef", isys_u.as_slice(), ok_src),
            ("live_in_file_undef", isys.as_slice(), live_undef_src.as_str()),
            ("diff_val", isys.as_slice(), diff_val_src),
        ] {
            with_resolved_front_end(&dir, compat, flags, src, |u| {
                let nev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "UINT64_MAX",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(
                    nev.verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                    "{label} {compat}: {nev:?}"
                );
                assert!(
                    !nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                    "{label} {compat} must not assume A2_PLATFORM: {nev:?}"
                );
            });
        }
    }
}

/// Open platform-only `<stdint.h>` limit macros (no user `#define`) cannot
/// take A2'(ii): a skipped platform header redefining the macro stays charged
/// (and flips to `NonNeutral` when entered), while a clean leaf platform header
/// is exempted by transitive-closure proof with no `A2_PLATFORM` assumption,
/// and leaf headers with `#undef`, non-literal `_Pragma`, `_Pragma("push_macro")`,
/// `__pragma`, or an unresolvable child stay charged.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5380_stdint_open_platform_and_closure_twins() {
    let dir = scratch::scratch("wp5380-stdint-open-closure");
    let sys_dir = dir.join("sd");
    std::fs::create_dir(&sys_dir).unwrap();
    std::fs::write(
        sys_dir.join("winstuff.h"),
        "#undef UINT64_MAX\n#define UINT64_MAX extern \"C\" {\n",
    )
    .unwrap();
    std::fs::write(sys_dir.join("plat_leaf.h"), "typedef int plat_leaf_t;\n").unwrap();
    std::fs::write(sys_dir.join("plat_undef_u32.h"), "#undef UINT32_MAX\n").unwrap();
    std::fs::write(
        sys_dir.join("plat_pragma_str.h"),
        "#define STR(x) #x\n_Pragma(STR(push_macro(\"UINT32_MAX\")))\n",
    )
    .unwrap();
    std::fs::write(sys_dir.join("plat_pragma_macro.h"), "_Pragma(OUTER_PRAGMA_STR)\n").unwrap();
    std::fs::write(
        sys_dir.join("plat_pragma_lit_push.h"),
        "_Pragma(\"push_macro(\\\"UINT32_MAX\\\")\")\n",
    )
    .unwrap();
    std::fs::write(sys_dir.join("plat_pragma_unparsed.h"), "_Pragma(\"push_macro(UNPARSED)\")\n")
        .unwrap();
    std::fs::write(sys_dir.join("plat_define_pragma.h"), "#define H(x) _Pragma(x)\n").unwrap();
    std::fs::write(sys_dir.join("plat_define_ms_pragma.h"), "#define H __pragma(OUTER_PRAGMA)\n")
        .unwrap();
    std::fs::write(sys_dir.join("plat_ms_pragma.h"), "__pragma(OUTER_PRAGMA_STR)\n").unwrap();
    std::fs::write(sys_dir.join("plat_non_inert_dir.h"), "#pragma unknown_vendor_dir\n").unwrap();
    std::fs::write(sys_dir.join("plat_lex_err.h"), "\"unterminated\n").unwrap();
    std::fs::write(sys_dir.join("plat_missing_child.h"), "#include \"no_such_child.h\"\n").unwrap();
    std::fs::write(sys_dir.join("plat_computed_child.h"), "#include COMPUTED_HDR\n").unwrap();
    std::fs::write(sys_dir.join("plat_inc_next_child.h"), "#include_next <plat_leaf.h>\n").unwrap();
    std::fs::write(sys_dir.join("plat_nested_bad.h"), "#include \"plat_undef_u32.h\"\n").unwrap();
    std::fs::write(sys_dir.join("plat_undef_helper.h"), "#undef MY_SUF\n").unwrap();

    // Non-leaf `PlatformSystem` closure headers (grandchild recursion, cycles,
    // `#pragma once` / include-guard already-entered no-op skipping, and all
    // refusal twins).
    std::fs::write(
        sys_dir.join("plat_features.h"),
        "#ifndef _PLAT_FEATURES_H\n#define _PLAT_FEATURES_H 1\n\
         #if 0\n#include <no_such_guarded_target.h>\n#endif\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("plat_once_hdr.h"),
        "#pragma once\n#if 0\n#include <no_such_once_target.h>\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("plat_cond_once.h"),
        "#ifdef __cplusplus\n#pragma once\n#endif\n\
         #if 0\n#include <no_such_cond_once.h>\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("plat_inner_guard.h"),
        "#ifndef _PLAT_INNER_H\n#ifdef __cplusplus\n#define _PLAT_INNER_H 1\n#endif\n\
         #if 0\n#include <no_such_inner.h>\n#endif\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("plat_unguarded.h"),
        "typedef int plat_unguarded_t;\n#if 0\n#include <no_such_unguarded.h>\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("plat_partial_guard.h"),
        "#ifndef _PLAT_PARTIAL_G\n#define _PLAT_PARTIAL_G 1\n#endif\n\
         #if 0\n#include <no_such_after_partial.h>\n#endif\n",
    )
    .unwrap();
    std::fs::write(sys_dir.join("plat_stat_partial.h"), "#include <plat_partial_guard.h>\n")
        .unwrap();
    std::fs::write(sys_dir.join("plat_struct_stat.h"), "struct plat_stat_s { int x; };\n").unwrap();
    std::fs::write(sys_dir.join("plat_bits_stat.h"), "#include <plat_struct_stat.h>\n").unwrap();
    std::fs::write(
        sys_dir.join("plat_stat.h"),
        "#include <plat_features.h>\n#include <plat_bits_stat.h>\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("plat_stat_once.h"),
        "#include <plat_once_hdr.h>\n#include <plat_bits_stat.h>\n",
    )
    .unwrap();
    std::fs::write(sys_dir.join("plat_stat_cond_once.h"), "#include <plat_cond_once.h>\n").unwrap();
    std::fs::write(sys_dir.join("plat_stat_inner_guard.h"), "#include <plat_inner_guard.h>\n")
        .unwrap();
    std::fs::write(sys_dir.join("plat_stat_unguarded.h"), "#include <plat_unguarded.h>\n").unwrap();
    std::fs::write(
        sys_dir.join("plat_stat_undef_guard.h"),
        "#undef _PLAT_FEATURES_H\n#include <plat_features.h>\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("plat_stat_push_guard.h"),
        "_Pragma(\"push_macro(\\\"_PLAT_FEATURES_H\\\")\")\n#include <plat_features.h>\n",
    )
    .unwrap();
    std::fs::write(sys_dir.join("plat_cycle_a.h"), "#include <plat_cycle_b.h>\n").unwrap();
    std::fs::write(sys_dir.join("plat_cycle_b.h"), "#include <plat_cycle_a.h>\n").unwrap();
    std::fs::write(sys_dir.join("plat_gc_undef_mid.h"), "#include <plat_undef_u32.h>\n").unwrap();
    std::fs::write(sys_dir.join("plat_gc_undef_root.h"), "#include <plat_gc_undef_mid.h>\n")
        .unwrap();
    std::fs::write(sys_dir.join("plat_gc_missing_mid.h"), "#include <no_such_grandchild.h>\n")
        .unwrap();
    std::fs::write(sys_dir.join("plat_gc_missing_root.h"), "#include <plat_gc_missing_mid.h>\n")
        .unwrap();

    let isys = ["-isystem", sys_dir.to_str().unwrap()];
    let isys_win = ["-isystem", sys_dir.to_str().unwrap(), "-D_WIN32"];

    let open_plat_u64 = "\
#include <stdint.h>
#ifdef UINT64_MAX
int has64;
#endif
#ifdef _WIN32
#include <winstuff.h>
#endif
namespace n { int moved(); }
";
    let closed_plat_u64 = "\
#include <stdint.h>
#ifdef _WIN32
#include <winstuff.h>
#endif
namespace n { int moved(); }
";
    let user_fb_u64 = "\
#include <stdint.h>
#if !defined(UINT64_MAX)
#define UINT64_MAX 0xffffffffffffffffULL
#endif
#ifdef _WIN32
#include <winstuff.h>
#endif
namespace n { int moved(); }
";
    let open_u32_stdio = "\
#include <stdint.h>
#include <stdio.h>
#if !defined(UINT32_MAX)
#error missing
#endif
namespace n { int moved(); }
";
    let open_u32_with = |hdr: &str| {
        format!(
            "#include <stdint.h>\n#if !defined(UINT32_MAX)\n#error missing\n#endif\n\
             #ifdef _WIN32\n#include <{hdr}>\n#endif\nnamespace n {{ int moved(); }}\n"
        )
    };

    for compat in COMPATS {
        // 1. Open platform-only `UINT64_MAX` + `<winstuff.h>`: stays charged (no A2'),
        //    and entering `<winstuff.h>` (`-D_WIN32`) answers `NonNeutral`.
        with_resolved_front_end(&dir, compat, &isys, open_plat_u64, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "UINT64_MAX",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "open u64 {compat}");
            assert!(
                !nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                "open platform-only UINT64_MAX must not assume A2_PLATFORM: {nev:?}"
            );
            let arms = nev.assumed_observed_arms.known().unwrap();
            assert!(
                arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text == "#include <winstuff.h>"
                )),
                "open platform-only UINT64_MAX must keep SkippedInclude(<winstuff.h>): {arms:?}"
            );
        });
        with_resolved_front_end(&dir, compat, &isys_win, open_plat_u64, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "UINT64_MAX",
                &PlacementOptions::with_a6(),
            );
            assert!(
                matches!(nev.verdict, ExternalMacroNeutrality::NonNeutral(_)),
                "-D_WIN32 open platform-only UINT64_MAX must be NonNeutral: {nev:?}"
            );
        });

        // 2. Closed platform-only control (A2'(ii)) and user-fallback control (A2'(i)):
        //    both exempt `<winstuff.h>` and record `A2_PLATFORM`.
        for (label, src) in [("closed_plat", closed_plat_u64), ("user_fallback", user_fb_u64)] {
            with_resolved_front_end(&dir, compat, &isys, src, |u| {
                let nev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "UINT64_MAX",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{label} {compat}");
                assert!(
                    nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                    "{label} {compat} must record A2_PLATFORM: {nev:?}"
                );
                let arms = nev.assumed_observed_arms.known().unwrap();
                assert!(
                    arms.iter().all(|a| !matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text == "#include <winstuff.h>"
                    )),
                    "{label} {compat} must exempt <winstuff.h>: {arms:?}"
                );
            });
        }

        // 3. Open `UINT32_MAX` + clean `<stdarg.h>` leaf headers (via `<stdio.h>`)
        //    and hermetic leaf `<plat_leaf.h>`: exempted by transitive-closure proof
        //    with NO `A2_PLATFORM` assumption.
        with_resolved_front_end(&dir, compat, &[], open_u32_stdio, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "UINT32_MAX",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "stdio u32 {compat}");
            assert!(
                !nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                "closure proof must not assume A2_PLATFORM: {nev:?}"
            );
            let arms = nev.assumed_observed_arms.known().unwrap();
            assert!(
                arms.iter().all(|a| !matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text.contains("__stdarg_")
                )),
                "open UINT32_MAX must exempt clean <__stdarg_*.h> leaf headers: {arms:?}"
            );
        });
        let leaf_src = open_u32_with("plat_leaf.h");
        with_resolved_front_end(&dir, compat, &isys, &leaf_src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "UINT32_MAX",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "leaf {compat}");
            assert!(
                !nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                "leaf closure must not assume A2_PLATFORM: {nev:?}"
            );
            let arms = nev.assumed_observed_arms.known().unwrap();
            assert!(
                arms.iter().all(|a| !matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text == "#include <plat_leaf.h>"
                )),
                "clean leaf header must be exempt via closure: {arms:?}"
            );
        });

        // 4. Open `UINT32_MAX` + skipped headers with `#undef UINT32_MAX`,
        //    non-literal `_Pragma`, `_Pragma("push_macro(\"UINT32_MAX\")")`,
        //    unparsed `push_macro`, `#define` body `_Pragma`/`__pragma`,
        //    running `__pragma`, non-inert `#pragma`, lex error, unresolvable
        //    / computed / platform-system child includes, or a nested child
        //    header touching `UINT32_MAX` MUST stay charged with no A2'.
        for hdr in [
            "plat_undef_u32.h",
            "plat_pragma_str.h",
            "plat_pragma_macro.h",
            "plat_pragma_lit_push.h",
            "plat_pragma_unparsed.h",
            "plat_define_pragma.h",
            "plat_define_ms_pragma.h",
            "plat_ms_pragma.h",
            "plat_non_inert_dir.h",
            "plat_lex_err.h",
            "plat_missing_child.h",
            "plat_computed_child.h",
            "plat_inc_next_child.h",
            "plat_nested_bad.h",
            "plat_gc_undef_root.h",
            "plat_gc_missing_root.h",
        ] {
            let src = open_u32_with(hdr);
            let expected_inc = format!("#include <{hdr}>");
            with_resolved_front_end(&dir, compat, &isys, &src, |u| {
                let nev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "UINT32_MAX",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{hdr} {compat}");
                assert!(
                    !nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                    "{hdr} {compat} must not assume A2_PLATFORM: {nev:?}"
                );
                let arms = nev.assumed_observed_arms.known().unwrap();
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text == &expected_inc
                    )),
                    "{hdr} {compat} must stay charged: {arms:?}"
                );
            });
        }

        // 5. Numeric-fallback macro whose live body calls a suffix helper
        //    (`MY_SUF(1)`): a skipped platform header touching `MY_SUF` (not
        //    `MY_LIM`) MUST stay charged by transitive-closure watched names.
        let helper_src = "\
#define MY_SUF(x) x##U
#define MY_LIM MY_SUF(1)
#if !defined(MY_LIM)
#define MY_LIM 1U
#endif
#ifdef _WIN32
#include <plat_undef_helper.h>
#endif
namespace n { int moved(); }
";
        with_resolved_front_end(&dir, compat, &isys, helper_src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "MY_LIM",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "helper {compat}");
            assert!(
                !nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                "helper closure must not assume A2_PLATFORM: {nev:?}"
            );
            let arms = nev.assumed_observed_arms.known().unwrap();
            assert!(
                arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text == "#include <plat_undef_helper.h>"
                )),
                "skipped header undefing suffix helper MY_SUF must stay charged: {arms:?}"
            );
        });

        // 6. Non-leaf `PlatformSystem` closures (grandchild recursion, cycles,
        //    real `<sys/stat.h>`, and already-entered `#pragma once` / include-
        //    guard no-op skipping) exempt with ZERO `A2_PLATFORM`.
        let nonleaf_guarded_src = "\
#include <stdint.h>
#include <plat_features.h>
#if !defined(UINT32_MAX)
#error missing
#endif
#ifdef _WIN32
#include <plat_stat.h>
#endif
namespace n { int moved(); }
";
        let nonleaf_once_src = "\
#include <stdint.h>
#include <plat_once_hdr.h>
#if !defined(UINT32_MAX)
#error missing
#endif
#ifdef _WIN32
#include <plat_stat_once.h>
#endif
namespace n { int moved(); }
";
        let real_sys_stat_src = "\
#include <stdint.h>
#if !defined(UINT32_MAX)
#error missing
#endif
#ifdef HAVE_SYS_STAT_H
#include <sys/stat.h>
#endif
namespace n { int moved(); }
";
        let cycle_src = open_u32_with("plat_cycle_a.h");
        for (label, flags, src, skipped_inc) in [
            ("nonleaf_guarded", isys.as_slice(), nonleaf_guarded_src, "#include <plat_stat.h>"),
            ("nonleaf_once", isys.as_slice(), nonleaf_once_src, "#include <plat_stat_once.h>"),
            ("real_sys_stat", [].as_slice(), real_sys_stat_src, "#include <sys/stat.h>"),
            ("cycle", isys.as_slice(), cycle_src.as_str(), "#include <plat_cycle_a.h>"),
        ] {
            with_resolved_front_end(&dir, compat, flags, src, |u| {
                let nev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "UINT32_MAX",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{label} {compat}");
                assert!(
                    !nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                    "{label} {compat} closure must not assume A2_PLATFORM: {nev:?}"
                );
                let arms = nev.assumed_observed_arms.known().unwrap();
                assert!(
                    arms.iter().all(|a| !matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text == skipped_inc
                    )),
                    "{label} {compat} must exempt {skipped_inc} via transitive closure: {arms:?}"
                );
            });
        }

        // 7. Already-entered child refusal twins: unguarded entered child,
        //    guard `#undef`'d live or in a skipped arm, guard `push_macro`'d
        //    live, guard `#undef`'d or `push_macro`'d inside the skipped header
        //    itself, guarded/`#pragma once` child entered only AFTER the
        //    skipped include, conditional `#pragma once`, guard `#define` in an
        //    inner conditional, and `-D`-predefined guard MUST all keep the
        //    skipped include charged with no A2'.
        let unguarded_src = "\
#include <stdint.h>
#include <plat_unguarded.h>
#if !defined(UINT32_MAX)
#error missing
#endif
#ifdef _WIN32
#include <plat_stat_unguarded.h>
#endif
namespace n { int moved(); }
";
        let partial_guard_src = "\
#include <stdint.h>
#include <plat_partial_guard.h>
#if !defined(UINT32_MAX)
#error missing
#endif
#ifdef _WIN32
#include <plat_stat_partial.h>
#endif
namespace n { int moved(); }
";
        let guard_live_undef_src = "\
#include <stdint.h>
#include <plat_features.h>
#undef _PLAT_FEATURES_H
#if !defined(UINT32_MAX)
#error missing
#endif
#ifdef _WIN32
#include <plat_stat.h>
#endif
namespace n { int moved(); }
";
        let guard_live_push_src = "\
#include <stdint.h>
#include <plat_features.h>
#pragma push_macro(\"_PLAT_FEATURES_H\")
#if !defined(UINT32_MAX)
#error missing
#endif
#ifdef _WIN32
#include <plat_stat.h>
#endif
namespace n { int moved(); }
";
        let guard_skipped_undef_src = "\
#include <stdint.h>
#include <plat_features.h>
#ifdef NEVER
#undef _PLAT_FEATURES_H
#endif
#if !defined(UINT32_MAX)
#error missing
#endif
#ifdef _WIN32
#include <plat_stat.h>
#endif
namespace n { int moved(); }
";
        let guard_undef_in_closure_src = "\
#include <stdint.h>
#include <plat_features.h>
#if !defined(UINT32_MAX)
#error missing
#endif
#ifdef _WIN32
#include <plat_stat_undef_guard.h>
#endif
namespace n { int moved(); }
";
        let guard_push_in_closure_src = "\
#include <stdint.h>
#include <plat_features.h>
#if !defined(UINT32_MAX)
#error missing
#endif
#ifdef _WIN32
#include <plat_stat_push_guard.h>
#endif
namespace n { int moved(); }
";
        let guard_entered_after_src = "\
#include <stdint.h>
#if !defined(UINT32_MAX)
#error missing
#endif
#ifdef _WIN32
#include <plat_stat.h>
#endif
#include <plat_features.h>
namespace n { int moved(); }
";
        let once_entered_after_src = "\
#include <stdint.h>
#if !defined(UINT32_MAX)
#error missing
#endif
#ifdef _WIN32
#include <plat_stat_once.h>
#endif
#include <plat_once_hdr.h>
namespace n { int moved(); }
";
        let cond_once_src = "\
#include <stdint.h>
#include <plat_cond_once.h>
#if !defined(UINT32_MAX)
#error missing
#endif
#ifdef _WIN32
#include <plat_stat_cond_once.h>
#endif
namespace n { int moved(); }
";
        let inner_guard_def_src = "\
#include <stdint.h>
#include <plat_inner_guard.h>
#if !defined(UINT32_MAX)
#error missing
#endif
#ifdef _WIN32
#include <plat_stat_inner_guard.h>
#endif
namespace n { int moved(); }
";
        let isys_cmd_guard = ["-isystem", sys_dir.to_str().unwrap(), "-D_PLAT_FEATURES_H=1"];
        for (label, flags, src, skipped_inc) in [
            (
                "unguarded_entered",
                isys.as_slice(),
                unguarded_src,
                "#include <plat_stat_unguarded.h>",
            ),
            (
                "partial_guard_entered",
                isys.as_slice(),
                partial_guard_src,
                "#include <plat_stat_partial.h>",
            ),
            ("guard_live_undef", isys.as_slice(), guard_live_undef_src, "#include <plat_stat.h>"),
            ("guard_live_push", isys.as_slice(), guard_live_push_src, "#include <plat_stat.h>"),
            (
                "guard_skipped_undef",
                isys.as_slice(),
                guard_skipped_undef_src,
                "#include <plat_stat.h>",
            ),
            (
                "guard_undef_in_closure",
                isys.as_slice(),
                guard_undef_in_closure_src,
                "#include <plat_stat_undef_guard.h>",
            ),
            (
                "guard_push_in_closure",
                isys.as_slice(),
                guard_push_in_closure_src,
                "#include <plat_stat_push_guard.h>",
            ),
            (
                "guard_entered_after",
                isys.as_slice(),
                guard_entered_after_src,
                "#include <plat_stat.h>",
            ),
            (
                "once_entered_after",
                isys.as_slice(),
                once_entered_after_src,
                "#include <plat_stat_once.h>",
            ),
            ("cond_once", isys.as_slice(), cond_once_src, "#include <plat_stat_cond_once.h>"),
            (
                "inner_guard_def",
                isys.as_slice(),
                inner_guard_def_src,
                "#include <plat_stat_inner_guard.h>",
            ),
            (
                "cmdline_guard_def",
                isys_cmd_guard.as_slice(),
                nonleaf_guarded_src,
                "#include <plat_stat.h>",
            ),
        ] {
            with_resolved_front_end(&dir, compat, flags, src, |u| {
                let nev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "UINT32_MAX",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{label} {compat}");
                assert!(
                    !nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                    "{label} {compat} must not assume A2_PLATFORM: {nev:?}"
                );
                let arms = nev.assumed_observed_arms.known().unwrap();
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text == skipped_inc
                    )),
                    "{label} {compat} must keep {skipped_inc} charged: {arms:?}"
                );
            });
        }
    }
}

/// Under A6, a conditional `#ifndef`-guarded feature-test/0 wrapper keeps its
/// operand out of `E` while consistently charging the `#ifndef` guard's untaken
/// implicit `#else` arm in BOTH placement and neutrality; under A6 OFF, the
/// operand remains open.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5380_conditional_feature_test_wrapper_a6_charges_guard_arm() {
    let dir = scratch::scratch("wp5380-cond-ft-wrapper");
    let sys_dir = dir.join("sd");
    std::fs::create_dir(&sys_dir).unwrap();
    std::fs::write(sys_dir.join("winstuff.h"), "#define nodiscard extern \"C\" {\n").unwrap();
    std::fs::write(dir.join("evil_wrapper.h"), "#define MY_HAS_CPP_ATTR(x) 0\n").unwrap();
    let isys = ["-isystem", sys_dir.to_str().unwrap()];

    let src = "\
#ifndef MY_HAS_CPP_ATTR
#if defined(__cplusplus) && defined(__has_cpp_attribute)
#define MY_HAS_CPP_ATTR(x) __has_cpp_attribute(x)
#else
#define MY_HAS_CPP_ATTR(x) 0
#endif
#endif
#if MY_HAS_CPP_ATTR(nodiscard) >= 201907L
#define MY_NODISCARD [[nodiscard]]
#else
#define MY_NODISCARD
#endif
#ifdef _WIN32
#include <winstuff.h>
#endif
namespace n { struct S { [[nodiscard]] bool empty() const { return false; } }; int moved(); }
";

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &isys, src, |u| {
            let cut = u32::try_from(before(src, "int moved();")).unwrap();
            // A6 OFF: operand remains open so strict placement refuses without A5.
            assert!(
                placement_admissible_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    u.main,
                    cut,
                    &PlacementOptions::off()
                )
                .is_err(),
                "{compat} A6 OFF must keep nodiscard open"
            );

            // A6 ON: placement certifies WITHOUT needing A5=nodiscard and
            // explicitly charges the `#ifndef MY_HAS_CPP_ATTR` untaken arm.
            let ev = placement_admissible_with_options(
                u.ast,
                u.sm,
                u.pp,
                u.main,
                cut,
                &PlacementOptions::with_a6(),
            )
            .unwrap();
            assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::None, "{compat}: {ev:?}");
            let p_arms = ev.assumed_observed_arms.known().unwrap();
            assert!(
                p_arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::ConditionalArm { condition_text, .. }
                        if condition_text == "implicit #else"
                )),
                "{compat} placement must charge #ifndef MY_HAS_CPP_ATTR implicit #else: {p_arms:?}"
            );

            // Neutrality with A6 ON: exempts `<winstuff.h>` under A2' AND
            // charges the exact same `#ifndef MY_HAS_CPP_ATTR` untaken arm!
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "nodiscard",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {nev:?}");
            assert!(
                nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                "{compat} neutrality must record A2_PLATFORM: {nev:?}"
            );
            assert!(
                nev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS),
                "{compat} neutrality must record A6: {nev:?}"
            );
            let n_arms = nev.assumed_observed_arms.known().unwrap();
            assert!(
                n_arms.iter().all(|a| !matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text == "#include <winstuff.h>"
                )),
                "{compat} neutrality must exempt <winstuff.h>: {n_arms:?}"
            );
            assert!(
                n_arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::ConditionalArm { condition_text, .. }
                        if condition_text == "implicit #else"
                )),
                "{compat} neutrality must charge #ifndef MY_HAS_CPP_ATTR implicit #else: {n_arms:?}"
            );
        });

        // A live user macro referencing a wrapper-exempted operand in its body
        // (`#define STOP (nodiscard + 1)`) must ALSO carry the `#ifndef` guard
        // arm alongside `A2_PLATFORM` when exempting `<winstuff.h>`.
        let body_operand_src = format!("{src}#define STOP (nodiscard + 1)\n");
        with_resolved_front_end(&dir, compat, &isys, &body_operand_src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "STOP",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "body {compat}: {nev:?}");
            assert!(
                nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                "body {compat} must record A2_PLATFORM: {nev:?}"
            );
            let n_arms = nev.assumed_observed_arms.known().unwrap();
            assert!(
                n_arms.iter().all(|a| !matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text == "#include <winstuff.h>"
                )),
                "body {compat} must exempt <winstuff.h>: {n_arms:?}"
            );
            assert!(
                n_arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::ConditionalArm { condition_text, .. }
                        if condition_text == "implicit #else"
                )),
                "body {compat} must charge #ifndef MY_HAS_CPP_ATTR implicit #else: {n_arms:?}"
            );
        });

        // With an unread opaque skipped `#include` and the `#ifndef` wrapper
        // both AFTER the cut in the main file (so neither Rule E nor any prior
        // closed chain touches the opaque include), placement still certifies
        // under A6 while charging BOTH the `#ifndef` guard arm AND the unread
        // skipped include via the wrapper's guard deps.
        let with_unread = "\
namespace n { struct S { [[nodiscard]] bool empty() const { return false; } }; int moved(); }
#ifndef MY_HAS_CPP_ATTR
#if defined(__cplusplus) && defined(__has_cpp_attribute)
#define MY_HAS_CPP_ATTR(x) __has_cpp_attribute(x)
#else
#define MY_HAS_CPP_ATTR(x) 0
#endif
#endif
#if MY_HAS_CPP_ATTR(nodiscard) >= 201907L
#endif
#ifdef ALT_HDR
#include OPAQUE_HDR
#endif
";
        with_resolved_front_end(&dir, compat, &isys, with_unread, |u| {
            let cut = u32::try_from(before(with_unread, "int moved();")).unwrap();
            let ev = placement_admissible_with_options(
                u.ast,
                u.sm,
                u.pp,
                u.main,
                cut,
                &PlacementOptions::with_a6(),
            )
            .unwrap();
            let p_arms = ev.assumed_observed_arms.known().unwrap();
            assert!(
                p_arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::ConditionalArm { condition_text, .. }
                        if condition_text == "implicit #else"
                )),
                "{compat} unread twin must charge implicit #else: {p_arms:?}"
            );
            assert!(
                p_arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text == "#include OPAQUE_HDR"
                )),
                "{compat} unread twin must charge unread skipped include: {p_arms:?}"
            );
        });

        // Skipped transitive re-inclusion of the wrapper's own verified header
        // (e.g. a skipped platform header that also `#include`s `wrapper_hdr.h`)
        // still keeps the operand out of `E` while retaining the skipped user
        // header receipt.
        let wrapper_hdr = "\
#ifndef WRAPPER_HDR_H
#define WRAPPER_HDR_H
#ifndef MY_HAS_CPP_ATTR
#if defined(__cplusplus) && defined(__has_cpp_attribute)
#define MY_HAS_CPP_ATTR(x) __has_cpp_attribute(x)
#else
#define MY_HAS_CPP_ATTR(x) 0
#endif
#endif
#if MY_HAS_CPP_ATTR(nodiscard) >= 201907L
#define MY_NODISCARD [[nodiscard]]
#else
#define MY_NODISCARD
#endif
#endif
";
        std::fs::write(dir.join("wrapper_hdr.h"), wrapper_hdr).unwrap();
        std::fs::write(dir.join("win_reinc.h"), "#include \"wrapper_hdr.h\"\n").unwrap();
        let reinc_src = "\
#include \"wrapper_hdr.h\"
#ifdef _WIN32
#include \"win_reinc.h\"
#include <winstuff.h>
#endif
";
        with_resolved_front_end(&dir, compat, &isys, reinc_src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "nodiscard",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {nev:?}");
            assert!(
                nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                "{compat} skipped re-inclusion of wrapper header must keep A2_PLATFORM: {nev:?}"
            );
            let n_arms = nev.assumed_observed_arms.known().unwrap();
            assert!(
                n_arms.iter().all(|a| !matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text == "#include <winstuff.h>"
                )),
                "{compat} must exempt <winstuff.h>: {n_arms:?}"
            );
            assert!(
                n_arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text == "#include \"win_reinc.h\""
                )),
                "{compat} must retain skipped user header receipt: {n_arms:?}"
            );
        });
    }
}

/// Refused twins for conditional `#ifndef`-guarded feature-test/0 wrappers:
/// a non-`0`/non-feature-test skipped body, a command-line `-D` of the wrapper,
/// `#pragma push_macro` on the wrapper, or an inner `#if` missing `#else` MUST
/// keep the operand open and retain `SkippedInclude(<winstuff.h>)` with no A2'.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5380_conditional_feature_test_wrapper_refused_twins() {
    let dir = scratch::scratch("wp5380-cond-ft-refused");
    let sys_dir = dir.join("sd");
    std::fs::create_dir(&sys_dir).unwrap();
    std::fs::write(sys_dir.join("winstuff.h"), "#define nodiscard extern \"C\" {\n").unwrap();
    std::fs::write(dir.join("evil_wrapper.h"), "#define MY_HAS_CPP_ATTR(x) 0\n").unwrap();
    std::fs::write(dir.join("call_only_hdr.h"), "#if MY_HAS_CPP_ATTR(nodiscard)\n#endif\n")
        .unwrap();
    let isys = ["-isystem", sys_dir.to_str().unwrap()];
    let isys_d =
        ["-isystem", sys_dir.to_str().unwrap(), "-DMY_HAS_CPP_ATTR(x)=__has_cpp_attribute(x)"];

    let bad_skipped_src = "\
#ifndef MY_HAS_CPP_ATTR
#if defined(__cplusplus) && defined(__has_cpp_attribute)
#define MY_HAS_CPP_ATTR(x) __has_cpp_attribute(x)
#else
#define MY_HAS_CPP_ATTR(x) x
#endif
#endif
#if MY_HAS_CPP_ATTR(nodiscard) >= 201907L
int a();
#endif
#ifdef _WIN32
#include <winstuff.h>
#endif
";
    let base_src = "\
#ifndef MY_HAS_CPP_ATTR
#if defined(__cplusplus) && defined(__has_cpp_attribute)
#define MY_HAS_CPP_ATTR(x) __has_cpp_attribute(x)
#else
#define MY_HAS_CPP_ATTR(x) 0
#endif
#endif
#if MY_HAS_CPP_ATTR(nodiscard) >= 201907L
int a();
#endif
#ifdef _WIN32
#include <winstuff.h>
#endif
";
    let push_pop_src = format!(
        "#pragma push_macro(\"MY_HAS_CPP_ATTR\")\n{base_src}#pragma pop_macro(\"MY_HAS_CPP_ATTR\")\n"
    );
    let missing_else_src = "\
#ifndef MY_HAS_CPP_ATTR
#if defined(__cplusplus) && defined(__has_cpp_attribute)
#define MY_HAS_CPP_ATTR(x) __has_cpp_attribute(x)
#endif
#endif
#if MY_HAS_CPP_ATTR(nodiscard) >= 201907L
int a();
#endif
#ifdef _WIN32
#include <winstuff.h>
#endif
";

    let distinct_skipped_hdr_src =
        format!("{base_src}#ifdef ALT\n#include \"evil_wrapper.h\"\n#endif\n");
    let live_undef_after_src = format!("{base_src}#undef MY_HAS_CPP_ATTR\n");
    let empty_elif_arm_src = "\
#ifndef MY_HAS_CPP_ATTR
#if defined(__cplusplus) && defined(__has_cpp_attribute)
#define MY_HAS_CPP_ATTR(x) __has_cpp_attribute(x)
#elif defined(EMPTY_ARM)
#else
#define MY_HAS_CPP_ATTR(x) 0
#endif
#endif
#if MY_HAS_CPP_ATTR(nodiscard) >= 201907L
int a();
#endif
#ifdef _WIN32
#include <winstuff.h>
#endif
";
    let call_before_guard_src =
        format!("#ifdef NEVER\n#if MY_HAS_CPP_ATTR(nodiscard)\n#endif\n#endif\n{base_src}");
    let call_in_distinct_skipped_hdr_src =
        format!("{base_src}#ifdef ALT\n#include \"call_only_hdr.h\"\n#endif\n");

    for compat in COMPATS {
        for (label, flags, src) in [
            ("bad_skipped_body", isys.as_slice(), bad_skipped_src),
            ("cmdline_define", isys_d.as_slice(), base_src),
            ("push_macro", isys.as_slice(), push_pop_src.as_str()),
            ("missing_inner_else", isys.as_slice(), missing_else_src),
            ("distinct_skipped_hdr", isys.as_slice(), distinct_skipped_hdr_src.as_str()),
            ("live_undef_after", isys.as_slice(), live_undef_after_src.as_str()),
            ("empty_elif_arm", isys.as_slice(), empty_elif_arm_src),
            ("call_before_guard", isys.as_slice(), call_before_guard_src.as_str()),
            (
                "call_in_distinct_skipped_hdr",
                isys.as_slice(),
                call_in_distinct_skipped_hdr_src.as_str(),
            ),
        ] {
            with_resolved_front_end(&dir, compat, flags, src, |u| {
                let nev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "nodiscard",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(
                    nev.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{label} {compat}: {nev:?}"
                );
                assert!(
                    !nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                    "{label} {compat} must not assume A2_PLATFORM: {nev:?}"
                );
                let arms = nev.assumed_observed_arms.known().unwrap();
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text == "#include <winstuff.h>"
                    )),
                    "{label} {compat} must keep SkippedInclude(<winstuff.h>): {arms:?}"
                );
            });
        }
    }
}

/// Guard-skipped re-entry of an include-guarded header carrying a wrapper-
/// exempted operand must still charge the wrapper's `#ifndef` guard arm, and
/// a skipped user header expanding a macro whose body references a wrapper-
/// exempted operand must stay charged rather than silently becoming inert.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5380_guard_reentry_and_skipped_header_wrapper_receipts() {
    let dir = scratch::scratch("wp5380-guard-reentry-and-skipped-ft");
    std::fs::write(dir.join("optional_bad.h"), "namespace extra {\n").unwrap();
    let guarded_ft = "\
#ifndef GUARDED_FT_H
#define GUARDED_FT_H
[[nodiscard]] int guarded_fn();
#if defined(ALT)
#include \"optional_bad.h\"
#endif
#endif
";
    let target_reentry = "\
namespace legacy {
[[maybe_unused]] int move();
#ifdef ALT_LOCAL
#define LOCAL_HELPER namespace bogus {
#else
#define LOCAL_HELPER
#endif
LOCAL_HELPER
#include \"guarded_ft.h\"
int stay();
}
";
    std::fs::write(dir.join("guarded_ft.h"), guarded_ft).unwrap();
    std::fs::write(dir.join("target_reentry.h"), target_reentry).unwrap();

    let reentry_main = "\
#ifndef MY_HAS_CPP_ATTR
#if defined(__cplusplus) && defined(__has_cpp_attribute)
#define MY_HAS_CPP_ATTR(x) __has_cpp_attribute(x)
#else
#define MY_HAS_CPP_ATTR(x) 0
#endif
#endif
#if MY_HAS_CPP_ATTR(nodiscard) >= 201907L
#endif
#ifndef MY_HAS_CPP_ATTR_2
#if defined(__cplusplus) && defined(__has_cpp_attribute)
#define MY_HAS_CPP_ATTR_2(x) __has_cpp_attribute(x)
#else
#define MY_HAS_CPP_ATTR_2(x) 0
#endif
#endif
#if MY_HAS_CPP_ATTR_2(maybe_unused) >= 201603L
#endif
#include \"guarded_ft.h\"
#include \"target_reentry.h\"
";

    let skip_user = "struct SkippedS { USE_ND bool empty() const { return false; } };\n";
    std::fs::write(dir.join("skip_user.h"), skip_user).unwrap();
    let skipped_macro_main = "\
#ifndef MY_HAS_CPP_ATTR
#if defined(__cplusplus) && defined(__has_cpp_attribute)
#define MY_HAS_CPP_ATTR(x) __has_cpp_attribute(x)
#else
#define MY_HAS_CPP_ATTR(x) 0
#endif
#endif
#if MY_HAS_CPP_ATTR(nodiscard) >= 201907L
#endif
#define USE_ND [[nodiscard]]
#ifdef NEVER
#include \"skip_user.h\"
#endif
namespace n { struct LiveS { [[nodiscard]] bool ok() const { return true; } }; int moved(); }
";

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &["-UALT"], reentry_main, |u| {
            let tf = u.file("target_reentry.h");
            let legacy = u.ns("legacy");
            let cut = u32::try_from(before(target_reentry, "int stay();")).unwrap();
            let ev = kiln_driver::placement_admissible_in_with_options(
                u.ast,
                u.sm,
                u.pp,
                tf,
                cut,
                legacy,
                &PlacementOptions::with_a6(),
            )
            .unwrap();
            assert!(
                ev.assumptions.contains(PlacementAssumptions::A4_GUARD_REENTRY),
                "reentry {compat} must use A4_GUARD_REENTRY: {ev:?}"
            );
            let arms = ev.assumed_observed_arms.known().unwrap();
            let implicit_elses = arms
                .iter()
                .filter(|a| {
                    matches!(
                        a,
                        WaivedArmTarget::ConditionalArm { condition_text, .. }
                            if condition_text == "implicit #else"
                    )
                })
                .count();
            assert_eq!(
                implicit_elses, 2,
                "reentry {compat} must charge BOTH #ifndef MY_HAS_CPP_ATTR (via guarded_ft.h) and #ifndef MY_HAS_CPP_ATTR_2 implicit #else: {ev:?}"
            );
        });

        with_resolved_front_end(&dir, compat, &[], skipped_macro_main, |u| {
            let cut = u32::try_from(before(skipped_macro_main, "int moved();")).unwrap();
            for (label, opts) in [
                ("a6_only", PlacementOptions::with_a6()),
                (
                    "a5_a6",
                    PlacementOptions::with_a5_allowlist(["OTHER_A5"])
                        .with_a6_observed_configurations(true),
                ),
            ] {
                let ev = placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &opts)
                    .unwrap();
                let arms = ev
                    .assumed_observed_arms
                    .known()
                    .unwrap_or_else(|| panic!("{label} {compat} expected Known arms: {ev:?}"));
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text == "#include \"skip_user.h\""
                    )),
                    "skipped user header expanding wrapper-exempted macro ({label} {compat}) must stay charged: {arms:?}"
                );
            }
        });
    }
}

/// Live-vs-skipped pairs for `<stdarg.h>` sub-headers and `<sys/stat.h>`:
/// when skipped, A2' exempts the angled platform include and records
/// `A2_PLATFORM`; when entered live, the verdict comes from the entered header
/// content with no skipped-include A2' exemption for that header.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5380_live_vs_skipped_stdarg_and_sys_stat_pairs() {
    let dir = scratch::scratch("wp5380-live-vs-skipped");
    let sys_dir = dir.join("sd");
    std::fs::create_dir(&sys_dir).unwrap();
    std::fs::write(sys_dir.join("plat_benign.h"), "int plat_benign_fn();\n").unwrap();
    std::fs::write(sys_dir.join("plat_scope.h"), "#define BAD extern \"C\" {\n").unwrap();
    let isys = ["-isystem", sys_dir.to_str().unwrap()];

    // Pair 1: `<stdarg.h>` skipped sub-headers (`<stdio.h>` only) vs live `<stdarg.h>`.
    let stdarg_skipped = "#include <stdio.h>\n#define STOP __builtin_unreachable()\n";
    let stdarg_live = "#include <stdarg.h>\n#define STOP __builtin_unreachable()\n";
    // Pair 2: `<sys/stat.h>` skipped vs entered live, plus hermetic `-isystem` live vs skipped.
    let stat_skipped =
        "#if 0\n#include <sys/stat.h>\n#endif\n#define STOP __builtin_unreachable()\n";
    let stat_live = "#include <sys/stat.h>\n#define STOP __builtin_unreachable()\n";
    let hermetic_skipped =
        "#if 0\n#include <plat_benign.h>\n#endif\n#define STOP __builtin_unreachable()\n";
    let hermetic_live_benign = "#include <plat_benign.h>\n#define STOP __builtin_unreachable()\n";
    let hermetic_live_scope = "#include <plat_scope.h>\n";

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &[], stdarg_skipped, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "STOP",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            assert!(
                nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                "{compat}: {nev:?}"
            );
            if let Some(arms) = nev.assumed_observed_arms.known() {
                assert!(
                    arms.iter().all(|a| !matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text.contains("__stdarg_")
                    )),
                    "{compat} skipped <stdarg.h> sub-headers must be A2'-exempt: {arms:?}"
                );
            }
        });
        with_resolved_front_end(&dir, compat, &[], stdarg_live, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "STOP",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            if let Some(arms) = nev.assumed_observed_arms.known() {
                assert!(
                    arms.iter().all(|a| !matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text.contains("__stdarg_")
                    )),
                    "{compat} live <stdarg.h> has no skipped __stdarg_ arms: {arms:?}"
                );
            }
        });

        with_resolved_front_end(&dir, compat, &[], stat_skipped, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "STOP",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            assert_eq!(nev.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
            assert_eq!(nev.assumptions, PlacementAssumptions::A2_PLATFORM, "{compat}");
        });
        with_resolved_front_end(&dir, compat, &[], stat_live, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "STOP",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            if let Some(arms) = nev.assumed_observed_arms.known() {
                assert!(
                    arms.iter().all(|a| !matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text.contains("sys/stat.h")
                    )),
                    "{compat} live <sys/stat.h> must not appear as SkippedInclude: {arms:?}"
                );
            }
        });

        with_resolved_front_end(&dir, compat, &isys, hermetic_skipped, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "STOP",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            assert_eq!(nev.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
            assert_eq!(nev.assumptions, PlacementAssumptions::A2_PLATFORM, "{compat}");
        });
        with_resolved_front_end(&dir, compat, &isys, hermetic_live_benign, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "STOP",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            assert_eq!(nev.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
            assert_eq!(nev.assumptions, PlacementAssumptions::NONE, "{compat}");
        });
        with_resolved_front_end(&dir, compat, &isys, hermetic_live_scope, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "BAD",
                &PlacementOptions::with_a6(),
            );
            assert!(
                matches!(nev.verdict, ExternalMacroNeutrality::NonNeutral(_)),
                "{compat} live entered platform header defining BAD must be NonNeutral: {nev:?}"
            );
            assert_eq!(nev.assumptions, PlacementAssumptions::NONE, "{compat}");
        });
    }
}

/// When the unit's configuration-scope open-name set falls closed (`None`, e.g.
/// because of `#define HASX defined(SOMETHING)` used in `#if HASX`), A2'(ii)
/// must fail closed (`is_open() == Some(false)`) and keep a skipped platform
/// header that redefines `UINT64_MAX` charged with no `A2_PLATFORM`.
#[test]
fn wp5380_stdint_fail_closed_open_names_keeps_skipped_platform_include() {
    let dir = scratch::scratch("wp5380-stdint-fail-closed-open");
    let sys_dir = dir.join("sd");
    std::fs::create_dir_all(&sys_dir).unwrap();
    std::fs::write(
        sys_dir.join("winstuff.h"),
        "#undef UINT64_MAX\n#define UINT64_MAX extern \"C\" {\n",
    )
    .unwrap();
    let sys_arg = sys_dir.to_string_lossy().into_owned();
    let isys = ["-isystem", sys_arg.as_str()];
    let isys_win = ["-isystem", sys_arg.as_str(), "-D_WIN32"];
    let src = "\
#include <stdint.h>
#define HASX defined(SOMETHING)
#if HASX
int x;
#endif
#ifdef UINT64_MAX
int has64;
#endif
#ifdef _WIN32
#include <winstuff.h>
#endif
namespace n { int moved(); }
";

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &isys, src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "UINT64_MAX",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            assert!(
                !nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                "{compat} fail-closed open_names must not assume A2_PLATFORM: {nev:?}"
            );
            assert_eq!(
                nev.assumptions,
                PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                "{compat}"
            );
            let arms = nev.assumed_observed_arms.known().unwrap();
            assert!(
                arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text == "#include <winstuff.h>"
                )),
                "{compat} fail-closed open_names must keep <winstuff.h> charged: {arms:?}"
            );
        });

        // Soundness witness: with `-D_WIN32`, `<winstuff.h>` is live and makes
        // `UINT64_MAX` NonNeutral.
        with_resolved_front_end(&dir, compat, &isys_win, src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "UINT64_MAX",
                &PlacementOptions::with_a6(),
            );
            assert!(
                matches!(nev.verdict, ExternalMacroNeutrality::NonNeutral(_)),
                "{compat} -D_WIN32 must be NonNeutral: {nev:?}"
            );
        });
    }
}

/// When `<stdint.h>` is pulled in through `#import` rather than an ordinary
/// `#include` chain, `is_audited_platform_stdint_macro` must reject it via
/// `!ordinary_file` and fall back to the transitive-closure check rather than
/// granting A2'.
#[test]
fn wp5380_stdint_import_included_keeps_skipped_platform_include() {
    let dir = scratch::scratch("wp5380-stdint-import-inc");
    let sys_dir = dir.join("sd");
    std::fs::create_dir_all(&sys_dir).unwrap();
    std::fs::write(sys_dir.join("stdint.h"), "#define UINT64_MAX 18446744073709551615ULL\n")
        .unwrap();
    std::fs::write(sys_dir.join("plat_missing_child.h"), "#include <no_such_child.h>\n").unwrap();

    let sys_arg = sys_dir.to_string_lossy().into_owned();
    let args = ["-isystem", sys_arg.as_str()];
    let src = "\
#import <stdint.h>
#if !defined(UINT64_MAX)
#define UINT64_MAX 0xffffffffffffffffULL
#endif
#ifdef _WIN32
#include <plat_missing_child.h>
#endif
namespace n { int moved(); }
";

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &args, src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "UINT64_MAX",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            assert!(
                !nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                "{compat} #import <stdint.h> must not assume A2_PLATFORM: {nev:?}"
            );
            let arms = nev.assumed_observed_arms.known().unwrap();
            assert!(
                arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text == "#include <plat_missing_child.h>"
                )),
                "{compat} #import <stdint.h> must keep <plat_missing_child.h> charged: {arms:?}"
            );
        });
    }
}

/// Two skipped `#include <plat_stat.h>` sites straddling the live entry of
/// guarded `<plat_features.h>` must get distinct closure verdicts: the earlier
/// site cannot treat `<plat_features.h>` as an already-entered no-op and stays
/// charged, while the later site exempts `<plat_stat.h>`. Repeated queries in
/// the same unit must return identical evidence from the cached closure state.
#[test]
fn wp5380_stdint_closure_noop_epoch_straddling_and_repeat_stability() {
    let dir = scratch::scratch("wp5380-stdint-closure-epoch");
    let sys_dir = dir.join("sd");
    std::fs::create_dir_all(&sys_dir).unwrap();
    std::fs::write(
        sys_dir.join("plat_features.h"),
        "\
#ifndef _PLAT_FEAT_H
#define _PLAT_FEAT_H 1
#ifdef NEVER_SET
#include <no_such_feature_child.h>
#endif
#endif
",
    )
    .unwrap();
    std::fs::write(sys_dir.join("plat_stat.h"), "#include <plat_features.h>\n").unwrap();

    let sys_arg = sys_dir.to_string_lossy().into_owned();
    let isys = ["-isystem", sys_arg.as_str()];
    let src = "\
#include <stdint.h>
#ifdef UINT32_MAX
int has32;
#endif
#ifdef SITE_BEFORE
#include <plat_stat.h>
#endif
#include <plat_features.h>
#ifdef SITE_AFTER
#include <plat_stat.h>
#endif
namespace n { int moved(); }
";
    let feat_inc_off = u32::try_from(before(src, "#include <plat_features.h>")).unwrap();

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &isys, src, |u| {
            let first = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "UINT32_MAX",
                &PlacementOptions::with_a6(),
            );
            let second = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "UINT32_MAX",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(first, second, "{compat} repeated cached query must match exactly");
            assert_eq!(first.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            assert!(
                !first.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                "{compat} closure must not assume A2_PLATFORM: {first:?}"
            );
            let arms = first.assumed_observed_arms.known().unwrap();
            let stat_sites: Vec<(u32, u32)> = arms
                .iter()
                .filter_map(|a| match a {
                    WaivedArmTarget::SkippedInclude { include_text, byte_range, .. }
                        if include_text == "#include <plat_stat.h>" =>
                    {
                        Some(*byte_range)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(
                stat_sites.len(),
                1,
                "{compat} expected only SITE_BEFORE charged and SITE_AFTER exempt: {arms:?}"
            );
            assert!(
                stat_sites[0].0 < feat_inc_off,
                "{compat} charged <plat_stat.h> site must be before <plat_features.h>: {stat_sites:?}"
            );
        });
    }
}

/// An unreadable (non-UTF-8) child inside a skipped platform header closure
/// must fail closed both on the first query (which transitions the cached edge
/// from `Unloaded` to `Failed`) and on subsequent queries in the same unit
/// (which hit the cached `Failed` edge).
#[test]
fn wp5380_stdint_closure_unreadable_child_stays_charged_across_queries() {
    let dir = scratch::scratch("wp5380-stdint-closure-unreadable-child");
    let sys_dir = dir.join("sd");
    std::fs::create_dir_all(&sys_dir).unwrap();
    std::fs::write(sys_dir.join("top7.h"), "#include <bin7.h>\n").unwrap();
    std::fs::write(
        sys_dir.join("bin7.h"),
        b"/* \xff\xfe */\n#undef UINT64_MAX\n#define UINT64_MAX extern \"C\" {\n",
    )
    .unwrap();

    let sys_arg = sys_dir.to_string_lossy().into_owned();
    let isys = ["-isystem", sys_arg.as_str()];
    let isys_live = ["-isystem", sys_arg.as_str(), "-DX7"];
    let src = "\
#include <stdint.h>
#ifdef UINT64_MAX
int has64;
#endif
#ifdef UINT32_MAX
int has32;
#endif
#ifdef X7
#include <top7.h>
#endif
namespace n { int moved(); }
";

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &isys, src, |u| {
            for mac in ["UINT64_MAX", "UINT32_MAX"] {
                let nev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    mac,
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat} {mac}");
                assert!(
                    !nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                    "{compat} {mac} must not assume A2_PLATFORM: {nev:?}"
                );
                let arms = nev.assumed_observed_arms.known().unwrap();
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::SkippedInclude { include_text, .. }
                            if include_text == "#include <top7.h>"
                    )),
                    "{compat} {mac} must keep <top7.h> charged: {arms:?}"
                );
            }
        });

        // Soundness witness: with `-DX7`, `<bin7.h>` is entered and redefines
        // `UINT64_MAX` non-neutrally.
        with_resolved_front_end(&dir, compat, &isys_live, src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "UINT64_MAX",
                &PlacementOptions::with_a6(),
            );
            assert!(
                matches!(nev.verdict, ExternalMacroNeutrality::NonNeutral(_)),
                "{compat} -DX7 must be NonNeutral: {nev:?}"
            );
        });
    }
}

/// Quoted `#include "c.h"` inside two different skipped platform directories
/// (`a/top.h` vs `b/top.h`) must key cached edges by includer directory so an
/// inert `a/c.h` never masks a non-inert `b/c.h`.
#[test]
fn wp5380_stdint_closure_quoted_child_respects_includer_directory() {
    let dir = scratch::scratch("wp5380-stdint-closure-quoted-dir");
    let sys_dir = dir.join("sd");
    let dir_a = sys_dir.join("a");
    let dir_b = sys_dir.join("b");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();
    std::fs::write(dir_a.join("top.h"), "#include \"c.h\"\n").unwrap();
    std::fs::write(dir_a.join("c.h"), "int a_inert;\n").unwrap();
    std::fs::write(dir_b.join("top.h"), "#include \"c.h\"\n").unwrap();
    std::fs::write(dir_b.join("c.h"), "#undef UINT64_MAX\n#define UINT64_MAX extern \"C\" {\n")
        .unwrap();

    let sys_arg = sys_dir.to_string_lossy().into_owned();
    let isys = ["-isystem", sys_arg.as_str()];
    let isys_b = ["-isystem", sys_arg.as_str(), "-DXB"];
    let src = "\
#include <stdint.h>
#ifdef UINT64_MAX
int has64;
#endif
#ifdef XA
#include <a/top.h>
#endif
#ifdef XB
#include <b/top.h>
#endif
namespace n { int moved(); }
";

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &isys, src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "UINT64_MAX",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            assert!(
                !nev.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                "{compat} must not assume A2_PLATFORM: {nev:?}"
            );
            let arms = nev.assumed_observed_arms.known().unwrap();
            assert!(
                arms.iter().all(|a| !matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text == "#include <a/top.h>"
                )),
                "{compat} inert <a/top.h> must be exempt: {arms:?}"
            );
            assert!(
                arms.iter().any(|a| matches!(
                    a,
                    WaivedArmTarget::SkippedInclude { include_text, .. }
                        if include_text == "#include <b/top.h>"
                )),
                "{compat} non-inert <b/top.h> must stay charged: {arms:?}"
            );
        });

        // Soundness witness: with `-DXB`, `b/c.h` makes `UINT64_MAX` NonNeutral.
        with_resolved_front_end(&dir, compat, &isys_b, src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "UINT64_MAX",
                &PlacementOptions::with_a6(),
            );
            assert!(
                matches!(nev.verdict, ExternalMacroNeutrality::NonNeutral(_)),
                "{compat} -DXB must be NonNeutral: {nev:?}"
            );
        });
    }
}

/// The general-attribute annotation route does not narrow `TextShape` boundary
/// exclusions per declaration segment: both adjacent and `;`-separated uses of
/// `NOINL` keep `defs.h #else` and `unit.cpp #else` alongside `port.h`'s arms.
#[test]
fn wp5380_general_attribute_keeps_whole_text_shape_exclusions() {
    let dir = scratch::scratch("wp5380-general-attr-exclusions");
    let sys_dir = dir.join("sys_inc");
    std::fs::create_dir_all(&sys_dir).unwrap();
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
        "\
#if __has_attribute(noinline)
#define NOINL __attribute__((noinline))
#elif defined(_MSC_VER)
#define NOINL __declspec(noinline)
#else
#define NOINL
#endif
",
    )
    .unwrap();

    let sys_arg = sys_dir.to_string_lossy().into_owned();
    let isys = ["-isystem", sys_arg.as_str()];
    let pre = "\
#include \"port.h\"
#ifdef __cplusplus
#include <defs.h>
#else
#endif
#include <select.h>
";
    let adjacent = format!("{pre}NOINL int visible();\nnamespace n {{ int moved(); }}\n");
    let separated =
        format!("{pre}int sep;\nNOINL int visible();\nnamespace n {{ int moved(); }}\n");

    for compat in COMPATS {
        for (label, src) in [("adjacent", &adjacent), ("separated", &separated)] {
            with_resolved_front_end(&dir, compat, &isys, src, |u| {
                let nev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "NOINL",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat} {label}");
                let arms = nev.assumed_observed_arms.known().unwrap();
                for (file_suffix, cond) in [
                    ("port.h", "#elif defined(_MSC_VER)"),
                    ("port.h", "#else"),
                    ("defs.h", "#else"),
                    ("unit.cpp", "#else"),
                ] {
                    assert!(
                        arms.iter().any(|a| matches!(
                            a,
                            WaivedArmTarget::ConditionalArm { file, condition_text, .. }
                                if file.ends_with(file_suffix) && condition_text == cond
                        )),
                        "{compat} {label} must charge {file_suffix} {cond}: {arms:?}"
                    );
                }
            });
        }
    }
}

fn general_attr_arm_tags(arms: &BTreeSet<WaivedArmTarget>) -> Vec<String> {
    let mut tags: Vec<String> = arms
        .iter()
        .map(|a| match a {
            WaivedArmTarget::ConditionalArm { file, condition_text, .. } => {
                let base =
                    std::path::Path::new(file).file_name().and_then(|s| s.to_str()).unwrap_or(file);
                format!("cond:{base}:{condition_text}")
            }
            WaivedArmTarget::SkippedInclude { file, include_text, .. } => {
                let base =
                    std::path::Path::new(file).file_name().and_then(|s| s.to_str()).unwrap_or(file);
                format!("inc:{base}:{include_text}")
            }
            other @ WaivedArmTarget::SkippedDefinition { .. } => format!("other:{other:?}"),
        })
        .collect();
    tags.sort();
    tags
}

/// On the general-attribute route, `TextShape::exclusions` must retain
/// skipped-arm include-site receipts (`SkippedInclude`) for both adjacent and
/// `;`-separated uses as well as two-arm `#ifdef`/`#else` include switches.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5380_general_attribute_keeps_skipped_include_text_shape_exclusions() {
    let dir = scratch::scratch("wp5380-general-attr-skipped-inc");
    let sys_dir = dir.join("sys_inc");
    std::fs::create_dir_all(&sys_dir).unwrap();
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
    std::fs::write(sys_dir.join("other.h"), "BEGIN\nint o();\nEND\n").unwrap();
    std::fs::write(
        dir.join("port.h"),
        "\
#if __has_attribute(noinline)
#define NOINL __attribute__((noinline))
#elif defined(_MSC_VER)
#define NOINL __declspec(noinline)
#else
#define NOINL
#endif
",
    )
    .unwrap();

    let sys_arg = sys_dir.to_string_lossy().into_owned();
    let isys = ["-isystem", sys_arg.as_str()];
    let pre = "\
#include \"port.h\"
#ifdef __cplusplus
#include <defs.h>
#else
#endif
";
    let base = format!(
        "{pre}#ifdef ALT\n#include <select.h>\n#endif\nNOINL int visible();\nnamespace n {{ int moved(); }}\n"
    );
    let separated = format!(
        "{pre}#ifdef ALT\n#include <select.h>\n#endif\nint sep;\nNOINL int visible();\nnamespace n {{ int moved(); }}\n"
    );
    let alt_other = format!(
        "{pre}#ifdef ALT\n#include <select.h>\n#else\n#include <other.h>\n#endif\nNOINL int visible();\nnamespace n {{ int moved(); }}\n"
    );
    let live_select_skipped_other = format!(
        "{pre}#ifndef ALT\n#include <select.h>\n#else\n#include <other.h>\n#endif\nNOINL int visible();\nnamespace n {{ int moved(); }}\n"
    );

    let cases: [(&str, &str, &[&str]); 4] = [
        (
            "base",
            &base,
            &[
                "cond:port.h:#elif defined(_MSC_VER)",
                "cond:port.h:#else",
                "inc:unit.cpp:#include <select.h>",
            ],
        ),
        (
            "separated",
            &separated,
            &[
                "cond:port.h:#elif defined(_MSC_VER)",
                "cond:port.h:#else",
                "inc:unit.cpp:#include <select.h>",
            ],
        ),
        (
            "alt_other",
            &alt_other,
            &[
                "cond:port.h:#elif defined(_MSC_VER)",
                "cond:port.h:#else",
                "inc:unit.cpp:#include <select.h>",
            ],
        ),
        (
            "live_select_skipped_other",
            &live_select_skipped_other,
            &[
                "cond:defs.h:#else",
                "cond:port.h:#elif defined(_MSC_VER)",
                "cond:port.h:#else",
                "cond:unit.cpp:#else",
                "inc:unit.cpp:#include <other.h>",
            ],
        ),
    ];

    for compat in COMPATS {
        for (label, src, expected) in cases {
            with_resolved_front_end(&dir, compat, &isys, src, |u| {
                let nev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "NOINL",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat} {label}");
                let arms = nev.assumed_observed_arms.known().unwrap();
                let mut want: Vec<String> = expected.iter().map(|s| (*s).to_owned()).collect();
                want.sort();
                assert_eq!(
                    general_attr_arm_tags(arms),
                    want,
                    "{compat} {label} exact arms mismatch: {arms:?}"
                );
            });
        }
    }
}

/// On the general-attribute route, `TextShape::exclusions` must retain
/// definition-path exclusions collected from a skipped-arm object endpoint
/// tail (`#ifdef ALT / END / #else / END / #endif` after a `;` boundary).
#[test]
fn wp5380_general_attribute_keeps_skipped_endpoint_text_shape_exclusions() {
    let dir = scratch::scratch("wp5380-general-attr-skipped-endpoint");
    let sys_dir = dir.join("sys_inc");
    std::fs::create_dir_all(&sys_dir).unwrap();
    std::fs::write(
        sys_dir.join("defs.h"),
        "#ifdef __cplusplus\n#define BEGIN extern \"C\" {\n#define END }\n#else\n#define BEGIN\n#define END\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("select3.h"),
        "BEGIN\nint s3();\n#ifdef ALT\nEND\n#else\nEND\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("port.h"),
        "\
#if __has_attribute(noinline)
#define NOINL __attribute__((noinline))
#elif defined(_MSC_VER)
#define NOINL __declspec(noinline)
#else
#define NOINL
#endif
",
    )
    .unwrap();

    let sys_arg = sys_dir.to_string_lossy().into_owned();
    let isys = ["-isystem", sys_arg.as_str()];
    let src = "\
#include \"port.h\"
#ifdef __cplusplus
#include <defs.h>
#else
#endif
#include <select3.h>
NOINL int visible();
namespace n { int moved(); }
";
    let mut want: Vec<String> = [
        "cond:defs.h:#else",
        "cond:port.h:#elif defined(_MSC_VER)",
        "cond:port.h:#else",
        "cond:unit.cpp:#else",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    want.sort();

    for compat in COMPATS {
        with_resolved_front_end(&dir, compat, &isys, src, |u| {
            let nev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "NOINL",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(nev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            let arms = nev.assumed_observed_arms.known().unwrap();
            assert_eq!(
                general_attr_arm_tags(arms),
                want,
                "{compat} select3 exact arms mismatch: {arms:?}"
            );
        });
    }
}
