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
    let src = format!(
        "#include <stdint.h>\n{GUARD}#if !defined(UINT32_C)\n#error missing helper\n#endif\n{body}"
    );
    let cut = before(&src, "int stay");
    std::fs::write(dir.join("unit.cpp"), &src).unwrap();
    for compat in COMPATS {
        let mut opts = kiln_driver::front_end::FrontEndOptions::default();
        opts.working_directory = Some(dir.to_path_buf());
        opts.decl_extents = true;
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        // Resolve the resource wrapper's other #include_next to the same
        // entered system header. It needs no separate skipped-include waiver.
        opts.pp_record_resolve_skipped = true;
        let argv = ["-std=c++20", compat, "-fsyntax-only"]
            .into_iter()
            .chain(include_flags.iter().copied())
            .chain(["unit.cpp"])
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let result = kiln_driver::front_end::run_front_end("kiln++", &argv, opts, |fe| {
            let u = Unit {
                ast: fe.ast,
                sm: fe.sm,
                pp: fe.pp.record().unwrap(),
                main: fe.main_file.unwrap(),
            };
            inspect(&u, cut);
        })
        .unwrap();
        assert_eq!(result.errors + result.driver_errors, 0, "{compat} {src} {live}");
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
