//! WP-5371. spec/ast.md §4.3.1, [cpp.cond], [cpp.replace], [cpp.rescan].
//! The hosted literal is safe only together with the exact skipped resource arm.
use super::{
    AssumedExternalMacros, AssumedObservedArms, ExternalMacroNeutrality, PlacementAssumptions,
    PlacementOptions, PpRecordScope, Unit, WaivedArmTarget, before, compile_with_clang,
    external_macro_neutrality_with_options, scratch, with_front_end,
};
use std::path::Path;

const RESOURCE: &str = include_str!("../../../../resource/include/stdint.h");
const NAME: &str = "UINT32_MAX";
const LITERAL: &str = "#define UINT32_MAX (4294967295U)\n";
const GUARD: &str = "#if !defined(UINT32_MAX)\n#error missing limit\n#endif\n";
const HELPER_GUARD: &str = "#if !defined(UINT32_C)\n#error missing helper\n#endif\n";
const ASSERT: &str = "#define assert(c) ((void)(c))\n";
const ARG: &str =
    "namespace legacy { void f(unsigned n) { assert(n <= UINT32_MAX); } int stay(); }\n";
const BARE: &str = "namespace legacy { unsigned n = UINT32_MAX; int stay(); }\n";
const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

fn hosted(
    dir: &Path,
    resource: &str,
    live: &str,
    extra: &[&str],
    body: &str,
    inspect: impl Fn(&Unit<'_>, usize) + Sync,
) {
    let src = format!("#include <stdint.h>\n{GUARD}{HELPER_GUARD}{body}");
    hosted_source(dir, resource, live, extra, Source::unit(&src), inspect);
}

#[derive(Clone, Copy)]
struct Source<'a> {
    file: &'a str,
    text: &'a str,
    errors: u32,
}

impl<'a> Source<'a> {
    fn unit(text: &'a str) -> Self {
        Self { file: "unit.cpp", text, errors: 0 }
    }
}

fn hosted_source(
    dir: &Path,
    resource: &str,
    live: &str,
    extra: &[&str],
    source: Source<'_>,
    inspect: impl Fn(&Unit<'_>, usize) + Sync,
) {
    let Source { file, text: src, errors } = source;
    let wrapper = dir.join("resource/include");
    let system = dir.join("system");
    std::fs::create_dir_all(&wrapper).unwrap();
    std::fs::create_dir_all(&system).unwrap();
    std::fs::write(wrapper.join("stdint.h"), resource).unwrap();
    std::fs::write(system.join("stdint.h"), format!("#define UINT32_C(v) v ## U\n{live}")).unwrap();
    let mut include_flags = vec![
        "-nostdinc",
        "-isystem",
        wrapper.to_str().unwrap(),
        "-isystem",
        system.to_str().unwrap(),
    ];
    include_flags.extend(extra);
    let cut = before(src, "int stay");
    std::fs::write(dir.join(file), src).unwrap();
    for compat in COMPATS {
        let mut opts = kiln_driver::front_end::FrontEndOptions::default();
        opts.working_directory = Some(dir.to_path_buf());
        opts.decl_extents = true;
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        // Resolve the resource wrapper's other #include_next to the same
        // entered system header. It needs no separate skipped-include waiver.
        opts.pp_record_resolve_skipped = true;
        // The live missing header cuts the unit short; the query answers
        // on it (WP-5444).
        opts.call_on_cut_short = true;
        let argv = ["-std=c++20", compat, "-fsyntax-only"]
            .into_iter()
            .chain(include_flags.iter().copied())
            .chain([file])
            .map(str::to_owned)
            .collect::<Vec<_>>();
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
        assert_eq!(result.driver_errors, 0, "{compat} {src} {live}");
        assert_eq!(result.errors, errors, "{compat} {src} {live}");
        assert!(result.value.is_some());
    }
}

fn receipt(u: &Unit<'_>) -> AssumedObservedArms {
    let file = u.file("resource/include/stdint.h");
    let start = u32::try_from(before(RESOURCE, "#else\n\n/* C99 7.18.1.1")).unwrap();
    AssumedObservedArms::Known(
        [WaivedArmTarget::ConditionalArm {
            file: u.sm.file_name(file).to_owned(),
            chain_id: 3,
            arm_index: 1,
            byte_range: (start, start + 5),
            condition_text: "#else".into(),
        }]
        .into(),
    )
}

fn discover() -> PlacementOptions {
    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true)
}

