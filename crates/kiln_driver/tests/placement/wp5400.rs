//! WP-5400: complete plain macro-free function definitions in unread
//! conditional arms preserve declaration-boundary state at their closing `}`
//! without requiring A6, while unfinished braced declarations, macro/directive
//! bodies, and mis-nested brackets continue to fail closed.
use super::{
    PlacementAssumptions, PlacementOptions, PpRecordScope, R, before, scratch, with_front_end,
};

fn assert_admits_without_a6(
    dir: &std::path::Path,
    extra_args: &[&str],
    main_src: &str,
    target_file: Option<&str>,
    target_src: &str,
    cut_marker: &str,
    ns_name: &str,
) {
    let cut = before(target_src, cut_marker);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir, compat, extra_args, main_src, scope, |u| {
                let fid = target_file.map_or(u.main, |name| u.file(name));
                let ns = u.ns(ns_name);
                for policy in [
                    PlacementOptions::off(),
                    PlacementOptions::with_a5_discover_all(),
                    PlacementOptions::with_a6(),
                ] {
                    for res in
                        [u.check_opts(fid, cut, &policy), u.check_in_opts(fid, cut, ns, &policy)]
                    {
                        let ev = res.unwrap_or_else(|e| {
                            panic!("{compat} {scope:?} {extra_args:?} {policy:?} refused: {e:?}")
                        });
                        assert_eq!(ev.placement.opening, ns);
                        assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
                        assert!(ev.assumed_external_macros.is_none());
                        assert!(ev.assumed_observed_arms.is_none());
                    }
                }
            });
        }
    }
}

fn assert_refuses_without_a6(
    dir: &std::path::Path,
    extra_args: &[&str],
    src: &str,
    cut_marker: &str,
    ns_name: &str,
) {
    let cut = before(src, cut_marker);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir, compat, extra_args, src, scope, |u| {
                let ns = u.ns(ns_name);
                for policy in [PlacementOptions::off(), PlacementOptions::with_a5_discover_all()] {
                    for res in [
                        u.check_opts(u.main, cut, &policy),
                        u.check_in_opts(u.main, cut, ns, &policy),
                    ] {
                        assert!(
                            matches!(res, Err(R::ConditionalArmChangesScope { .. })),
                            "{compat} {scope:?} {extra_args:?} {policy:?} expected refusal, got {res:?}\n{src}"
                        );
                    }
                }
            });
        }
    }
}

#[test]
fn wp5400_admits_unread_plain_inline_function_in_header() {
    let dir = scratch::scratch("wp5400-header-single-arm");
    let header = "#pragma once\nnamespace legacy {\n#ifdef A\ninline int m() { return 0; }\n#endif\ninline int s() { return 0; }\n}\n";
    std::fs::write(dir.join("h.h"), header).unwrap();
    let main_src = "#include \"h.h\"\n";
    assert_admits_without_a6(&dir, &[], main_src, Some("h.h"), header, "inline int s()", "legacy");
    assert_admits_without_a6(
        &dir,
        &["-DA"],
        main_src,
        Some("h.h"),
        header,
        "inline int s()",
        "legacy",
    );
}

#[test]
fn wp5400_admits_both_views_of_if_else_plain_functions_in_header() {
    let dir = scratch::scratch("wp5400-header-if-else");
    let header = "#pragma once\nnamespace legacy {\ninline int m1() { return 0; }\n#ifdef A\ninline int s() { return 0; }\n#else\ninline int t() { return 0; }\n#endif\ninline int m2() { return 0; }\n}\n";
    std::fs::write(dir.join("h.h"), header).unwrap();
    let main_src = "#include \"h.h\"\n";
    assert_admits_without_a6(
        &dir,
        &["-DA"],
        main_src,
        Some("h.h"),
        header,
        "inline int m2()",
        "legacy",
    );
    assert_admits_without_a6(&dir, &[], main_src, Some("h.h"), header, "inline int m2()", "legacy");
}

