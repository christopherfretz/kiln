//! WP-5376, spec/ast.md §4.3.1, Step 7 R3 and Rule E. A computed
//! inclusion must have the literal site's target in every admitted run.
use std::fs;
use std::path::Path;

use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::{
    AssumedExternalMacros, AssumedObservedArms, PlacementHazardReport, PlacementHazardRule,
    PlacementOptions, WaivedArmTarget, placement_admissible_with_options, placement_hazards,
};
use kiln_pp::PpRecordScope;

const LEVELS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];
const MAIN: &str = "#ifdef ON_UNIX\n#include \"Signals.inc\"\n#endif\n";
// Unguarded so Rule E cannot shield `Demangle.h` from a later open computed
// `#include` via WP-5391's A6-observed include-guard fallback, keeping every
// refusal below exercising the computed-operand proof itself.
const DEMANGLE: &str = "namespace legacy {\nenum E { A };\nint held();\nint other();\n}\n";
const DEF: &str = "#define HAVE_BACKTRACE 1\n#define BACKTRACE_HEADER <extra.h>\n";
const INC: &str = "#include \"config.h\"\n#include \"Demangle.h\"\n#ifdef HAVE_BACKTRACE\n#include BACKTRACE_HEADER\n#endif\n";
const BEFORE: &str = "#include \"config.h\"\n#include BACKTRACE_HEADER\n#include \"Demangle.h\"\n";
const NAME: &str = "BACKTRACE_HEADER";

fn setup(dir: &Path, config: &str, inc: &str) {
    fs::write(dir.join("Signals.cpp"), MAIN).unwrap();
    fs::write(dir.join("Signals.inc"), inc).unwrap();
    fs::write(dir.join("config.h"), config).unwrap();
    fs::write(dir.join("Demangle.h"), DEMANGLE).unwrap();
    fs::write(dir.join("extra.h"), "").unwrap();
    fs::write(dir.join("other.h"), "").unwrap();
}

