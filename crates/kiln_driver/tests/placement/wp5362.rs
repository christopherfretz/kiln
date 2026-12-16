//! WP-5362. Function-like `__builtin_*` call macros used strictly inside
//! parsed function bodies (spec/ast.md §4.3.1).
use super::{
    AssumedExternalMacros, AssumedObservedArms, ExternalMacroNeutrality, PlacementAssumptions,
    PlacementOptions, PpRecordScope, Unit, UnknownNeutralityReason, WaivedArmTarget, before,
    external_macro_neutrality, external_macro_neutrality_with_options, placement_hazards, scratch,
    with_front_end,
};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

const BASE_DEFS: &str = r"#ifndef __has_builtin
#define __has_builtin(x) 0
#endif
#if __has_builtin(__builtin_unreachable) || defined(__GNUC__)
#define TEST_UNREACHABLE __builtin_unreachable()
#elif defined(_MSC_VER)
#define TEST_UNREACHABLE __assume(false)
#endif
#if __has_builtin(__builtin_assume_aligned) || defined(__GNUC__)
#define ASSUME_ALIGNED(p, a) __builtin_assume_aligned(p, a)
#elif defined(TEST_UNREACHABLE)
#define ASSUME_ALIGNED(p, a) (((unsigned long)(p) % (a)) == 0 ? (p) : (TEST_UNREACHABLE, (p)))
#else
#define ASSUME_ALIGNED(p, a) (p)
#endif
";

const OPEN_DEFS: &str = r"#ifndef __has_builtin
#define __has_builtin(x) 0
#endif
#ifndef ASSUME_ALIGNED
#if __has_builtin(__builtin_assume_aligned) || defined(__GNUC__)
#define ASSUME_ALIGNED(p, a) __builtin_assume_aligned(p, a)
#else
#define ASSUME_ALIGNED(p, a) (p)
#endif
#endif
";

const CUT: &str = "namespace n { int moved(); }\n";

fn discover() -> PlacementOptions {
    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true)
}

fn check_admitted(u: &Unit<'_>, src: &str, name: &str, expected_a5: &str, expect_arms: &[&str]) {
    let cut = before(src, "int moved");
    let found = u.at_opts(cut, &discover()).unwrap();
    let names = found
        .assumed_external_macros
        .known()
        .unwrap_or_else(|| panic!("expected Known A5 macros, got {found:?}"));
    assert!(names.contains(expected_a5), "missing {expected_a5} in {names:?}");

    let replay = |drop_expected: bool| {
        u.at_opts(
            cut,
            &PlacementOptions::with_a5_allowlist(
                names.iter().filter(|s| !drop_expected || s.as_str() != expected_a5).cloned(),
            )
            .with_a6_observed_configurations(true),
        )
    };
    assert_eq!(replay(false), Ok(found.clone()));
    if expected_a5 == name {
        // When `name` itself is open (`#ifndef name`), dropping it from the A5
        // allowlist or enabling only A6 must refuse.
        let dropped = replay(true);
        assert!(dropped.is_err(), "replay(true) returned {dropped:?} (found={found:?})");
        assert!(u.at_opts(cut, &PlacementOptions::with_a6()).is_err());
    }

    // A6 OFF must not admit: allowlist refuses and discovery downgrades to Unknown.
    assert!(u.at(cut).is_err());
    let allow_no_a6 = u.at_opts(cut, &PlacementOptions::with_a5_allowlist(names.iter().cloned()));
    assert!(allow_no_a6.is_err(), "allow_no_a6 returned {allow_no_a6:?} (found={found:?})");
    assert_eq!(
        u.at_opts(cut, &PlacementOptions::with_a5_discover_all()).unwrap().assumed_external_macros,
        AssumedExternalMacros::Unknown
    );

    // Per-command neutrality must agree with placement under A6 ON and A6 OFF.
    assert!(matches!(
        external_macro_neutrality(u.ast, u.sm, u.pp, name),
        ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::MacroAlias)
    ));
    let ev = external_macro_neutrality_with_options(
        u.ast,
        u.sm,
        u.pp,
        name,
        &PlacementOptions::with_a6(),
    );
    assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{ev:?}");
    assert_eq!(ev.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
    let arms = ev.assumed_observed_arms.known().expect("expected A6 arm receipts");
    for expected_cond in expect_arms {
        assert!(
            arms.iter().any(|arm| matches!(
                arm,
                WaivedArmTarget::ConditionalArm { condition_text, .. }
                    if condition_text == expected_cond
            )),
            "missing arm `{expected_cond}` in {arms:?}"
        );
    }
    let found_arms = found.assumed_observed_arms.known().expect("expected placement A6 arms");
    assert!(arms.is_subset(found_arms), "neutrality arms {arms:?} not subset of {found_arms:?}");
}

