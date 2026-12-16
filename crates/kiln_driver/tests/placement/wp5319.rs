//! Conditional definition credit on the observed table (WP-5319).
use super::{
    AssumedExternalMacros, AssumedObservedArms, PlacementOptions, PpRecordScope, WaivedArmTarget,
    before, scratch, with_front_end,
};
use kiln_driver::{AssumedPasteProducts, SkippedDefinitionKind};

const API: &str = "#ifndef API\n#define API\n#endif\n";
const FLAG: &str = "#if !defined(FLAG)\n#define FLAG(n) FLAGS_##n\n#endif\n";
const BAD: &str = "#define DECL(n) namespace changed {";
const LIVE: &str = "#define DECL(n) namespace t { API extern bool n; }";
// Keep the definition proof separate from H3's independent check of
// the previous lexical sibling. The adjacent variant is pinned below.
const CALL: &str = "namespace legacy { DECL(one); int anchor(); int moved(); }\n";

fn both() -> PlacementOptions {
    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true)
}

fn source(pre: &str, skipped: &str, live: &str) -> String {
    format!("{pre}#ifdef ALT\n{skipped}\n#else\n{live}\n#endif\n{CALL}")
}

fn check_receipt(
    receipt: &AssumedObservedArms,
    defs: &[(&str, SkippedDefinitionKind, &str)],
    source: &str,
) {
    let targets = receipt.known().expect("complete definition credit");
    let mut count = 0;
    for target in targets {
        if let WaivedArmTarget::SkippedDefinition {
            arm_file,
            chain_id,
            arm_index,
            file,
            byte_range,
            macro_name,
            kind,
        } = target
        {
            assert!(targets.iter().any(|arm| matches!(arm,
                WaivedArmTarget::ConditionalArm{file,chain_id:c, arm_index:i,..}
                if file == arm_file && c == chain_id && i == arm_index)));
            let directive = &source[byte_range.0 as usize..byte_range.1 as usize];
            assert!(file.ends_with("unit.cpp"), "{target:?}");
            assert!(defs.contains(&(macro_name, *kind, directive)), "{target:?} {directive}");
            count += 1;
        }
    }
    assert_eq!(count, defs.len(), "{targets:?}");
}

#[test]
fn wp5319_observed_table_positive_ladder() {
    use SkippedDefinitionKind::{Define, Undef};
    let dir = scratch::scratch("wp5319-ladder");
    for (label, pre, skipped, live, a5, expected) in [
        (
            "fixed",
            "",
            BAD,
            "#define DECL(n) namespace t { extern bool n; }",
            false,
            vec![("DECL", Define, BAD)],
        ),
        ("fixed helper", "#define API\n", BAD, LIVE, false, vec![("DECL", Define, BAD)]),
        ("live only", "", "", "#define DECL(n) namespace t { extern bool n; }", false, vec![]),
        ("open", API, BAD, LIVE, true, vec![("DECL", Define, BAD)]),
        ("open live only", API, "", LIVE, true, vec![]),
        ("undef", API, "#undef DECL", LIVE, true, vec![("DECL", Undef, "#undef DECL")]),
        (
            "nested",
            API,
            "#ifdef DEEP\n#define DECL(n) namespace changed {\n#endif",
            LIVE,
            true,
            vec![("DECL", Define, BAD)],
        ),
        (
            "two",
            API,
            "#undef DECL\n#define DECL(n) namespace changed {",
            LIVE,
            true,
            vec![("DECL", Undef, "#undef DECL"), ("DECL", Define, BAD)],
        ),
    ] {
        let src = source(pre, skipped, live);
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
                with_front_end(&dir, compat, &[], &src, scope, |u| {
                    let cut = before(&src, "int moved();");
                    let ctx = format!("{label} {compat} {scope:?}\n{src}");
                    assert!(
                        u.at_opts(cut, &PlacementOptions::with_a5_discover_all()).is_err(),
                        "S1 {ctx}"
                    );
                    let a6only = u.at_opts(cut, &PlacementOptions::with_a6());
                    assert_eq!(a6only.is_ok(), !a5, "S2 {ctx} {a6only:?}");
                    let ev = u.at_opts(cut, &both()).unwrap_or_else(|e| panic!("{ctx} {e:?}"));
                    let names = if a5 {
                        AssumedExternalMacros::Known(["API".to_owned()].into())
                    } else {
                        AssumedExternalMacros::None
                    };
                    assert_eq!(ev.assumed_external_macros, names, "{ctx}");
                    check_receipt(&ev.assumed_observed_arms, &expected, &src);
                    assert_eq!(
                        ev.assumed_observed_arms.known().unwrap().len(),
                        1 + expected.len(),
                        "{ctx} {ev:?}"
                    );
                    let allow = PlacementOptions::with_a5_allowlist(["API"])
                        .with_a6_observed_configurations(true);
                    assert_eq!(u.at_opts(cut, &allow), Ok(ev), "{ctx}");
                });
            }
        }
    }
}