fn inspect(
    dir: &Path,
    compat: &str,
    flags: &[&str],
    scope: PpRecordScope,
    check: impl FnOnce(&super::Unit<'_>) + Send,
) {
    inspect_result(dir, compat, flags, scope, false, check);
}

fn inspect_result(
    dir: &Path,
    compat: &str,
    flags: &[&str],
    scope: PpRecordScope,
    pp_error: bool,
    check: impl FnOnce(&super::Unit<'_>) + Send,
) {
    let mut opts = FrontEndOptions::default();
    opts.working_directory = Some(dir.to_path_buf());
    opts.pp_record = true;
    opts.pp_record_scope = scope;
    opts.pp_record_resolve_skipped = true;
    opts.decl_extents = true;
    let mut args = vec!["-std=c++17", compat, "-fsyntax-only", "-DON_UNIX"];
    args.extend(flags);
    args.extend(["-I.", "Signals.cpp"]);
    let command = args.iter().map(ToString::to_string).collect::<Vec<_>>();
    let r = run_front_end("kiln++", &command, opts, |fe| {
        super::wp6968::front(fe);
        let u = super::Unit {
            ast: fe.ast,
            sm: fe.sm,
            pp: fe.pp.record().unwrap(),
            main: fe.main_file.unwrap(),
        };
        assert_eq!(u.pp.has_preprocessing_error(), pp_error, "{args:?}");
        check(&u);
    })
    .unwrap();
    assert_eq!((r.errors, r.driver_errors), (u32::from(pp_error), 0), "{args:?}");
    assert!(r.value.is_some());
}

fn report(u: &super::Unit<'_>, opts: &PlacementOptions) -> PlacementHazardReport {
    let file = u.file("Demangle.h");
    let offset = u32::try_from(DEMANGLE.find("int held();").unwrap()).unwrap();
    assert!(u.sm.text(file)[offset as usize..].starts_with("int held();"));
    let normal = placement_admissible_with_options(u.ast, u.sm, u.pp, file, offset, opts);
    let result = placement_hazards(u.ast, u.sm, u.pp, file, offset, opts);
    super::assert_hazards_verdict_equal("WP-5376", normal, &result);
    result
}

fn refused(result: &PlacementHazardReport, name: &str) {
    assert!(result.verdict.is_err(), "{result}");
    assert!(
        result.blocking_hazards().any(|h| h.include_operand.as_deref() == Some(name)),
        "{result}"
    );
    assert!(result.to_string().contains(&format!("include_operand={name}")), "{result}");
}

fn discovery() -> PlacementOptions {
    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true)
}

#[test]
fn wp5376_common_enclosing_arm_needs_no_assumption() {
    let dir = super::scratch::scratch("wp5376-shared");
    for compat in LEVELS {
        for target in ["<extra.h>", "\"extra.h\""] {
            for use_text in [
                INC.to_owned(),
                INC.replace(NAME, target),
                BEFORE.to_owned(),
                BEFORE.replace(NAME, target),
            ] {
                setup(dir.as_ref(), &DEF.replace("<extra.h>", target), &use_text);
                inspect(dir.as_ref(), compat, &[], PpRecordScope::Full, |u| {
                    let strict = report(u, &PlacementOptions::off()).verdict.unwrap();
                    assert_eq!(strict.placement.opening, u.ns("legacy"));
                    assert!(strict.assumptions.is_empty());
                    assert_eq!(report(u, &discovery()).verdict, Ok(strict));
                });
            }
        }
        setup(dir.as_ref(), DEF, INC);
        inspect(dir.as_ref(), compat, &[], PpRecordScope::Structure, |u| {
            refused(&report(u, &discovery()), NAME);
        });
    }
}

#[test]
fn wp5376_unsupported_bindings_stay_open_and_name_the_operand() {
    let dir = super::scratch::scratch("wp5376-open");
    let have = "#define HAVE_BACKTRACE 1\n";
    let different =
        INC.replace("#include \"config.h\"", "#if ON_UNIX\n#include \"config.h\"\n#endif");
    let redefined = format!("{INC}#undef BACKTRACE_HEADER\n#define BACKTRACE_HEADER <other.h>\n");
    let stringized = INC.replace(NAME, "STR(extra.h)");
    let pasted = INC.replace(NAME, "JOIN(HEADER,NAME)");
    let push_pop = format!(
        "{INC}#pragma push_macro(\"BACKTRACE_HEADER\")\n#pragma pop_macro(\"BACKTRACE_HEADER\")\n"
    );
    let rescan = format!("{DEF}#ifdef ALT\n#define extra Demangle\n#endif\n");
    let skipped = format!("{DEF}#ifdef ALT\n#include \"mutate.h\"\n#endif\n");
    fs::write(dir.join("mutate.h"), "#define extra Demangle\n").unwrap();
    for compat in LEVELS {
        for (def, inc, args, name) in [
            (DEF, different.as_str(), &[][..], NAME),
            (have, INC, &["-DBACKTRACE_HEADER=<extra.h>"], NAME),
            (DEF, &redefined, &[], NAME),
            (DEF, &push_pop, &[], NAME),
            (&rescan, INC, &[], NAME),
            (&skipped, INC, &[], NAME),
            ("#define HAVE_BACKTRACE 1\n#define STR(x) #x\n", &stringized, &[], "STR"),
            (
                "#define HAVE_BACKTRACE 1\n#define HEADERNAME <extra.h>\n#define JOIN(a,b) a##b\n",
                &pasted,
                &[],
                "JOIN",
            ),
        ] {
            setup(dir.as_ref(), def, inc);
            inspect(dir.as_ref(), compat, args, PpRecordScope::Full, |u| {
                let result = report(u, &discovery());
                assert!(result.verdict.is_err(), "{compat} {def} {inc} {args:?}");
                refused(&result, name);
            });
        }
    }
}

const SKIPPED: &str = "#define BACKTRACE_HEADER <other.h>";
const UNDEF: &str = "#undef BACKTRACE_HEADER";

fn exact_alternative(u: &super::Unit<'_>, config: &str, line: &str) -> AssumedObservedArms {
    let file = u.sm.file_name(u.file("config.h"));
    let arm = WaivedArmTarget::ConditionalArm {
        file: file.to_owned(),
        chain_id: 0,
        arm_index: 0,
        byte_range: super::wp5296_directive_range(config, "#ifdef ALT"),
        condition_text: "#ifdef ALT".into(),
    };
    let directive = super::wp5319_skipped_define(file, config, 0, 0, NAME, line);
    AssumedObservedArms::Known([arm, directive].into())
}

#[test]
fn wp5376_skipped_definition_requires_the_exact_arm_and_directive() {
    let dir = super::scratch::scratch("wp5376-alternatives");
    let config = format!("{DEF}#ifdef ALT\n{SKIPPED}\n#endif\n");
    setup(dir.as_ref(), &config, INC);
    for compat in LEVELS {
        inspect(dir.as_ref(), compat, &[], PpRecordScope::Full, |u| {
            refused(&report(u, &PlacementOptions::with_a5_discover_all()), NAME);
            for opts in
                [PlacementOptions::with_a6(), discovery(), discovery().with_a7_discover_all()]
            {
                let result = report(u, &opts);
                let ev = result.verdict.as_ref().unwrap_or_else(|_| panic!("{result}"));
                assert_eq!(ev.assumed_observed_arms, exact_alternative(u, &config, SKIPPED));
                assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::None);
            }
        });
    }
}

