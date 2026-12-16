//! WP-5394: `DeclarationBraces` exemptions for (a) proved non-brace
//! specifier/attribute macros (no A6 required) and (b) A6-conditional
//! declaration edges for audited guarded numeric fallbacks (charging every
//! waived arm into `cond_boundary_a6` / `assumed_observed_arms`).

use super::{
    AssumedObservedArms, PlacementAssumptions, PlacementHazardRule, PlacementOptions,
    PpRecordScope, Unit, WaivedArmTarget, placement_admissible_with_options, placement_hazards,
    scratch, with_front_end,
};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

fn with_args(
    name: &str,
    files: &[(&str, &str)],
    extra_args: &[&str],
    main_src: &str,
    scope: PpRecordScope,
    inspect: impl Fn(&Unit<'_>) + Sync,
) {
    let dir = scratch::scratch(name);
    for &(rel, content) in files {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, content).unwrap();
    }
    let resolved: Vec<String> =
        extra_args.iter().map(|a| a.replace("$DIR", &dir.to_string_lossy())).collect();
    let arg_refs: Vec<&str> = resolved.iter().map(String::as_str).collect();
    for compat in COMPATS {
        with_front_end(&dir, compat, &arg_refs, main_src, scope, |u| inspect(&u));
    }
}

/// Twin 1: A pure attribute/specifier macro before a function definition
/// (`#if __has_attribute(used)` -> `__attribute__((__used__))` else empty)
/// preserves the function's closing brace as an unconditional declaration
/// boundary for R4 H2 — admitting both with A6 off and with A6 on.
#[test]
fn wp5394_specifier_attribute_macro_admits_without_a6() {
    let compiler_h = r"#ifndef SAMPLE_COMPILER_H
#define SAMPLE_COMPILER_H
#if __has_attribute(used)
#define SAMPLE_ATTR_USED __attribute__((__used__))
#else
#define SAMPLE_ATTR_USED
#endif
#if __has_cpp_attribute(maybe_unused)
#define SAMPLE_MAYBE_UNUSED [[maybe_unused]]
#else
#define SAMPLE_MAYBE_UNUSED
#endif
#if __has_attribute(always_inline)
#define SAMPLE_ALWAYS_INLINE inline __attribute__((__always_inline__))
#else
#define SAMPLE_ALWAYS_INLINE inline
#endif
#endif
";
    let decl_h = r"#ifndef SAMPLE_DECL_H
#define SAMPLE_DECL_H
namespace sample {
int stay();
int moved();
}
#endif
";
    let unix_inc = "namespace sample { int unix_helper() { return 1; } }\n";
    let main_src = r#"#include "compiler.h"
#include "decl.h"

SAMPLE_ATTR_USED
static bool print_trace(int depth) {
  return depth > 0;
}

#ifdef SAMPLE_ON_UNIX
#include "unix_impl.inc"
#endif

SAMPLE_MAYBE_UNUSED
static int helper_b(int x) { return x; }

#ifdef SAMPLE_EXTRA
int extra_fn();
#endif

SAMPLE_ALWAYS_INLINE
static int helper_c(int x) { return x + 1; }

#ifdef SAMPLE_EXTRA2
int extra_fn2();
#endif
"#;

    let files = [("compiler.h", compiler_h), ("decl.h", decl_h), ("unix_impl.inc", unix_inc)];
    with_args(
        "wp5394-specifier-admit",
        &files,
        &["-DSAMPLE_ON_UNIX"],
        main_src,
        PpRecordScope::Full,
        |u| {
            let decl_fid =
                u.sm.file_ids().find(|&f| u.sm.file_name(f).ends_with("decl.h")).unwrap();
            let decl_cut = u32::try_from(decl_h.find("int moved();").unwrap()).unwrap();
            let main_cut = u32::try_from(main_src.len()).unwrap();

            for (fid, off) in [(decl_fid, decl_cut), (u.main, main_cut)] {
                for policy in [
                    PlacementOptions::off(),
                    PlacementOptions::with_a6(),
                    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
                ] {
                    let ev =
                        placement_admissible_with_options(u.ast, u.sm, u.pp, fid, off, &policy)
                            .unwrap_or_else(|r| {
                                panic!("expected admit under {policy:?}, got {r:?}")
                            });
                    assert!(
                        !ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS),
                        "specifier macro should not require A6: {ev:?}"
                    );
                    let report = placement_hazards(u.ast, u.sm, u.pp, fid, off, &policy);
                    assert!(
                        report.hazards.iter().all(|h| h.rule != PlacementHazardRule::R4H2Chain),
                        "expected zero R4H2Chain hazards, got {:?}",
                        report.hazards
                    );
                }
            }
        },
    );
}

