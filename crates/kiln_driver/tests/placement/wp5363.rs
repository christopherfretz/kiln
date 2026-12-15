//! WP-5363: A macro-supplied closing brace (`#define END }`, `#define END2 } }`)
//! establishes a declaration boundary if and only if every brace it expands to
//! closes a namespace, linkage, export, or function body with a
//! configuration-invariant head; the caller's prior `at_boundary` state is
//! irrelevant.
use super::{PlacementOptions, PpRecordScope, R, Unit, scratch, with_front_end};

/// All five refused repros plus enum, unstable-head, multi-brace partial-close,
/// and function-like wrapper attacks. Every case is valid C++20 in both `-UALT`
/// and `-DALT` (the trailing `;` terminates the unfinished declaration), while
/// inserting a declaration immediately after `#endif` breaks `-DALT` or closes
/// an unstable/non-boundary construct.
const REFUSED_CASES: &[(&str, &str)] = &[
    (
        "struct-member-end",
        "#define END }\nstruct S { int x; END",
    ),
    (
        "lambda-end",
        "#define END }\nauto l = [] { return 0; END",
    ),
    (
        "struct-after-method-end",
        "#define END }\nstruct S { void f() {} END",
    ),
    (
        "nested-aggregate-end",
        "#define END }\nint arr[2][1] = { {1}, {2} END",
    ),
    (
        "macro-struct-open-end",
        "#define OPEN(n) struct n {\n#define END }\nOPEN(S) int x;\nEND",
    ),
    (
        "enum-end",
        "#define END }\nenum E { a END",
    ),
    (
        "unstable-macro-head-ns-vs-struct",
        "#define END }\n#ifndef CFG\n#define HEAD namespace inner {\n#else\n#define HEAD struct S {\n#endif\nHEAD int x; END",
    ),
    (
        "unstable-func-open-ns-vs-struct",
        "#define END }\n#ifndef CFG\n#define OPEN(n) namespace n {\n#else\n#define OPEN(n) struct n {\n#endif\nOPEN(S) int x; END",
    ),
    (
        "cond-arm-fn-vs-lambda-head-end",
        "#define END }\n#ifndef CFG\nint f() {\n#else\nauto va = [] {\n#endif\nreturn 0; END",
    ),
    (
        "unstable-ns-name-end",
        "#define END }\nnamespace other {}\n#ifndef CFG\n#define NAME inner\n#else\n#define NAME A = other; int va\n#endif\nnamespace NAME { END",
    ),
    (
        "end2-struct-plus-method",
        "#define END2 } }\nstruct S {\n  void f() { int x = 0;\nEND2",
    ),
    (
        "end2-nested-aggregate",
        "#define END2 } }\nint arr[1][1] = { { 1 END2",
    ),
    (
        "func-wrapper-zero-arg",
        "#define END }\n#define WRAP() END\nnamespace inner { int x; WRAP()",
    ),
    (
        "func-wrapper-pass-through",
        "#define END }\n#define CALL(x) x\nnamespace inner { int x; CALL(END)",
    ),
];

/// Positive controls that MUST certify: macro-spelled `}` closing a namespace,
/// function body, template function body, linkage block, macro-opened
/// namespace, or multiple nested namespaces/functions (`END2`, object-like
/// wrapper `WRAP_END`).
const ACCEPTED_CASES: &[(&str, &str)] = &[
    (
        "namespace-end",
        "#define END }\nnamespace inner { int x; END",
    ),
    (
        "function-body-end",
        "#define END }\nvoid f() { int x = 0; END",
    ),
    (
        "template-function-body-end",
        "#define END }\ntemplate<class T> void f() { int x = 0; END",
    ),
    (
        "extern-c-end",
        "#define END }\nextern \"C\" { int x; END",
    ),
    (
        "macro-opened-namespace-end",
        "#define NS_OPEN namespace inner {\n#define END }\nNS_OPEN int x; END",
    ),
    (
        "end2-nested-namespaces",
        "#define END2 } }\nnamespace a { namespace b { int x; END2",
    ),
    (
        "end2-namespace-and-function",
        "#define END2 } }\nnamespace a { void f() { int x = 0; END2",
    ),
    (
        "obj-wrapper-end",
        "#define END }\n#define WRAP_END END\nnamespace inner { int x; WRAP_END",
    ),
    (
        "obj-wrapper-end2",
        "#define END }\n#define WRAP_END2 END END\nnamespace a { namespace b { int x; WRAP_END2",
    ),
];