fn no_definition_credit(u: &super::Unit<'_>) {
    for opts in policies().into_iter().chain([discovery().with_a7_discover_all()]) {
        let result = report(u, &opts);
        refused(&result, NAME);
        named_rows(&result, PlacementHazardRule::RuleEConditionalEntry, 3, NAME);
    }
}

#[test]
fn wp5376_preprocessing_errors_disable_operand_credit() {
    let dir = super::scratch::scratch("wp5376-errors");
    fs::write(dir.join("err.h"), "#error boom\n").unwrap();
    for compat in LEVELS {
        // The define-only case isolates the error veto. A skipped object
        // undefinition is independently ineligible even on a clean command.
        for alt in [SKIPPED.to_owned(), format!("{UNDEF}\n{SKIPPED}")] {
            let config = format!("{DEF}#ifdef ALT\n{alt}\n#endif\n");
            for (main, header) in [
                (format!("{MAIN}#error boom\n"), config.clone()),
                (format!("#error boom\n{MAIN}"), config.clone()),
                (format!("#if 1 +\n#endif\n{MAIN}"), config.clone()),
                (MAIN.to_owned(), format!("{config}#include \"err.h\"\n")),
            ] {
                setup(dir.as_ref(), &header, INC);
                fs::write(dir.join("Signals.cpp"), main).unwrap();
                inspect_result(
                    dir.as_ref(),
                    compat,
                    &[],
                    PpRecordScope::Full,
                    true,
                    no_definition_credit,
                );
            }
        }
    }
}

#[test]
fn wp5376_phase_sensitive_definition_or_object_undef_refuses() {
    let dir = super::scratch::scratch("wp5376-phase");
    for compat in LEVELS {
        for alt in [
            UNDEF.to_owned(),
            format!("{UNDEF}\n{SKIPPED}"),
            "#define BACKTRACE_HEADER \\\n<other.h>".to_owned(),
            "#define BACKTRACE_HEADER /*\n*/ <other.h>".to_owned(),
        ] {
            let config = format!("{DEF}#ifdef ALT\n{alt}\n#endif\n");
            setup(dir.as_ref(), &config, INC);
            inspect(dir.as_ref(), compat, &[], PpRecordScope::Full, no_definition_credit);
        }
    }
}

