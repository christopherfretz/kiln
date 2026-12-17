//! WP-5401: Export-annotation neutrality (`GTEST_API_`) inside namespace-opening
//! wrapper macros (`GMOCK_DECLARE_*` / `GMOCK_DEFINE_*`) judged by the
//! candidate's positions within each wrapper body rather than unrelated
//! scope-opening tokens elsewhere in the wrapper.

use super::{
    AssumedObservedArms, ExternalMacroNeutrality, NonNeutralMacroReason, PlacementAssumptions,
    PlacementOptions, PpRecordScope, UnknownNeutralityReason, WaivedArmTarget, before,
    external_macro_neutrality_with_options, scratch, with_front_end,
};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

const EXPORT_GUARD: &str = r#"#ifndef GTEST_API_
#ifdef _MSC_VER
#define GTEST_API_ __declspec(dllimport)
#else
#define GTEST_API_ __attribute__((visibility("default")))
#endif
#endif
"#;

const FULL_EXPORT_GUARD: &str = r#"#ifdef __has_attribute
#define GTEST_HAVE_ATTRIBUTE_(x) __has_attribute(x)
#else
#define GTEST_HAVE_ATTRIBUTE_(x) 0
#endif
#ifndef GTEST_API_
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
#ifndef GTEST_API_
#define GTEST_API_
#endif
"#;

fn assert_head_neutral(src: &str, label: &str) {
    let dir = scratch::scratch("wp5401-pos");
    let a6 = PlacementOptions::with_a6();
    let a6_a7 = PlacementOptions::with_a6().with_a7_discover_all();
    let off = PlacementOptions::off();
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], src, PpRecordScope::Full, |u| {
            let strict =
                external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "GTEST_API_", &off);
            assert_eq!(
                strict.verdict,
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                "{label} {compat} A6-off: {strict:?}"
            );
            assert_eq!(strict.assumptions, PlacementAssumptions::NONE);
            assert_eq!(strict.assumed_observed_arms, AssumedObservedArms::None);

            for (mode, opts) in [("A6", &a6), ("A6+A7", &a6_a7)] {
                let ev =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "GTEST_API_", opts);
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{label} {compat} {mode}: {ev:?}\n{src}"
                );
                assert_eq!(
                    ev.assumptions,
                    PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                    "{label} {compat} {mode}: {ev:?}"
                );
                let arms = ev
                    .assumed_observed_arms
                    .known()
                    .unwrap_or_else(|| panic!("{label} {compat} {mode}: expected known A6 arms"));
                assert!(
                    arms.iter().any(|arm| matches!(
                        arm,
                        WaivedArmTarget::ConditionalArm { condition_text, .. }
                            if condition_text == "#ifdef _MSC_VER"
                    )),
                    "{label} {compat} {mode}: missing #ifdef _MSC_VER in {arms:?}"
                );
            }
        });
    }
}

fn assert_refused_unknown(src: &str, label: &str) {
    let dir = scratch::scratch("wp5401-neg");
    let a6 = PlacementOptions::with_a6();
    let a6_a7 = PlacementOptions::with_a6().with_a7_discover_all();
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], src, PpRecordScope::Full, |u| {
            for (mode, opts) in [("A6", &a6), ("A6+A7", &a6_a7)] {
                let ev =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "GTEST_API_", opts);
                assert!(
                    matches!(ev.verdict, ExternalMacroNeutrality::Unknown(_)),
                    "{label} {compat} {mode}: expected Unknown, got {ev:?}\n{src}"
                );
                assert_eq!(
                    ev.assumptions,
                    PlacementAssumptions::NONE,
                    "{label} {compat} {mode}: {ev:?}"
                );
                assert_eq!(
                    ev.assumed_observed_arms,
                    AssumedObservedArms::None,
                    "{label} {compat} {mode}: {ev:?}"
                );
            }
        });
    }
}

