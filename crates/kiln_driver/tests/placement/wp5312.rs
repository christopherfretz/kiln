//! WP-5312. Check both halves of the command proof and the retained A5 name.
use super::{
    AssumedExternalMacros, AssumedObservedArms, ExternalMacroNeutrality, PlacementAssumptions,
    PlacementOptions, PpRecordScope, Unit, WP5309_EXPORT, WaivedArmTarget, before,
    external_macro_neutrality, external_macro_neutrality_with_options, scratch, with_front_end,
};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];
const GNU: &str = "__attribute__((deprecated(message)))";
const STANDARD: &str = "[[deprecated(message)]]";
const MS: &str = "__declspec(deprecated(message))";
const DEFS: &str = "#if !defined(OLD)
#if defined(_MSC_VER)
#define OLD(message) __declspec(deprecated(message))
#elif defined(__GNUC__)
#define OLD(message) __attribute__((deprecated(message)))
#else
#define OLD(message)
#endif
#endif
";
const USE: &str = r#"OLD(
    "The old call is deprecated, "
    "please use the new call.")
constexpr bool IsDeprecated() { return true; }
"#;
const CUT: &str = "namespace n { int moved(); }\n";

fn discover() -> PlacementOptions {
    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true)
}

fn check(u: &Unit<'_>, src: &str) {
    let cut = before(src, "int moved");
    let found = u.at_opts(cut, &discover()).unwrap();
    let names = found.assumed_external_macros.known().expect("identified all external names");
    assert!(names.contains("OLD"));
    let replay = |drop_old: bool| {
        u.at_opts(
            cut,
            &PlacementOptions::with_a5_allowlist(
                names.iter().filter(|s| !drop_old || *s != "OLD").cloned(),
            )
            .with_a6_observed_configurations(true),
        )
    };
    assert_eq!(replay(false), Ok(found.clone()));
    assert!(replay(true).is_err());
    assert!(u.at(cut).is_err());
    assert!(u.at_opts(cut, &PlacementOptions::with_a6()).is_err());
    assert!(u.at_opts(cut, &PlacementOptions::with_a5_allowlist(names.iter().cloned())).is_err());
    assert_eq!(
        u.at_opts(cut, &PlacementOptions::with_a5_discover_all()).unwrap().assumed_external_macros,
        AssumedExternalMacros::Unknown
    );
    let ev = external_macro_neutrality_with_options(
        u.ast,
        u.sm,
        u.pp,
        "OLD",
        &PlacementOptions::with_a6(),
    );
    assert!(matches!(
        external_macro_neutrality(u.ast, u.sm, u.pp, "OLD"),
        ExternalMacroNeutrality::Unknown(_)
    ));
    assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
    assert_eq!(ev.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
    let arms = ev.assumed_observed_arms.known().unwrap();
    assert_eq!(arms.len(), 2);
    for (i, guard) in [(0, "#if defined(_MSC_VER)"), (2, "#else")] {
        assert!(arms.iter().any(|arm| matches!(arm, WaivedArmTarget::ConditionalArm {arm_index, condition_text, ..} if *arm_index == i && condition_text == guard)), "{arms:?}");
    }
    assert!(arms.is_subset(found.assumed_observed_arms.known().unwrap()));
}

#[test]
fn wp5312_adjacent_literals_and_skipped_declarations() {
    let dir = scratch::scratch("wp5312-literals");
    for body in [GNU, STANDARD] {
        let defs = DEFS.replace(GNU, body);
        let src = format!(
            "{defs}{USE}#if 0\nclass OLD(\"a\") Foo;\nOLD(\"b\") int other();\n#endif\n{CUT}"
        );
        for compat in COMPATS {
            with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| check(&u, &src));
        }
    }
}

#[test]
fn wp5312_combined_header_is_independent_of_first_witness() {
    let dir = scratch::scratch("wp5312-combined");
    let src = format!("#include \"decl.h\"\n{CUT}");
    for decls in [format!("API int next();\n{USE}"), format!("{USE}API int next();\n")] {
        let header =
            format!("#ifndef DECL_H\n#define DECL_H\n{WP5309_EXPORT}{DEFS}{decls}#endif\n");
        std::fs::write(dir.join("decl.h"), header).unwrap();
        for compat in COMPATS {
            with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
                check(&u, &src);
                let found = u.at_opts(before(&src, "int moved"), &discover()).unwrap();
                assert!(found.assumed_external_macros.known().unwrap().contains("API"));
                assert_eq!(found.assumed_observed_arms.known().unwrap().len(), 4);
            });
        }
    }
}

fn refused(u: &Unit<'_>, src: &str) {
    let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "OLD", &discover());
    assert_ne!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{src}\n{ev:?}");
    assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
    let opts = PlacementOptions::with_a5_allowlist([
        "OLD",
        "deprecated",
        "__declspec",
        "__attribute__",
        "ALIAS",
        "ARG",
    ])
    .with_a6_observed_configurations(true);
    assert!(u.at_opts(before(src, "int moved"), &opts).is_err(), "{src}");
}