fn check_refused(u: &Unit<'_>, src: &str, name: &str) {
    let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, name, &discover());
    assert_ne!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{src}\n{ev:?}");
    assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{src}\n{ev:?}");

    let cut = before(src, "int moved");
    let report =
        placement_hazards(u.ast, u.sm, u.pp, u.main, u32::try_from(cut).unwrap(), &discover());
    let allow = PlacementOptions::with_a5_allowlist([
        name,
        "TEST_UNREACHABLE",
        "WRAP",
        "ID",
        "CAT",
        "DEF",
        "__builtin_assume_aligned",
    ])
    .with_a6_observed_configurations(true);
    let admitted_by_allow = u.at_opts(cut, &allow).is_ok();
    assert!(
        !admitted_by_allow,
        "refused twin unexpectedly admitted under allowlist+A6:\n{src}\nreport={report:?}"
    );
    if let Ok(ev) = &report.verdict {
        assert_eq!(
            ev.assumed_external_macros,
            AssumedExternalMacros::Unknown,
            "expected Unknown A5 in discovery:\n{src}"
        );
    }
}

#[test]
fn wp5362_function_and_template_bodies_admitted() {
    let dir = scratch::scratch("wp5362-bodies");
    let src = format!(
        "{BASE_DEFS}
void *plain_fn(void *p) {{
    return ASSUME_ALIGNED(p, 8);
}}
template <typename T, unsigned long Align>
T *tmpl_fn(void *p) {{
    void *q = ASSUME_ALIGNED(p, Align);
    return static_cast<T *>(q);
}}
struct Box {{
    void *ptr;
    Box(void *p) : ptr(nullptr) {{
        ptr = ASSUME_ALIGNED(p, 8);
    }}
    ~Box() {{
        (void)ASSUME_ALIGNED(ptr, 8);
    }}
    void *get() const {{
        return ASSUME_ALIGNED(ptr, 8);
    }}
    void try_body(void *p) try {{
        ptr = ASSUME_ALIGNED(p, 8);
    }} catch (...) {{
        ptr = ASSUME_ALIGNED(p, 8);
    }}
}};
{CUT}"
    );
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
            check_admitted(
                &u,
                &src,
                "ASSUME_ALIGNED",
                "TEST_UNREACHABLE",
                &["#ifndef __has_builtin", "#elif defined(TEST_UNREACHABLE)", "#else"],
            );
        });
    }
}

#[test]
fn wp5362_open_macro_retains_own_a5_name() {
    let dir = scratch::scratch("wp5362-open");
    let src = format!(
        "{OPEN_DEFS}
void *use_open(void *p) {{
    return ASSUME_ALIGNED(p, 16);
}}
{CUT}"
    );
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
            check_admitted(
                &u,
                &src,
                "ASSUME_ALIGNED",
                "ASSUME_ALIGNED",
                &["#ifndef __has_builtin", "#else"],
            );
        });
    }
}