#[test]
fn wp5376_include_search_and_e0_use_the_includers_actual_target() {
    let dir = super::scratch::scratch("wp5376-search");
    let local = dir.join("local");
    fs::create_dir(&local).unwrap();
    fs::write(dir.join("Signals.cpp"), MAIN.replace("Signals.inc", "local/Signals.inc")).unwrap();
    // The definition lives beside the misleading -I target. The use lives
    // beside the real one. Look up the quoted header relative to the use.
    fs::write(dir.join("Demangle.h"), "#error wrong search directory\n").unwrap();
    fs::write(local.join("Demangle.h"), DEMANGLE).unwrap();
    for compat in LEVELS {
        for tail in ["", "#ifdef ALT\n#define BACKTRACE_HEADER \"other.h\"\n#endif\n"] {
            let config = format!("#define BACKTRACE_HEADER \"Demangle.h\"\n{tail}");
            fs::write(dir.join("config.h"), &config).unwrap();
            for spelling in [NAME, "\"Demangle.h\""] {
                let inc = format!("#include \"config.h\"\n#include {spelling}\n");
                fs::write(local.join("Signals.inc"), inc).unwrap();
                inspect(dir.as_ref(), compat, &[], PpRecordScope::Full, |u| {
                    assert!(u.sm.file_name(u.file("Demangle.h")).ends_with("local/Demangle.h"));
                    let strict = report(u, &PlacementOptions::off());
                    let observed = report(u, &discovery());
                    let ev = observed.verdict.as_ref().unwrap_or_else(|_| panic!("{observed}"));
                    if !tail.is_empty() && spelling == NAME {
                        refused(&strict, NAME);
                        assert_eq!(
                            ev.assumed_observed_arms,
                            exact_alternative(u, &config, "#define BACKTRACE_HEADER \"other.h\"")
                        );
                    } else {
                        assert!(ev.assumptions.is_empty());
                        assert_eq!(strict.verdict, observed.verdict);
                    }
                });
            }
        }
    }
}

#[test]
fn wp5376_r3_and_rule_e_preserve_the_operands_own_pair() {
    let dir = super::scratch::scratch("wp5376-pair");
    let config = format!(
        "{DEF}#ifdef ALT\n#define BACKTRACE_HEADER <other.h>\n#endif\n#ifdef BACKTRACE_HEADER\n#endif\n"
    );
    for compat in LEVELS {
        // The earlier inclusion must pass R3 as well as Rule E. The later
        // one tests Rule E on its own, after the query's include horizon.
        for text in [INC, BEFORE] {
            setup(dir.as_ref(), &config, text);
            inspect(dir.as_ref(), compat, &[], PpRecordScope::Full, |u| {
                let found = report(u, &discovery());
                let ev = found.verdict.as_ref().unwrap_or_else(|_| panic!("{found}"));
                assert_eq!(
                    ev.assumed_external_macros,
                    AssumedExternalMacros::Known([NAME.to_owned()].into())
                );
                assert_eq!(ev.assumed_observed_arms, exact_alternative(u, &config, SKIPPED));
                let allow = PlacementOptions::with_a5_allowlist([NAME])
                    .with_a6_observed_configurations(true);
                assert_eq!(report(u, &allow).verdict, found.verdict);
                refused(&report(u, &PlacementOptions::with_a6()), NAME);
                refused(&report(u, &PlacementOptions::with_a5_allowlist([NAME])), NAME);
            });
        }
    }
}