#[test]
fn wp5319_composes_with_paste_and_tested_flag() {
    let dir = scratch::scratch("wp5319-paste");
    let decl = "#define DECL() namespace t { API extern bool FLAG(one); }";
    let pre = format!("{FLAG}{API}");
    let src = source(
        &pre,
        "#define USE_OWN 0\n#define DECL() namespace alt {",
        &format!("#define USE_OWN 1\n{decl}"),
    )
    .replace(
        CALL,
        "namespace legacy {\n#if USE_OWN\nDECL();\n#endif\nint anchor(); int moved(); }\n",
    );
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
            with_front_end(&dir, compat, &[], &src, scope, |u| {
                let cut = before(&src, "int moved();");
                assert!(u.at_opts(cut, &both()).is_err(), "S13 live paste");
                let opts = both().with_a7_discover_all();
                let ev = u
                    .at_opts(cut, &opts)
                    .unwrap_or_else(|e| panic!("{compat} {scope:?} {e:?}\n{src}"));
                assert_eq!(
                    ev.assumed_external_macros,
                    AssumedExternalMacros::Known(["API".into(), "FLAG".into()].into())
                );
                assert_eq!(
                    ev.assumed_paste_products,
                    AssumedPasteProducts::Known(["FLAGS_one".into()].into())
                );
                check_receipt(
                    &ev.assumed_observed_arms,
                    &[
                        ("DECL", SkippedDefinitionKind::Define, "#define DECL() namespace alt {"),
                        ("USE_OWN", SkippedDefinitionKind::Define, "#define USE_OWN 0"),
                    ],
                    &src,
                );
                let allow = PlacementOptions::with_a5_allowlist(["FLAG", "API"])
                    .with_a6_observed_configurations(true)
                    .with_a7_allowlist(["FLAGS_one"]);
                assert_eq!(u.at_opts(cut, &allow), Ok(ev));
            });
        }
    }
}

#[test]
fn wp5319_tests_inside_skipped_arms_are_still_open() {
    let dir = scratch::scratch("wp5319-knob");
    let other = "#define DECL(n) other(n)";
    let src = source(
        "",
        &format!("#ifdef KNOB\n#endif\n{other}"),
        "#define DECL(n) namespace t { struct KNOB; extern bool n; }",
    );
    for (compat, clang) in
        [("-fclang-compat=19", "clang++-19"), ("-fclang-compat=22", "clang++-22")]
    {
        if std::process::Command::new(clang).arg("--version").output().is_ok() {
            super::compile_with_clang(
                clang,
                &dir,
                &format!("{src}auto witness = &legacy::moved;"),
                &[],
            );
            super::compile_with_clang(
                clang,
                &dir,
                &format!("{src}auto witness = &shifted::moved;"),
                &["-DKNOB=q; } } namespace shifted { namespace u { struct r"],
            );
        }
        with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
            let cut = before(&src, "int moved();");
            assert!(u.at_opts(cut, &PlacementOptions::with_a6()).is_err(), "S3");
            let result = u.at_opts(cut, &both()).unwrap();
            assert_eq!(
                result.assumed_external_macros,
                AssumedExternalMacros::Known(["KNOB".into()].into())
            );
            check_receipt(
                &result.assumed_observed_arms,
                &[("DECL", SkippedDefinitionKind::Define, other)],
                &src,
            );
        });
    }
}