/// Twin 2: A macro in `[start, through)` with a brace-bearing (`{` / `}`),
/// semicolon-bearing (`;`), or unbalanced-paren/bracket alternative definition
/// refuses even under A5+A6.
#[test]
fn wp5394_brace_semicolon_unbalanced_alternatives_refuse_even_under_a6() {
    let policy_a5_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);

    for (label, alt_def) in [
        ("lbrace", "{"),
        ("rbrace", "}"),
        ("semi", ";"),
        ("unbalanced-lparen", "(1"),
        ("unbalanced-rparen", "1)"),
        ("unbalanced-lsquare", "[1"),
    ] {
        let src = format!(
            "#ifdef ALT\n#define BAD_SPEC {alt_def}\n#else\n#define BAD_SPEC __attribute__((__used__))\n#endif\n\
             namespace ns {{\n\
             BAD_SPEC static int f(int x) {{ return x; }}\n\
             #ifdef PROBE\nint probe();\n#endif\n\
             int tail();\n}}\n"
        );
        let cut = u32::try_from(src.find("int tail();").unwrap()).unwrap();
        with_args(&format!("wp5394-bad-spec-{label}"), &[], &[], &src, PpRecordScope::Full, |u| {
            let res =
                placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &policy_a5_a6);
            assert!(res.is_err(), "{label}: expected refusal even under A5+A6, got {res:?}");
            let report = placement_hazards(u.ast, u.sm, u.pp, u.main, cut, &policy_a5_a6);
            assert!(
                report
                    .hazards
                    .iter()
                    .any(|h| h.waived_by.is_empty() && h.rule == PlacementHazardRule::R4H2Chain),
                "{label}: expected blocking R4H2Chain, got {:?}",
                report.hazards
            );
        });
    }

    // Also test brace/semicolon/unbalanced alternative inside a `#if !defined(N)` fallback.
    for (label, alt_def) in
        [("fallback-lbrace", "{"), ("fallback-semi", ";"), ("fallback-unbalanced", "(1")]
    {
        let sys_lim = "#define SAMPLE_LIMIT 4096\n";
        let src = format!(
            "#include <sys_lim.h>\n\
             #if !defined(SAMPLE_LIMIT)\n#define SAMPLE_LIMIT {alt_def}\n#endif\n\
             namespace ns {{\n\
             static char *f(char ret[SAMPLE_LIMIT]) {{ return ret; }}\n\
             #ifdef PROBE\nint probe();\n#endif\n\
             int tail();\n}}\n"
        );
        let cut = u32::try_from(src.find("int tail();").unwrap()).unwrap();
        with_args(
            &format!("wp5394-bad-fb-{label}"),
            &[("sys/sys_lim.h", sys_lim)],
            &["-isystem", "$DIR/sys"],
            &src,
            PpRecordScope::Full,
            |u| {
                let res = placement_admissible_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    u.main,
                    cut,
                    &policy_a5_a6,
                );
                assert!(res.is_err(), "{label}: expected refusal even under A5+A6, got {res:?}");
                let report = placement_hazards(u.ast, u.sm, u.pp, u.main, cut, &policy_a5_a6);
                assert!(
                    report.hazards.iter().any(|h| {
                        h.waived_by.is_empty() && h.rule == PlacementHazardRule::R4H2Chain
                    }),
                    "{label}: expected blocking R4H2Chain, got {:?}",
                    report.hazards
                );
            },
        );
    }
}

