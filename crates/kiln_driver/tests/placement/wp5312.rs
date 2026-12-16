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

const WRAP: &str = "\
#define STR(x) #x
#define XSTR(x) STR(x)
#define WRAP(x) static const char wrapped[] = XSTR(x);
";
const PASTE: &str = "#define CAT(a,b) a##b\n";

/// Query independently of placement. An unrelated placement hazard can
/// hide an unsound query, and A6 can waive an entire skipped arm.
fn query_refused(u: &Unit<'_>, src: &str) {
    for opts in [PlacementOptions::with_a6(), discover()] {
        let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "OLD", &opts);
        assert!(matches!(ev.verdict, ExternalMacroNeutrality::Unknown(_)), "{src}\n{ev:?}");
        assert_eq!(ev.assumptions, PlacementAssumptions::NONE, "{src}");
        assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{src}");
    }
}

fn check_extra(dir: &std::path::Path, extra: &str, neutral: bool) {
    let src = format!("{DEFS}{USE}{extra}\n{CUT}");
    for compat in COMPATS {
        with_front_end(dir, compat, &[], &src, PpRecordScope::Full, |u| {
            if neutral {
                let ev =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "OLD", &discover());
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{src}");
                assert_eq!(ev.assumed_observed_arms.known().unwrap().len(), 2);
            } else {
                query_refused(&u, &src);
            }
        });
    }
}

#[test]
fn wp5312_argument_depth_and_expansion_openers() {
    let dir = scratch::scratch("wp5312-openers");
    for (defs, call) in [
        ("", "WRAP(; OLD(\"m\") int f(); )"),
        ("#define BEGIN WRAP(\n", "BEGIN ; OLD(\"m\") int f(); )"),
    ] {
        check_extra(&dir, &format!("{WRAP}{defs}{call}"), false);
        check_extra(&dir, &format!("{WRAP}{defs}#if 0\n{call}\n#endif"), false);
    }
    // A new file starts with a fresh lexical context. Its first token
    // can still be a parameter if a preceding file ended after `(`.
    for header in ["open2.h", "pre.h"] {
        std::fs::write(dir.join(header), "void hf(\n").unwrap();
    }
    // A later OLD would see the unmatched closer in the main file
    // and independently refuse, masking the header EOF check.
    for (args, prefix) in [
        (&[][..], format!("{DEFS}{USE}#include \"open2.h\"\n")),
        (&["-include", "pre.h"][..], DEFS.to_owned()),
    ] {
        let src = format!("{prefix}OLD(\"m\") int p = 1);\n{CUT}");
        for compat in COMPATS {
            with_front_end(&dir, compat, args, &src, PpRecordScope::Full, |u| {
                let ev =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "OLD", &discover());
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::Unknown(super::UnknownNeutralityReason::MacroAlias),
                    "{compat} {args:?}\n{src}\n{ev:?}",
                );
                refused(&u, &src);
            });
        }
    }
    // Isolate the replacement-list check from the use and EOF checks.
    for extra in [
        "#define BEGIN WRAP(",
        "#if 0\n#define BEGIN WRAP(\n#endif",
        "#if 0\n#define OPEN [\n#endif",
        "#if 0\n#define CLOSE ]\n#endif",
        "#if 0\n(\n#endif",
        "#if 0\n[\n#endif",
    ] {
        check_extra(&dir, extra, false);
    }
    check_extra(&dir, &format!("{WRAP}WRAP(int ok;);\nOLD(\"m\") int f();"), true);
}