#[test]
fn wp5319_live_hazards_and_unreduced_facts_still_refuse() {
    let dir = scratch::scratch("wp5319-twins");
    let paste = "#define DECL() namespace t { API extern bool FLAG(one); }";
    for (label, src) in [
        ("S4", source("#ifndef API\n#define API namespace nonneutral {}\n#endif\n", BAD, LIVE)),
        ("S5 undef", source(API, BAD, &format!("#undef DECL\n{LIVE}"))),
        ("S5 differing", source(&format!("{API}#define DECL(n) int n;\n"), BAD, LIVE)),
        (
            "S5 later",
                "namespace legacy { int DECL; int moved(); }\n#ifdef ALT\n#define DECL namespace other {\n#else\n#define DECL harmless\n#endif\n".to_owned(),
        ),
        ("S8 push", source(API, &format!("#pragma push_macro(\"DECL\")\n{BAD}"), LIVE)),
        ("S8 pop", source(API, &format!("#pragma pop_macro(\"DECL\")\n{BAD}"), LIVE)),
        ("S9", source(API, &format!("#define D defined\n{BAD}"), LIVE)),
        (
            "S11",
            source(&format!("{FLAG}{API}"), &format!("#define FLAGS_one changed\n{BAD}"), paste)
                .replace("DECL(one);", "DECL();"),
        ),
        (
            "S13",
            source(API, BAD, "#define DECL(n) namespace t { API extern bool n;")
                .replace("int moved(); }", "int moved(); } }"),
        ),
    ] {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
                let result =
                    u.at_opts(before(&src, "int moved();"), &both().with_a7_discover_all());
                assert!(result.is_err(), "{label} {compat}: {result:?}\n{src}");
            });
        }
    }
}

#[test]
fn wp5319_skipped_header_credits_its_own_directive_range() {
    let dir = scratch::scratch("wp5319-header");
    let header = format!("// skipped\n{BAD}\n#define UNRELATED 3\n");
    std::fs::write(dir.join("other.h"), &header).unwrap();
    let src = source(API, "#include \"other.h\"", LIVE);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
            let ev = u.at_opts(before(&src, "int moved();"), &both()).unwrap();
            let targets = ev.assumed_observed_arms.known().unwrap();
            assert_eq!(targets.len(), 3, "{targets:?}");
            assert!(targets.iter().any(|a| matches!(
                a,
                WaivedArmTarget::SkippedInclude { chain_id: 1, arm_index: 0, .. }
            )));
            assert!(targets.iter().any(|a| matches!(
                a,
                WaivedArmTarget::ConditionalArm { chain_id: 1, arm_index: 0, .. }
            )));
            assert!(targets.iter().any(|a|matches!(a,WaivedArmTarget::SkippedDefinition {chain_id:1,arm_index:0,arm_file,file,byte_range,macro_name,..}
                if file.ends_with("other.h") && arm_file.ends_with("unit.cpp") && macro_name=="DECL" && &header[byte_range.0 as usize..byte_range.1 as usize]==BAD)));
        });
    }
}

#[test]
fn wp5319_two_commands_list_opposite_arms_and_same_command_conflicts() {
    let dir = scratch::scratch("wp5319-commands");
    let alt = "#define DECL(n) namespace alternate { API extern bool n; }";
    let src = source(API, alt, LIVE);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (arg, arm, other) in [("-UALT", 0, alt), ("-DALT", 1, LIVE)] {
            with_front_end(&dir, compat, &[arg], &src, PpRecordScope::Full, |u| {
                let ev = u.at_opts(before(&src, "int moved();"), &both()).unwrap();
                check_receipt(
                    &ev.assumed_observed_arms,
                    &[("DECL", SkippedDefinitionKind::Define, other)],
                    &src,
                );
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert!(arms.iter().any(|a| matches!(a,WaivedArmTarget::ConditionalArm {chain_id:1,arm_index,..} if *arm_index==arm)));
                assert_eq!(arms.len(), 2);
            });
        }
        std::fs::write(dir.join("twice.h"), format!("#ifdef ALT\n{alt}\n#else\n{LIVE}\n#endif\n"))
            .unwrap();
        let twice = format!("{API}#include \"twice.h\"\n#define ALT\n#include \"twice.h\"\n{CALL}");
        with_front_end(&dir, compat, &[], &twice, PpRecordScope::Full, |u| {
            assert!(u.at_opts(before(&twice, "int moved();"), &both()).is_err(), "S6");
        });
    }
}