#[test]
fn wp5362_builtin_prefetch_keywords_numbers_and_skipped_arm_mention() {
    let dir = scratch::scratch("wp5362-prefetch");
    let src = format!(
        r"#ifndef __has_builtin
#define __has_builtin(x) 0
#endif
#ifndef PREFETCH
#if __has_builtin(__builtin_prefetch) || defined(__GNUC__)
#define PREFETCH(p, hint) __builtin_prefetch(p, 0, (int)(hint))
#else
#define PREFETCH(p, hint) ((void)(p), (void)(hint))
#endif
#endif
void warm_cache(const void *p) {{
    PREFETCH(p, 3);
}}
#if 0
int dead_global = (PREFETCH((const void *)0, 3), 0);
#endif
{CUT}"
    );
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
            check_admitted(
                &u,
                &src,
                "PREFETCH",
                "PREFETCH",
                &["#ifndef __has_builtin", "#else", "#if 0"],
            );
        });
    }
}

#[test]
fn wp5362_skipped_include_carries_receipt() {
    let dir = scratch::scratch("wp5362-skipped-inc");
    std::fs::write(dir.join("alt.h"), "int from_alt();\n").unwrap();
    let src = format!(
        "{BASE_DEFS}
#if 0
#include \"alt.h\"
#endif
void *use_it(void *p) {{
    return ASSUME_ALIGNED(p, 8);
}}
{CUT}"
    );
    let cut = before(&src, "int moved");
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
            // Placement lexes the skipped user header into its skipped-header
            // cache, verifies it does not mention `ASSUME_ALIGNED`, and charges
            // only the macro's own selector arms.
            let found = u.at_opts(cut, &discover()).unwrap();
            let names = found.assumed_external_macros.known().unwrap();
            assert!(names.contains("TEST_UNREACHABLE"), "{names:?}");
            let found_arms = found.assumed_observed_arms.known().unwrap();
            for expected_cond in
                ["#ifndef __has_builtin", "#elif defined(TEST_UNREACHABLE)", "#else"]
            {
                assert!(
                    found_arms.iter().any(|arm| matches!(
                        arm,
                        WaivedArmTarget::ConditionalArm { condition_text, .. }
                            if condition_text == expected_cond
                    )),
                    "missing arm `{expected_cond}` in {found_arms:?}"
                );
            }
            assert!(
                !found_arms.iter().any(|a| matches!(a, WaivedArmTarget::SkippedInclude { .. })),
                "clean skipped user header should not charge SkippedInclude in placement: {found_arms:?}"
            );

            // Standalone neutrality does not lex skipped user headers, so it
            // still carries the SkippedInclude receipt for `"alt.h"`.
            let ev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "ASSUME_ALIGNED",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{ev:?}");
            let arms = ev.assumed_observed_arms.known().unwrap();
            assert!(
                arms.iter().any(|a| matches!(a, WaivedArmTarget::SkippedInclude { .. })),
                "expected SkippedInclude receipt in {arms:?}"
            );
        });
    }
}

