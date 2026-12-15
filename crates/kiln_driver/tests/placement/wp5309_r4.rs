//! Step 7 export annotations across branches, replacement lists and includes.

use super::{
    AssumedObservedArms, ExternalMacroNeutrality, PlacementAssumptions, PlacementOptions,
    PpRecordScope, UnknownNeutralityReason, WP5309_EXPORT, WaivedArmTarget,
    external_macro_neutrality_with_options, scratch, with_front_end,
};

fn case(label: &str, headers: &[(&str, &str)], body: &str, accepts: bool) {
    let dir = scratch::scratch("wp5309-text-shape");
    std::fs::write(dir.join("port.h"), WP5309_EXPORT).unwrap();
    for (name, contents) in headers {
        std::fs::write(dir.join(name), contents).unwrap();
    }
    let source = format!(
        "#include \"port.h\"\nAPI int valid();\n{body}\nnamespace legacy {{ int moved(); }}\n"
    );
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &[], &source, PpRecordScope::Full, |u| {
            for opts in [
                PlacementOptions::off(),
                PlacementOptions::with_a6(),
                PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
            ] {
                let answer =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "API", &opts);
                let ctx = format!("{label} {compat} {opts:?}\n{source}\n{headers:?}");
                if accepts && opts.a6_observed_configurations {
                    assert_eq!(answer.verdict, ExternalMacroNeutrality::HeadNeutral, "{ctx}");
                    let arms = [(1, "#ifdef _MSC_VER"), (3, "#ifndef API")].map(|(id, text)| {
                        let start = WP5309_EXPORT.rfind(text).unwrap();
                        WaivedArmTarget::ConditionalArm {
                            file: u.sm.file_name(u.file("port.h")).to_owned(),
                            chain_id: id,
                            arm_index: 0,
                            byte_range: (
                                u32::try_from(start).unwrap(),
                                u32::try_from(start + text.len()).unwrap(),
                            ),
                            condition_text: text.to_owned(),
                        }
                    });
                    assert_eq!(
                        answer.assumed_observed_arms,
                        AssumedObservedArms::Known(arms.into()),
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
        });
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