#[test]
fn wp5376_actual_operand_gate_and_prefix_origin() {
    let dir = super::scratch::scratch("wp5376-gates");
    let tested = INC.replace("#ifdef HAVE_BACKTRACE", "#ifdef BACKTRACE_HEADER");
    let def = format!("{DEF}#ifdef ALT\n#define BACKTRACE_HEADER <other.h>\n#endif\n");
    let gated = "#if __has_include(\"config.h\")";
    let separate =
        INC.replace("#include \"config.h\"", &format!("{gated}\n#include \"config.h\"\n#endif"));
    fs::write(dir.join("prefix.h"), DEF).unwrap();
    for compat in LEVELS {
        setup(dir.as_ref(), &def, &tested);
        inspect(dir.as_ref(), compat, &[], PpRecordScope::Full, |u| {
            let found = report(u, &discovery());
            let ev = found.verdict.as_ref().unwrap_or_else(|_| panic!("{found}"));
            assert_eq!(
                ev.assumed_external_macros,
                AssumedExternalMacros::Known([NAME.to_owned()].into())
            );
            let allow =
                PlacementOptions::with_a5_allowlist([NAME]).with_a6_observed_configurations(true);
            assert_eq!(report(u, &allow).verdict, found.verdict);
            refused(&report(u, &PlacementOptions::with_a6()), NAME);
        });
        setup(dir.as_ref(), "", INC);
        inspect(dir.as_ref(), compat, &["-include", "prefix.h"], PpRecordScope::Full, |u| {
            refused(&report(u, &discovery()), NAME);
        });
        setup(dir.as_ref(), DEF, &separate);
        inspect(dir.as_ref(), compat, &[], PpRecordScope::Full, |u| {
            refused(&report(u, &discovery()), NAME);
        });
        setup(dir.as_ref(), DEF, INC);
        fs::write(dir.join("Signals.cpp"), MAIN.replace("#ifdef ON_UNIX", gated)).unwrap();
        inspect(dir.as_ref(), compat, &[], PpRecordScope::Full, |u| {
            let strict = report(u, &PlacementOptions::off()).verdict.unwrap();
            assert!(strict.assumptions.is_empty());
        });
    }
}

#[test]
fn wp5376_skipped_header_or_skipped_operand_requires_exact_receipts() {
    let dir = super::scratch::scratch("wp5376-unentered");
    let mutate = "#include \"mutate.h\"";
    let def = format!("{DEF}#ifdef ALT\n{mutate}\n#endif\n");
    let dead = INC.replace("#ifdef HAVE_BACKTRACE", "#ifdef ALT");
    for compat in LEVELS {
        fs::write(dir.join("mutate.h"), format!("{UNDEF}\n{SKIPPED}\n")).unwrap();
        setup(dir.as_ref(), &def, INC);
        inspect(dir.as_ref(), compat, &[], PpRecordScope::Full, no_definition_credit);
        fs::write(dir.join("mutate.h"), format!("{SKIPPED}\n")).unwrap();
        for (config, text, path, src, include) in [
            (def.as_str(), INC, "config.h", def.as_str(), mutate),
            (DEF, dead.as_str(), "Signals.inc", dead.as_str(), "#include BACKTRACE_HEADER"),
        ] {
            setup(dir.as_ref(), config, text);
            inspect(dir.as_ref(), compat, &[], PpRecordScope::Full, |u| {
                let strict = report(u, &PlacementOptions::with_a5_discover_all());
                assert!(strict.verdict.is_err(), "{strict}");
                let found = report(u, &discovery());
                let ev = found.verdict.as_ref().unwrap_or_else(|_| panic!("{found}"));
                let file = u.sm.file_name(u.file(path)).to_owned();
                let arm = WaivedArmTarget::ConditionalArm {
                    file: file.clone(),
                    chain_id: 0,
                    arm_index: 0,
                    byte_range: super::wp5296_directive_range(src, "#ifdef ALT"),
                    condition_text: "#ifdef ALT".into(),
                };
                let site = WaivedArmTarget::SkippedInclude {
                    file: file.clone(),
                    chain_id: 0,
                    arm_index: 0,
                    byte_range: super::wp5296_directive_range(src, include),
                    include_text: include.to_owned(),
                };
                let mut expected = std::collections::BTreeSet::from([arm, site]);
                if include == mutate {
                    expected.insert(WaivedArmTarget::SkippedDefinition {
                        file: file.replace("config.h", "mutate.h"),
                        arm_file: file,
                        chain_id: 0,
                        arm_index: 0,
                        byte_range: super::wp5296_directive_range(SKIPPED, SKIPPED),
                        macro_name: NAME.to_owned(),
                        kind: kiln_driver::SkippedDefinitionKind::Define,
                    });
                }
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::Known(expected));
            });
        }
    }
}