fn check_query(u: &Unit<'_>, expected: bool) {
    for options in [PlacementOptions::with_a6(), discover()] {
        let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, NAME, &options);
        if expected {
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{ev:?}");
            assert_eq!(ev.assumed_observed_arms, receipt(u));
            assert_eq!(ev.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
        } else {
            assert_ne!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{ev:?}");
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
        }
    }
}

#[test]
fn hosted_guard_bare_and_argument_need_both_receipts() {
    let dir = scratch::scratch("wp5371-hosted");
    for body in [
        BARE.to_owned(),
        format!("{ASSERT}{ARG}"),
        "#if 1\nunsigned n=UINT32_MAX;\n#endif\nnamespace legacy { int stay(); }\n".to_owned(),
    ] {
        hosted(&dir, RESOURCE, LITERAL, &[], &body, |u, at| {
            for opts in [
                PlacementOptions::off(),
                PlacementOptions::with_a6(),
                PlacementOptions::with_a5_discover_all(),
                PlacementOptions::with_a5_allowlist([NAME]),
                PlacementOptions::with_a5_allowlist(["OTHER"])
                    .with_a6_observed_configurations(true),
            ] {
                assert!(u.at_opts(at, &opts).is_err(), "{body} {opts:?}");
            }
            let ev = u.at_opts(at, &discover()).unwrap_or_else(|e| panic!("{body} {e:?}"));
            assert_eq!(ev.placement.opening, u.ns("legacy"));
            assert_eq!(
                ev.assumed_external_macros,
                AssumedExternalMacros::Known([NAME.to_owned()].into())
            );
            assert_eq!(ev.assumed_observed_arms, receipt(u));
            assert!(ev.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
            assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
            let allow =
                PlacementOptions::with_a5_allowlist([NAME]).with_a6_observed_configurations(true);
            assert_eq!(u.at_opts(at, &allow), Ok(ev));
            check_query(u, true);
            check_query_off(u);
        });
    }
}

fn check_query_off(u: &Unit<'_>) {
    let ev =
        external_macro_neutrality_with_options(u.ast, u.sm, u.pp, NAME, &PlacementOptions::off());
    assert_ne!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
    assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
}

fn refused(u: &Unit<'_>, at: usize) {
    for options in [
        discover(),
        PlacementOptions::with_a5_allowlist([NAME]).with_a6_observed_configurations(true),
    ] {
        assert!(u.at_opts(at, &options).is_err(), "{options:?} {}", u.sm.text(u.main));
    }
    check_query(u, false);
}

#[test]
fn every_definition_and_local_state_change_counts() {
    let dir = scratch::scratch("wp5371-refused");
    let src = BARE;
    for live in [
        format!("{LITERAL}#define UINT32_MAX 4294967295U\n"),
        "#define VALUE 4294967295U\n#define UINT32_MAX VALUE\n".into(),
        format!("{LITERAL}#if 0\n#define UINT32_MAX 4294967295U\n#endif\n"),
        format!("#undef UINT32_MAX\n{LITERAL}"),
        format!("{LITERAL}#pragma push_macro(\"UINT32_MAX\")\n#pragma pop_macro(\"UINT32_MAX\")\n"),
        "#define UINT32_MAX 4294967295 ## U\n".into(),
    ] {
        hosted(&dir, RESOURCE, &live, &[], src, refused);
    }
    // Reverse the order as well. The audited row must not hide a
    // subsequent skipped definition, even one that follows the cut.
    let late = format!("{BARE}#if 0\n#define UINT32_MAX 4294967295U\n#endif\n");
    hosted(&dir, RESOURCE, LITERAL, &[], &late, refused);
    let altered = RESOURCE.replace(
        "UINT32_MAX         UINT32_C(4294967295)",
        "UINT32_MAX          UINT32_C(4294967295)",
    );
    assert_eq!(altered.len(), RESOURCE.len() + 1);
    hosted(&dir, &altered, LITERAL, &[], src, refused);
    std::fs::write(dir.join("prefix.h"), LITERAL).unwrap();
    hosted(&dir, RESOURCE, "", &["-include", "prefix.h"], src, refused);
}

#[test]
fn freestanding_arm_live_in_another_instance_is_not_a_receipt() {
    let dir = scratch::scratch("wp5371-live");
    let src = format!(
        "{BARE}#undef __CLANG_STDINT_H\n#undef __STDC_HOSTED__\n#define __STDC_HOSTED__ 0\n#undef __INT32_TYPE__\n#include <stdint.h>\n"
    );
    hosted(&dir, RESOURCE, LITERAL, &[], &src, |u, at| {
        use kiln_pp::CondOutcome::{NotTaken, Taken};
        let start = before(RESOURCE, "#else\n\n/* C99 7.18.1.1");
        let outcomes: Vec<_> =
            u.pp.conds()
                .iter()
                .filter_map(|c| {
                    let (f, offset) = u.sm.offset_of(c.hash)?;
                    (u.sm.text(f) == RESOURCE && offset as usize == start).then(|| c.outcome())
                })
                .collect();
        assert_eq!(outcomes, [NotTaken, Taken]);
        refused(u, at);
    });
}

#[test]
fn numeric_override_is_local_to_the_mention() {
    let dir = scratch::scratch("wp5371-local");
    let reference = format!("#define INDIRECT UINT32_MAX\n{}", BARE.replace(NAME, "INDIRECT"));
    let unstable = format!(
        "#ifdef OTHER\n#define assert(c) }} namespace shifted {{ int n\n#else\n{ASSERT}#endif\n{ARG}"
    );
    let nested = format!(
        "#define CHECK(c) ((void)(c))\n#ifdef OTHER\n#define INNER(c) }} namespace shifted {{ int n\n#else\n#define INNER(c) (c)\n#endif\n{}",
        ARG.replace("assert(n <= UINT32_MAX)", "CHECK(INNER(UINT32_MAX))")
    );
    let nested_unstable = format!(
        "{ASSERT}#ifdef OTHER\n#define WRAP(c) ((c))\n#else\n#define WRAP(c) (c)\n#endif\n{}",
        ARG.replace("UINT32_MAX", "WRAP(UINT32_MAX)")
    );
    for src in [reference, unstable, nested, nested_unstable] {
        hosted(&dir, RESOURCE, LITERAL, &[], &src, |u, at| {
            assert!(u.at_opts(at, &discover()).is_err(), "{src}");
            check_query(u, true);
        });
    }
}

// A terminal error in one includer cannot establish the scope of a cut
// shared with a different command. The latter does not see the guard.
#[test]
fn terminal_error_in_one_command_does_not_close_an_open_name() {
    let dir = scratch::scratch("wp5371-terminal");
    let header = "namespace legacy { int X; int stay(); }\n";
    std::fs::write(dir.join("shared.h"), header).unwrap();
    let observer = "#if defined(X)\n#error unexpected definition\n#endif\n#include \"shared.h\"\n";
    let attack =
        "#ifdef Y\n#define X x; } namespace shifted { int y\n#endif\n#include \"shared.h\"\n";
    for (compat, clang) in
        [("-fclang-compat=19", "clang++-19"), ("-fclang-compat=22", "clang++-22")]
    {
        compile_with_clang(
            clang,
            &dir,
            &format!("{observer}int (*witness)() = &legacy::stay;\n"),
            &[],
        );
        compile_with_clang(
            clang,
            &dir,
            &format!("{attack}int (*witness)() = &shifted::stay;\n"),
            &["-DY"],
        );
        with_front_end(&dir, compat, &[], observer, PpRecordScope::Full, |u| {
            let file = u.file("shared.h");
            let cut = before(header, "int stay");
            for a6 in [false, true] {
                let off = PlacementOptions::off().with_a6_observed_configurations(a6);
                assert!(u.check_opts(file, cut, &off).is_err());
                let allow =
                    PlacementOptions::with_a5_allowlist(["X"]).with_a6_observed_configurations(a6);
                let ev = u.check_opts(file, cut, &allow).unwrap();
                assert_eq!(
                    ev.assumed_external_macros,
                    AssumedExternalMacros::Known(["X".to_owned()].into())
                );
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            }
        });
        with_front_end(&dir, compat, &["-DY"], attack, PpRecordScope::Full, |u| {
            let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "X", &discover());
            assert!(matches!(ev.verdict, ExternalMacroNeutrality::NonNeutral(_)), "{ev:?}");
        });
    }
}