#[test]
fn wp5312_sibling_context_and_declaration_boundaries() {
    let dir = scratch::scratch("wp5312-siblings");
    for extra in [
        // A semicolon inside an invocation cannot start a declaration.
        "WRAP(; OLD(\"x\") int f();)",
        // All exits must be boundaries, even if the last one is clean.
        "#if 1\nint n =\n#else\n;\n#endif\nOLD(\"x\") int f();",
        // Neither the closing parenthesis nor the semicolon in a sibling
        // belongs to the arm containing OLD.
        "WRAP(\n#if 1\n);\n#else\nOLD(\"x\") int f();\n#endif",
        "int n =\n#if 1\n0;\n#else\nOLD(\"x\") int f();\n#endif",
        "int n =\n#if 1\n0;\n#elif ALT\nOLD(\"x\") int f();\n#endif",
        "return class OLD(\"x\") Foo;",
        "using X = struct OLD(\"x\") Foo;",
        // The bad character literal can consume its line's semicolon.
        // A fresh semicolon isolates the lexer error from a bad boundary.
        "int q = 'x;\nOLD(\"x\") int f();",
        "int q = 'x;\n;\nOLD(\"x\") int f();",
    ] {
        check_extra(&dir, &format!("#if 0\n{extra}\n#endif"), false);
    }
    let safe = "#if 0\n#if 1\nint witness;\n#else\n;\n#endif\nclass OLD(\"x\") Foo;\n#endif";
    check_extra(&dir, safe, true);
}

#[test]
fn wp5312_plain_string_spellings_only() {
    let dir = scratch::scratch("wp5312-spelling");
    for arg in [r#"u8"x""#, r#"L"x""#, r#"R"(x)""#, r#""x"_msg"#, r#""ok" u8"x""#] {
        check_extra(&dir, &format!("#if 0\nOLD({arg}) int f();\n#endif"), false);
    }
    check_extra(&dir, r#"OLD("x" "y") int f();"#, true);
}

#[test]
fn wp5312_refuses_indirect_and_pasted_sites() {
    let dir = scratch::scratch("wp5312-indirect");
    // This live use looks like a valid declaration after expansion. The
    // invocation name itself must still have a physical source location.
    check_extra(&dir, &format!("{PASTE}CAT(OL,D)(\"m\") int g();"), false);
    for extra in [
        format!("{PASTE}#if 0\nint k = CAT(OL,D)(\"m\") 1;\n#endif"),
        format!("{PASTE}{WRAP}#if 0\nWRAP(; CAT(OL,D)(\"m\") int g();)\n#endif"),
        format!("#if 0\n{PASTE}int k = CAT(OL,D)(\"m\") 1;\n#endif"),
        "#define CAT(a,b) a%:%:b\n#if 0\nint k = CAT(O,LD)(\"m\") 1;\n#endif".into(),
        "#define CAT(a,b,c) a##b##c\n#if 0\nint k = CAT(O,L,D)(\"m\") 1;\n#endif".into(),
        format!("{PASTE}#define JOIN(a,b) CAT(a,b)\n#if 0\nint k = JOIN(OL,D)(\"m\") 1;\n#endif"),
    ] {
        check_extra(&dir, &extra, false);
    }
    check_extra(&dir, &format!("{PASTE}#if 0\nint CAT(ot,her);\n#endif"), true);
}

#[test]
fn wp5312_requires_a_use_and_credit_for_a_skipped_helper() {
    let dir = scratch::scratch("wp5312-no-credit");
    for compat in COMPATS {
        let unused = format!("{DEFS}{CUT}");
        with_front_end(&dir, compat, &[], &unused, PpRecordScope::Full, |u| {
            query_refused(&u, &unused);
        });
        // OLD itself has just one definition, so the direct proof runs
        // even without A6. Only the empty helper shim requires a receipt.
        let src = format!(
            "#if 0\n#define __attribute__(x)\n#endif\n#ifndef OLD\n#define OLD(message) {GNU}\n#endif\n{USE}{CUT}"
        );
        with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
            for opts in [PlacementOptions::off(), PlacementOptions::with_a5_discover_all()] {
                let strict =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "OLD", &opts);
                assert!(matches!(strict.verdict, ExternalMacroNeutrality::Unknown(_)));
                assert_eq!(strict.assumed_observed_arms, AssumedObservedArms::None);
                assert_eq!(strict.assumptions, PlacementAssumptions::NONE);
            }
            let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "OLD", &discover());
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
            let arms = ev.assumed_observed_arms.known().unwrap();
            assert_eq!(arms.len(), 1);
            assert!(
                matches!(arms.first(), Some(WaivedArmTarget::ConditionalArm { condition_text, .. }) if condition_text == "#if 0")
            );
        });
    }
}

