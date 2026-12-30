//! Step 7 export annotations across branches, replacement lists and includes.

use super::{
    AssumedObservedArms, ExternalMacroNeutrality, PlacementAssumptions, PlacementOptions,
    PpRecordScope, UnknownNeutralityReason, WP5309_EXPORT, WaivedArmTarget,
    external_macro_neutrality_with_options, scratch, with_front_end,
};

#[derive(Clone, Copy)]
enum Headers {
    User,
    Resolved,
    System,
    DefinitionPath,
    Select,
    Sibling,
    OpenSibling,
}

fn select_case(label: &str, headers: &[(&str, &str)], body: &str, accepts: bool) {
    check_case(label, headers, body, accepts, Headers::Select);
}

fn path_case(label: &str, headers: &[(&str, &str)], body: &str, accepts: bool) {
    check_case(label, headers, body, accepts, Headers::DefinitionPath);
}

fn system(label: &str, headers: &[(&str, &str)], body: &str, accepts: bool) {
    check_case(label, headers, body, accepts, Headers::System);
}

fn case(label: &str, headers: &[(&str, &str)], body: &str, accepts: bool) {
    check_case(label, headers, body, accepts, Headers::User);
}

fn resolved(label: &str, headers: &[(&str, &str)], body: &str, accepts: bool) {
    check_case(label, headers, body, accepts, Headers::Resolved);
}

/// Pin the resolved path explicitly. An unresolved target already inherits the boundary.
fn with_resolution(
    dir: &std::path::Path,
    compat: &str,
    source: &str,
    inspect: impl FnOnce(super::Unit<'_>) + Send,
) {
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};
    std::fs::write(dir.join("unit.cpp"), source).unwrap();
    let mut options = FrontEndOptions::default();
    options.working_directory = Some(dir.to_path_buf());
    options.pp_record = true;
    options.pp_record_scope = PpRecordScope::Full;
    options.pp_record_resolve_skipped = true;
    options.decl_extents = true;
    let args = ["-std=c++20", compat, "-fsyntax-only", "unit.cpp"].map(str::to_owned);
    let result = run_front_end("kiln++", &args, options, |fe| {
        super::wp6968::front(fe);
        let pp = fe.pp.record().unwrap();
        let [site] = pp.skipped_inclusions() else { panic!("expected one skipped include") };
        let kiln_pp::SkippedIncResolution::Found(file) = site.resolution else {
            panic!("expected a resolved skipped include");
        };
        let entered = pp.incs().iter().any(|inc| {
            inc.file == Some(file) && matches!(inc.outcome, kiln_pp::IncOutcome::Entered { .. })
        });
        assert_eq!(entered, source.matches(WAIVED_INCLUDE).count() == 2);

        inspect(super::Unit { ast: fe.ast, sm: fe.sm, pp, main: fe.main_file.unwrap() });
    })
    .unwrap();
    assert_eq!((result.errors, result.driver_errors), (0, 0), "{compat} {source}");
    assert!(result.value.is_some());
}

const WAIVED_INCLUDE: &str = "#include \"boundary.h\"";

fn expected_receipts(u: &super::Unit<'_>, source: &str, mode: Headers) -> AssumedObservedArms {
    let arms = [(1, "#ifdef _MSC_VER"), (3, "#ifndef API")].map(|(id, text)| {
        let start = WP5309_EXPORT.rfind(text).unwrap();
        WaivedArmTarget::ConditionalArm {
            file: u.sm.file_name(u.file("port.h")).to_owned(),
            chain_id: id,
            arm_index: 0,
            byte_range: (u32::try_from(start).unwrap(), u32::try_from(start + text.len()).unwrap()),
            condition_text: text.to_owned(),
        }
    });
    let mut expected = std::collections::BTreeSet::from(arms);
    if matches!(mode, Headers::Resolved) {
        let start = source.find(WAIVED_INCLUDE).unwrap();
        expected.insert(WaivedArmTarget::SkippedInclude {
            file: u.sm.file_name(u.main).to_owned(),
            chain_id: 0,
            arm_index: 0,
            byte_range: (
                u32::try_from(start).unwrap(),
                u32::try_from(start + WAIVED_INCLUDE.len()).unwrap(),
            ),
            include_text: WAIVED_INCLUDE.to_owned(),
        });
    }
    if matches!(mode, Headers::DefinitionPath | Headers::Select) {
        // The live definition needs both the local arm and its includer's selection.
        for file in [u.main, u.file("defs.h")] {
            let offset = u32::try_from(u.sm.text(file).find("#else").unwrap()).unwrap();
            expected.insert(WaivedArmTarget::ConditionalArm {
                file: u.sm.file_name(file).to_owned(),
                chain_id: 0,
                arm_index: 1,
                byte_range: (offset, offset + 5),
                condition_text: "#else".to_owned(),
            });
        }
    }
    if matches!(mode, Headers::Sibling) {
        expected.insert(WaivedArmTarget::ConditionalArm {
            file: u.sm.file_name(u.file("end.h")).to_owned(),
            chain_id: 0,
            arm_index: 0,
            byte_range: (0, 8),
            condition_text: "#if HIDE".to_owned(),
        });
    }
    AssumedObservedArms::Known(expected)
}

