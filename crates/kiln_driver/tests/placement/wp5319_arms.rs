//! WP-5319. A6 needs closed arms and every governing value test.
use super::{
    AssumedObservedArms, PlacementOptions, PpRecordScope, R, Unit, WaivedArmTarget, before,
    scratch, with_front_end, wp5319_skipped_define,
};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

const API: &str = "#ifndef API\n#define API\n#endif\n";
const BAD: &str = "#define DECL(n) namespace changed {";
const LIVE: &str = "#define DECL(n) namespace t { API extern bool n; }";
const ALT2: &str = "#ifdef ALT2\n#define USE_OWN 0\n#else\n#define USE_OWN 1\n#endif\n";

fn both() -> PlacementOptions {
    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true)
}

#[test]
fn wp5319_credit_follows_all_and_only_the_tests_selecting_the_live_arm() {
    let dir = scratch::scratch("wp5319-governing-tests");
    let pre = format!("{API}{ALT2}#ifdef ALT\n{BAD}\n#else\n{LIVE}\n#endif\n");
    for (body, controls) in [
        ("#if USE_OWN\nDECL(one);\n#endif", true),
        ("#if !USE_OWN\n#else\nDECL(one);\n#endif", true),
        ("#if !USE_OWN\n#elif 1\nDECL(one);\n#endif", true),
        ("#if 0\n#elif !USE_OWN\n#else\nDECL(one);\n#endif", true),
        ("#if 0\n#elif !USE_OWN\n#elif 1\nDECL(one);\n#endif", true),
        ("#if !USE_OWN\n#else\n#if 1\nDECL(one);\n#endif\n#endif", true),
        ("#if 1\nDECL(one);\n#elif USE_OWN\n#endif", false),
    ] {
        let src = format!("{pre}namespace legacy {{\n{body}\nint anchor(); int moved(); }}\n");
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
                with_front_end(&dir, compat, &[], &src, scope, |u| {
                    let file = u.sm.file_name(u.main);
                    let arm = |chain_id, text: &str| {
                        let pos = before(&src, &format!("{text}\n"));
                        WaivedArmTarget::ConditionalArm {
                            file: file.to_owned(),
                            chain_id,
                            arm_index: 0,
                            byte_range: (
                                u32::try_from(pos).unwrap(),
                                u32::try_from(pos + text.len()).unwrap(),
                            ),
                            condition_text: text.to_owned(),
                        }
                    };
                    let mut expected = super::BTreeSet::from([
                        arm(2, "#ifdef ALT"),
                        wp5319_skipped_define(file, &src, 2, 0, "DECL", BAD),
                    ]);
                    if controls {
                        expected.insert(arm(1, "#ifdef ALT2"));
                        expected.insert(wp5319_skipped_define(
                            file,
                            &src,
                            1,
                            0,
                            "USE_OWN",
                            "#define USE_OWN 0",
                        ));
                    }
                    let at = before(&src, "int moved();");
                    let proof = u.at_opts(at, &both()).unwrap_or_else(|e| panic!("{e:?} {src}"));
                    assert_eq!(
                        proof.assumed_observed_arms,
                        AssumedObservedArms::Known(expected),
                        "{compat} {scope:?} {body}"
                    );
                    let replay = PlacementOptions::with_a5_allowlist(["API"])
                        .with_a6_observed_configurations(true);
                    assert_eq!(u.at_opts(at, &replay), Ok(proof));
                });
            }
        }
    }
}

#[test]
fn wp5319_never_waive_a_directive_in_an_unterminated_arm_after_the_cut() {
    let dir = scratch::scratch("wp5319-unterminated");
    let closed = "#define DECL(n) namespace t { extern bool n; }";
    for (pre, live, opts) in [(API, LIVE, both()), ("", closed, PlacementOptions::with_a6())] {
        for opener in ["#ifdef ALT", "#if 0\n#elif defined(ALT)"] {
            let src = format!(
                "{pre}{live}\nnamespace legacy {{ DECL(one); int anchor(); int moved(); }}\n{opener}\n{BAD}\n"
            );
            let at = before(&src, "int moved();");
            for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
                    // With the matching #endif the same receipt is valid.
                    with_front_end(&dir, compat, &[], &format!("{src}#endif\n"), scope, |u| {
                        let ev = u.at_opts(at, &opts).unwrap();
                        assert!(matches!(ev.assumed_observed_arms, AssumedObservedArms::Known(_)));
                    });
                    std::fs::write(dir.join("unit.cpp"), &src).unwrap();
                    let mut options = FrontEndOptions::default();
                    options.working_directory = Some(dir.to_path_buf());
                    options.pp_record = true;
                    options.pp_record_scope = scope;
                    options.decl_extents = true;
                    let args = [
                        "-std=c++20".into(),
                        compat.into(),
                        "-fsyntax-only".into(),
                        "unit.cpp".into(),
                    ];
                    let result = run_front_end("kiln++", &args, options, |fe| {
                        super::wp6968::front(fe);
                        let u = Unit {
                            ast: fe.ast,
                            sm: fe.sm,
                            pp: fe.pp.record().unwrap(),
                            main: fe.main_file.unwrap(),
                        };
                        u.at_opts(at, &opts)
                    })
                    .unwrap();
                    assert_eq!(result.errors, 1, "{compat} {scope:?} {src}");
                    assert!(
                        matches!(result.value, Some(Err(R::ConditionalArmChangesScope { .. }))),
                        "{compat} {scope:?} {src} {:?}",
                        result.value
                    );
                }
            }
        }
    }
}

