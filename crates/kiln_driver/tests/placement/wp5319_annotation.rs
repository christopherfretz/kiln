//! WP-5319. Export annotations in an observed declaration wrapper.
use super::{
    AssumedObservedArms, BTreeSet, PlacementOptions, PpRecordScope, WaivedArmTarget, before,
    scratch, with_front_end, wp5319_skipped_define,
};

// Keep the platform and attribute selectors intact. Spell each paste
// directly so the separate forwarded-argument proof is not needed.
const ATTRIBUTE: &str = "#ifdef __has_attribute
#define GTEST_HAVE_ATTRIBUTE_(x) __has_attribute(x)
#else
#define GTEST_HAVE_ATTRIBUTE_(x) 0
#endif
";
const FLAT: &str = r#"#ifdef _MSC_VER
#define GTEST_API_ __declspec(dllimport)
#else
#define GTEST_API_ __attribute__((visibility("default")))
#endif
"#;
const NESTED: &str = r#"#ifndef GTEST_API_
#ifdef _MSC_VER
#if GTEST_LINKED_AS_SHARED_LIBRARY
#define GTEST_API_ __declspec(dllimport)
#elif GTEST_CREATE_SHARED_LIBRARY
#define GTEST_API_ __declspec(dllexport)
#endif
#elif GTEST_HAVE_ATTRIBUTE_(visibility)
#define GTEST_API_ __attribute__((visibility("default")))
#endif
#endif
"#;
const FALLBACK: &str = "#ifndef GTEST_API_
#define GTEST_API_
#endif
";
const FLAGS: &str = "#if !defined(GTEST_FLAG)
#define GTEST_FLAG_NAME_(name) gtest_##name
#define GTEST_FLAG(name) FLAGS_gtest_##name
#endif
namespace types { using int32_t = int; struct string {}; }
#ifdef GTEST_HAS_ABSL
#define GTEST_DECLARE_bool_(name) ABSL_DECLARE_FLAG(bool, GTEST_FLAG_NAME_(name))
#define GTEST_DECLARE_int32_(name) ABSL_DECLARE_FLAG(types::int32_t, GTEST_FLAG_NAME_(name))
#define GTEST_DECLARE_string_(name) ABSL_DECLARE_FLAG(types::string, GTEST_FLAG_NAME_(name))
#define GTEST_USE_OWN_FLAGFILE_FLAG_ 0
#define GTEST_DEFINE_bool_(name) ABSL_FLAG(bool, GTEST_FLAG_NAME_(name))
#else
#define GTEST_DECLARE_bool_(name) namespace testing { GTEST_API_ extern bool FLAGS_gtest_##name; }
#define GTEST_DECLARE_int32_(name) namespace testing { GTEST_API_ extern types::int32_t FLAGS_gtest_##name; }
#define GTEST_DECLARE_string_(name) namespace testing { GTEST_API_ extern ::types::string FLAGS_gtest_##name; }
#define GTEST_USE_OWN_FLAGFILE_FLAG_ 1
#endif
GTEST_DECLARE_bool_(enabled);
GTEST_DECLARE_int32_(count);
#if GTEST_USE_OWN_FLAGFILE_FLAG_
GTEST_DECLARE_string_(file);
#endif
int anchor();
namespace legacy { int moved(); }
";

#[derive(Debug, Clone, Copy)]
enum Selector {
    Flat,
    FlatFallback,
    Nested,
    Full,
}

impl Selector {
    fn source(self) -> String {
        let api = match self {
            Self::Flat => FLAT.to_owned(),
            Self::FlatFallback => format!("{FLAT}{FALLBACK}"),
            Self::Nested => NESTED.replace("#elif GTEST_HAVE_ATTRIBUTE_(visibility)", "#elif 1"),
            Self::Full => format!("{NESTED}{FALLBACK}"),
        };
        format!("{ATTRIBUTE}{api}{FLAGS}")
    }