fn check_case(label: &str, headers: &[(&str, &str)], body: &str, accepts: bool, mode: Headers) {
    let dir = scratch::scratch("wp5309-text-shape");
    std::fs::write(dir.join("port.h"), WP5309_EXPORT).unwrap();
    let header_dir = if matches!(mode, Headers::System | Headers::Select) {
        let sys = dir.join("sys");
        std::fs::create_dir(&sys).unwrap();
        sys
    } else {
        dir.to_path_buf()
    };
    for (name, contents) in headers {
        std::fs::write(header_dir.join(name), contents).unwrap();
    }
    let source = format!(
        "#include \"port.h\"\nAPI int valid();\n{body}\nnamespace legacy {{ int moved(); }}\n"
    );
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let inspect = |u: super::Unit<'_>| {
            if matches!(mode, Headers::System | Headers::Select) {
                let header = if matches!(mode, Headers::Select) { "select.h" } else { "end.h" };
                assert!(
                    u.pp.incs().iter().any(|i| i.file == Some(u.file(header)) && i.resolved_system)
                );
            }
            let mut policies = vec![
                PlacementOptions::off(),
                PlacementOptions::with_a6(),
                PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
            ];
            if matches!(mode, Headers::OpenSibling) {
                policies.push(
                    PlacementOptions::with_a5_allowlist(["API", "END"])
                        .with_a6_observed_configurations(true),
                );
            }
            for opts in policies {
                let answer =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "API", &opts);
                let ctx = format!("{label} {compat} {opts:?}\n{source}\n{headers:?}");
                if accepts && opts.a6_observed_configurations {
                    assert_eq!(answer.verdict, ExternalMacroNeutrality::HeadNeutral, "{ctx}");
                    check_receipt_locations(&u, &answer.assumed_observed_arms);
                    assert_eq!(
                        answer.assumed_observed_arms,
                        expected_receipts(&u, &source, mode),
                        "{ctx}"
                    );
                    assert_eq!(
                        answer.assumptions,
                        PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                        "{ctx}"
                    );
                } else {
                    assert_eq!(
                        answer.verdict,
                        ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                        "{ctx}"
                    );
                    assert_eq!(answer.assumptions, PlacementAssumptions::NONE, "{ctx}");
                    assert_eq!(answer.assumed_observed_arms, AssumedObservedArms::None, "{ctx}");
                }
            }
        };
        if matches!(mode, Headers::Resolved) {
            with_resolution(dir.as_ref(), compat, &source, inspect);
        } else {
            let system = ["-isystem", header_dir.to_str().unwrap()];
            let flags =
                if matches!(mode, Headers::System | Headers::Select) { &system[..] } else { &[] };
            with_front_end(dir.as_ref(), compat, flags, &source, PpRecordScope::Full, inspect);
        }
    }
}

/// Credit for the recorded empty expansion must not close an externally supplied name.
/// The explicit semicolon isolates the A5 obligation from the header-exit proof.
#[test]
fn wp5309_open_object_requires_a5() {
    let dir = scratch::scratch("wp5309-open-object");
    std::fs::write(dir.join("end.h"), "#ifndef END\n#define END\n#endif\nEND\n").unwrap();
    let source = "#include \"decl.h\"\nnamespace legacy { int moved(); }\n";
    let cut = super::before(source, "int moved();");
    for reset in [";", ""] {
        let decl = format!("{WP5309_EXPORT}#include \"end.h\"\n{reset} API int visible();\n");
        std::fs::write(dir.join("decl.h"), decl).unwrap();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &[], source, PpRecordScope::Full, |u| {
                let with = PlacementOptions::with_a5_allowlist(["API", "END"])
                    .with_a6_observed_configurations(true);
                let without = PlacementOptions::with_a5_allowlist(["API"])
                    .with_a6_observed_configurations(true);
                let ev = u.at_opts(cut, &with).unwrap();
                assert_eq!(
                    ev.assumed_external_macros,
                    super::AssumedExternalMacros::Known(
                        ["API".to_owned(), "END".to_owned()].into()
                    )
                );
                assert!(u.at_opts(cut, &without).is_err());
                assert!(u.at_opts(cut, &PlacementOptions::with_a6()).is_err());
                let query =
                    |opts| external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "API", opts);
                let allowed = query(&with);
                assert_eq!(allowed.verdict, ExternalMacroNeutrality::HeadNeutral);
                assert_eq!(
                    allowed.assumptions,
                    PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS
                        .union(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
                );
                for denied in [&without, &PlacementOptions::with_a6()] {
                    let answer = query(denied);
                    assert_eq!(
                        answer.verdict,
                        ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine)
                    );
                    assert_eq!(answer.assumptions, PlacementAssumptions::NONE);
                    assert_eq!(answer.assumed_observed_arms, AssumedObservedArms::None);
                }
            });
        }
    }
}