/// Twin 3: `PATH_MAX` array bound (`char ret[SAMPLE_PATH_MAX]`) with live
/// integer literal in a system header and skipped `#if !defined(SAMPLE_PATH_MAX)`
/// fallback admits under A6 ONLY, refuses without A6, and records the exact
/// `#if !defined(SAMPLE_PATH_MAX)` arm in `assumed_observed_arms`.
#[test]
fn wp5394_path_max_array_bound_admits_under_a6_only() {
    let sys_lim = "#ifndef _SYS_LIM_H\n#define _SYS_LIM_H\n#define SAMPLE_PATH_MAX 4096\n#endif\n";
    let main_src = r"#include <sys_lim.h>

#if !defined(SAMPLE_PATH_MAX)
#if defined(__GNU__)
#define SAMPLE_PATH_MAX 4096
#elif defined(__MVS__)
#define SAMPLE_PATH_MAX _XOPEN_PATH_MAX
#endif
#endif

namespace ns {
#ifdef SAMPLE_LINUX
static char *getprogpath(char ret[SAMPLE_PATH_MAX], const char *bin) {
  (void)bin;
  return ret;
}
#endif
int after();
}
";
    let cut = u32::try_from(main_src.find("int after();").unwrap()).unwrap();
    let policy_a5_only = PlacementOptions::with_a5_discover_all();
    let policy_a5_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);

    with_args(
        "wp5394-path-max-twin",
        &[("sys/sys_lim.h", sys_lim)],
        &["-isystem", "$DIR/sys", "-DSAMPLE_LINUX"],
        main_src,
        PpRecordScope::Full,
        |u| {
            // Without A6: MUST refuse with R4H2Chain.
            let res_no_a6 =
                placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &policy_a5_only);
            assert!(res_no_a6.is_err(), "expected refusal without A6, got {res_no_a6:?}");
            let diag_no_a6 = placement_hazards(u.ast, u.sm, u.pp, u.main, cut, &policy_a5_only);
            assert!(
                diag_no_a6
                    .hazards
                    .iter()
                    .any(|h| h.waived_by.is_empty() && h.rule == PlacementHazardRule::R4H2Chain),
                "expected blocking R4H2Chain without A6, got {:?}",
                diag_no_a6.hazards
            );

            // With A6: admits and charges exact `#if !defined(SAMPLE_PATH_MAX)` arm!
            let ev =
                placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &policy_a5_a6)
                    .unwrap_or_else(|r| panic!("expected admit under A5+A6, got {r:?}"));
            assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
            let AssumedObservedArms::Known(ref arms) = ev.assumed_observed_arms else {
                panic!("expected Known assumed_observed_arms, got {:?}", ev.assumed_observed_arms);
            };
            assert!(
                arms.iter().any(|t| matches!(
                    t,
                    WaivedArmTarget::ConditionalArm { condition_text, .. }
                        if condition_text == "#if !defined(SAMPLE_PATH_MAX)"
                )),
                "expected exact `#if !defined(SAMPLE_PATH_MAX)` in assumed_observed_arms, got {arms:?}"
            );

            let diag_a6 = placement_hazards(u.ast, u.sm, u.pp, u.main, cut, &policy_a5_a6);
            assert!(
                diag_a6
                    .hazards
                    .iter()
                    .all(|h| !(h.waived_by.is_empty() && h.rule == PlacementHazardRule::R4H2Chain)),
                "expected zero blocking R4H2Chain under A5+A6, got {:?}",
                diag_a6.hazards
            );
            assert!(
                diag_a6.hazards.iter().any(|h| {
                    h.rule == PlacementHazardRule::R4H2Chain
                        && h.waived_by.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
                        && matches!(&h.a6_receipt, AssumedObservedArms::Known(set) if set.iter().any(|t| matches!(
                            t,
                            WaivedArmTarget::ConditionalArm { condition_text, .. }
                                if condition_text == "#if !defined(SAMPLE_PATH_MAX)"
                        )))
                }),
                "expected waived R4H2Chain carrying exact receipt, got {:?}",
                diag_a6.hazards
            );
        },
    );
}

/// Twin 3b: `a6_closes` also charges every waived `#if !defined(...)` arm when
/// a sibling `#ifdef` opens immediately after the function's `}`, including
/// merging multiple distinct A6-waivable macros in one function head.
#[test]
fn wp5394_path_max_a6_closes_before_sibling_chain_merges_arms() {
    let sys_lim = "#define SAMPLE_LIM_A 64\n#define SAMPLE_LIM_B 128\n";
    let main_src = r"#include <sys_lim.h>
#if !defined(SAMPLE_LIM_A)
#define SAMPLE_LIM_A 64
#endif
#if !defined(SAMPLE_LIM_B)
#define SAMPLE_LIM_B 128
#endif
namespace ns {
static void copy_bufs(char a[SAMPLE_LIM_A], char b[SAMPLE_LIM_B]) {
  (void)a;
  (void)b;
}
#ifdef AFTER_FLAG
int after_helper();
#endif
int after();
}
";
    let cut = u32::try_from(main_src.find("int after();").unwrap()).unwrap();
    let policy_a5_only = PlacementOptions::with_a5_discover_all();
    let policy_a5_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);

    with_args(
        "wp5394-path-max-sibling",
        &[("sys/sys_lim.h", sys_lim)],
        &["-isystem", "$DIR/sys"],
        main_src,
        PpRecordScope::Full,
        |u| {
            assert!(
                placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &policy_a5_only)
                    .is_err()
            );
            let diag_no_a6 = placement_hazards(u.ast, u.sm, u.pp, u.main, cut, &policy_a5_only);
            assert!(
                diag_no_a6
                    .hazards
                    .iter()
                    .any(|h| h.waived_by.is_empty() && h.rule == PlacementHazardRule::R4H2Chain),
                "expected blocking R4H2Chain without A6, got {:?}",
                diag_no_a6.hazards
            );

            let ev =
                placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &policy_a5_a6)
                    .unwrap_or_else(|r| panic!("expected admit under A5+A6, got {r:?}"));
            let AssumedObservedArms::Known(ref arms) = ev.assumed_observed_arms else {
                panic!("expected Known arms, got {:?}", ev.assumed_observed_arms);
            };
            for want in ["#if !defined(SAMPLE_LIM_A)", "#if !defined(SAMPLE_LIM_B)"] {
                assert!(
                    arms.iter().any(|t| matches!(
                        t,
                        WaivedArmTarget::ConditionalArm { condition_text, .. }
                            if condition_text == want
                    )),
                    "missing {want} in assumed_observed_arms: {arms:?}"
                );
            }
        },
    );
}