#[test]
fn skipped_pragma_is_still_local_placement_taint() {
    let dir = scratch::scratch("wp5371-pragma");
    let src = format!("{BARE}#if 0\n#pragma push_macro(\"UINT32_MAX\")\n#endif\n");
    hosted(&dir, RESOURCE, LITERAL, &[], &src, |u, at| {
        assert!(u.at_opts(at, &discover()).is_err());
        check_query(u, true);
    });
}

// A platform definition is transparent under A2', but it is not Fixed.
// The same spelling in a stable user definition is covered above.
#[test]
fn platform_wrapper_cannot_carry_the_pair() {
    let dir = scratch::scratch("wp5371-platform");
    let live = format!("{LITERAL}{ASSERT}");
    hosted(&dir, RESOURCE, &live, &[], ARG, |u, at| {
        assert!(u.at_opts(at, &discover()).is_err());
        check_query(u, true);
    });
}

// The command query can receipt the skipped inclusion. Placement has
// read its contents, so a definition there is independent evidence.
#[test]
fn unentered_header_definition_blocks_only_its_own_name() {
    let dir = scratch::scratch("wp5371-unentered");
    let src = format!("#if 0\n#include \"extra.h\"\n#endif\n{BARE}");
    for (name, ok) in [(NAME, false), ("UNRELATED", true)] {
        std::fs::write(dir.join("extra.h"), format!("#define {name} 7\n")).unwrap();
        hosted(&dir, RESOURCE, LITERAL, &[], &src, |u, at| {
            let result = u.at_opts(at, &discover());
            assert_eq!(result.is_ok(), ok, "{name} {result:?}");
            if let Ok(ev) = result {
                let query =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, NAME, &discover());
                assert_eq!(query.verdict, ExternalMacroNeutrality::HeadNeutral);
                assert_eq!(ev.assumed_observed_arms, query.assumed_observed_arms);
                assert_eq!(query.assumed_observed_arms.known().unwrap().len(), 2);
            }
        });
    }
}