fn policies() -> [PlacementOptions; 4] {
    [
        PlacementOptions::off(),
        PlacementOptions::with_a6(),
        PlacementOptions::with_a5_allowlist([NAME]).with_a6_observed_configurations(true),
        discovery(),
    ]
}

#[test]
fn wp5376_unread_skipped_include_blocks_definition_credit() {
    let dir = super::scratch::scratch("wp5376-unread");
    // A skipped #undef would independently disqualify the definition.
    // The unread include matters even when it uses a different operand.
    for unread in ["#include BACKTRACE_HEADER", "#define H2 <Demangle.h>\n#include H2"] {
        let inc = INC.replace(
            "#include \"Demangle.h\"",
            &format!("#ifdef ALT\n#define BACKTRACE_HEADER <Demangle.h>\n{unread}\n#endif\n#include \"Demangle.h\""),
        );
        setup(dir.as_ref(), DEF, &inc);
        for compat in LEVELS {
            inspect(dir.as_ref(), compat, &[], PpRecordScope::Full, no_definition_credit);
        }
    }
}

// The remaining redundant checks on record consistency, lexical shape and
// entry ancestry are defensive even when an earlier check excludes the input.
#[test]
fn wp5376_definition_source_and_header_shape() {
    let dir = super::scratch::scratch("wp5376-source");
    fs::write(dir.join("prefix.h"), "#ifdef ALT\n#define BACKTRACE_HEADER <other.h>\n#endif\n")
        .unwrap();
    fs::create_dir(dir.join("sys")).unwrap();
    fs::write(
        dir.join("sys/sysconf.h"),
        "#ifdef ALT\n#undef BACKTRACE_HEADER\n#define BACKTRACE_HEADER <other.h>\n#endif\n",
    )
    .unwrap();
    let platform =
        INC.replace("#include \"Demangle.h\"", "#include \"Demangle.h\"\n#include <sysconf.h>");
    let undef = format!("#undef BACKTRACE_HEADER\n{INC}");
    let twice = INC.replace(
        "#include \"config.h\"",
        "#include \"config.h\"\n#define BACKTRACE_HEADER <extra.h>",
    );
    let unread = INC.replace(
        "#include \"Demangle.h\"",
        concat!(
            "#ifdef ALT\n#undef BACKTRACE_HEADER\n#define BACKTRACE_HEADER <Demangle.h>\n",
            "#include BACKTRACE_HEADER\n#endif\n#include \"Demangle.h\"",
        ),
    );
    let junk = DEF.replace("<extra.h>", "<extra.h> junk");
    for compat in LEVELS {
        for (config, inc, args) in [
            (DEF, INC, &["-include", "prefix.h"][..]),
            (DEF, platform.as_str(), &["-isystem", "sys"]),
            (DEF, &undef, &[]),
            (DEF, &twice, &[]),
            (&junk, INC, &[]),
            (DEF, &unread, &[]),
        ] {
            setup(dir.as_ref(), config, inc);
            inspect(dir.as_ref(), compat, args, PpRecordScope::Full, |u| {
                for opts in policies() {
                    let result = report(u, &opts);
                    assert!(result.verdict.is_err(), "{compat} {config} {inc} {args:?}");
                    refused(&result, NAME);
                }
            });
        }
        // Confirmed A4 guards do not count as a separate controlling arm.
        setup(dir.as_ref(), &format!("#ifndef CONFIG_H\n#define CONFIG_H\n{DEF}#endif\n"), INC);
        inspect(dir.as_ref(), compat, &[], PpRecordScope::Full, |u| {
            let ev = report(u, &PlacementOptions::off()).verdict.unwrap();
            assert_eq!(ev.placement.opening, u.ns("legacy"));
            assert!(ev.assumptions.is_empty());
        });
    }
}