/// H1 checks both live and skipped lists, even in files with no live expansion of the opener.
#[test]
fn wp5309_replacement_balance() {
    case(
        "F1a",
        &[],
        "#define IGNORE(...)\n#define BEGIN IGNORE(\n#if HIDE\nBEGIN ;\n#endif\nAPI int hidden();\n#if HIDE\n)\n#endif",
        false,
    );
    case(
        "F1b ID",
        &[],
        "#define ID(...) __VA_ARGS__\n#define BEGIN ID(\n#if HIDE\nBEGIN ; API int variable; )\n#endif",
        false,
    );
    case(
        "F1b string",
        &[],
        "#define S2(...) #__VA_ARGS__\n#define S1(...) S2(__VA_ARGS__)\n#define BEGIN S1(\n#if HIDE\nconst char *spelled = BEGIN ; API int f(); );\n#endif",
        false,
    );
    case(
        "F1c live span",
        &[],
        "#define S2(...) #__VA_ARGS__\n#define S1(...) S2(__VA_ARGS__)\n#define BEGIN S1(\nconst char *spelled = BEGIN\n#if HIDE\n; API int f();\n#endif\n);",
        false,
    );
    case(
        "C live use",
        &[],
        "#define IGNORE(...)\n#if HIDE\n#define BEGIN IGNORE(\n#else\n#define BEGIN\n#endif\nBEGIN ;\nAPI int hidden();\n#if HIDE\n)\n#endif",
        false,
    );
    case(
        "skipped opener alone",
        &[],
        "#define IGNORE(...)\n#if HIDE\n#define BEGIN IGNORE(\n#endif\nAPI int hidden();",
        false,
    );
    case("live closer alone", &[], "#define END )\nAPI int hidden();", false);
    case("negative prefix", &[], "#define REVERSED )(\nAPI int hidden();", false);
    case(
        "balanced",
        &[],
        "#define IGNORE(...)\n#define BEGIN IGNORE()\nBEGIN ;\nAPI int hidden();",
        true,
    );
}

/// H2 compares sibling depths, including the implicit else. Siblings may share a nonzero exit.
#[test]
fn wp5309_branch_depth() {
    case(
        "B skipped opener",
        &[],
        "#define IGNORE(...)\n#if HIDE\nIGNORE(\n#endif\n; API int hidden();\n#if HIDE\n)\n#endif",
        false,
    );
    case(
        "different siblings",
        &[],
        "#define IGNORE(...)\n#if HIDE\nIGNORE(\n#else\n;\n#endif\n; API int hidden();\n#if HIDE\n)\n#endif",
        false,
    );
    case(
        "same call depth",
        &[],
        "int f(int);\nint n =\n#if HIDE\nf(\n#else\nf(\n#endif\n1);\nAPI int visible();",
        true,
    );
    case(
        "balanced call",
        &[],
        "#define IGNORE(...)\n#if HIDE\nIGNORE(1);\n#endif\nAPI int visible();",
        true,
    );
}

/// H3 and H4 apply to every read file, including headers with no API token.
#[test]
fn wp5309_file_depth() {
    case(
        "F header opener",
        &[("open.h", "int f(int); int n = f(\n")],
        "#include \"open.h\"\n1);\nAPI int hidden();",
        false,
    );
    case(
        "F two unrelated headers",
        &[("open.h", "int f(int); int n = f(\n"), ("close.h", "1);\n")],
        "#include \"open.h\"\n#include \"close.h\"\nAPI int hidden();",
        false,
    );
    case(
        "balanced header",
        &[("open.h", "int f(int); int n = f(1);\n")],
        "#include \"open.h\"\nAPI int visible();",
        true,
    );
    case(
        "include at depth",
        &[("arg.h", "1\n")],
        "int f(int); int n = f(\n#include \"arg.h\"\n);\nAPI int hidden();",
        false,
    );
    case(
        "include after call",
        &[("arg.h", "int x;\n")],
        "int f(int); int n = f(1);\n#include \"arg.h\"\nAPI int visible();",
        true,
    );
    case(
        "skipped include at depth",
        &[("arg.h", "1\n")],
        "int f(int); int n = f(\n#if HIDE\n#include \"arg.h\"\n#else\n1\n#endif\n);\nAPI int hidden();",
        false,
    );
}