#[test]
fn skipped_operations_and_external_providers_refuse() {
    let dir = scratch::scratch("wp5371-external");
    for directive in
        ["#define UINT32_MAX(x) x", "#define UINT32_MAX _Pragma(\"pack(1)\") 4294967295U"]
    {
        let src = format!("{BARE}#if 0\n{directive}\n#endif\n");
        hosted(&dir, RESOURCE, LITERAL, &[], &src, refused);
    }
    // WP-5325 lets the command query exclude this #undef. The placement
    // proof still requires the name to have no undefinitions anywhere.
    let src = format!("{BARE}#if 0\n#undef UINT32_MAX\n#endif\n");
    hosted(&dir, RESOURCE, LITERAL, &[], &src, |u, at| {
        let mut expected = receipt(u).known().unwrap().clone();
        let start = u32::try_from(before(u.sm.text(u.main), "#if 0")).unwrap();
        expected.insert(WaivedArmTarget::ConditionalArm {
            file: u.sm.file_name(u.main).to_owned(),
            chain_id: 2,
            arm_index: 0,
            byte_range: (start, start + 5),
            condition_text: "#if 0".to_owned(),
        });
        let expected = AssumedObservedArms::Known(expected);
        for options in [PlacementOptions::with_a6(), discover()] {
            let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, NAME, &options);
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{ev:?}");
            assert_eq!(ev.assumed_observed_arms, expected);
            assert_eq!(ev.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
        }
        check_query_off(u);
        for options in [
            discover(),
            PlacementOptions::with_a5_allowlist([NAME]).with_a6_observed_configurations(true),
        ] {
            assert!(u.at_opts(at, &options).is_err(), "skipped #undef: {options:?}");
        }
    });
    hosted(&dir, RESOURCE, "", &["-DUINT32_MAX=4294967295U"], BARE, refused);
    hosted(&dir, RESOURCE, LITERAL, &["-UUINT32_MAX"], BARE, refused);

    // A file included by a forced header also belongs to the prefix.
    std::fs::write(dir.join("prefix.h"), "#include \"inner.h\"\n").unwrap();
    std::fs::write(dir.join("inner.h"), LITERAL).unwrap();
    hosted(&dir, RESOURCE, "", &["-include", "prefix.h"], BARE, refused);
    std::fs::write(dir.join("prefix.h"), "#include <stdint.h>\n").unwrap();
    hosted(&dir, RESOURCE, LITERAL, &["-include", "prefix.h"], BARE, refused);
}