#[test]
fn wp5362_refused_namespace_scope_declarator_and_template_arg_uses() {
    let dir = scratch::scratch("wp5362-refused-sites");
    let cases = [
        // Namespace-scope variable initializer.
        "void *g = ASSUME_ALIGNED((void *)0, 8);\n",
        // Return type in a function declarator.
        "decltype(ASSUME_ALIGNED((void *)0, 8)) decl_ret();\n",
        // Trailing return type in a function declarator.
        "auto decl_trailing(void *p) -> decltype(ASSUME_ALIGNED(p, 8)) { return p; }\n",
        // Parameter default argument in a function declarator.
        "void decl_default_arg(void *p = ASSUME_ALIGNED((void *)0, 8)) { (void)p; }\n",
        // Exception specification in a function declarator.
        "void decl_noexcept(void *p) noexcept(noexcept(ASSUME_ALIGNED(p, 8))) { (void)p; }\n",
        // Template argument of a namespace-scope declaration.
        "template <unsigned long N> struct Box {};\nBox<sizeof(ASSUME_ALIGNED((void *)0, 8))> g_box;\n",
        // Class default member initializer.
        "struct S { void *p = ASSUME_ALIGNED((void *)0, 8); };\n",
        // Constructor member-initializer list (outside the compound body).
        "struct C { void *q; C(void *p) : q(ASSUME_ALIGNED(p, 8)) {} };\n",
        // Lambda inside a namespace-scope variable initializer.
        "auto lam = [](void *p) { return ASSUME_ALIGNED(p, 8); };\n",
        // Un-invoked live mention of the function-like macro name alongside a body call.
        "void *bare_mention(void *p) { int ASSUME_ALIGNED = 1; (void)ASSUME_ALIGNED; return ASSUME_ALIGNED(p, 8); }\n",
    ];
    for (i, use_code) in cases.iter().enumerate() {
        for (tag, defs) in [("base", BASE_DEFS), ("open", OPEN_DEFS)] {
            let src = format!("{defs}{use_code}{CUT}");
            for compat in COMPATS {
                with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
                    let ev = external_macro_neutrality_with_options(
                        u.ast,
                        u.sm,
                        u.pp,
                        "ASSUME_ALIGNED",
                        &discover(),
                    );
                    assert_ne!(
                        ev.verdict,
                        ExternalMacroNeutrality::HeadNeutral,
                        "{tag} case {i}:\n{src}\n{ev:?}"
                    );
                    assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
                    let cut = before(&src, "int moved");
                    let report = placement_hazards(
                        u.ast,
                        u.sm,
                        u.pp,
                        u.main,
                        u32::try_from(cut).unwrap(),
                        &discover(),
                    );
                    if let Ok(ev) = &report.verdict {
                        if tag == "open" {
                            assert_eq!(
                                ev.assumed_external_macros,
                                AssumedExternalMacros::Unknown,
                                "{tag} case {i} expected Unknown A5:\n{src}"
                            );
                        } else {
                            // WP-5392: for non-open `BASE_DEFS`, pure A6
                            // independently excludes both alternative arms
                            // instead of collapsing `DiscoverAll + A6` to
                            // `Unknown`.
                            assert_eq!(
                                ev.assumed_external_macros,
                                AssumedExternalMacros::None,
                                "{tag} case {i} expected pure A6 waiver:\n{src}"
                            );
                            let arms = ev.assumed_observed_arms.known().unwrap_or_else(|| {
                                panic!("{tag} case {i} expected A6 arms:\n{src}")
                            });
                            assert!(
                                arms.iter().any(|arm| matches!(
                                    arm,
                                    WaivedArmTarget::ConditionalArm { condition_text, .. }
                                        if condition_text == "#elif defined(TEST_UNREACHABLE)"
                                )),
                                "{tag} case {i} missing #elif arm in {arms:?}"
                            );
                        }
                    }
                    // With A6 OFF, both `base` and `open` still collapse to `Unknown`.
                    let report_no_a6 = placement_hazards(
                        u.ast,
                        u.sm,
                        u.pp,
                        u.main,
                        u32::try_from(cut).unwrap(),
                        &PlacementOptions::with_a5_discover_all(),
                    );
                    if let Ok(ev) = &report_no_a6.verdict {
                        assert_eq!(
                            ev.assumed_external_macros,
                            AssumedExternalMacros::Unknown,
                            "{tag} case {i} A6 OFF expected Unknown A5:\n{src}"
                        );
                    }
                    if tag == "open" {
                        let allow = PlacementOptions::with_a5_allowlist([
                            "ASSUME_ALIGNED",
                            "TEST_UNREACHABLE",
                        ])
                        .with_a6_observed_configurations(true);
                        assert!(
                            u.at_opts(cut, &allow).is_err(),
                            "open case {i} unexpectedly admitted:\n{src}"
                        );
                    }
                });
            }
        }
    }
}

fn assert_refused_cases(dir_name: &str, cases: &[(&str, String)]) {
    let dir = scratch::scratch(dir_name);
    for (label, src) in cases {
        for compat in COMPATS {
            with_front_end(&dir, compat, &[], src, PpRecordScope::Full, |u| {
                check_refused(&u, &format!("{label}:\n{src}"), "ASSUME_ALIGNED");
            });
        }
    }
}