#[test]
fn wp5319_external_query_credits_only_a_skipped_obstacle() {
    use super::{ExternalMacroNeutrality, external_macro_neutrality_with_options};
    let dir = scratch::scratch("wp5319-neutral");
    let skipped = "#define M namespace unbalanced {";
    let src = format!(
        "#ifdef ALT\n{skipped}\n#else\n#define M\n#endif\nnamespace legacy {{ M int moved(); }}\n"
    );
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
            let opts = PlacementOptions::with_a6();
            let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "M", &opts);
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
            check_receipt(
                &ev.assumed_observed_arms,
                &[("M", SkippedDefinitionKind::Define, skipped)],
                &src,
            );
            let placed = u.at_opts(before(&src, "int moved();"), &opts).unwrap();
            assert_eq!(placed.assumed_observed_arms, ev.assumed_observed_arms);
        });
    }
}

#[test]
fn wp5319_platform_and_ordinary_proof_are_unchanged() {
    let dir = scratch::scratch("wp5319-platform");
    let sys = dir.join("sys");
    std::fs::create_dir_all(&sys).unwrap();
    std::fs::write(sys.join("api.h"), "#define API\n").unwrap();
    let src =
        source("#include <api.h>\n", &format!("#define API namespace changed {{\n{BAD}"), LIVE);
    let clean = source("", "#define DECL(n) int n", "#define DECL(n) int n");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            &dir,
            compat,
            &["-isystem", sys.to_str().unwrap()],
            &src,
            PpRecordScope::Full,
            |u| {
                let result = u.at_opts(before(&src, "int moved();"), &both());
                assert!(result.is_err(), "S12: {result:?}");
            },
        );
        with_front_end(&dir, compat, &[], &clean, PpRecordScope::Full, |u| {
            let result = u.at_opts(before(&clean, "int moved();"), &both()).unwrap();
            assert_eq!(result.assumed_observed_arms, AssumedObservedArms::None);
        });
    }
}

#[test]
fn wp5319_does_not_waive_the_preceding_sibling_check() {
    let dir = scratch::scratch("wp5319-adjacent");
    for src in [
        source(API, BAD, LIVE),
        format!("{API}{LIVE}\n{CALL}"),
        source(
            "",
            "#ifdef KNOB\n#endif\n#define DECL(n) other(n)",
            "#define DECL(n) namespace t { struct KNOB; extern bool n; }",
        ),
    ] {
        let adjacent = src.replace("int anchor(); ", "");
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(&dir, compat, &[], &adjacent, PpRecordScope::Full, |u| {
                assert!(u.at_opts(before(&adjacent, "int moved();"), &both()).is_err());
            });
        }
    }
}