/// H5 and H6 reject an ill-formed skipped token or a paste-ready identifier at a file boundary.
#[test]
fn wp5309_file_lexing_and_paste_tail() {
    // Reset the boundary after the skipped string so only lexer errors matter.
    case(
        "lexer error",
        &[("odd.h", "#if 0\n\"unfinished\n#endif\n")],
        "#include \"odd.h\"\n; API int hidden();",
        false,
    );
    case(
        "well formed",
        &[("odd.h", "#if 0\n\"complete\"\n#endif\n")],
        "#include \"odd.h\"\n; API int visible();",
        true,
    );
    case(
        "paste before include",
        &[("end.h", ";\n")],
        "constexpr int CAT = 1;\n#define CAT(x,y) x##y\nint n = CAT\n#include \"end.h\"\nAPI int hidden();",
        false,
    );
    case(
        "paste at EOF",
        &[("start.h", "int n = CAT\n")],
        "constexpr int CAT = 1;\n#define CAT(x,y) x##y\n#include \"start.h\"\n; API int hidden();",
        false,
    );
    case(
        "terminated before include",
        &[("end.h", ";\n")],
        "constexpr int CAT = 1;\n#define CAT(x,y) x##y\nint n = CAT;\n#include \"end.h\"\nAPI int visible();",
        true,
    );
}

/// U1 and U2 require proof of the declaration prefix even when the live parser saw a declaration.
#[test]
fn wp5309_parsed_prefix() {
    case(
        "M skipped storage",
        &[],
        "#if HIDE\n#define PRE static\n#else\n#define PRE\n#endif\nPRE API int hidden();",
        false,
    );
    case("argument", &[], "#define IGNORE(...)\nIGNORE(; API int hidden(); )", false);
    case("two warning numbers", &[], "#define CTL(n)\nCTL(4100 4805) API int visible();", true);
    case(
        "through directive",
        &[],
        "#define CTL(n)\n#if 1\nCTL(4100 4805)\n#endif\nAPI int visible();",
        true,
    );
    case(
        "control argument identifier",
        &[],
        "#define CTL(n)\nCTL(4100 bad) API int hidden();",
        false,
    );
}

/// U3 and U4 propagate both the caller boundary and the included file exit, including guard skips.
#[test]
fn wp5309_include_boundaries() {
    case(
        "D skipped prefix",
        &[("decl.h", "API int hidden();\n")],
        "#if HIDE\nstatic\n#endif\n#include \"decl.h\"",
        false,
    );
    case(
        "E live prefix",
        &[("decl.h", "API int hidden();\n")],
        "static\n#include \"decl.h\"",
        false,
    );
    case(
        "J dirty exit",
        &[("prefix.h", "#if HIDE\nstatic\n#endif\n")],
        "#include \"prefix.h\"\nAPI int hidden();",
        false,
    );
    case(
        "J transitive exit",
        &[("prefix.h", "#include \"inner.h\"\n"), ("inner.h", "#if HIDE\nstatic\n#endif\n")],
        "#include \"prefix.h\"\nAPI int hidden();",
        false,
    );
    case(
        "inherited dirty entry",
        &[("empty.h", "#define SOMETHING 1\n")],
        "static\n#include \"empty.h\"\nAPI int hidden();",
        false,
    );
    case(
        "skipped inclusion resolved later",
        &[("decl.h", "#ifndef DECL_H\n#define DECL_H\nAPI int hidden();\n#endif\n")],
        "#if HIDE\nstatic\n#include \"decl.h\"\n#endif\n#include \"decl.h\"",
        false,
    );
    case(
        "N guard skip",
        &[("decl.h", "#ifndef DECL_H\n#define DECL_H\nAPI int hidden();\n#endif\n")],
        "#include \"decl.h\"\nstatic\n#include \"decl.h\"\nint continuation;",
        false,
    );
    case(
        "once skip",
        &[("decl.h", "#pragma once\nAPI int hidden();\n")],
        "#include \"decl.h\"\nstatic\n#include \"decl.h\"\nint continuation;",
        false,
    );
    case(
        "clean entry",
        &[("decl.h", "API int hidden();\n")],
        "static int x;\n#include \"decl.h\"",
        true,
    );
    case(
        "inherits boundary",
        &[("empty.h", "#define SOMETHING 1\n")],
        "#include \"empty.h\"\nAPI int visible();",
        true,
    );
    case(
        "clean exit",
        &[("suffix.h", "namespace clean {}\n")],
        "#include \"suffix.h\"\nAPI int visible();",
        true,
    );
    case(
        "restored by exit",
        &[("suffix.h", "int x; namespace clean {}\n")],
        "static\n#include \"suffix.h\"\nAPI int visible();",
        true,
    );
    case(
        "clean guard skip",
        &[("decl.h", "#ifndef DECL_H\n#define DECL_H\nAPI int hidden();\n#endif\n")],
        "#include \"decl.h\"\n#include \"decl.h\"",
        true,
    );
}