#[test]
fn wp5312_skipped_header_sites_agree_with_placement() {
    let dir = scratch::scratch("wp5312-skipped-headers");
    std::fs::write(dir.join("bad.h"), "int k = OLD(\"m\") 1;\n").unwrap();
    std::fs::write(dir.join("good.h"), "OLD(\"m\") int gg();\n").unwrap();
    for header in ["bad.h", "good.h"] {
        std::fs::write(dir.join("wrapper.h"), format!("#include \"{header}\"\n")).unwrap();
        for target in [header, "wrapper.h"] {
            let src = format!("{DEFS}{USE}#if 0\n#include \"{target}\"\n#endif\n{CUT}");
            for compat in COMPATS {
                with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
                    let cut = before(&src, "int moved");
                    let allow = PlacementOptions::with_a5_allowlist(["OLD"])
                        .with_a6_observed_configurations(true);
                    let verdict = u.at_opts(cut, &allow);
                    if header == "bad.h" {
                        query_refused(&u, &src);
                        assert!(verdict.is_err(), "{src}\n{verdict:?}");
                    } else {
                        let ev = external_macro_neutrality_with_options(
                            u.ast,
                            u.sm,
                            u.pp,
                            "OLD",
                            &discover(),
                        );
                        assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{src}");
                        let placed = verdict.unwrap_or_else(|e| panic!("{src}\n{e:?}"));
                        assert_eq!(
                            placed.assumed_external_macros,
                            AssumedExternalMacros::Known(["OLD".into()].into())
                        );
                        assert_eq!(u.at_opts(cut, &discover()), Ok(placed));
                        assert!(u.at_opts(cut, &PlacementOptions::with_a6()).is_err());
                    }
                });
            }
        }
    }
}

#[test]
fn wp5312_common_depth_in_a_spelling_file() {
    let dir = scratch::scratch("wp5312-nested-arm");
    let expr = "const bool simple = (true\n#if 1\n && true\n#endif\n);\n";
    for (suffix, neutral) in [
        ("", true),
        ("OLD(\"msg\") int inside();", true),
        ("int OL, D;", true),
        ("#if 0\n(\n#endif", false),
        ("#if 0\n[\n#endif", false),
    ] {
        let header = format!("{expr}{suffix}\n");
        std::fs::write(dir.join("expression.h"), &header).unwrap();
        check_extra(&dir, "#include \"expression.h\"", neutral);
    }

    // A caller may supply an expression around a site in a child file.
    std::fs::write(dir.join("child.h"), "OLD(\"msg\") int inside();\n").unwrap();
    std::fs::write(dir.join("outer.h"), "(\n#include \"child.h\"\n)\n").unwrap();
    check_extra(&dir, "#if 0\n#include \"outer.h\"\n#endif", false);
}

#[test]
fn wp5312_unrelated_exits_agree_even_when_depth_changes() {
    let dir = scratch::scratch("wp5312-depth-exits");
    // libstdc++ algorithmfwd.h:839 closes the declaration in each arm.
    let close = "void shuffle(int,\n#if 1\nint);\n#else\nlong);\n#endif\n";
    let open = "#if 1\nvoid f(int,\n#else\nvoid f(long,\n#endif\nint);\n";
    for (body, neutral) in [
        (close, true),
        (open, true),
        ("void shuffle(int,\n#if 1\nint);\n#else\nlong\n#endif\n", false),
        ("void shuffle(int,\n#if 1\nint);\n#endif\n", false),
        ("#if 1\nint number;\n#else\n[\n#endif\n", false),
    ] {
        std::fs::write(dir.join("expression.h"), body).unwrap();
        check_extra(&dir, "#include \"expression.h\"", neutral);
    }
    // A spelling file uses the same common-depth rule. A later call in
    // the expression itself is still an argument, even in skipped text.
    check_extra(&dir, close, true);
    check_extra(&dir, open, true);
    for body in [
        "#if 0\n#if X\nWRAP(\n#else\nWRAP(\n#endif\n; OLD(\"m\") int x; )\n#endif",
        "#if 0\n#if X\nWRAP(\n#endif\n; OLD(\"m\") int x; )\n#endif",
        "#if 0\nWRAP(\n#if X\n)\n#endif\n; OLD(\"m\") int x;\n#endif",
        "#if 0\n[; OLD(\"m\") int x; ]\n#endif",
    ] {
        check_extra(&dir, body, false);
    }
}