fn named_rows(result: &PlacementHazardReport, rule: PlacementHazardRule, count: usize, name: &str) {
    let rows = result.blocking_hazards().filter(|h| h.rule == rule).collect::<Vec<_>>();
    assert_eq!(rows.len(), count, "{result}");
    for row in rows {
        assert_eq!(row.include_operand.as_deref(), Some(name), "{result}");
    }
}

#[test]
fn wp5376_include_next_reports_operand_on_every_entry() {
    let dir = super::scratch::scratch("wp5376-next");
    setup(dir.as_ref(), DEF, &INC.replace(NAME, "<wrap.h>"));
    for path in ["a", "b"] {
        fs::create_dir(dir.join(path)).unwrap();
        fs::write(dir.join(path).join("extra.h"), "").unwrap();
    }
    fs::write(dir.join("a/wrap.h"), "#include_next BACKTRACE_HEADER\n").unwrap();
    for compat in LEVELS {
        inspect(dir.as_ref(), compat, &["-Ia", "-Ib"], PpRecordScope::Full, |u| {
            for opts in policies() {
                let result = report(u, &opts);
                refused(&result, NAME);
                named_rows(&result, PlacementHazardRule::RuleEConditionalEntry, 3, NAME);
            }
        });
    }
}

#[test]
fn wp5376_spliced_include_keeps_the_operand_on_the_inactive_branch() {
    let dir = super::scratch::scratch("wp5376-splice");
    let config = format!("{DEF}#ifdef ALT\n#undef BACKTRACE_HEADER\n#endif\n");
    let spliced = BEFORE.replace("#include BACKTRACE_HEADER", "\\\n#include BACKTRACE_HEADER");
    for compat in LEVELS {
        for inc in [BEFORE, spliced.as_str()] {
            setup(dir.as_ref(), &config, inc);
            inspect(dir.as_ref(), compat, &[], PpRecordScope::Full, |u| {
                let result = report(u, &PlacementOptions::off());
                refused(&result, NAME);
                named_rows(&result, PlacementHazardRule::R1InactiveBranch, 1, NAME);
                named_rows(&result, PlacementHazardRule::RuleEConditionalEntry, 3, NAME);
            });
        }
    }
}

#[test]
fn wp5376_unconditional_stringize_refuses_direct_and_transitive_operands() {
    let dir = super::scratch::scratch("wp5376-fixed-stringize");
    // Both definitions precede the conditional. Only reaching the stringize
    // operator makes these operands open, even through the object-like H.
    for compat in LEVELS {
        for (operand, name) in
            [("STR(extra.h)", Some("STR")), ("H", Some("H")), ("\"extra.h\"", None)]
        {
            let inc = format!("#include \"Demangle.h\"\n#include {operand}\n");
            setup(dir.as_ref(), "", &inc);
            let main = format!("#define STR(x) #x\n#define H STR(extra.h)\n{MAIN}");
            fs::write(dir.join("Signals.cpp"), main).unwrap();
            inspect(dir.as_ref(), compat, &[], PpRecordScope::Full, |u| {
                for opts in [PlacementOptions::off(), PlacementOptions::with_a6()] {
                    let result = report(u, &opts);
                    if let Some(name) = name {
                        refused(&result, name);
                        named_rows(&result, PlacementHazardRule::RuleEConditionalEntry, 3, name);
                    } else {
                        let ev = result.verdict.unwrap();
                        assert_eq!(ev.placement.opening, u.ns("legacy"));
                        assert!(ev.assumptions.is_empty());
                    }
                }
            });
        }
    }
}