fn wrap_source(head: &str) -> String {
    format!("namespace num {{\n{head}\n#ifndef ALT\n;\n#endif\n;\nint tail();\n}}\n")
}

fn cut_offset(src: &str) -> usize {
    src.rfind("#endif\n").unwrap() + "#endif\n".len()
}

fn check_case(u: &Unit<'_>, label: &str, src: &str, accept: bool) {
    let cut = cut_offset(src);
    let opener = u.sm.loc(u.main, u32::try_from(src.rfind("#ifndef ALT").unwrap()).unwrap());
    let chain =
        kiln_pp::CondIx::from_index(u.pp.conds().iter().position(|c| c.hash == opener).unwrap());
    let policies: &[PlacementOptions] = if accept {
        &[
            PlacementOptions::off(),
            PlacementOptions::with_a6(),
            PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
        ]
    } else if src.contains("#ifndef CFG") {
        // Under `-UCFG`, A6 alone would waive `#ifndef CFG`'s skipped arm on
        // strict placement, so check `off()` here (the head-instability edge
        // itself is also pinned in `brace_tests`).
        &[PlacementOptions::off()]
    } else {
        &[
            PlacementOptions::off(),
            PlacementOptions::with_a6(),
            PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
        ]
    };
    for policy in policies {
        for result in
            [u.check_opts(u.main, cut, policy), u.check_in_opts(u.main, cut, u.ns("num"), policy)]
        {
            if accept {
                assert_eq!(result.unwrap().placement.opening, u.ns("num"), "{label}:\n{src}");
            } else if src.contains("#ifndef CFG") {
                assert!(
                    matches!(result, Err(R::ConditionalArmChangesScope { .. })),
                    "{label}: expected ConditionalArmChangesScope, got {result:?}\n{src}"
                );
            } else {
                assert_eq!(
                    result.unwrap_err(),
                    R::ConditionalArmChangesScope { chain, arm: chain },
                    "{label}:\n{src}"
                );
            }
        }
    }
}

#[test]
fn wp5363_macro_rbrace_boundary_soundness() {
    let dir = scratch::scratch("wp5363-macro-rbrace");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            for &(label, head) in REFUSED_CASES {
                let src = wrap_source(head);
                with_front_end(&dir, compat, &["-std=c++20", "-UALT", "-UCFG"], &src, scope, |u| {
                    check_case(&u, label, &src, false);
                });
            }
            for &(label, head) in ACCEPTED_CASES {
                let src = wrap_source(head);
                with_front_end(&dir, compat, &["-std=c++20", "-UALT"], &src, scope, |u| {
                    check_case(&u, label, &src, true);
                });
            }
        }
    }
}

#[test]
fn wp5363_skipped_header_macro_rbrace_is_non_boundary() {
    let dir = scratch::scratch("wp5363-skipped-hdr-rbrace");
    // A skipped header whose only closing token is a macro-spelled `END`
    // cannot claim a declaration boundary (`NonBoundary` in skipped headers).
    std::fs::write(dir.join("skipped_end.h"), "struct S { int x; END\n").unwrap();
    let src = "\
namespace num {
#define END }
#ifdef ALT
#include \"skipped_end.h\"
#endif
#ifndef ALT2
;
#endif
;
int tail();
}
";
    let cut = before_last(src, ";\nint tail();");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(
                &dir,
                compat,
                &["-std=c++20", "-UALT", "-UALT2"],
                src,
                scope,
                |u| {
                    assert!(
                        matches!(
                            u.check_opts(u.main, cut, &PlacementOptions::off()),
                            Err(R::ConditionalArmChangesScope { .. })
                        ),
                        "{compat} {scope:?} skipped header ending in END must refuse under off"
                    );
                },
            );
        }
    }
}

fn before_last(haystack: &str, needle: &str) -> usize {
    haystack.rfind(needle).unwrap()
}