#[test]
fn wp5362_refused_builtin_and_body_hazards() {
    let use_body = "void *use_it(void *p) { return ASSUME_ALIGNED(p, 8); }\n";
    let cases = [
        (
            "non-builtin callee",
            format!(
                r"void *helper_fn(void *p, unsigned long a);
#ifndef ASSUME_ALIGNED
#ifdef __GNUC__
#define ASSUME_ALIGNED(p, a) helper_fn(p, a)
#else
#define ASSUME_ALIGNED(p, a) (p)
#endif
#endif
{use_body}{CUT}"
            ),
        ),
        (
            "redefined builtin callee",
            format!(
                r"#if 0
#define __builtin_assume_aligned(p, a) unknown_fn(p, a)
#endif
{OPEN_DEFS}{use_body}{CUT}"
            ),
        ),
        (
            "definedness test on builtin callee",
            format!(
                r"#ifdef __builtin_assume_aligned
#endif
{OPEN_DEFS}{use_body}{CUT}"
            ),
        ),
        (
            "extra non-keyword identifier in live body",
            format!(
                r"#ifndef __has_builtin
#define __has_builtin(x) 0
#endif
static constexpr unsigned long extra_align = 8;
#ifndef ASSUME_ALIGNED
#if __has_builtin(__builtin_assume_aligned) || defined(__GNUC__)
#define ASSUME_ALIGNED(p, a) __builtin_assume_aligned(p, extra_align)
#else
#define ASSUME_ALIGNED(p, a) (p)
#endif
#endif
{use_body}{CUT}"
            ),
        ),
        (
            "expanded defined in condition",
            format!(
                r"{OPEN_DEFS}
#define DEF defined
#if DEF(FOO)
#endif
{use_body}{CUT}"
            ),
        ),
    ];
    assert_refused_cases("wp5362-refused-builtin", &cases);
}

#[test]
fn wp5362_refused_macro_wrapper_arg_and_state_hazards() {
    let use_body = "void *use_it(void *p) { return ASSUME_ALIGNED(p, 8); }\n";
    let cases = [
        (
            "wrapper macro spelling target",
            format!(
                r"{OPEN_DEFS}
#define WRAP(p, a) ASSUME_ALIGNED(p, a)
void *use_wrap(void *p) {{ return WRAP(p, 8); }}
{CUT}"
            ),
        ),
        (
            "target passed in another macro argument",
            format!(
                r"{OPEN_DEFS}
#define ID(x) (x)
void *use_arg(void *p) {{ return ID(ASSUME_ALIGNED(p, 8)); }}
{CUT}"
            ),
        ),
        ("live undef", format!("{OPEN_DEFS}{use_body}#undef ASSUME_ALIGNED\n{CUT}")),
        (
            "skipped undef",
            format!(
                r"{OPEN_DEFS}{use_body}#if 0
#undef ASSUME_ALIGNED
#endif
{CUT}"
            ),
        ),
        (
            "pragma push_macro",
            format!(
                r#"{OPEN_DEFS}#pragma push_macro("ASSUME_ALIGNED")
{use_body}{CUT}"#
            ),
        ),
    ];
    assert_refused_cases("wp5362-refused-macro", &cases);
}

#[test]
fn wp5362_refused_live_conflict_on_skipped_arm() {
    let dir = scratch::scratch("wp5362-live-conflict");
    std::fs::write(
        dir.join("conflict.h"),
        r"#ifndef __has_builtin
#define __has_builtin(x) 0
#endif
#ifdef PICK_BUILTIN
#define ASSUME_ALIGNED(p, a) __builtin_assume_aligned(p, a)
#else
#define OTHER_ARM_FLAG 1
#endif
",
    )
    .unwrap();
    let src = format!(
        r#"#include "conflict.h"
#define PICK_BUILTIN 1
#include "conflict.h"
void *use_it(void *p) {{ return ASSUME_ALIGNED(p, 8); }}
{CUT}"#
    );
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
            let ev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "ASSUME_ALIGNED",
                &discover(),
            );
            assert_ne!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{src}\n{ev:?}");
        });
    }
}

const DIRECT_USE: &str = "void *u35(void *p) { return ASSUME_ALIGNED(p, 8); }\n";