/// U4 may inherit across a never-entered file only with the exact skipped-site receipt.
#[test]
fn wp5309_receipted_skipped_include() {
    resolved(
        "U4 never entered",
        &[("boundary.h", "static\n")],
        "#if HIDE\n#include \"boundary.h\"\n#endif\nAPI int visible();",
        true,
    );
    resolved(
        "U4 never entered dirty entry",
        &[("boundary.h", "static\n")],
        "#if HIDE\nstatic\n#include \"boundary.h\"\n#endif\nAPI int hidden();",
        false,
    );
}

/// A later live site supplies no prior exit for a skipped edge. Only the skipped site
/// may be waived. The live site still carries its header's worst exit.
#[test]
fn wp5309_read_target_skipped_exit() {
    resolved(
        "U4 later entered",
        &[("boundary.h", "#if HIDE\nstatic\n#endif\n")],
        "#if HIDE\n#include \"boundary.h\"\n#endif\nAPI int visible();\n#include \"boundary.h\"",
        true,
    );
    resolved(
        "U4 later live dirty",
        &[("boundary.h", "#if HIDE\nstatic\n#endif\n")],
        "#if HIDE\n#include \"boundary.h\"\n#endif\n#include \"boundary.h\"\nAPI int hidden();",
        false,
    );
}

/// Isolate header entry from its exit. The reset separates the skipped include from
/// the live one, so only an unwaived dirty entry can spoil the leading annotation.
#[test]
fn wp5309_read_target_skipped_entry() {
    resolved(
        "U4 skipped dirty entry waived",
        &[("boundary.h", "API int visible();\n")],
        "#if HIDE\nstatic\n#include \"boundary.h\"\n#endif\nint reset;\n#include \"boundary.h\"",
        true,
    );
    resolved(
        "U4 live dirty entry retained",
        &[("boundary.h", "API int hidden();\n")],
        "#if HIDE\nstatic\n#include \"boundary.h\"\n#endif\nint reset;\nstatic\n#include \"boundary.h\"",
        false,
    );
}

/// With HIDE, the guard is cleared and the second include can re-enter after
/// the reset. Without HIDE, the guard skip must still use the prior exit.
#[test]
fn wp5309_prior_guard_exit() {
    case(
        "U4 ordinary guard skip dirty",
        &[("prior.h", "#ifndef PRIOR_H\n#define PRIOR_H\n#if HIDE\nstatic\n#endif\n#endif\n")],
        "#include \"prior.h\"\nint reset;\n#if HIDE\n#undef PRIOR_H\n#endif\n#include \"prior.h\"\nAPI int hidden();",
        false,
    );
    case(
        "U4 ordinary guard skip clean",
        &[(
            "prior.h",
            "#ifndef PRIOR_H\n#define PRIOR_H\n#if HIDE\nstatic int f();\n#endif\n#endif\n",
        )],
        "#include \"prior.h\"\nint reset;\n#if HIDE\n#undef PRIOR_H\n#endif\n#include \"prior.h\"\nAPI int visible();",
        true,
    );
}

/// U4 can credit an empty trailing control, including through a closing guard.
#[test]
fn wp5309_empty_control_header_exit() {
    case(
        "U4 trailing pop",
        &[(
            "pop.h",
            "#ifndef POP_H\n#define POP_H\n#if HIDE\n#define POP_() __pragma(warning(pop))\n#else\n#define POP_()\n#endif\nPOP_()\n#endif\n",
        )],
        "#include \"pop.h\"\nAPI int visible();",
        true,
    );
    case(
        "U4 trailing static",
        &[(
            "pop.h",
            "#ifndef POP_H\n#define POP_H\n#if HIDE\n#define POP_() static\n#else\n#define POP_()\n#endif\nPOP_()\n#endif\n",
        )],
        "#include \"pop.h\"\nAPI int hidden();",
        false,
    );
    case(
        "U4 pop preserves dirty",
        &[("pop.h", "#define POP_()\nPOP_()\n")],
        "static\n#include \"pop.h\"\nAPI int hidden();",
        false,
    );
}