    fn receipt(self, file: &str, src: &str) -> AssumedObservedArms {
        // Select by physical directive (including repeated #ifndef
        // and #endif lines). Check the actual byte ranges as well as IDs.
        let arm = |chain_id, arm_index, text: &str, occurrence| {
            let start = src.match_indices(text).nth(occurrence).unwrap().0;
            let condition = if text == "#endif" { "implicit #else" } else { text };
            WaivedArmTarget::ConditionalArm {
                file: file.to_owned(),
                chain_id,
                arm_index,
                byte_range: (
                    u32::try_from(start).unwrap(),
                    u32::try_from(start + text.len()).unwrap(),
                ),
                condition_text: condition.to_owned(),
            }
        };
        let api = |chain_id, line: &str| {
            // Match the whole directive: the empty fallback is a prefix
            // of both the platform definitions and the live annotation.
            let start = before(src, &format!("{line}\n"));
            WaivedArmTarget::SkippedDefinition {
                arm_file: file.to_owned(),
                file: file.to_owned(),
                chain_id,
                arm_index: 0,
                byte_range: (
                    u32::try_from(start).unwrap(),
                    u32::try_from(start + line.len()).unwrap(),
                ),
                macro_name: "GTEST_API_".to_owned(),
                kind: kiln_driver::SkippedDefinitionKind::Define,
            }
        };
        let nested = matches!(self, Self::Nested | Self::Full);
        let msc = if nested { 2 } else { 1 };
        let mut set = BTreeSet::from([
            arm(msc, 0, "#ifdef _MSC_VER", 0),
            api(msc, "#define GTEST_API_ __declspec(dllimport)"),
        ]);
        if nested {
            // Both DLL definitions are skipped by the enclosing _MSC_VER
            // arm. Its own unselected fallback and the outer name guard
            // also govern the live definition.
            set.insert(api(msc, "#define GTEST_API_ __declspec(dllexport)"));
            set.insert(arm(2, 2, "#endif", 2));
            set.insert(arm(1, 1, "#endif", 3));
        }
        if matches!(self, Self::Full) {
            set.insert(arm(0, 1, "#else", 0));
        }
        if matches!(self, Self::FlatFallback | Self::Full) {
            let fallback = if nested { 4 } else { 2 };
            set.insert(arm(fallback, 0, "#ifndef GTEST_API_", usize::from(nested)));
            set.insert(api(fallback, "#define GTEST_API_"));
        }
        let absl = match self {
            Self::Flat => 3,
            Self::FlatFallback => 4,
            Self::Nested => 5,
            Self::Full => 6,
        };
        set.insert(arm(absl, 0, "#ifdef GTEST_HAS_ABSL", 0));
        for name in [
            "GTEST_DECLARE_bool_",
            "GTEST_DECLARE_int32_",
            "GTEST_DECLARE_string_",
            "GTEST_USE_OWN_FLAGFILE_FLAG_",
        ] {
            let line =
                src.lines().find(|line| line.starts_with(&format!("#define {name}"))).unwrap();
            set.insert(wp5319_skipped_define(file, src, absl, 0, name, line));
        }
        AssumedObservedArms::Known(set)
    }
}

#[test]
fn wp5319_declarations_with_export_selectors_charge_the_exact_directives() {
    let dir = scratch::scratch("wp5319-export");
    let off = PlacementOptions::with_a5_discover_all().with_a7_discover_all();
    let on = off.clone().with_a6_observed_configurations(true);
    for selector in [Selector::Flat, Selector::FlatFallback, Selector::Nested, Selector::Full] {
        let src = selector.source();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
                with_front_end(&dir, compat, &[], &src, scope, |u| {
                    let cut = before(&src, "int moved();");
                    assert!(u.at_opts(cut, &off).is_err(), "{selector:?} {compat} {scope:?}");
                    let answer = u.at_opts(cut, &on);
                    // Only the flat selector avoids the full-record
                    // declaration-position and operand proof of WP-5309.
                    if scope == PpRecordScope::Structure && !matches!(selector, Selector::Flat) {
                        assert!(
                            matches!(answer, Err(super::R::ConditionalArmChangesScope { .. })),
                            "{selector:?} {compat} {scope:?}: {answer:?}"
                        );
                        return;
                    }
                    let proof =
                        answer.unwrap_or_else(|e| panic!("{selector:?} {compat} {scope:?}: {e:?}"));
                    assert_eq!(
                        proof.assumed_observed_arms,
                        selector.receipt(u.sm.file_name(u.main), &src),
                        "{selector:?} {compat} {scope:?}"
                    );
                });
            }
        }
    }
}

#[test]
fn wp5319_pasted_export_name_must_be_the_only_identifier_of_the_declarator() {
    let dir = scratch::scratch("wp5319-export-paste");
    let opts = PlacementOptions::with_a5_discover_all()
        .with_a7_discover_all()
        .with_a6_observed_configurations(true);
    for (prefix, declaration) in [
        ("using FLAGS_gtest_enabled = bool;", "FLAGS_gtest_##name value"),
        ("namespace FLAGS_gtest_enabled { using type = bool; }", "FLAGS_gtest_##name::type value"),
        ("", "bool first, FLAGS_gtest_##name"),
    ] {
        let control = format!("{prefix}\n{}", Selector::Full.source());
        let src = control.replace("bool FLAGS_gtest_##name", declaration);
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(&dir, compat, &[], &control, PpRecordScope::Full, |u| {
                u.at_opts(before(&control, "int moved();"), &opts).unwrap();
            });
            with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
                assert!(
                    u.at_opts(before(&src, "int moved();"), &opts).is_err(),
                    "{declaration} {compat}"
                );
            });
        }
    }
}