fn check_unknown_call(u: &Unit<'_>, src: &str) {
    for options in [PlacementOptions::with_a6(), discover()] {
        let ev =
            external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "ASSUME_ALIGNED", &options);
        assert_eq!(
            ev.verdict,
            ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::MacroAlias),
            "{src}\n{ev:?}"
        );
        assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
        assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
    }
}

// [cpp.concat] can produce a call that the direct spelling walk cannot see.
// Retain an ordinary in-body call so a missing live use cannot explain refusal.
#[test]
fn wp5362_paste_in_skipped_text_or_function_body_refuses() {
    let dir = scratch::scratch("wp5362-paste");
    for pasted in [
        "#ifdef SOME_FLAG\nvoid *g35 = CAT(ASSUME_, ALIGNED)((void *)0, 8);\n#endif\n",
        "void *other(void *p) { return CAT(ASSUME_, ALIGNED)(p, 8); }\n",
    ] {
        let src = format!("{BASE_DEFS}#define CAT(a, b) a##b\n{pasted}{DIRECT_USE}{CUT}");
        for compat in COMPATS {
            with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
                check_unknown_call(&u, &src);
            });
        }
    }
}

// [cpp.replace], [cpp.rescan]. Only a direct function-like invocation
// after its definition can be matched to a recorded expansion in a body.
#[test]
fn wp5362_object_alias_early_call_and_skipped_wrapper_refuse() {
    let dir = scratch::scratch("wp5362-indirect");
    let object = BASE_DEFS.replace(
        "#define ASSUME_ALIGNED(p, a) __builtin_assume_aligned(p, a)",
        "#define ASSUME_ALIGNED __builtin_assume_aligned",
    );
    let early = "template<class T> void *early(T p) { return ASSUME_ALIGNED(p, 8); }\n";
    let wrapper = "#ifdef SOME_FLAG
#define WRAP(p, a) ASSUME_ALIGNED(p, a)
#else
#define WRAP(p, a) (p)
#endif
void *global = WRAP((void *)0, 8);
";
    for src in [
        format!("{object}{DIRECT_USE}{CUT}"),
        format!("{early}{BASE_DEFS}{DIRECT_USE}{CUT}"),
        format!("{BASE_DEFS}{wrapper}{DIRECT_USE}{CUT}"),
    ] {
        for compat in COMPATS {
            with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
                check_unknown_call(&u, &src);
            });
        }
    }
}

// [cpp.cond]. A skipped alternative can close the function and introduce
// a namespace declaration. Its exact exclusion is essential to the proof.
#[test]
fn wp5362_declaration_forming_alternative_needs_elif_receipt() {
    let dir = scratch::scratch("wp5362-elif");
    let defs = BASE_DEFS.replace(
        "(((unsigned long)(p) % (a)) == 0 ? (p) : (TEST_UNREACHABLE, (p)))",
        "(p); } namespace evil { void *q = (nullptr)",
    );
    let src = format!("{defs}{DIRECT_USE}{CUT}");
    for (compat, clang) in COMPATS.into_iter().zip(["clang++-19", "clang++-22"]) {
        super::compile_with_clang(
            clang,
            &dir,
            &format!("{src}void **witness = &evil::q;\n"),
            &["-U__GNUC__", "-D__has_builtin(x)=0", "-DTEST_UNREACHABLE=0"],
        );
        with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
            let query = |opts: &PlacementOptions| {
                external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "ASSUME_ALIGNED", opts)
            };
            let off = query(&PlacementOptions::off());
            assert_eq!(
                off.verdict,
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::MacroAlias)
            );
            assert_eq!(off.assumed_observed_arms, AssumedObservedArms::None);
            let on = query(&PlacementOptions::with_a6());
            assert_eq!(on.verdict, ExternalMacroNeutrality::HeadNeutral, "{on:?}");
            assert_eq!(on.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
            let arm = "#elif defined(TEST_UNREACHABLE)";
            let start = u32::try_from(before(&src, arm)).unwrap();
            assert!(
                on.assumed_observed_arms.known().unwrap().contains(
                    &WaivedArmTarget::ConditionalArm {
                        file: u.sm.file_name(u.main).to_owned(),
                        chain_id: 2,
                        arm_index: 1,
                        byte_range: (start, start + u32::try_from(arm.len()).unwrap()),
                        condition_text: arm.to_owned(),
                    }
                ),
                "{on:?}"
            );
        });
    }
}