#[test]
fn wp5312_paste_inside_directives_numbers_and_other_headers() {
    let dir = scratch::scratch("wp5312-paste-follows");
    check_extra(&dir, &format!("{PASTE}#if 0\n#if CAT(OL,D)(\"x\") 1\n#endif\n#endif"), false);
    let defs = format!("{DEFS}{USE}").replace("OLD", "OLD_2");
    let text = format!("{defs}{PASTE}#if 0\nint k = CAT(OLD_,2)(\"m\") 1;\n#endif\n{CUT}");
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], &text, PpRecordScope::Full, |u| {
            let ev =
                external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "OLD_2", &discover());
            assert!(matches!(ev.verdict, ExternalMacroNeutrality::Unknown(_)), "{text}\n{ev:?}");
        });
    }
    std::fs::write(dir.join("join.h"), PASTE).unwrap();
    std::fs::write(dir.join("use.h"), "int n = CAT(OL,D)(\"x\") 1;\n").unwrap();
    check_extra(&dir, "#if 0\n#include \"join.h\"\n#include \"use.h\"\n#endif", false);
}

/// A live expansion of VAL can hide a different call in the skipped
/// replacement. Its pieces count even without a raw CAT call in code.
#[test]
fn wp5312_skipped_replacement_paste() {
    let dir = scratch::scratch("wp5312-val");
    for (piece, neutral) in [("D", false), ("X", true)] {
        let body = format!(
            "{PASTE}#if 0\n#define VAL CAT(OL,{piece})(\"m\") 1\n#else\n#define VAL 1\n#endif\nint value = VAL;"
        );
        check_extra(&dir, &body, neutral);
    }
    check_extra(&dir, "#define STR(x) #x\nconst char *v = STR(OL) STR(D);", true);
    for call in ["CAT EMPTY (OL,D)", "APPLY(CAT, OL, D)"] {
        let body = format!(
            "{PASTE}#define EMPTY\n#define APPLY(f,x,y) f(x,y)\n#if 0\nint n = {call}(\"m\") 1;\n#endif"
        );
        check_extra(&dir, &body, false);
    }
}

#[test]
fn wp5312_skipped_graph_precedes_site_checks() {
    let dir = scratch::scratch("wp5312-scratch-graph");
    std::fs::write(dir.join("join.h"), PASTE).unwrap();
    for (piece, neutral) in [("D", false), ("X", true)] {
        std::fs::write(
            dir.join("use.h"),
            format!("#define VAL CAT(OL,{piece})(\"m\") 1\nint value = VAL;\n"),
        )
        .unwrap();
        for (first, second) in [("join", "use"), ("use", "join")] {
            let body = format!("#if 0\n#include \"{first}.h\"\n#include \"{second}.h\"\n#endif");
            if neutral {
                // Skipped-include receipts are additional to the selector.
                let src = format!("{DEFS}{USE}{body}\n{CUT}");
                for compat in COMPATS {
                    with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
                        let ev = external_macro_neutrality_with_options(
                            u.ast,
                            u.sm,
                            u.pp,
                            "OLD",
                            &discover(),
                        );
                        assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{src}");
                        assert!(
                            ev.assumed_observed_arms
                                .known()
                                .unwrap()
                                .iter()
                                .any(|a| matches!(a, WaivedArmTarget::SkippedInclude { .. }))
                        );
                    });
                }
            } else {
                check_extra(&dir, &body, false);
            }
        }
    }
}