/// An object can close a declaration or preserve its input. Every read spelling matters.
#[test]
fn wp5309_object_header_exit() {
    case(
        "object empty",
        &[("end.h", "#define END\nEND\n")],
        "#include \"end.h\"\nAPI int visible();",
        true,
    );
    case(
        "object close",
        &[("end.h", "#define START namespace detail {\n#define END }\nSTART END\n")],
        "#include \"end.h\"\nAPI int visible();",
        true,
    );
    case(
        "object empty preserves dirty",
        &[("end.h", "#define END\nEND\n")],
        "static\n#include \"end.h\"\nAPI int hidden();",
        false,
    );
    case(
        "object skipped semicolon",
        &[("end.h", "#if HIDE\nstruct Other {\n#define END };\n#else\n#define END\n#endif\nEND\n")],
        "#include \"end.h\"\nAPI int hidden();",
        false,
    );
    case(
        "object skipped static",
        &[("end.h", "#if HIDE\n#define END static\n#else\n#define END\n#endif\nEND\n")],
        "#include \"end.h\"\nAPI int hidden();",
        false,
    );
    case(
        "object undefined",
        &[("end.h", "#define END\nEND\n#undef END\n")],
        "#include \"end.h\"\nAPI int hidden();",
        false,
    );
    case(
        "object redefined",
        &[("end.h", "#define END\n#undef END\n#define END\nEND\n")],
        "#include \"end.h\"\nAPI int hidden();",
        false,
    );
    case(
        "object function-like",
        &[("end.h", "#define END() }\nnamespace detail { END()\n")],
        "#include \"end.h\"\nAPI int hidden();",
        false,
    );
}

/// Platform declaration brackets usually have a language-specific empty alternative.
#[test]
fn wp5309_platform_object_header_exit() {
    system(
        "platform close or empty",
        &[(
            "end.h",
            "#ifdef __cplusplus\n#define BEGIN extern \"C\" {\n#define END }\n#else\n#define BEGIN\n#define END\n#endif\nBEGIN\nint platform();\nEND\n",
        )],
        "#include <end.h>\nAPI int visible();",
        true,
    );
    system(
        "platform close or static",
        &[(
            "end.h",
            "#ifdef __cplusplus\n#define BEGIN extern \"C\" {\n#define END }\n#else\n#define BEGIN\n#define END static\n#endif\nBEGIN\nint platform();\nEND\n",
        )],
        "#include <end.h>\nAPI int hidden();",
        false,
    );
}

/// A skipped raw occurrence has no expansion record. The unique stable definition
/// must precede it in translation-unit order, including across header boundaries.
#[test]
fn wp5309_skipped_object_path() {
    case(
        "raw earlier definition",
        &[("use.h", "#if HIDE\nEND\n#endif\n")],
        "#define END\n#include \"use.h\"\nAPI int visible();",
        true,
    );
    case(
        "raw later definition",
        &[("use.h", "#if HIDE\nEND\n#endif\n")],
        "#include \"use.h\"\n#define END\nAPI int hidden();",
        false,
    );
    path_case(
        "raw conditional include",
        &[
            ("defs.h", "#ifdef PROVIDER\n#define END\n#else\n#endif\n"),
            ("use.h", "#if HIDE\nEND\n#endif\n"),
        ],
        "#define PROVIDER 1\n#ifdef PROVIDER\n#include \"defs.h\"\n#else\n#endif\n#include \"use.h\"\nAPI int visible();",
        true,
    );
    path_case(
        "raw later conditional include",
        &[
            ("defs.h", "#ifdef PROVIDER\n#define END\n#else\n#endif\n"),
            ("use.h", "#if HIDE\nEND\n#endif\n"),
        ],
        "#include \"use.h\"\n#define PROVIDER 1\n#ifdef PROVIDER\n#include \"defs.h\"\n#else\n#endif\nAPI int hidden();",
        false,
    );
}

/// A recorded closing brace can displace an empty sibling only with that sibling
/// excluded. Even explicit A5 permission cannot upgrade an open name this way.
#[test]
fn wp5309_live_close_sibling() {
    check_case(
        "live close excludes sibling",
        &[(
            "end.h",
            "#if HIDE\n#define START static\n#define END\n#else\n#define START namespace detail {\n#define END }\n#endif\nSTART END\n",
        )],
        "#include \"end.h\"\nAPI int visible();",
        true,
        Headers::Sibling,
    );
    check_case(
        "live close open sibling",
        &[(
            "end.h",
            "#if HIDE\n#define START static\n#define END\n#else\n#define START namespace detail {\n#define END }\n#endif\nSTART END\n",
        )],
        "#ifdef END\n#endif\n#include \"end.h\"\nAPI int hidden();",
        false,
        Headers::OpenSibling,
    );
}