#[test]
fn wp5400_admits_reduced_debug_helper_and_member_shapes() {
    let dir = scratch::scratch("wp5400-real-shapes");
    // Reduced from real header conditional debug helpers: consecutive inline
    // definitions with qualified return types, references, nested blocks,
    // braced call arguments, attributes, templates, operators, trailing return
    // types, noexcept, and class member/destructor definitions.
    let src = "\
namespace detail {
struct Box { int value; };
struct Text { const char *p; };
inline Text format_val(int v) { return v ? Text{\"a\"} : Text{\"b\"}; }
inline void sink(Box b) { (void)b; }
}
namespace legacy {
#ifndef NDEBUG
inline detail::Text debug_str(const detail::Box &a) {
    return detail::format_val(a.value);
}
inline detail::Text debug_str_nested(const detail::Box &b) {
    if (b.value > 0) {
        detail::sink({b.value});
        return detail::format_val(b.value);
    }
    return detail::Text{\"none\"};
}
[[nodiscard]] inline auto trailing_ret(int x) noexcept(true) -> int {
    return x + 1;
}
template<class T> inline T id_fn(T v) { return v; }
inline bool operator==(detail::Box l, detail::Box r) { return l.value == r.value; }
extern \"C\" inline int c_leaf() { return 0; }
#endif
struct Checked {
#ifndef NDEBUG
    void assert_valid() const {
        if (value < 0) {
            return;
        }
    }
    ~Checked() { value = 0; }
#endif
    int value = 0;
};
inline int tail() { return 0; }
}
";
    assert_admits_without_a6(&dir, &["-DNDEBUG"], src, None, src, "struct Checked", "legacy");
    assert_admits_without_a6(&dir, &["-DNDEBUG"], src, None, src, "inline int tail()", "legacy");
    assert_admits_without_a6(&dir, &["-UNDEBUG"], src, None, src, "inline int tail()", "legacy");
}

#[test]
fn wp5400_admits_plain_function_inside_skipped_namespace() {
    let dir = scratch::scratch("wp5400-nested-scope");
    let src = "\
namespace legacy {
#ifdef A
namespace inner {
inline int helper() { return 1; }
}
#endif
inline int tail() { return 0; }
}
";
    assert_admits_without_a6(&dir, &[], src, None, src, "inline int tail()", "legacy");
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp5400_refuses_soundness_attacks_in_unread_arms() {
    let dir = scratch::scratch("wp5400-soundness-controls");
    std::fs::write(dir.join("body_inc.h"), "return 0;\n").unwrap();

    // Every case below MUST refuse under PlacementOptions::off() and A5-only.
    let cases: &[(&str, &str)] = &[
        // Unbalanced / scope-changing unread arms.
        (
            "unclosed-ns",
            "namespace legacy {\n#ifdef A\nnamespace extra {\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "unclosed-fn",
            "namespace legacy {\n#ifdef A\ninline int m() { return 0;\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "extra-rbrace",
            "namespace legacy {\n#ifdef A\n}\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        // Macro in function head (defined in another skipped arm or tested).
        (
            "macro-in-head-whole",
            "#ifdef OTHER\n#define HEAD int va\n#endif\nnamespace legacy {\n#ifdef A\nHEAD { return 0; }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "macro-in-head-name",
            "#ifdef OTHER\n#define m() va\n#endif\nnamespace legacy {\n#ifdef A\ninline int m() { return 0; }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "macro-in-head-tested",
            "#ifdef TESTED_NAME\n#endif\nnamespace legacy {\n#ifdef A\ninline int TESTED_NAME() { return 0; }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        // Macro in function body (could expand to `} int va {` in another config).
        (
            "macro-in-body",
            "#ifdef OTHER\n#define BAD } int va {\n#endif\nnamespace legacy {\n#ifdef A\ninline int m() { return BAD; }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "pragma-push-pop-in-body",
            "#pragma push_macro(\"TAG\")\n#pragma pop_macro(\"TAG\")\nnamespace legacy {\n#ifdef A\ninline int m() { int TAG = 0; return TAG; }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "builtin-macro-in-body",
            "namespace legacy {\n#ifdef A\ninline int m() { return __LINE__; }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        // Directives inside unread arm / function body.
        (
            "include-in-body",
            "namespace legacy {\n#ifdef A\ninline int m() {\n#include \"body_inc.h\"\n}\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "define-before-fn",
            "namespace legacy {\n#ifdef A\n#define LOCAL_X 1\ninline int m() { return 0; }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "undef-before-fn",
            "namespace legacy {\n#ifdef A\n#undef UNUSED_MACRO\ninline int m() { return 0; }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "inert-dir-before-fn",
            "namespace legacy {\n#ifdef A\n#line 10\ninline int m() { return 0; }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "undef-in-body",
            "namespace legacy {\n#ifdef A\ninline int m() {\n#undef LOCAL_Y\nreturn 0;\n}\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "inert-dir-in-body",
            "namespace legacy {\n#ifdef A\ninline int m() {\n#line 20\nreturn 0;\n}\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "nested-cond-in-body",
            "namespace legacy {\n#ifdef A\ninline int m() {\n#ifdef B\nreturn 1;\n#endif\nreturn 0;\n}\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "nested-cond-splitting-head",
            "namespace legacy {\n#ifdef A\ninline int\n#ifdef B\nm()\n#else\nva\n#endif\n{ return 0; }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "pragma-in-body",
            "namespace legacy {\n#ifdef A\ninline int m() {\n_Pragma(\"GCC diagnostic push\")\nreturn 0;\n}\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        // Unfinished braced declarations & non-function braced heads.
        (
            "braced-var-init",
            "namespace legacy {\n#ifdef A\nint va {}\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "paren-declarator-init",
            "namespace legacy {\n#ifdef A\nint (va) {}\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "fn-ptr-var-init",
            "namespace legacy {\n#ifdef A\nint (*va)() {}\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "decltype-var-init",
            "namespace legacy {\n#ifdef A\ndecltype(0) va {}\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "tag-def-no-semi",
            "namespace legacy {\n#ifdef A\nstruct S {}\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "enum-def-no-semi",
            "namespace legacy {\n#ifdef A\nenum E { zero }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "lambda-init-no-semi",
            "namespace legacy {\n#ifdef A\nauto va = []() { return 0; }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "alignas-init",
            "namespace legacy {\n#ifdef A\nint va alignas(8) {}\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "ctor-mem-init",
            "namespace legacy {\nstruct S { int x; S(); };\n#ifdef A\nS::S() : x{1} {}\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "fn-try-block",
            "namespace legacy {\n#ifdef A\nint f() try { return 0; } catch (...) { return 1; }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "stmt-else-if",
            "namespace legacy {\n#ifdef A\nelse if (1) {}\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "digraph-var-init",
            "namespace legacy {\n#ifdef A\nint va <%%>\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        // Mis-nested parens/brackets across braces inside skipped body
        // (including balanced-at-close `{ ( } { ) }` where only the `}` depth
        // check catches the crossed boundary).
        (
            "misnested-paren-brace",
            "namespace legacy {\n#ifdef A\ninline int m() { ( { ); } }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "misnested-brace-paren",
            "namespace legacy {\n#ifdef A\ninline int m() { { ( } ) }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "misnested-crossed-brace-paren",
            "namespace legacy {\n#ifdef A\ninline int m() { { ( } { ) } }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "misnested-bracket-brace",
            "namespace legacy {\n#ifdef A\ninline int m() { [ { ]; } }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "misnested-brace-bracket",
            "namespace legacy {\n#ifdef A\ninline int m() { { [ } ] }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "misnested-crossed-brace-bracket",
            "namespace legacy {\n#ifdef A\ninline int m() { { [ } { ] } }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        (
            "unclosed-paren-in-body",
            "namespace legacy {\n#ifdef A\ninline int m() { ( { } }\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        // Trailing non-boundary tokens after a complete skipped function.
        (
            "dangling-after-fn",
            "namespace legacy {\n#ifdef A\ninline int m() { return 0; } int dangling\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
        // Unread arm entered mid-declaration (not at boundary): even with an
        // `#else` supplying `;`, the skipped arm must not establish a boundary
        // from its non-boundary entry before the following conditional `;`.
        (
            "non-boundary-entry",
            "namespace legacy {\nint x = 1\n#ifdef A\ninline int m() { return 0; }\n#else\n;\n#endif\n#ifndef ALT\n;\n#endif\n/*CUT*/;\ninline int tail() { return 0; }\n}\n",
        ),
        // Paired skipped function body split across two chains.
        (
            "paired-split-fn",
            "namespace legacy {\n#ifdef A\ninline int m() { return 0;\n#endif\n#ifdef A\n}\n#endif\ninline int tail() { return 0; }\n}\n",
        ),
    ];

    for &(label, src) in cases {
        let _ = label;
        let marker = if src.contains("/*CUT*/") { "/*CUT*/" } else { "inline int tail()" };
        assert_refuses_without_a6(&dir, &[], src, marker, "legacy");
    }

    // Sibling `#else` arm entered from a non-boundary parent must also refuse
    // to treat a skipped function definition as starting at a boundary.
    let else_non_boundary = "namespace legacy {\nint x = 1\n#ifdef A\n;\n#else\ninline int m() { return 0; }\n#endif\n#ifndef ALT\n;\n#endif\n/*CUT*/;\ninline int tail() { return 0; }\n}\n";
    assert_refuses_without_a6(&dir, &["-DA"], else_non_boundary, "/*CUT*/", "legacy");

    // Cross-header H4 propagation: when an entered header has a conditional
    // entered mid-declaration whose skipped arm starts with a plain function
    // definition, `ends_at_boundary` of that header must stay false so a
    // subsequent conditional `;` in the includer cannot pass H2.
    std::fs::write(
        dir.join("mid_if.h"),
        "int x = 1\n#ifdef A\ninline int m() { return 0; }\n#else\n;\n#endif\n",
    )
    .unwrap();
    let inc_if = "namespace legacy {\n#include \"mid_if.h\"\n#ifndef ALT\n;\n#endif\n/*CUT*/;\ninline int tail() { return 0; }\n}\n";
    assert_refuses_without_a6(&dir, &[], inc_if, "/*CUT*/", "legacy");

    std::fs::write(
        dir.join("mid_else.h"),
        "int x = 1\n#ifdef A\n;\n#else\ninline int m() { return 0; }\n#endif\n",
    )
    .unwrap();
    let inc_else = "namespace legacy {\n#include \"mid_else.h\"\n#ifndef ALT\n;\n#endif\n/*CUT*/;\ninline int tail() { return 0; }\n}\n";
    assert_refuses_without_a6(&dir, &["-DA"], inc_else, "/*CUT*/", "legacy");
}