/// In a live cross-file declaration the unmatched closer in the caller
/// independently fails the depth check. Isolate EOF in a skipped file
/// whose caller is fully balanced and contains no compensating closer.
#[test]
fn wp5312_isolated_header_eof() {
    let dir = scratch::scratch("wp5312-isolated-eof");
    for body in ["void hf(\n", "void hf(\nint);\n"] {
        std::fs::write(dir.join("open.h"), body).unwrap();
        let src = format!("{DEFS}{USE}#if 0\n#include \"open.h\"\n#endif\n{CUT}");
        for compat in COMPATS {
            with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
                if body.ends_with("(\n") {
                    query_refused(&u, &src);
                } else {
                    let ev = external_macro_neutrality_with_options(
                        u.ast,
                        u.sm,
                        u.pp,
                        "OLD",
                        &discover(),
                    );
                    assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{src}");
                    assert!(
                        ev.assumed_observed_arms
                            .known()
                            .unwrap()
                            .iter()
                            .any(|a| matches!(a, WaivedArmTarget::SkippedInclude { .. }))
                    );
                }
            });
        }
    }
}

/// Exercise both direct and forwarded productions of a function-like
/// annotation from an inactive definition referenced in live code.
#[test]
fn wp5312_skipped_call_in_live_producer() {
    let dir = scratch::scratch("wp5312-skipped-call");
    for (name, pieces) in
        [("OLD", "OL,D"), ("GTEST_INTERNAL_DEPRECATED", "GTEST_INTERNAL_,DEPRECATED")]
    {
        for body in [
            "#if 0\n#define VAL CAT(PIECES)(\"m\") 1\n#else\n#define VAL 1\n#endif\nint k = VAL;",
            "#define EXPRQ(x) int k = x(\"m\") 1;\n#if 0\n#define USEQ EXPRQ(CAT(PIECES))\n#else\n#define USEQ int k = 1;\n#endif\nUSEQ",
        ] {
            let src = format!("{DEFS}{USE}{PASTE}{body}\n{CUT}")
                .replace("OLD", name)
                .replace("PIECES", pieces);
            for compat in COMPATS {
                with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
                    let ev = external_macro_neutrality_with_options(
                        u.ast,
                        u.sm,
                        u.pp,
                        name,
                        &discover(),
                    );
                    assert!(
                        matches!(ev.verdict, ExternalMacroNeutrality::Unknown(_)),
                        "{src}\n{ev:?}"
                    );
                    assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
                    assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
                    let cut = before(&src, "int moved");
                    let allow = PlacementOptions::with_a5_allowlist([name])
                        .with_a6_observed_configurations(true);
                    assert!(u.at_opts(cut, &allow).is_err(), "{src}");
                    if let Ok(found) = u.at_opts(cut, &discover()) {
                        assert_eq!(found.assumed_external_macros, AssumedExternalMacros::Unknown);
                    }
                });
            }
        }
    }
}

/// WP-5350. The annotation proof covers only OLD. An unrelated open
/// suffix can still supply `; int va` and leave a braced initializer.
#[test]
fn wp5312_declaration_boundary_needs_each_unstable_name_proved() {
    let dir = scratch::scratch("wp5312-boundary");
    for compat in COMPATS {
        for unstable in [false, true] {
            let suffix = if unstable { "SUFFIX" } else { "" };
            let src = format!(
                "{DEFS}#ifndef SUFFIX\n#define SUFFIX\n#endif\nnamespace n {{\n\
                 OLD(\"m\") void f() {suffix} {{}}\n#ifndef ALT\n;\n#endif\n;\nint tail();\n}}\n"
            );
            with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
                let cut = src.rfind("#endif\n").unwrap() + "#endif\n".len();
                let opts = discover();
                for result in [u.at_opts(cut, &opts), u.at_in_opts(cut, u.ns("n"), &opts)] {
                    if unstable {
                        assert!(
                            matches!(result, Err(super::R::ConditionalArmChangesScope { .. })),
                            "{result:?}"
                        );
                    } else {
                        let ev = result.unwrap();
                        assert!(ev.assumed_external_macros.known().unwrap().contains("OLD"));
                        let arms = ev.assumed_observed_arms.known().unwrap();
                        for guard in ["#if defined(_MSC_VER)", "#else"] {
                            assert!(arms.iter().any(|arm| matches!(arm, WaivedArmTarget::ConditionalArm { condition_text, .. } if condition_text == guard)), "{arms:?}");
                        }
                    }
                }
            });
        }
    }
}