/// Like sys/select.h, the declaration can disappear while the linkage opener
/// remains. Both the defining header and the directive entering it need receipts.
#[test]
fn wp5309_live_close_definition_path() {
    select_case(
        "select dirty",
        &[
            (
                "defs.h",
                "#ifdef __cplusplus\n#define BEGIN extern \"C\" {\n#define END }\n#else\n#define BEGIN\n#define END\n#endif\n",
            ),
            (
                "select.h",
                "BEGIN\n#ifdef REDIRECT\n#define select select64\n#else\nint select();\n#endif\nEND\n",
            ),
        ],
        "#ifdef __cplusplus\n#include <defs.h>\n#else\n#endif\n#include <select.h>\nAPI int visible();",
        true,
    );
    select_case(
        "select inherited",
        &[
            (
                "defs.h",
                "#ifdef __cplusplus\n#define BEGIN extern \"C\" {\n#define END }\n#else\n#define BEGIN\n#define END\n#endif\n",
            ),
            ("select.h", "END\n"),
        ],
        "#ifdef __cplusplus\n#include <defs.h>\n#else\n#endif\nBEGIN\n#include <select.h>\nAPI int visible();",
        true,
    );
    select_case(
        "select independent empty",
        &[
            (
                "defs.h",
                "#ifdef __cplusplus\n#define BEGIN extern \"C\" {\n#define END }\n#else\n#define BEGIN\n#define END\n#endif\n#if ALT\n#define END\n#endif\n",
            ),
            (
                "select.h",
                "BEGIN\n#ifdef REDIRECT\n#define select select64\n#else\nint select();\n#endif\nEND\n",
            ),
        ],
        "#ifdef __cplusplus\n#include <defs.h>\n#else\n#endif\n#include <select.h>\nAPI int hidden();",
        false,
    );
}

/// U5 includes skipped-only wrappers and the lists that refer to them.
#[test]
fn wp5309_skipped_wrappers() {
    case(
        "skipped argument",
        &[],
        "#define IGNORE(...)\n#if HIDE\n#define DECLARE(n) namespace flags { API extern bool n; }\nIGNORE(DECLARE(flag));\n#endif",
        false,
    );
    case(
        "live list references wrapper",
        &[],
        "#define DECLARE(n) namespace flags { API extern bool n; }\n#define FORWARD(n) DECLARE(n)\nDECLARE(flag);",
        false,
    );
    case(
        "skipped list references wrapper",
        &[],
        "#define DECLARE(n) namespace flags { API extern bool n; }\n#if HIDE\n#define FORWARD(n) DECLARE(n)\n#endif\nDECLARE(flag);",
        false,
    );
    case(
        "skipped declaration",
        &[],
        "#if HIDE\n#define DECLARE(n) namespace flags { API extern bool n; }\nDECLARE(flag);\n#endif",
        true,
    );
    case(
        "live declaration",
        &[],
        "#define DECLARE(n) namespace flags { API extern bool n; }\nDECLARE(flag);",
        true,
    );
}

/// G1 checks arguments and body pieces independently of visibility, adjacency and macro forwarding.
#[test]
fn wp5309_paste_arguments() {
    case(
        "skipped producer",
        &[],
        "#define CAT(x,y) x##y\n#if HIDE\n#define DECORATE CAT(AP,I)\n#else\n#define DECORATE\n#endif\nDECORATE int x;",
        false,
    );
    case(
        "empty token run",
        &[],
        "#define CAT(x,y) x##y\n#define EMPTY\n#if HIDE\nCAT EMPTY (AP, I) int x;\n#endif",
        false,
    );
    case(
        "rescan separated callee",
        &[],
        "#define CAT(x,y) x##y\n#define EMPTY\n#define ID(x) x\n#if HIDE\nID(CAT EMPTY (AP, I)) int x;\n#endif",
        false,
    );
    case(
        "parameter callee",
        &[],
        "#define CAT(x,y) x##y\n#define APPLY(f,x,y) f(x,y)\nAPPLY(CAT, AP, I) int x;",
        false,
    );
    case("directive argument", &[], "#define CAT(x,y) x##y\n#if 1\n#elif CAT(AP,I)\n#endif", false);
    case(
        "open across directive",
        &[],
        "#define CAT(x,y) x##y\nenum { AP=0, I=1 }; int sum(int, int); int n = sum(\n#if HIDE\nAP,\n#else\nAP,\n#endif\nI);",
        false,
    );
    case(
        "callee from earlier group",
        &[],
        "#define CAT(x,y) x##y\n#define PICK(a) a\n#if HIDE\nPICK(CAT)(AP, I) int x;\n#endif",
        false,
    );
    case(
        "wrapper product",
        &[],
        "#define DECLARE(n) namespace flags { API extern bool n; }\n#define CAT(x,y) x##y\n#if HIDE\nCAT(DECL,ARE)(flag);\n#endif",
        false,
    );
    case(
        "three pieces",
        &[],
        "#define JOIN(a,b,c) a %:%: b %:%: c\n#if HIDE\nJOIN(A,P,I) int x;\n#endif",
        false,
    );
    case(
        "escaped piece",
        &[],
        "#define CAT(x,y) x##y\n#if HIDE\nint CAT(A\\\nP, J);\n#endif",
        false,
    );
    case("different product", &[], "#define CAT(x,y) x##y\nint CAT(AP, J);", true);
    case(
        "stringification",
        &[],
        "#define CAT(x,y) x##y\n#define STR(x) #x\nconst char *s = STR(AP) STR(I);",
        true,
    );
    case(
        "piece in skipped replacement",
        &[],
        "#define CAT(x,y) x##y\n#if HIDE\n#define PIECE AP\n#else\n#define PIECE B\n#endif\nint CAT(PIECE,I);",
        false,
    );
    case(
        "plain arguments",
        &[],
        "#define CAT(x,y) x##y\nenum { AP=0, I=1 }; int sum(int, int); int n = sum(AP, I);",
        true,
    );
}