// A recovered preprocessing stream can have a complete conditional
// tree, including the arm that would otherwise supply the X5 waiver.
fn error_unit(
    dir: &std::path::Path,
    compat: &str,
    scope: PpRecordScope,
    src: &str,
    prefix: bool,
    check: impl FnOnce(Unit<'_>) + Send,
) {
    std::fs::write(dir.join("unit.cpp"), src).unwrap();
    let mut options = FrontEndOptions::default();
    options.working_directory = Some(dir.to_path_buf());
    options.pp_record = true;
    options.pp_record_scope = scope;
    options.decl_extents = true;
    let mut args = vec![
        "-std=c++20".into(),
        compat.into(),
        "-fsyntax-only".into(),
        "-I".into(),
        dir.to_string_lossy().into_owned(),
    ];
    if prefix {
        args.extend(["-include".into(), "pre.h".into()]);
    }
    args.push("unit.cpp".into());
    let result = run_front_end("kiln++", &args, options, |fe| {
        super::wp6968::front(fe);
        let pp = fe.pp.record().unwrap();
        assert!(pp.has_preprocessing_error(), "{args:?} {scope:?} {src}");
        check(Unit { ast: fe.ast, sm: fe.sm, pp, main: fe.main_file.unwrap() });
    })
    .unwrap();
    assert_eq!((result.driver_errors, result.errors), (0, 1), "{args:?} {scope:?} {src}");
    assert!(result.value.is_some());
}

/// With no skipped definition, only the observed retry checks the
/// command's preprocessing status. Its sole receipt is the empty ALT arm.
#[test]
fn wp5319_preprocessing_errors_disable_arm_only_retry() {
    let dir = scratch::scratch("wp5319-arm-only-retry");
    let defs = format!("{API}#ifdef ALT\n#else\n{LIVE}\n#endif\n");
    let call = "namespace legacy { DECL(one); int anchor(); int moved(); }\n";
    let control = format!("{defs}{call}");
    let mut unexpected = Vec::new();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
            with_front_end(&dir, compat, &[], &control, scope, |u| {
                assert!(!u.pp.has_preprocessing_error());
                let ev = u.at_opts(before(&control, "int moved();"), &both()).unwrap();
                let text = "#ifdef ALT";
                let pos = before(&control, text);
                let arm = WaivedArmTarget::ConditionalArm {
                    file: u.sm.file_name(u.main).to_owned(),
                    chain_id: 1,
                    arm_index: 0,
                    byte_range: (
                        u32::try_from(pos).unwrap(),
                        u32::try_from(pos + text.len()).unwrap(),
                    ),
                    condition_text: text.to_owned(),
                };
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::Known([arm].into()));
            });
            for src in [format!("{control}#error boom\n"), format!("{defs}#if 1 +\n#endif\n{call}")]
            {
                error_unit(&dir, compat, scope, &src, false, |u| {
                    let verdict = u.at_opts(before(&src, "int moved();"), &both());
                    if !matches!(verdict, Err(R::ConditionalArmChangesScope { .. })) {
                        unexpected.push(format!("{compat} {scope:?} {src} => {verdict:?}"));
                    }
                });
            }
        }
    }
    assert!(unexpected.is_empty(), "{}", unexpected.join("\n"));
}

#[test]
fn wp5319_preprocessing_errors_disable_observed_retry() {
    let dir = scratch::scratch("wp5319-errors");
    let error = "#error boom\n";
    for name in ["err.h", "pre.h"] {
        std::fs::write(dir.join(name), error).unwrap();
    }
    let defs = format!("{API}#ifdef ALT\n{BAD}\n#else\n{LIVE}\n#endif\n");
    let call = "namespace legacy { DECL(one); int anchor(); int moved(); }\n";
    let control = format!("{defs}{call}");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
            with_front_end(&dir, compat, &[], &control, scope, |u| {
                assert!(!u.pp.has_preprocessing_error());
                let ev = u.at_opts(before(&control, "int moved();"), &both()).unwrap();
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert_eq!(arms.len(), 2);
                assert!(arms.iter().any(|a| matches!(a,
                    WaivedArmTarget::SkippedDefinition { macro_name, .. } if macro_name == "DECL"
                )));
            });
            for (src, prefix) in [
                (format!("{control}{error}"), false),
                (format!("{defs}{error}{call}"), false),
                (format!("{defs}#include \"err.h\"\n{call}"), false),
                (format!("{defs}#if 1 +\n#endif\n{call}"), false),
                (control.clone(), true),
            ] {
                error_unit(&dir, compat, scope, &src, prefix, |u| {
                    let verdict = u.at_opts(before(&src, "int moved();"), &both());
                    assert!(
                        matches!(verdict, Err(R::ConditionalArmChangesScope { .. })),
                        "{compat} {scope:?} {prefix} {src}: {verdict:?}"
                    );
                });
            }
        }
    }
}

#[test]
fn wp5319_preprocessing_errors_disable_ordinary_definition_credit() {
    use super::{ExternalMacroNeutrality, external_macro_neutrality_with_options};
    // Without the error this is the ordinary-table and neutrality
    // positive in wp5319_external_query_credits_only_a_skipped_obstacle.
    let dir = scratch::scratch("wp5319-ordinary-error");
    let src = "#ifdef ALT\n#define M namespace unbalanced {\n#else\n#define M\n#endif\nnamespace legacy { M int moved(); }\n#error boom\n";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
            error_unit(&dir, compat, scope, src, false, |u| {
                let policy = PlacementOptions::with_a6();
                assert!(u.at_opts(before(src, "int moved();"), &policy).is_err());
                let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "M", &policy);
                assert!(matches!(ev.verdict, ExternalMacroNeutrality::Unknown(_)));
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            });
        }
    }
}