// [cpp.include]. The live definition and command receipt are identical.
// Only ordinary include ancestry qualifies the mention for placement.
#[test]
fn imported_live_definition_cannot_supply_the_pair() {
    let dir = scratch::scratch("wp5371-import");
    std::fs::write(dir.join("lim.h"), LITERAL).unwrap();
    for directive in ["#include", "#import"] {
        let src =
            format!("#include <stdint.h>\n{directive} \"lim.h\"\n{GUARD}{HELPER_GUARD}{BARE}");
        hosted_source(&dir, RESOURCE, "", &[], Source::unit(&src), |u, at| {
            check_query(u, true);
            let result = u.at_opts(at, &discover());
            if directive == "#import" {
                assert!(result.is_err(), "imported live definition: {result:?}");
            } else {
                let ev = result.unwrap();
                assert_eq!(ev.assumed_observed_arms, receipt(u));
                assert_eq!(
                    ev.assumed_external_macros,
                    AssumedExternalMacros::Known([NAME.to_owned()].into())
                );
            }
        });
    }
}

#[test]
fn only_the_skipped_resource_row_is_in_the_prefix() {
    let dir = scratch::scratch("wp5371-prefix-arm");
    std::fs::write(dir.join("prefix.h"), "#include <stdint.h>\n").unwrap();
    // The ordinary file supplies the only live definition. The resource
    // arm passes the command proof, but placement also checks its ancestry.
    for prefix in [false, true] {
        let (args, include): (&[&str], _) =
            if prefix { (&["-include", "prefix.h"], "") } else { (&[], "#include \"prefix.h\"\n") };
        let src = format!("{include}{LITERAL}{GUARD}{HELPER_GUARD}{BARE}");
        hosted_source(&dir, RESOURCE, "", args, Source::unit(&src), |u, at| {
            check_query(u, true);
            let result = u.at_opts(at, &discover());
            assert_eq!(result.is_err(), prefix, "{result:?}");
            if let Ok(ev) = result {
                assert_eq!(ev.assumed_observed_arms, receipt(u));
            }
        });
    }
}

#[test]
fn skipped_include_needs_an_identifiable_receipt() {
    let dir = scratch::scratch("wp5371-unnamed");
    let src = format!(
        "#include <stdint.h>\n{GUARD}{HELPER_GUARD}{BARE}#if 0\n#include \"skip.h\"\n#endif\n"
    );
    // A real file with the reserved stdin spelling exercises the same
    // unstable identity as stdin, without reading the test process's input.
    for file in ["<stdin>", "unit.cpp"] {
        let input = Source { file, ..Source::unit(&src) };
        hosted_source(&dir, RESOURCE, LITERAL, &["-x", "c++"], input, |u, at| {
            assert_eq!(u.sm.file_name(u.main), file);
            if file == "<stdin>" {
                refused(u, at);
            } else {
                let ev = u.at_opts(at, &discover()).unwrap();
                let query =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, NAME, &discover());
                assert_eq!(query.verdict, ExternalMacroNeutrality::HeadNeutral);
                assert_eq!(ev.assumed_observed_arms, query.assumed_observed_arms);
                assert_eq!(ev.assumed_observed_arms.known().unwrap().len(), 2);
            }
        });
    }
}