#[test]
fn wp5312_refuses_escaping_parameters_and_unsafe_alternatives() {
    let dir = scratch::scratch("wp5312-alternatives");
    for alt in [
        "namespace bad {",
        "}",
        "extern \"C\" {",
        "message",
        "[[deprecated(message)]] message",
        "__declspec(deprecated(message)) {",
        "__declspec(deprecated(OTHER(message)))",
        "__attribute__((deprecated(#message)))",
        "[[deprecated(mes ## sage)]]",
        "ALIAS(message)",
        "__attribute__((deprecated(message),unused))",
        "[[deprecated(message)]] int extra;",
    ] {
        let src = format!("{}{USE}{CUT}", DEFS.replace(MS, alt));
        for compat in COMPATS {
            with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| refused(&u, &src));
        }
    }
}

#[test]
fn wp5312_refuses_alias_directive_and_non_declaration_sites() {
    let dir = scratch::scratch("wp5312-positions");
    for extra in [
        "#define ALIAS OLD",
        "#define WRAP(p) OLD(p)",
        "#define NESTED(p) WRAP(OLD(p))",
        "#if 0\n#undef OLD\n#endif",
        "#if 0\n#define deprecated BAD\n#endif",
        "#if 0\n#define OLD(x,y)\n#endif",
        "#if 0\n#define OLD(x,...)\n#endif",
        "#if 0\n#define OLD (message)\n#endif",
        "#if 0\n#define ALIAS OLD(\"x\")\n#endif",
        "#define ARG \"old\"\nOLD(ARG) int aliased();",
        "#define STR(x) #x\nconst char *s = STR(OLD(\"x\"));",
        "#if 0\nOLD(a, b) int f();\n#endif",
        "#if 0\nOLD() int f();\n#endif",
        "#if 0\nOLD(\"x\" BAD) int f();\n#endif",
        "#if 0\nOLD(}) int f();\n#endif",
        "#if 0\nint n = OLD(\"x\") 1;\n#endif",
        "#if 0\nvoid f(OLD(\"x\") int x);\n#endif",
        "#if 0\nOLD(\"x\") return n;\n#endif",
        "#if 0\n#if OLD(\"x\")\n#endif\n#endif",
        "#if 0\nint n =\n#if 1\nOLD(\"x\") int f();\n#endif\n#endif",
        "#if 0\nWRAP(\n#if 1\n)\n#else\nOLD(\"x\") int f();\n#endif\n#endif",
    ] {
        let src = format!("{DEFS}{USE}{extra}\n{CUT}");
        for compat in COMPATS {
            with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| refused(&u, &src));
        }
    }
}

#[test]
fn wp5312_standard_and_empty_alternatives_check_even_unexpanded_calls() {
    let dir = scratch::scratch("wp5312-standard");
    // An empty alternative looks like a self-contained skipped definition.
    // Its existence cannot discharge a use-position or argument obligation.
    for live in [true, false] {
        let defs = format!(
            "#ifndef OLD\n#if {}\n#define OLD(message) {STANDARD}\n#else\n#define OLD(message)\n#endif\n#endif\n",
            u8::from(live)
        );
        for compat in COMPATS {
            let src = format!("{defs}{USE}{CUT}");
            with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
                let query =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "OLD", &discover());
                assert_eq!(query.verdict, ExternalMacroNeutrality::HeadNeutral);
                let replay = PlacementOptions::with_a5_allowlist(["OLD"])
                    .with_a6_observed_configurations(true);
                let found = u.at_opts(before(&src, "int moved"), &replay).unwrap();
                assert_eq!(found.assumed_observed_arms, query.assumed_observed_arms);
                let arms = query.assumed_observed_arms.known().unwrap();
                assert_eq!(arms.len(), 1);
                assert!(
                    matches!(arms.first(),Some(WaivedArmTarget::ConditionalArm {arm_index, ..}) if *arm_index == u32::from(live))
                );
            });
            with_front_end(&dir, compat, &["-DALIAS=OLD"], &src, PpRecordScope::Full, |u| {
                refused(&u, &src);
            });
            let src = format!("{defs}{USE}#if 0\nOLD(BAD) int no();\n#endif\n{CUT}");
            with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| refused(&u, &src));
        }
    }
}

#[test]
fn wp5312_single_direct_declaration_has_no_arm_obligation() {
    let dir = scratch::scratch("wp5312-single");
    for body in [GNU, STANDARD] {
        let defs = format!("#ifndef OLD\n#define OLD(message) {body}\n#endif\n");
        for compat in COMPATS {
            let src = format!("{defs}{USE}{CUT}");
            with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, "OLD"),
                    ExternalMacroNeutrality::HeadNeutral
                );
                let opts = PlacementOptions::with_a5_allowlist(["OLD"]);
                let ev = u.at_opts(before(&src, "int moved"), &opts).unwrap();
                assert_eq!(
                    ev.assumed_external_macros,
                    AssumedExternalMacros::Known(["OLD".to_owned()].into())
                );
                assert!(ev.assumed_observed_arms.is_none());
            });
            with_front_end(&dir, compat, &["-DALIAS=OLD"], &src, PpRecordScope::Full, |u| {
                refused(&u, &src);
            });
            let src = format!("{defs}{USE}#if 0\nOLD(BAD) int no();\n#endif\n{CUT}");
            with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| refused(&u, &src));
        }
    }
}