// [expr.prim.lambda], [class.local]. L::f has a record as its immediate
// parent, but its body cannot certify a call inside an enclosing lambda.
fn check_lambda_local_class(site: &str) {
    let dir = scratch::scratch("wp5362-lambda-local");
    // The review witness also calls the macro in an ordinary function.
    // Check the local method on its own as well.
    for extra in [DIRECT_USE, ""] {
        let src = format!("{BASE_DEFS}{site}\n{extra}{CUT}");
        for (compat, clang) in COMPATS.into_iter().zip(["clang++-19", "clang++-22"]) {
            super::compile_with_clang(clang, &dir, &src, &[]);
            super::compile_with_clang(
                clang,
                &dir,
                &src,
                &["-U__GNUC__", "-D__has_builtin(x)=0", "-DTEST_UNREACHABLE=0"],
            );
            with_front_end(&dir, compat, &[], &src, PpRecordScope::Full, |u| {
                check_unknown_call(&u, &src);
                let cut = before(&src, "int moved");
                let report = placement_hazards(
                    u.ast,
                    u.sm,
                    u.pp,
                    u.main,
                    u32::try_from(cut).unwrap(),
                    &discover(),
                );
                // WP-5392: A6 independently excludes both alternative arms of
                // non-open `BASE_DEFS`, taking pure A6 over `Unknown` A5.
                let ev = report.verdict.unwrap();
                assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::None);
                let arms = ev.assumed_observed_arms.known().expect("expected pure A6 arms");
                for expected_cond in ["#elif defined(TEST_UNREACHABLE)", "#else"] {
                    assert!(
                        arms.iter().any(|arm| matches!(
                            arm,
                            WaivedArmTarget::ConditionalArm { condition_text, .. }
                                if condition_text == expected_cond
                        )),
                        "missing `{expected_cond}` in {arms:?}"
                    );
                }
                assert!(report.first_unknown_a5.is_none());

                // With A6 OFF, `DiscoverAll` still collapses to `Unknown(MacroAlias)`
                // and `Allowlist(["TEST_UNREACHABLE"])` refuses.
                let report_no_a6 = placement_hazards(
                    u.ast,
                    u.sm,
                    u.pp,
                    u.main,
                    u32::try_from(cut).unwrap(),
                    &PlacementOptions::with_a5_discover_all(),
                );
                let ev_no_a6 = report_no_a6.verdict.unwrap();
                assert_eq!(ev_no_a6.assumed_external_macros, AssumedExternalMacros::Unknown);
                assert_eq!(ev_no_a6.assumed_observed_arms, AssumedObservedArms::None);
                let cause = report_no_a6.first_unknown_a5.unwrap();
                assert_eq!(cause.reason, super::ExternalMacroUnknown::MacroAlias);
                assert_eq!(cause.macro_name.as_deref(), Some("ASSUME_ALIGNED"));
                let allow = PlacementOptions::with_a5_allowlist(["TEST_UNREACHABLE"]);
                assert!(u.at_opts(cut, &allow).is_err());
            });
        }
    }
}

#[test]
fn wp5362_local_class_in_namespace_initializer_lambda_refuses() {
    check_lambda_local_class(
        "auto lam2 = [] { struct L { static void *f(void *p) { return ASSUME_ALIGNED(p, 8); } }; return &L::f; }();",
    );
}

#[test]
fn wp5362_local_class_in_template_argument_lambda_refuses() {
    check_lambda_local_class(
        "template <int N> struct T2 {};
T2<[] { struct L { static void *f(void *p) { return ASSUME_ALIGNED(p, 8); } }; return 1; }()> t2;",
    );
}