struct ControlCase<'a> {
    label: &'a str,
    src: String,
    files: Vec<(&'a str, &'a str)>,
    extra_args: Vec<&'a str>,
}

/// Twin 4: Refused controls for (a) and (b) — `-D`/`-U`, skipped `#undef`,
/// `push_macro`/`pop_macro`, skipped user header redefining with `{`/`;`,
/// and non-specifier alternative in (a) — must all keep R4 H2 refused.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5394_refused_controls_for_specifier_and_a6_fallback() {
    let policy_off = PlacementOptions::off();
    let policy_a5_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);

    let attr_defs = "#if __has_attribute(used)\n#define SAMPLE_ATTR __attribute__((__used__))\n#else\n#define SAMPLE_ATTR\n#endif\n";
    let attr_body = "namespace ns {\nSAMPLE_ATTR static int f(int x) { return x; }\n#ifdef PROBE\nint probe();\n#endif\nint tail();\n}\n";

    // (a) controls: `-D`, `-U`, skipped `#undef`, `push_macro`, skipped user
    // header with `{` / `;`, non-specifier alternative.
    let a_cases = [
        ControlCase {
            label: "a-cmdline-d",
            src: format!("#ifdef ALT\n#define SAMPLE_ATTR\n#endif\n{attr_body}"),
            files: vec![],
            extra_args: vec!["-DSAMPLE_ATTR=__attribute__((__used__))"],
        },
        ControlCase {
            label: "a-cmdline-u",
            src: format!("{attr_defs}{attr_body}"),
            files: vec![],
            extra_args: vec!["-USAMPLE_ATTR"],
        },
        ControlCase {
            label: "a-skipped-undef",
            src: format!("{attr_defs}#ifdef ALT\n#undef SAMPLE_ATTR\n#endif\n{attr_body}"),
            files: vec![],
            extra_args: vec![],
        },
        ControlCase {
            label: "a-push-macro",
            src: format!(
                "{attr_defs}#ifdef ALT\n#pragma push_macro(\"SAMPLE_ATTR\")\n#pragma pop_macro(\"SAMPLE_ATTR\")\n#endif\n{attr_body}"
            ),
            files: vec![],
            extra_args: vec![],
        },
        ControlCase {
            label: "a-skipped-hdr-brace",
            src: format!("{attr_defs}#ifdef ALT\n#include \"redef.h\"\n#endif\n{attr_body}"),
            files: vec![("redef.h", "#define SAMPLE_ATTR {\n")],
            extra_args: vec![],
        },
        ControlCase {
            label: "a-skipped-hdr-semi",
            src: format!("{attr_defs}#ifdef ALT\n#include \"redef.h\"\n#endif\n{attr_body}"),
            files: vec![("redef.h", "#define SAMPLE_ATTR ;\n")],
            extra_args: vec![],
        },
        ControlCase {
            label: "a-non-specifier-alt",
            src: format!(
                "#ifdef ALT\n#define SAMPLE_ATTR int va\n#else\n#define SAMPLE_ATTR __attribute__((__used__))\n#endif\n{attr_body}"
            ),
            files: vec![],
            extra_args: vec![],
        },
    ];

    for case in &a_cases {
        let cut = u32::try_from(case.src.find("int tail();").unwrap()).unwrap();
        with_args(
            &format!("wp5394-ctrl-{}", case.label),
            &case.files,
            &case.extra_args,
            &case.src,
            PpRecordScope::Full,
            |u| {
                let res =
                    placement_admissible_with_options(u.ast, u.sm, u.pp, u.main, cut, &policy_off);
                assert!(res.is_err(), "{}: expected refusal without A6, got {res:?}", case.label);
                let report = placement_hazards(u.ast, u.sm, u.pp, u.main, cut, &policy_off);
                assert!(
                    report.hazards.iter().any(|h| {
                        h.waived_by.is_empty() && h.rule == PlacementHazardRule::R4H2Chain
                    }),
                    "{}: expected blocking R4H2Chain, got {:?}",
                    case.label,
                    report.hazards
                );
            },
        );
    }

    // (b) controls: `-D`, `-U`, skipped `#undef`, `push_macro`, skipped user
    // header redefining with `{` / `;` / plain constant.
    let sys_lim = "#define SAMPLE_PATH_MAX 4096\n";
    let fb = "#if !defined(SAMPLE_PATH_MAX)\n#define SAMPLE_PATH_MAX 4096\n#endif\n";
    let pm_body = "namespace ns {\nstatic char *f(char ret[SAMPLE_PATH_MAX]) { return ret; }\n#ifdef PROBE\nint probe();\n#endif\nint tail();\n}\n";

    let b_cases = [
        ControlCase {
            label: "b-cmdline-d",
            src: format!("{fb}{pm_body}"),
            files: vec![],
            extra_args: vec!["-DSAMPLE_PATH_MAX=4096"],
        },
        ControlCase {
            label: "b-cmdline-u",
            src: format!("#include <sys_lim.h>\n{fb}{pm_body}"),
            files: vec![("sys/sys_lim.h", sys_lim)],
            extra_args: vec!["-USAMPLE_PATH_MAX", "-isystem", "$DIR/sys"],
        },
        ControlCase {
            label: "b-skipped-undef",
            src: format!(
                "#include <sys_lim.h>\n{fb}#ifdef ALT\n#undef SAMPLE_PATH_MAX\n#endif\n{pm_body}"
            ),
            files: vec![("sys/sys_lim.h", sys_lim)],
            extra_args: vec!["-isystem", "$DIR/sys"],
        },
        ControlCase {
            label: "b-push-macro",
            src: format!(
                "#include <sys_lim.h>\n{fb}#ifdef ALT\n#pragma push_macro(\"SAMPLE_PATH_MAX\")\n#pragma pop_macro(\"SAMPLE_PATH_MAX\")\n#endif\n{pm_body}"
            ),
            files: vec![("sys/sys_lim.h", sys_lim)],
            extra_args: vec!["-isystem", "$DIR/sys"],
        },
        ControlCase {
            label: "b-skipped-hdr-brace",
            src: format!(
                "#include <sys_lim.h>\n{fb}#ifdef ALT\n#include \"redef.h\"\n#endif\n{pm_body}"
            ),
            files: vec![("sys/sys_lim.h", sys_lim), ("redef.h", "#define SAMPLE_PATH_MAX {\n")],
            extra_args: vec!["-isystem", "$DIR/sys"],
        },
        ControlCase {
            label: "b-skipped-hdr-semi",
            src: format!(
                "#include <sys_lim.h>\n{fb}#ifdef ALT\n#include \"redef.h\"\n#endif\n{pm_body}"
            ),
            files: vec![("sys/sys_lim.h", sys_lim), ("redef.h", "#define SAMPLE_PATH_MAX ;\n")],
            extra_args: vec!["-isystem", "$DIR/sys"],
        },
        ControlCase {
            label: "b-skipped-hdr-const",
            src: format!(
                "#include <sys_lim.h>\n{fb}#ifdef ALT\n#include \"redef.h\"\n#endif\n{pm_body}"
            ),
            files: vec![("sys/sys_lim.h", sys_lim), ("redef.h", "#define SAMPLE_PATH_MAX 4096\n")],
            extra_args: vec!["-isystem", "$DIR/sys"],
        },
    ];

    for case in &b_cases {
        let cut = u32::try_from(case.src.find("int tail();").unwrap()).unwrap();
        with_args(
            &format!("wp5394-ctrl-{}", case.label),
            &case.files,
            &case.extra_args,
            &case.src,
            PpRecordScope::Full,
            |u| {
                let res = placement_admissible_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    u.main,
                    cut,
                    &policy_a5_a6,
                );
                assert!(
                    res.is_err(),
                    "{}: expected refusal even under A5+A6, got {res:?}",
                    case.label
                );
                let report = placement_hazards(u.ast, u.sm, u.pp, u.main, cut, &policy_a5_a6);
                assert!(
                    report.hazards.iter().any(|h| {
                        h.waived_by.is_empty() && h.rule == PlacementHazardRule::R4H2Chain
                    }),
                    "{}: expected blocking R4H2Chain even under A5+A6, got {:?}",
                    case.label,
                    report.hazards
                );
            },
        );
    }
}