#[test]
fn wp5319_googletest_declarations_charge_only_the_used_directives() {
    // Inline only the forwarded argument to isolate X5 from X4. Keep
    // the two gating conditions and the exact names at the real sites.
    let dir = scratch::scratch("wp5319-gtest");
    let src = r"#if !defined(GTEST_FLAG)
#define GTEST_FLAG(name) FLAGS_gtest_##name
#endif
#ifndef GTEST_API_
#define GTEST_API_
#endif
#ifdef GTEST_HAS_ABSL
#define GTEST_USE_OWN_FLAGFILE_FLAG_ 0
#define GTEST_DECLARE_bool_(name) ABSL_DECLARE_FLAG(bool, GTEST_FLAG_NAME_(name))
#define GTEST_DECLARE_int32_(name) ABSL_DECLARE_FLAG(int, GTEST_FLAG_NAME_(name))
#define GTEST_DECLARE_string_(name) ABSL_DECLARE_FLAG(string, GTEST_FLAG_NAME_(name))
#define GTEST_DEFINE_bool_(name) ABSL_DEFINE_FLAG(bool, GTEST_FLAG_NAME_(name))
#else
#define GTEST_USE_OWN_FLAGFILE_FLAG_ 1
#define GTEST_DECLARE_bool_(name) namespace testing { GTEST_API_ extern bool GTEST_FLAG(death_test_use_fork); }
#define GTEST_DECLARE_int32_(name) namespace testing { GTEST_API_ extern int GTEST_FLAG(repeat); }
#define GTEST_DECLARE_string_(name) namespace testing { GTEST_API_ extern char* GTEST_FLAG(flagfile); }
#endif
GTEST_DECLARE_bool_(death_test_use_fork);
GTEST_DECLARE_int32_(repeat);
#if GTEST_USE_OWN_FLAGFILE_FLAG_
GTEST_DECLARE_string_(flagfile);
#endif
int anchor();
namespace legacy { int moved(); }
";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(&dir, compat, &[], src, PpRecordScope::Full, |u| {
            let cut = before(src, "int moved();");
            let allow = PlacementOptions::with_a5_allowlist(["GTEST_API_", "GTEST_FLAG"])
                .with_a6_observed_configurations(true)
                .with_a7_allowlist([
                    "FLAGS_gtest_death_test_use_fork",
                    "FLAGS_gtest_repeat",
                    "FLAGS_gtest_flagfile",
                ]);
            let ev = u.at_opts(cut, &both().with_a7_discover_all()).unwrap();
            assert_eq!(u.at_opts(cut, &allow), Ok(ev.clone()));
            assert_eq!(
                ev.assumed_external_macros,
                AssumedExternalMacros::Known(["GTEST_API_".into(), "GTEST_FLAG".into()].into())
            );
            assert_eq!(
                ev.assumed_paste_products,
                AssumedPasteProducts::Known(
                    [
                        "FLAGS_gtest_death_test_use_fork".into(),
                        "FLAGS_gtest_repeat".into(),
                        "FLAGS_gtest_flagfile".into()
                    ]
                    .into()
                )
            );
            let expected = [
                "GTEST_USE_OWN_FLAGFILE_FLAG_",
                "GTEST_DECLARE_bool_",
                "GTEST_DECLARE_int32_",
                "GTEST_DECLARE_string_",
            ]
            .map(|name| {
                (
                    name,
                    SkippedDefinitionKind::Define,
                    src.lines().find(|l| l.starts_with(&format!("#define {name}"))).unwrap(),
                )
            });
            check_receipt(&ev.assumed_observed_arms, &expected, src);
            assert_eq!(ev.assumed_observed_arms.known().unwrap().len(), 5);
        });
    }
}
/// The (file, chain, arm) link between a directive and its exclusion
/// survives a fresh preprocessing record. Another command can select the
/// opposite arm without changing any of the header bytes.
#[test]
fn wp5319_header_receipts_follow_the_selected_arm() {
    let dir = scratch::scratch("wp5319-header-replay");
    let alt = "#define DECL(n) namespace alternate { API extern bool n; }";
    let header = format!("#ifdef ALT\n{alt}\n#else\n{LIVE}\n#endif\n");
    std::fs::write(dir.join("selector.h"), &header).unwrap();
    let src = format!("{API}#include \"selector.h\"\n{CALL}");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let receipt = |flags: &[&str], index, condition: &str, line: &str| {
            let mut found = None;
            with_front_end(&dir, compat, flags, &src, PpRecordScope::Full, |u| {
                let ev = u.at_opts(before(&src, "int moved();"), &both()).unwrap();
                let path = u.sm.file_name(u.file("selector.h")).to_owned();
                let range = |text: &str| {
                    let start = before(&header, text);
                    (u32::try_from(start).unwrap(), u32::try_from(start + text.len()).unwrap())
                };
                let expected = [
                    WaivedArmTarget::ConditionalArm {
                        file: path.clone(),
                        chain_id: 0,
                        arm_index: index,
                        byte_range: range(condition),
                        condition_text: condition.to_owned(),
                    },
                    WaivedArmTarget::SkippedDefinition {
                        arm_file: path.clone(),
                        chain_id: 0,
                        arm_index: index,
                        file: path,
                        byte_range: range(line),
                        macro_name: "DECL".to_owned(),
                        kind: SkippedDefinitionKind::Define,
                    },
                ];
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::Known(expected.into()));
                found = Some(ev.assumed_observed_arms);
            });
            found.unwrap()
        };
        let first = receipt(&["-UALT"], 0, "#ifdef ALT", alt);
        assert_eq!(first, receipt(&["-UALT", "-DUNRELATED=1"], 0, "#ifdef ALT", alt));
        assert_ne!(first, receipt(&["-DALT"], 1, "#else", LIVE));
    }
}