/// Exact repro: `GTEST_API_` inside `GMOCK_DECLARE_bool_` returns `HeadNeutral`
/// under both A6 and A6+A7, whether the wrapper is called or only defined.
#[test]
fn wp5401_exact_repro_wrapper_returns_head_neutral() {
    let uncalled = format!(
        "{EXPORT_GUARD}#define GMOCK_DECLARE_bool_(name) namespace testing {{ GTEST_API_ extern bool FLAGS_##name; }}\n"
    );
    assert_head_neutral(&uncalled, "exact_repro_uncalled");

    let called = format!("{uncalled}GMOCK_DECLARE_bool_(verbose);\n");
    assert_head_neutral(&called, "exact_repro_called");

    let with_direct = format!("{uncalled}GTEST_API_ int direct_fn();\n");
    assert_head_neutral(&with_direct, "exact_repro_with_direct");
}

/// Reduced `gtest-port.h` + `gmock-port.h` flag macro shapes (indirect flag
/// macro and direct paste, 1-param declare and 3-param define with trailing
/// `static_assert`) all return `HeadNeutral` under A6 and A6+A7 and certify
/// placement.
#[test]
fn wp5401_reduced_port_header_wrapper_shapes_return_head_neutral() {
    let indirect = format!(
        r#"{FULL_EXPORT_GUARD}
namespace std {{ struct string {{}}; }}
using int32_t = int;
#define GMOCK_FLAG_NAME_(name) gmock_##name
#define GMOCK_FLAG(name) FLAGS_gmock_##name
#ifdef GTEST_HAS_ABSL
#define GMOCK_DEFINE_bool_(name, default_val, doc) ABSL_FLAG(bool, GMOCK_FLAG_NAME_(name), default_val, doc)
#define GMOCK_DEFINE_int32_(name, default_val, doc) ABSL_FLAG(int32_t, GMOCK_FLAG_NAME_(name), default_val, doc)
#define GMOCK_DEFINE_string_(name, default_val, doc) ABSL_FLAG(std::string, GMOCK_FLAG_NAME_(name), default_val, doc)
#define GMOCK_DECLARE_bool_(name) ABSL_DECLARE_FLAG(bool, GMOCK_FLAG_NAME_(name))
#define GMOCK_DECLARE_int32_(name) ABSL_DECLARE_FLAG(int32_t, GMOCK_FLAG_NAME_(name))
#define GMOCK_DECLARE_string_(name) ABSL_DECLARE_FLAG(std::string, GMOCK_FLAG_NAME_(name))
#else
#define GMOCK_DEFINE_bool_(name, default_val, doc) \
  namespace testing {{ GTEST_API_ bool GMOCK_FLAG(name) = (default_val); }} \
  static_assert(true, "no-op to require trailing semicolon")
#define GMOCK_DEFINE_int32_(name, default_val, doc) \
  namespace testing {{ GTEST_API_ int32_t GMOCK_FLAG(name) = (default_val); }} \
  static_assert(true, "no-op to require trailing semicolon")
#define GMOCK_DEFINE_string_(name, default_val, doc) \
  namespace testing {{ GTEST_API_ ::std::string GMOCK_FLAG(name) = (default_val); }} \
  static_assert(true, "no-op to require trailing semicolon")
#define GMOCK_DECLARE_bool_(name) \
  namespace testing {{ GTEST_API_ extern bool GMOCK_FLAG(name); }} \
  static_assert(true, "no-op to require trailing semicolon")
#define GMOCK_DECLARE_int32_(name) \
  namespace testing {{ GTEST_API_ extern int32_t GMOCK_FLAG(name); }} \
  static_assert(true, "no-op to require trailing semicolon")
#define GMOCK_DECLARE_string_(name) \
  namespace testing {{ GTEST_API_ extern ::std::string GMOCK_FLAG(name); }} \
  static_assert(true, "no-op to require trailing semicolon")
#endif
GMOCK_DECLARE_bool_(catch_leaked_mocks);
GMOCK_DECLARE_string_(verbose);
GMOCK_DECLARE_int32_(default_mock_behavior);
GMOCK_DEFINE_bool_(extra_flag, true, "doc");
namespace legacy {{ int moved(); }}
"#
    );
    assert_head_neutral(&indirect, "reduced_port_indirect");

    let direct_paste = format!(
        r#"{FULL_EXPORT_GUARD}
namespace std {{ struct string {{}}; }}
using int32_t = int;
#ifdef GTEST_HAS_ABSL
#define GMOCK_DEFINE_bool_(name, default_val, doc) ABSL_FLAG(bool, name, default_val, doc)
#define GMOCK_DEFINE_int32_(name, default_val, doc) ABSL_FLAG(int32_t, name, default_val, doc)
#define GMOCK_DEFINE_string_(name, default_val, doc) ABSL_FLAG(std::string, name, default_val, doc)
#define GMOCK_DECLARE_bool_(name) ABSL_DECLARE_FLAG(bool, name)
#define GMOCK_DECLARE_int32_(name) ABSL_DECLARE_FLAG(int32_t, name)
#define GMOCK_DECLARE_string_(name) ABSL_DECLARE_FLAG(std::string, name)
#else
#define GMOCK_DEFINE_bool_(name, default_val, doc) \
  namespace testing {{ GTEST_API_ bool FLAGS_gmock_##name = (default_val); }} \
  static_assert(true, "no-op to require trailing semicolon")
#define GMOCK_DEFINE_int32_(name, default_val, doc) \
  namespace testing {{ GTEST_API_ int32_t FLAGS_gmock_##name = (default_val); }} \
  static_assert(true, "no-op to require trailing semicolon")
#define GMOCK_DEFINE_string_(name, default_val, doc) \
  namespace testing {{ GTEST_API_ ::std::string FLAGS_gmock_##name = (default_val); }} \
  static_assert(true, "no-op to require trailing semicolon")
#define GMOCK_DECLARE_bool_(name) \
  namespace testing {{ GTEST_API_ extern bool FLAGS_gmock_##name; }} \
  static_assert(true, "no-op to require trailing semicolon")
#define GMOCK_DECLARE_int32_(name) \
  namespace testing {{ GTEST_API_ extern int32_t FLAGS_gmock_##name; }} \
  static_assert(true, "no-op to require trailing semicolon")
#define GMOCK_DECLARE_string_(name) \
  namespace testing {{ GTEST_API_ extern ::std::string FLAGS_gmock_##name; }} \
  static_assert(true, "no-op to require trailing semicolon")
#endif
GMOCK_DECLARE_bool_(catch_leaked_mocks);
GMOCK_DECLARE_string_(verbose);
GMOCK_DECLARE_int32_(default_mock_behavior);
GMOCK_DEFINE_bool_(extra_flag, true, "doc");
GMOCK_DEFINE_int32_(extra_num, 7, "doc");
GMOCK_DEFINE_string_(extra_str, ::std::string{{}}, "doc");
namespace legacy {{ int moved(); }}
"#
    );
    assert_head_neutral(&direct_paste, "reduced_port_direct_paste");

    // Placement under A5+A6+A7 also certifies on the direct-paste reduced port header.
    let dir = scratch::scratch("wp5401-placement");
    let opts = PlacementOptions::with_a5_discover_all()
        .with_a6_observed_configurations(true)
        .with_a7_discover_all();
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], &direct_paste, PpRecordScope::Full, |u| {
            let cut = before(&direct_paste, "int moved();");
            u.at_opts(cut, &opts).unwrap_or_else(|e| panic!("placement failed ({compat}): {e:?}"));
        });
    }
}

/// Additional sound namespace wrapper shapes: qualified nested namespaces,
/// inline namespaces, prior declarations inside the namespace, class heads,
/// and non-namespace declaration wrappers.
#[test]
fn wp5401_sound_namespace_and_class_wrapper_variants() {
    for (label, wrapper) in [
        (
            "nested_qualified_namespace",
            "#define W(name) namespace a::b { GTEST_API_ extern bool FLAGS_##name; }\nW(one);\n",
        ),
        (
            "inline_namespace",
            "#define W(name) inline namespace testing { GTEST_API_ extern bool name; }\nW(one);\n",
        ),
        (
            "prior_decl_in_namespace",
            "#define W(name) namespace testing { int helper; GTEST_API_ extern bool name; }\nW(one);\n",
        ),
        (
            "class_head_in_namespace",
            "#define W() namespace testing { class GTEST_API_ Helper { int x; }; }\nW()\n",
        ),
        (
            "after_closed_namespace_brace",
            "#define W() namespace a { int x; } GTEST_API_ extern bool flag;\nW()\n",
        ),
        (
            "after_closed_function_body",
            "#define W() void helper() { int x = 1; } GTEST_API_ extern bool flag;\nW()\n",
        ),
        (
            "after_closed_function_body_in_namespace",
            "#define W() namespace testing { inline void helper() noexcept { int x = 1; } GTEST_API_ extern bool flag; }\nW()\n",
        ),
        (
            "after_semicolon_terminated_struct",
            "#define W() struct S { int a; }; GTEST_API_ extern bool flag;\nW()\n",
        ),
        ("plain_decl_wrapper", "#define W(name) GTEST_API_ extern bool FLAGS_##name;\nW(one)\n"),
    ] {
        let src = format!("{EXPORT_GUARD}{wrapper}");
        assert_head_neutral(&src, label);
    }
}

/// Closing `}` of a `class`/`struct`/`union`/`enum` specifier (or any other
/// non-namespace, non-function-body brace) does not establish a declaration
/// boundary in a wrapper body or pasted wrapper, whether called or uncalled.
#[test]
fn wp5401_refuses_candidate_after_class_struct_union_enum_close_brace() {
    for (label, def, call) in [
        (
            "struct_close_brace_static",
            "#define W() struct S { int a; } GTEST_API_ static s;\n",
            "W()\n",
        ),
        (
            "namespace_struct_close_brace_volatile",
            "#define W() namespace testing { struct T { int a; } GTEST_API_ volatile t; }\n",
            "W()\n",
        ),
        ("enum_close_brace_volatile", "#define W() enum E { A } GTEST_API_ volatile e;\n", "W()\n"),
        (
            "union_close_brace_static",
            "#define W() union U { int a; } GTEST_API_ static u;\n",
            "W()\n",
        ),
        (
            "class_close_brace_static",
            "#define W() class C { int a; } GTEST_API_ static c;\n",
            "W()\n",
        ),
        (
            "pasted_struct_close_brace",
            "#define W(name) struct S { int a; } GTEST_API_ extern volatile FLAGS_##name;\n",
            "W(flag)\n",
        ),
        (
            "pasted_namespace_struct_close_brace",
            "#define W(name) namespace testing { struct T { int a; } GTEST_API_ extern volatile FLAGS_##name; }\n",
            "W(flag)\n",
        ),
        (
            "pasted_enum_close_brace",
            "#define W(name) enum E { A } GTEST_API_ extern volatile FLAGS_##name;\n",
            "W(flag)\n",
        ),
    ] {
        let uncalled = format!("{EXPORT_GUARD}{def}");
        assert_refused_unknown(&uncalled, &format!("{label}_uncalled"));
        let called = format!("{EXPORT_GUARD}{def}{call}");
        assert_refused_unknown(&called, &format!("{label}_called"));
    }

    for (label, extra) in [
        (
            "struct_close_brace_before_class_head",
            "#define W() struct S { int a; } class GTEST_API_ Foo { int x; };\n",
        ),
        ("bare_block_close_brace", "#define W() { int a; } GTEST_API_ extern bool s;\n"),
        (
            "struct_attr_paren_close_brace",
            "#define W() struct S __attribute__((packed)) { int a; } GTEST_API_ static s;\n",
        ),
        (
            "enum_underlying_decltype_close_brace",
            "#define W() enum E : decltype(f()) { A } GTEST_API_ volatile e;\n",
        ),
        ("param_dependent_fn_body_header", "#define W(T) T f() { } GTEST_API_ extern bool s;\n"),
        (
            "macro_dependent_fn_body_header",
            "#define DECL struct S\n#define W() DECL f() { } GTEST_API_ extern bool s;\n",
        ),
        (
            "struct_close_brace_before_namespace",
            "#define W() struct S { int a; } namespace testing { GTEST_API_ extern bool x; }\n",
        ),
    ] {
        let src = format!("{EXPORT_GUARD}GTEST_API_ int valid();\n{extra}");
        assert_refused_unknown(&src, label);
    }
}

/// Non-head positions inside a wrapper body must refuse.
#[test]
fn wp5401_refuses_non_head_positions_in_wrapper() {
    for (label, wrapper) in [
        ("initializer_expr", "#define W() namespace testing { int x = GTEST_API_; }\n"),
        ("after_type", "#define W() namespace testing { extern bool GTEST_API_ x; }\n"),
        ("inside_parens", "#define W() namespace testing { void f(GTEST_API_ int x); }\n"),
        ("inside_brackets", "#define W() namespace testing { int a[GTEST_API_ 1]; }\n"),
        (
            "inside_brackets_after_semi",
            "#define W() namespace testing { int a[; GTEST_API_ extern bool x; ]; }\n",
        ),
        ("after_prior_stmt_expr", "#define W() namespace testing { int x; int y = GTEST_API_; }\n"),
        ("inside_function_body", "#define W() void f() { GTEST_API_ int x; }\n"),
        ("bare_alias", "#define W GTEST_API_\n"),
    ] {
        let src = format!("{EXPORT_GUARD}GTEST_API_ int valid();\n{wrapper}");
        assert_refused_unknown(&src, label);
    }
}

/// Token paste or stringize acting on the candidate (or `#` in a wrapper)
/// must refuse.
#[test]
fn wp5401_refuses_paste_and_stringize_involving_candidate() {
    for (label, extra) in [
        ("paste_lhs", "#define W(a) namespace testing { a##GTEST_API_ extern bool x; }\n"),
        ("paste_rhs", "#define W(a) namespace testing { GTEST_API_##a extern bool x; }\n"),
        (
            "hash_in_wrapper",
            "#define W(x) namespace testing { GTEST_API_ extern bool x; const char* s = #x; }\n",
        ),
        ("stringify_candidate_arg", "#define STR(x) #x\nconst char* s = STR(GTEST_API_);\n"),
        (
            "paste_forms_candidate",
            "#define CAT(a, b) a##b\n#if 0\nCAT(GTEST_, API_) int x;\n#endif\n",
        ),
        (
            "pasted_wrapper_two_pastes",
            "#define W(n) namespace testing { GTEST_API_ extern bool FLAGS_##n; int b_##n; }\n",
        ),
        (
            "pasted_wrapper_param_prefix",
            "#define W(n) namespace testing { GTEST_API_ extern bool n##_flag; }\n",
        ),
        (
            "pasted_wrapper_nonparam_suffix",
            "#define W(n) namespace testing { GTEST_API_ extern bool FLAGS_##other; }\n",
        ),
        (
            "skipped_only_pasted_wrapper",
            "#if 0\n#define W(n) namespace testing { GTEST_API_ extern bool FLAGS_##n; }\n#endif\n",
        ),
    ] {
        let src = format!("{EXPORT_GUARD}GTEST_API_ int valid();\n{extra}");
        assert_refused_unknown(&src, label);
    }
}

/// Candidate immediately before `{`, `namespace`, `class`/`struct`/`union`,
/// or `extern "C" {` must refuse.
#[test]
fn wp5401_refuses_candidate_before_scope_or_type_head() {
    for (label, wrapper) in [
        ("before_lbrace", "#define W() namespace testing { GTEST_API_ { int x; } }\n"),
        (
            "before_namespace",
            "#define W() namespace testing { GTEST_API_ namespace inner { int x; } }\n",
        ),
        (
            "before_class_body",
            "#define W() namespace testing { GTEST_API_ class Foo { int x; }; }\n",
        ),
        ("before_class_fwd", "#define W() namespace testing { GTEST_API_ class Foo; }\n"),
        (
            "before_struct_body",
            "#define W() namespace testing { GTEST_API_ struct Foo { int x; }; }\n",
        ),
        (
            "before_union_body",
            "#define W() namespace testing { GTEST_API_ union Foo { int x; }; }\n",
        ),
        (
            "before_extern_c",
            "#define W() namespace testing { GTEST_API_ extern \"C\" { int x; } }\n",
        ),
    ] {
        let src = format!("{EXPORT_GUARD}GTEST_API_ int valid();\n{wrapper}");
        assert_refused_unknown(&src, label);
    }
}

/// Wrapper bodies ending mid-declaration, parameter-dependent positions,
/// macro-dependent type heads, and argument/call-site abuses must refuse.
#[test]
fn wp5401_refuses_incomplete_parameter_dependent_and_argument_sites() {
    for (label, extra) in [
        ("ends_mid_decl_unclosed", "#define W(x) namespace testing { GTEST_API_ extern bool x\n"),
        ("ends_mid_decl_no_semi", "#define W(x) namespace testing { GTEST_API_ extern bool x }\n"),
        ("ends_mid_decl_eq", "#define W(x) GTEST_API_ extern bool x =\n"),
        ("ends_mid_decl_fn", "#define W() GTEST_API_ void f()\n"),
        (
            "pasted_init_missing_semi",
            "#define W(x) namespace testing { GTEST_API_ bool FLAGS_##x = (1) }\n",
        ),
        (
            "pasted_init_second_declarator",
            "#define W(x) namespace testing { GTEST_API_ bool FLAGS_##x = 1, other = 2; }\n",
        ),
        ("pasted_init_empty", "#define W(x) namespace testing { GTEST_API_ bool FLAGS_##x = ; }\n"),
        ("param_after_candidate", "#define W(x) namespace testing { GTEST_API_ x }\n"),
        ("param_type_head", "#define W(x) namespace testing { GTEST_API_ x y; }\n"),
        ("param_after_extern", "#define W(x) namespace testing { GTEST_API_ extern x y; }\n"),
        ("param_class_name", "#define W(x) namespace testing { class GTEST_API_ x {}; }\n"),
        ("param_qualified_type", "#define W(x) namespace testing { GTEST_API_ std::x y; }\n"),
        ("param_namespace_name", "#define W(x) namespace x { GTEST_API_ extern bool y; }\n"),
        (
            "macro_type_head",
            "#define EVIL namespace bad { int\n#define W() namespace testing { GTEST_API_ EVIL x; }\n",
        ),
        ("variadic_wrapper", "#define W(...) namespace testing { GTEST_API_ extern bool x; }\n"),
        (
            "variadic_pasted_wrapper",
            "#define W(name, ...) namespace testing { GTEST_API_ extern bool FLAGS_##name; }\nW(foo, 1, 2);\n",
        ),
        (
            "param_shadows_candidate",
            "#define W(GTEST_API_) namespace testing { int x = GTEST_API_; }\n",
        ),
        ("candidate_as_id_macro_arg", "#define ID(x) x\nID(GTEST_API_) int valid2();\n"),
        ("candidate_as_ignored_macro_arg", "#define IGN(...)\nIGN(GTEST_API_)\n"),
        (
            "candidate_as_skipped_macro_arg",
            "#define ID(x) x\n#if 0\nint v = ID(GTEST_API_);\n#endif\n",
        ),
        (
            "safe_wrapper_called_in_parens",
            "#define W(n) namespace testing { GTEST_API_ extern bool n; }\n#define IGN(...)\nIGN(W(flag));\n",
        ),
        (
            "safe_wrapper_called_non_boundary",
            "#define W(n) namespace testing { GTEST_API_ extern bool n; }\n#if 0\nint x = W(flag);\n#endif\n",
        ),
    ] {
        let src = format!("{EXPORT_GUARD}GTEST_API_ int valid();\n{extra}");
        assert_refused_unknown(&src, label);
    }
}

/// Nested wrappers (unsafe or multi-layer forwarding), unbalanced delimiters,
/// `#undef`, and non-annotation redefinitions must refuse.
#[test]
fn wp5401_refuses_nested_unbalanced_undef_and_redefinition() {
    for (label, extra) in [
        (
            "nested_bad_inner",
            "#define BAD_INNER() int x = GTEST_API_;\n#define OUTER() namespace testing { BAD_INNER() }\n",
        ),
        (
            "nested_paste_inner",
            "#define PASTE_INNER(a) GTEST_API_##a\n#define OUTER(a) namespace testing { PASTE_INNER(a) }\n",
        ),
        (
            "nested_forwarding_wrapper",
            "#define INNER(n) GTEST_API_ extern bool FLAGS_##n;\n#define OUTER(n) namespace testing { INNER(n) }\n",
        ),
        ("unbalanced_open_brace", "#define W(n) namespace testing { GTEST_API_ extern bool n;\n"),
        (
            "unbalanced_close_brace",
            "#define W(n) namespace testing { GTEST_API_ extern bool n; } }\n",
        ),
        (
            "unbalanced_open_paren",
            "#define W(n) namespace testing { GTEST_API_ extern bool n; } (\n",
        ),
        (
            "unbalanced_open_bracket",
            "#define W(n) namespace testing { GTEST_API_ extern bool n; } [\n",
        ),
        ("mismatched_delims", "#define W(n) namespace testing { GTEST_API_ extern bool n; ) }\n"),
        ("undef_candidate_live", "#undef GTEST_API_\n"),
        ("undef_candidate_skipped", "#if 0\n#undef GTEST_API_\n#endif\n"),
        (
            "undef_wrapper_live",
            "#define W(n) namespace testing { GTEST_API_ extern bool n; }\n#undef W\n",
        ),
        (
            "undef_wrapper_skipped",
            "#define W(n) namespace testing { GTEST_API_ extern bool n; }\n#if 0\n#undef W\n#endif\n",
        ),
        ("skipped_redef_to_non_annotation", "#if 0\n#define GTEST_API_ namespace\n#endif\n"),
    ] {
        let src = format!("{EXPORT_GUARD}GTEST_API_ int valid();\n{extra}");
        assert_refused_unknown(&src, label);
    }

    // Live redefinition of candidate to a scope keyword yields `NonNeutral(ScopeKeyword)`.
    let dir = scratch::scratch("wp5401-redef-nonneutral");
    let redef_src = format!("{EXPORT_GUARD}#undef GTEST_API_\n#define GTEST_API_ namespace\n");
    for compat in COMPATS {
        with_front_end(&dir, compat, &[], &redef_src, PpRecordScope::Full, |u| {
            let ev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "GTEST_API_",
                &PlacementOptions::with_a6().with_a7_discover_all(),
            );
            assert!(
                matches!(
                    ev.verdict,
                    ExternalMacroNeutrality::NonNeutral(ref p)
                        if p.reason == NonNeutralMacroReason::ScopeKeyword
                ),
                "live redef to namespace ({compat}): {ev:?}"
            );
        });
    }
}