/// WP-5309. An A6 target names the directive in an entered file, even
/// when the target of a skipped include has no source instance.
fn check_receipt_locations(unit: &super::Unit<'_>, arms: &AssumedObservedArms) {
    use kiln_pp::IncOutcome;
    let mut entered = std::collections::HashSet::from([unit.main]);
    for inc in unit.pp.incs() {
        if matches!(inc.outcome, IncOutcome::Entered { .. }) {
            entered.insert(inc.file.unwrap());
        }
    }
    for arm in arms.known().unwrap() {
        let (file, (lo, hi), text) = match arm {
            WaivedArmTarget::ConditionalArm { file, byte_range, condition_text, .. } => {
                (file, *byte_range, condition_text)
            }
            WaivedArmTarget::SkippedInclude { file, byte_range, include_text, .. } => {
                (file, *byte_range, include_text)
            }
            WaivedArmTarget::SkippedDefinition { file, byte_range, macro_name, .. } => {
                (file, *byte_range, macro_name)
            }
        };
        let id = entered
            .iter()
            .copied()
            .find(|&f| unit.sm.file_name(f) == file.as_str())
            .unwrap_or_else(|| panic!("receipt outside entered files: {arm:?}"));
        assert!(!file.is_empty() && !file.starts_with('<') && lo < hi);
        let raw = unit.sm.text(id).get(lo as usize..hi as usize).unwrap();
        if matches!(arm, WaivedArmTarget::SkippedDefinition { .. }) {
            assert!(raw.contains(text));
        } else if text == "implicit #else" {
            assert!(raw.contains("endif"), "{arm:?}");
        } else {
            assert_eq!(raw.trim(), text.trim(), "{arm:?}");
        }
    }
}

/// WP-5309. Replay the actual `GoogleTest` include graph. The optional
/// input holds the command directory on line one, then one argument
/// per line including the source, without compiler, output or compat.
#[test]
#[ignore = "requires the LLVM VirtualFileSystemTest compile command"]
fn wp5309_vfs_receipts_are_in_entered_files() {
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};
    let input = std::fs::read_to_string(std::env::var_os("KILN_VFS_TEST_ARGS").unwrap()).unwrap();
    let mut lines = input.lines();
    let dir = std::path::PathBuf::from(lines.next().unwrap());
    let args = lines.map(str::to_owned).collect::<Vec<_>>();
    assert!(args.iter().any(|a| a.ends_with("VirtualFileSystemTest.cpp")));
    for level in [19, 22] {
        let mut command = vec!["-fsyntax-only".to_owned(), format!("-fclang-compat={level}")];
        command.extend_from_slice(&args);
        let mut opts = FrontEndOptions::default();
        opts.working_directory = Some(dir.clone());
        opts.decl_extents = true;
        opts.pp_record_resolve_skipped = true;
        let report = run_front_end("kiln++", &command, opts, |fe| {
            super::wp6968::front(fe);
            let pp = fe.pp.record().unwrap();
            let query = || {
                external_macro_neutrality_with_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    "GTEST_API_",
                    &PlacementOptions::with_a6(),
                )
            };
            let evidence = query();
            assert_eq!(evidence.verdict, ExternalMacroNeutrality::HeadNeutral);
            assert_eq!(evidence, query());
            check_receipt_locations(
                &super::Unit { ast: fe.ast, sm: fe.sm, pp, main: pp.main_file().unwrap() },
                &evidence.assumed_observed_arms,
            );
        })
        .unwrap();
        assert_eq!((report.driver_errors, report.errors), (0, 0));
    }
}