#[test]
fn live_missing_header_prevents_numeric_neutrality() {
    let dir = scratch::scratch("wp5371-live-missing");
    // The command has a recoverable diagnostic after the cut. No skipped
    // include receipt can account for a live include that was never read.
    let src = format!("#include <stdint.h>\n{GUARD}{HELPER_GUARD}{BARE}#include \"missing.h\"\n");
    let input = Source { errors: 1, ..Source::unit(&src) };
    hosted_source(&dir, RESOURCE, LITERAL, &[], input, |u, at| {
        assert!(u.pp.incs().iter().any(|i| i.outcome == kiln_pp::IncOutcome::NotFound));
        refused(u, at);
    });
}

#[derive(Clone, Copy)]
enum Credit {
    Neither,
    QueryOnly,
    Both,
}

// [cpp.cond], [cpp.rescan]. Without the system definition, ROGUE can move
// stay() into shifted. A command receipt alone establishes no integer value.
fn guarded_fallback(dir: &Path, definitions: &str, after: bool, credit: Credit) {
    const PREFIX: &str =
        "#define ROGUE 0; } namespace shifted { unsigned m = 0\n#include <stdint.h>\n";
    const CONDITION: &str = "#ifndef UINT32_MAX";
    let fallback = format!("{CONDITION}\n{definitions}\n#endif\n");
    let src = if after {
        format!("{PREFIX}{GUARD}{HELPER_GUARD}{BARE}{fallback}")
    } else {
        format!("{PREFIX}{fallback}{GUARD}{HELPER_GUARD}{BARE}")
    };
    hosted_source(dir, RESOURCE, LITERAL, &[], Source::unit(&src), |u, at| {
        if matches!(credit, Credit::Neither) {
            refused(u, at);
            return;
        }
        let mut expected = receipt(u).known().unwrap().clone();
        let start = u32::try_from(before(&src, CONDITION)).unwrap();
        expected.insert(WaivedArmTarget::ConditionalArm {
            file: u.sm.file_name(u.main).to_owned(),
            chain_id: if after { 2 } else { 0 },
            arm_index: 0,
            byte_range: (start, start + u32::try_from(CONDITION.len()).unwrap()),
            condition_text: CONDITION.to_owned(),
        });
        let expected = AssumedObservedArms::Known(expected);
        for options in [PlacementOptions::with_a6(), discover()] {
            let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, NAME, &options);
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{src} {ev:?}");
            assert_eq!(ev.assumed_observed_arms, expected);
            assert_eq!(ev.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
        }
        check_query_off(u);
        let allow =
            PlacementOptions::with_a5_allowlist([NAME]).with_a6_observed_configurations(true);
        let placed = u.at_opts(at, &discover());
        if matches!(credit, Credit::Both) {
            let ev = placed.unwrap_or_else(|err| panic!("{src} {err:?}"));
            assert_eq!(ev.assumed_observed_arms, expected);
            assert_eq!(
                ev.assumed_external_macros,
                AssumedExternalMacros::Known([NAME.to_owned()].into())
            );
            assert_eq!(u.at_opts(at, &allow), Ok(ev));
        } else {
            assert!(placed.is_err(), "identifier fallback admitted: {placed:?} {src}");
            assert!(u.at_opts(at, &allow).is_err(), "{src}");
        }
    });
}

#[test]
fn guarded_fallback_requires_the_live_integer_for_placement() {
    let dir = scratch::scratch("wp5371-guarded");
    for (atom, after, credit) in [
        ("ROGUE", false, Credit::QueryOnly),
        ("ROGUE", true, Credit::QueryOnly),
        ("OTHER_LIMIT", false, Credit::QueryOnly),
        ("7", false, Credit::Neither),
        ("0xFFFFFFFFU", false, Credit::Both),
    ] {
        guarded_fallback(&dir, &format!("#define UINT32_MAX {atom}"), after, credit);
    }
}

#[test]
fn guarded_fallback_audits_every_nested_definition_before_caching() {
    let dir = scratch::scratch("wp5371-guarded-nested");
    for (atom, credit) in [("ROGUE", Credit::QueryOnly), ("0xFFFFFFFFU", Credit::Both)] {
        let definitions = format!(
            "#if SELECT\n#define UINT32_MAX (4294967295U)\n#else\n#define UINT32_MAX {atom}\n#endif"
        );
        guarded_fallback(&dir, &definitions, false, credit);
    }
}
