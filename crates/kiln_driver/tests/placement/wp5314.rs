//! WP-5314: closed local `#define`/`#undef` macro brackets (spec/ast.md §4.3.1).

use super::*;

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

const GTEST_CMP_PRELUDE: &str = "\
struct AssertionResult {};
AssertionResult AssertionSuccess();
template <typename T1, typename T2>
AssertionResult CmpHelperOpFailure(const char*, const char*, const T1&, const T2&, const char*);
";

const GTEST_CMP_DEFINE: &str = "\
#define GTEST_IMPL_CMP_HELPER_(op_name, op)                                \\
  template <typename T1, typename T2>                                      \\
  AssertionResult CmpHelper##op_name(const char* expr1, const char* expr2, \\
                                     const T1& val1, const T2& val2) {     \\
    if (val1 op val2) {                                                    \\
      return AssertionSuccess();                                           \\
    } else {                                                               \\
      return CmpHelperOpFailure(expr1, expr2, val1, val2, #op);            \\
    }                                                                      \\
  }
";

const GTEST_CMP_USES: &str = "\
GTEST_IMPL_CMP_HELPER_(NE, !=)
GTEST_IMPL_CMP_HELPER_(LE, <=)
GTEST_IMPL_CMP_HELPER_(LT, <)
GTEST_IMPL_CMP_HELPER_(GE, >=)
GTEST_IMPL_CMP_HELPER_(GT, >)
";

fn assert_clean_cert(ev: &PlacementEvidence, compat: &str, label: &str) {
    assert_eq!(ev.assumptions, PlacementAssumptions::NONE, "{compat} {label}");
    assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::None, "{compat} {label}");
    assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{compat} {label}");
}

/// WP-5314: the exact `gtest.h` `GTEST_IMPL_CMP_HELPER_` local `#define`/`#undef`
/// bracket certifies with zero hazard and zero receipts, both right after
/// `#undef` (exercising R2 and R4 H3) and after including the guarded header
/// twice (exercising R3 and R4 H4), as well as inside a live conditional arm.
#[test]
fn wp5314_gtest_impl_cmp_helper_local_bracket_certifies() {
    let dir = scratch::scratch("wp5314-gtest-cmp-helper");
    let header = format!(
        "\
#ifndef TEST_GTEST_CMP_H_
#define TEST_GTEST_CMP_H_
namespace testing {{
namespace internal {{
{GTEST_CMP_PRELUDE}
{GTEST_CMP_DEFINE}
{GTEST_CMP_USES}
#undef GTEST_IMPL_CMP_HELPER_

AssertionResult CmpHelperSTREQ(const char* s1_expr, const char* s2_expr,
                               const char* s1, const char* s2);
}}
}}
#endif
"
    );
    std::fs::write(dir.join("gtest_cmp.h"), &header).unwrap();

    // Include the guarded header twice (second entry is guard-skipped) and also
    // verify a cut right after `#undef` inside `gtest_cmp.h` and in `unit.cpp`.
    let source = "\
#include \"gtest_cmp.h\"
#include \"gtest_cmp.h\"
namespace testing {
int stay();
}
";
    let hdr_cut = before(&header, "AssertionResult CmpHelperSTREQ");
    let tu_cut = before(source, "int stay();");
    for compat in COMPATS {
        with_front_end(dir.as_ref(), compat, &[], source, PpRecordScope::Full, |u| {
            let hdr_file = u.file("gtest_cmp.h");
            let ev_hdr = u.check_ev(hdr_file, hdr_cut).unwrap();
            assert_eq!(ev_hdr.placement.opening, u.ns("internal"), "{compat}");
            assert_clean_cert(&ev_hdr, compat, "after #undef in gtest_cmp.h");

            let ev_tu = u.at_ev(tu_cut).unwrap();
            assert_clean_cert(&ev_tu, compat, "after #include gtest_cmp.h in unit.cpp");
        });
    }

    // Same local bracket nested inside a live conditional arm at identical nesting:
    // both `#define` and `#undef` share the same arm with no intervening `#if` or `#include`.
    let cond_src = format!(
        "\
namespace testing {{
{GTEST_CMP_PRELUDE}
#ifdef ENABLE_CMP_HELPERS
{GTEST_CMP_DEFINE}
{GTEST_CMP_USES}
#undef GTEST_IMPL_CMP_HELPER_
#endif
int stay();
}}
"
    );
    let cond_cut = before(&cond_src, "int stay();");
    for compat in COMPATS {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-DENABLE_CMP_HELPERS"],
            &cond_src,
            PpRecordScope::Full,
            |u| {
                let ev = u.at_ev(cond_cut).unwrap();
                assert_eq!(ev.placement.opening, u.ns("testing"), "{compat}");
                assert_clean_cert(&ev, compat, "inside live conditional arm");
            },
        );
    }
}

/// WP-5314: an object-like local `#define`/`#undef` bracket (including one with
/// a scope keyword such as `inline` and balanced braces that would otherwise be
/// `Hot && Unstable`) certifies with zero hazard and zero receipts.
#[test]
fn wp5314_object_like_local_bracket_certifies() {
    let dir = scratch::scratch("wp5314-object-like-bracket");
    let src = "\
namespace sample {
#define LOCAL_TMP inline int helper_fn() { return 42; }
LOCAL_TMP
#undef LOCAL_TMP
int stay();
}
";
    let cut = before(src, "int stay();");
    for compat in COMPATS {
        with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Full, |u| {
            let ev = u.at_ev(cut).unwrap();
            assert_eq!(ev.placement.opening, u.ns("sample"), "{compat}");
            assert_clean_cert(&ev, compat, "object-like local bracket");
        });
    }
}

/// WP-5314: command-line `-U` and canonically identical `-D` preserve local
/// bracket certification when all mentions lie inside `[define, undef)`, while
/// a differing `-D` (`[cpp.replace]/2-3`) or an outside mention with `-D`/`-U`
/// fails closed.
#[test]
fn wp5314_cmdline_define_and_undef_local_bracket() {
    let dir = scratch::scratch("wp5314-cmdline-bracket");
    let obj_src = "\
namespace sample {
#define LOCAL_TMP inline int helper_fn() { return 1; }
LOCAL_TMP
#undef LOCAL_TMP
int stay();
}
";
    let obj_cut = before(obj_src, "int stay();");

    // With `-U`/`-D` on command line, an ordinary identifier BEFORE `#define`
    // could be expanded by a counterfactual `-D`, so it MUST fail closed.
    let obj_before_src = "\
namespace sample {
int LOCAL_TMP = 0;
#define LOCAL_TMP inline int helper_fn() { return 1; }
LOCAL_TMP
#undef LOCAL_TMP
int stay();
}
";
    let obj_before_cut = before(obj_before_src, "int stay();");

    for compat in COMPATS {
        // `-U LOCAL_TMP`: cleanly certifies with zero receipt.
        with_front_end(dir.as_ref(), compat, &["-ULOCAL_TMP"], obj_src, PpRecordScope::Full, |u| {
            let ev = u.at_ev(obj_cut).unwrap();
            assert_clean_cert(&ev, compat, "-U LOCAL_TMP");
        });

        // Identical `-D LOCAL_TMP=...`: cleanly certifies with zero receipt.
        with_front_end(
            dir.as_ref(),
            compat,
            &["-DLOCAL_TMP=inline int helper_fn() { return 1; }"],
            obj_src,
            PpRecordScope::Full,
            |u| {
                let ev = u.at_ev(obj_cut).unwrap();
                assert_clean_cert(&ev, compat, "identical -D LOCAL_TMP");
            },
        );

        // Differing `-D LOCAL_TMP=...`: fails closed!
        with_front_end(
            dir.as_ref(),
            compat,
            &["-DLOCAL_TMP=inline int helper_fn() { return 2; }"],
            obj_src,
            PpRecordScope::Full,
            |u| {
                assert!(u.at(obj_cut).is_err(), "{compat} differing -D LOCAL_TMP must refuse");
            },
        );

        // `-U LOCAL_TMP` with an earlier mention BEFORE `#define`: fails closed!
        with_front_end(
            dir.as_ref(),
            compat,
            &["-ULOCAL_TMP"],
            obj_before_src,
            PpRecordScope::Full,
            |u| {
                assert!(
                    u.at(obj_before_cut).is_err(),
                    "{compat} -U LOCAL_TMP with earlier mention before #define must refuse"
                );
            },
        );
    }

    // Function-like `GTEST_IMPL_CMP_HELPER_` with `-U` (certifies) and differing `-D` (refuses).
    let fn_src = format!(
        "\
namespace testing {{
{GTEST_CMP_PRELUDE}
{GTEST_CMP_DEFINE}
{GTEST_CMP_USES}
#undef GTEST_IMPL_CMP_HELPER_
int stay();
}}
"
    );
    let fn_cut = before(&fn_src, "int stay();");
    for compat in COMPATS {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-UGTEST_IMPL_CMP_HELPER_"],
            &fn_src,
            PpRecordScope::Full,
            |u| {
                let ev = u.at_ev(fn_cut).unwrap();
                assert_clean_cert(&ev, compat, "-U GTEST_IMPL_CMP_HELPER_");
            },
        );

        with_front_end(
            dir.as_ref(),
            compat,
            &["-DGTEST_IMPL_CMP_HELPER_(op_name,op)=int CmpHelper##op_name();"],
            &fn_src,
            PpRecordScope::Full,
            |u| {
                assert!(
                    u.at(fn_cut).is_err(),
                    "{compat} differing -D GTEST_IMPL_CMP_HELPER_ must refuse"
                );
            },
        );
    }
}

/// WP-5314: ordinary identifier uses in earlier headers (such as a function
/// parameter `F` called as `!F(c)` or `template <typename F>`) are NOT poisoned
/// by later closed local `#define F(...) ... #undef F` brackets in the TU —
/// including sequential brackets with differing bodies.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5314_earlier_header_ident_and_sequential_brackets_certify() {
    let dir = scratch::scratch("wp5314-earlier-ident-seq-brackets");
    let string_pred = "\
#ifndef TEST_STRING_PRED_H_
#define TEST_STRING_PRED_H_
namespace adt {
template <typename F>
bool apply_pred(F&& pred, char c) { return !pred(c); }
inline int find_if(bool (*F)(char), char c) {
  if (!F(c)) return 1;
  return 0;
}
}
#endif
";
    let hash_api = "\
#ifndef TEST_HASH_API_H_
#define TEST_HASH_API_H_
#include \"string_pred.h\"
namespace hash {
unsigned long long hash64(int len);
unsigned long long hash128(int len);
}
#endif
";
    let mock_gtest = "\
#ifndef TEST_MOCK_GTEST_H_
#define TEST_MOCK_GTEST_H_
#ifdef __INTEL_COMPILER
#define MOCK_AMBIGUOUS_ELSE_BLOCKER_
#else
#define MOCK_AMBIGUOUS_ELSE_BLOCKER_ switch (0) case 0: default:
#endif
#define MOCK_EXPECT_EQ(a, b) \\
  MOCK_AMBIGUOUS_ELSE_BLOCKER_ if (const int r = ((a) == (b))) ; else (void)r
template <typename F>
void gtest_apply(F&& f);
#endif
";
    std::fs::write(dir.join("string_pred.h"), string_pred).unwrap();
    std::fs::write(dir.join("hash_api.h"), hash_api).unwrap();
    std::fs::write(dir.join("mock_gtest.h"), mock_gtest).unwrap();

    // Case 1: single local bracket `#define F(x, y) MOCK_EXPECT_EQ(x, y) / F(1, 1); / #undef F`
    // after headers that spell `F` as a parameter and template parameter.
    let single_src = "\
#include \"hash_api.h\"
#include \"mock_gtest.h\"
void test_single() {
#define F(x, y) MOCK_EXPECT_EQ(x, y)
  F(1, 1);
#undef F
}
namespace hash {
int stay();
}
";
    // Case 2: two sequential closed brackets with differing replacement lists
    // (mirroring two test functions reusing `#define F(...) ... #undef F`).
    let two_seq_src = "\
#include \"hash_api.h\"
#include \"mock_gtest.h\"
void test_first() {
#define F(len, expected) MOCK_EXPECT_EQ(expected, hash::hash64(len))
  F(0, 1ULL);
  F(1, 2ULL);
#undef F
}
void test_second() {
#define F(len, expected) MOCK_EXPECT_EQ(expected, hash::hash128(len))
  F(0, 3ULL);
  F(12, 4ULL);
#undef F
}
namespace hash {
int stay();
}
";
    let hdr_cut = before(hash_api, "unsigned long long hash128");

    for compat in COMPATS {
        for (label, src) in
            [("single_bracket", single_src), ("two_sequential_brackets", two_seq_src)]
        {
            let tu_cut = before(src, "int stay();");
            with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Full, |u| {
                let hdr_file = u.file("hash_api.h");
                let ev_hdr = u.check_ev(hdr_file, hdr_cut).unwrap();
                assert_eq!(ev_hdr.placement.opening, u.ns("hash"), "{compat} {label} hdr");
                assert_clean_cert(&ev_hdr, compat, &format!("{label} header cut"));

                let ev_tu = u.at_ev(tu_cut).unwrap();
                assert_eq!(
                    u.name(Some(ev_tu.placement.opening)),
                    Some("hash"),
                    "{compat} {label} tu"
                );
                assert!(
                    ev_tu.assumptions.contains(PlacementAssumptions::R2_HEAD_NEUTRAL_MACRO),
                    "{compat} {label} tu should record R2_HEAD_NEUTRAL_MACRO from wrapped macro"
                );
                assert_eq!(ev_tu.assumed_external_macros, AssumedExternalMacros::None, "{compat}");
                assert_eq!(ev_tu.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
            });
        }
    }

    // Refused twins for the earlier-header-ident shape:
    // (a) Unclosed `#define F` (no `#undef F`) -> earlier header cut MUST refuse!
    let unclosed_src = "\
#include \"hash_api.h\"
#include \"mock_gtest.h\"
void test_unclosed() {
#define F(x, y) MOCK_EXPECT_EQ(x, y)
  F(1, 1);
}
";
    // (b) `#ifdef F` test anywhere -> earlier header cut MUST refuse!
    let tested_src = "\
#include \"hash_api.h\"
#include \"mock_gtest.h\"
#ifdef F
#endif
void test_tested() {
#define F(x, y) MOCK_EXPECT_EQ(x, y)
  F(1, 1);
#undef F
}
";
    // (c) `#define F` inside a conditional without matching `#undef` at same nesting -> MUST refuse!
    let cond_unclosed_src = "\
#include \"hash_api.h\"
#include \"mock_gtest.h\"
void test_cond() {
#ifdef DO_DEF
#define F(x, y) MOCK_EXPECT_EQ(x, y)
  F(1, 1);
#endif
#undef F
}
";
    for compat in COMPATS {
        for (label, src, extra) in [
            ("unclosed #define F", unclosed_src, &[][..]),
            ("#ifdef F test", tested_src, &[][..]),
            ("conditional #define F", cond_unclosed_src, &["-DDO_DEF"][..]),
        ] {
            with_front_end(dir.as_ref(), compat, extra, src, PpRecordScope::Full, |u| {
                let hdr_file = u.file("hash_api.h");
                assert!(
                    u.check(hdr_file, hdr_cut).is_err(),
                    "{compat} `{label}` must refuse header cut"
                );
            });
        }
    }
}

/// WP-5314: every fail-closed boundary of the local `#define`/`#undef` bracket
/// rule MUST still refuse.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5314_fail_closed_twins_refuse() {
    let dir = scratch::scratch("wp5314-fail-closed-twins");
    std::fs::write(dir.join("empty.h"), "// empty\n").unwrap();
    std::fs::write(dir.join("earlier.h"), format!("{GTEST_CMP_DEFINE}\n")).unwrap();

    // 1. `#include` inside the bracket (between `#define` and `#undef`).
    let twin_include = format!(
        "\
namespace testing {{
{GTEST_CMP_PRELUDE}
{GTEST_CMP_DEFINE}
#include \"empty.h\"
{GTEST_CMP_USES}
#undef GTEST_IMPL_CMP_HELPER_
int stay();
}}
"
    );

    // 2. Unclosed `#define` (missing `#undef`) with an earlier ordinary ident
    // `F` (e.g. from an earlier header): because the bracket is unclosed, the
    // earlier bare identifier is NOT exempted and MUST refuse.
    let twin_unclosed = "\
#ifdef __INTEL_COMPILER
#define MOCK_BLOCKER_
#else
#define MOCK_BLOCKER_ switch (0) case 0: default:
#endif
#define MOCK_EQ(a, b) MOCK_BLOCKER_ if (const int r = ((a) == (b))) ; else (void)r
template <typename F> void apply(F&&);
void run_unclosed() {
#define F(x, y) MOCK_EQ(x, y)
  F(1, 1);
}
namespace testing {
int stay();
}
";

    // 3. Stray `#undef` without matching `#define` after a closed bracket.
    let twin_stray_undef = format!(
        "\
namespace testing {{
{GTEST_CMP_PRELUDE}
{GTEST_CMP_DEFINE}
{GTEST_CMP_USES}
#undef GTEST_IMPL_CMP_HELPER_
#undef GTEST_IMPL_CMP_HELPER_
int stay();
}}
"
    );

    // 4a. Conditional inside the bracket.
    let twin_cond_inside = format!(
        "\
namespace testing {{
{GTEST_CMP_PRELUDE}
{GTEST_CMP_DEFINE}
#ifdef INNER_FLAG
int extra_decl();
#endif
{GTEST_CMP_USES}
#undef GTEST_IMPL_CMP_HELPER_
int stay();
}}
"
    );

    // 4b. Conditional `#undef` (different nesting from `#define`).
    let twin_cond_undef = format!(
        "\
namespace testing {{
{GTEST_CMP_PRELUDE}
{GTEST_CMP_DEFINE}
{GTEST_CMP_USES}
#ifdef DO_UNDEF
#undef GTEST_IMPL_CMP_HELPER_
#endif
int stay();
}}
"
    );

    // 4c. Conditional `#define`, unconditional `#undef`.
    let twin_cond_define = format!(
        "\
namespace testing {{
{GTEST_CMP_PRELUDE}
#ifdef DO_DEFINE
{GTEST_CMP_DEFINE}
{GTEST_CMP_USES}
#endif
#undef GTEST_IMPL_CMP_HELPER_
int stay();
}}
"
    );

    // 5a. Redefinition without intervening `#undef`.
    let twin_redef_no_undef = format!(
        "\
namespace testing {{
{GTEST_CMP_PRELUDE}
{GTEST_CMP_DEFINE}
{GTEST_CMP_DEFINE}
GTEST_IMPL_CMP_HELPER_(NE, !=)
#undef GTEST_IMPL_CMP_HELPER_
int stay();
}}
"
    );

    // 5b. Second `#define` / `#undef` in a skipped arm.
    let twin_skipped_redef = format!(
        "\
namespace testing {{
{GTEST_CMP_PRELUDE}
{GTEST_CMP_DEFINE}
{GTEST_CMP_USES}
#undef GTEST_IMPL_CMP_HELPER_
#if 0
{GTEST_CMP_DEFINE}
#undef GTEST_IMPL_CMP_HELPER_
#endif
int stay();
}}
"
    );

    // 5c. Two sequential paste brackets with differing bodies (static paste fails closed).
    let twin_two_differing_paste = format!(
        "\
namespace testing {{
{GTEST_CMP_PRELUDE}
{GTEST_CMP_DEFINE}
GTEST_IMPL_CMP_HELPER_(NE, !=)
#undef GTEST_IMPL_CMP_HELPER_
#define GTEST_IMPL_CMP_HELPER_(op_name, op)                                \\
  template <typename T1, typename T2>                                      \\
  AssertionResult CmpHelper2_##op_name(const char* expr1, const char* expr2, \\
                                       const T1& val1, const T2& val2) {{   \\
    if (val1 op val2) {{ return AssertionSuccess(); }}                     \\
    return CmpHelperOpFailure(expr1, expr2, val1, val2, #op);              \\
  }}
GTEST_IMPL_CMP_HELPER_(LE, <=)
#undef GTEST_IMPL_CMP_HELPER_
int stay();
}}
"
    );

    // 6. Prior unclosed `#define` in an earlier header.
    let twin_prior_hdr = format!(
        "\
#include \"earlier.h\"
namespace testing {{
{GTEST_CMP_PRELUDE}
{GTEST_CMP_DEFINE}
{GTEST_CMP_USES}
#undef GTEST_IMPL_CMP_HELPER_
int stay();
}}
"
    );

    // 7a. `#ifdef NAME` / `defined(NAME)` test anywhere.
    let twin_ifdef_test = format!(
        "\
namespace testing {{
{GTEST_CMP_PRELUDE}
#ifdef GTEST_IMPL_CMP_HELPER_
#endif
{GTEST_CMP_DEFINE}
{GTEST_CMP_USES}
#undef GTEST_IMPL_CMP_HELPER_
int stay();
}}
"
    );

    // 7b. Bare `#if NAME` test before `#define NAME` (even though NAME has a def later).
    let twin_bare_if_test = "\
namespace testing {
#if LOCAL_TMP
#endif
#define LOCAL_TMP inline int helper_fn() { return 1; }
LOCAL_TMP
#undef LOCAL_TMP
int stay();
}
";

    // 8a. Body of bracketed paste macro references an open/unstable macro `OPEN_MACRO`.
    let twin_open_body_paste = format!(
        "\
#ifndef OPEN_MACRO
#define OPEN_MACRO
#endif
namespace testing {{
{GTEST_CMP_PRELUDE}
#define GTEST_IMPL_CMP_HELPER_(op_name, op)                                \\
  template <typename T1, typename T2>                                      \\
  OPEN_MACRO AssertionResult CmpHelper##op_name(                           \\
      const char* expr1, const char* expr2,                                \\
      const T1& val1, const T2& val2) {{                                   \\
    if (val1 op val2) {{                                                   \\
      return AssertionSuccess();                                           \\
    }} else {{                                                             \\
      return CmpHelperOpFailure(expr1, expr2, val1, val2, #op);            \\
    }}                                                                     \\
  }}
{GTEST_CMP_USES}
#undef GTEST_IMPL_CMP_HELPER_
int stay();
}}
"
    );

    // 9a. Body with unclosed/unbalanced braces.
    let twin_unbalanced_braces = "\
namespace testing {
#define OPEN_INNER namespace inner {
OPEN_INNER
int inside();
#undef OPEN_INNER
}
int stay();
}
";

    // 9b. Body with unclosable paste (pasted result is itself a macro in NameTable).
    let twin_paste_to_macro = format!(
        "\
#define CmpHelperNE CmpHelperNotEq
namespace testing {{
{GTEST_CMP_PRELUDE}
{GTEST_CMP_DEFINE}
{GTEST_CMP_USES}
#undef GTEST_IMPL_CMP_HELPER_
int stay();
}}
"
    );

    // 9c. Body with unclosable paste (pasting forms scope keyword `namespace`).
    let twin_paste_to_keyword = "\
#define MAKE_KW(a, b) a##b
MAKE_KW(name, space) inner { int x; }
#undef MAKE_KW
namespace testing {
int stay();
}
";

    // 9d. Variadic paste macro (not eligible for static paste closure).
    let twin_variadic_paste = "\
namespace testing {
#define VAR_CMP(op_name, ...) \
  template <typename T> int CmpHelper##op_name(T a, T b) { return a __VA_ARGS__ b ? 1 : 0; }
VAR_CMP(NE, !=)
#undef VAR_CMP
int stay();
}
";

    // 10. Reference to bracketed macro inside another `#define` body.
    let twin_in_other_define = "\
namespace testing {
#define WRAP_LOCAL() LOCAL_TMP
#define LOCAL_TMP inline int helper_fn() { return 1; }
LOCAL_TMP
#undef LOCAL_TMP
int stay();
}
";

    // 11. Mixed object-like and function-like across two sequential brackets.
    let twin_mixed_kind = "\
namespace testing {
#define MIXED inline int f1() { return 1; }
MIXED
#undef MIXED
#define MIXED(x) inline int f2() { return x; }
MIXED(2)
#undef MIXED
int stay();
}
";

    let cases: [(&str, &str, &[&str]); 18] = [
        ("include inside bracket", &twin_include, &[]),
        ("unclosed #define without #undef", twin_unclosed, &[]),
        ("stray extra #undef", &twin_stray_undef, &[]),
        ("conditional inside bracket", &twin_cond_inside, &[]),
        ("conditional #undef", &twin_cond_undef, &["-DDO_UNDEF"]),
        ("conditional #define", &twin_cond_define, &["-DDO_DEFINE"]),
        ("redefinition without #undef", &twin_redef_no_undef, &[]),
        ("skipped arm #define/#undef", &twin_skipped_redef, &[]),
        ("two differing paste brackets", &twin_two_differing_paste, &[]),
        ("prior unclosed #define in earlier header", &twin_prior_hdr, &[]),
        ("#ifdef test of bracket macro", &twin_ifdef_test, &[]),
        ("bare #if test of bracket macro", twin_bare_if_test, &[]),
        ("paste body references open macro", &twin_open_body_paste, &[]),
        ("unbalanced braces in bracket body", twin_unbalanced_braces, &[]),
        ("paste forms known macro", &twin_paste_to_macro, &[]),
        ("paste forms scope keyword", twin_paste_to_keyword, &[]),
        ("variadic paste macro", twin_variadic_paste, &[]),
        ("mixed object-like and function-like brackets", twin_mixed_kind, &[]),
    ];

    for compat in COMPATS {
        for (label, src, extra) in cases {
            let cut = before(src, "int stay();");
            with_front_end(dir.as_ref(), compat, extra, src, PpRecordScope::Full, |u| {
                assert!(u.at(cut).is_err(), "{compat} fail-closed twin `{label}` must refuse");
            });
        }

        // Twin 10: reference inside another `#define` body must also refuse.
        let cut = before(twin_in_other_define, "int stay();");
        with_front_end(dir.as_ref(), compat, &[], twin_in_other_define, PpRecordScope::Full, |u| {
            assert!(
                u.at(cut).is_err(),
                "{compat} fail-closed twin `referenced in other #define body` must refuse"
            );
        });

        // Twin 8b: object-like local bracket referencing an open macro `OPEN_MACRO`
        // must STILL refuse under default options and report `OPEN_MACRO` under A5.
        let open_body_obj = "\
#ifndef OPEN_MACRO
#define OPEN_MACRO
#endif
namespace testing {
#define LOCAL_TMP inline OPEN_MACRO int helper_fn() { return 1; }
LOCAL_TMP
#undef LOCAL_TMP
int between();
int stay();
}
";
        let cut = before(open_body_obj, "int stay();");
        with_front_end(dir.as_ref(), compat, &[], open_body_obj, PpRecordScope::Full, |u| {
            assert!(
                u.at(cut).is_err(),
                "{compat} object-like bracket referencing OPEN_MACRO must refuse by default"
            );
            let ev = u.at_opts(cut, &PlacementOptions::with_a5_discover_all()).unwrap();
            assert_eq!(
                ev.assumed_external_macros,
                AssumedExternalMacros::Known(["OPEN_MACRO".to_owned()].into()),
                "{compat} OPEN_MACRO must remain attributed under A5"
            );
        });
    }
}

/// WP-5314: without `-D`/`-U`, an ordinary identifier spelling the bracket
/// macro's name AFTER `#undef` is provably undefined in every configuration
/// (no conditional test, no unread skipped `#include`) and certifies cleanly,
/// whereas naming it on the command line (`-D`/`-U`) requires zero outside
/// mentions and refuses with `PlacementReason::UnknownText`.
#[test]
fn wp5314_post_undef_ordinary_ident_certifies_without_cmdline() {
    let dir = scratch::scratch("wp5314-post-undef-ident");
    let src = "\
namespace sample {
#define LOCAL_TMP inline int helper_fn() { return 1; }
LOCAL_TMP
#undef LOCAL_TMP
int LOCAL_TMP = 0;
int stay();
}
";
    let cut = before(src, "int stay();");
    for compat in COMPATS {
        with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Full, |u| {
            let ev = u.at_ev(cut).unwrap();
            assert_eq!(ev.placement.opening, u.ns("sample"), "{compat}");
            assert_clean_cert(&ev, compat, "post-#undef ordinary ident without cmdline");
        });

        for (label, flag) in [
            ("-U LOCAL_TMP", "-ULOCAL_TMP"),
            ("identical -D LOCAL_TMP", "-DLOCAL_TMP=inline int helper_fn() { return 1; }"),
            ("bare -D LOCAL_TMP", "-DLOCAL_TMP"),
        ] {
            with_front_end(dir.as_ref(), compat, &[flag], src, PpRecordScope::Full, |u| {
                assert_eq!(
                    u.at(cut),
                    Err(R::UnknownText),
                    "{compat} post-#undef ident with `{label}` must refuse as UnknownText"
                );
            });
        }
    }
}

/// WP-5314: `push_macro`/`pop_macro` pragmas (around or inside the bracket,
/// via `#pragma`, direct `_Pragma`, helper-macro `_Pragma`, or a bracket body
/// carrying a `push_macro` string target), non-inert `_Pragma` inside the
/// bracket, and non-inert directives (`#ident`) inside the bracket all fail
/// closed with `PlacementReason::UnknownText`.
#[test]
fn wp5314_pragma_and_non_inert_directive_twins_refuse() {
    let dir = scratch::scratch("wp5314-pragma-non-inert-twins");

    // `#pragma push_macro` / `pop_macro` around the bracket.
    let pragma_around = "\
namespace testing {
#pragma push_macro(\"LOCAL_TMP\")
#define LOCAL_TMP inline int helper_fn() { return 1; }
LOCAL_TMP
#undef LOCAL_TMP
#pragma pop_macro(\"LOCAL_TMP\")
int stay();
}
";

    // `#pragma push_macro` inside the bracket + `#pragma pop_macro` after `#undef`.
    let pragma_inside_pop_after = "\
namespace testing {
#define LOCAL_TMP inline int helper_fn() { return 1; }
#pragma push_macro(\"LOCAL_TMP\")
LOCAL_TMP
#undef LOCAL_TMP
#pragma pop_macro(\"LOCAL_TMP\")
int stay();
}
";

    // Direct `_Pragma("push_macro(...)")` inside the bracket + `_Pragma("pop_macro(...)")` after.
    let u_pragma_direct = "\
namespace testing {
#define LOCAL_TMP inline int helper_fn() { return 1; }
_Pragma(\"push_macro(\\\"LOCAL_TMP\\\")\")
LOCAL_TMP
#undef LOCAL_TMP
_Pragma(\"pop_macro(\\\"LOCAL_TMP\\\")\")
int stay();
}
";

    // Helper-macro `_Pragma` wrapping `push_macro` / `pop_macro`.
    let u_pragma_helper = "\
namespace testing {
#define DO_PRAGMA(x) _Pragma(#x)
#define LOCAL_TMP inline int helper_fn() { return 1; }
DO_PRAGMA(push_macro(\"LOCAL_TMP\"))
LOCAL_TMP
#undef LOCAL_TMP
DO_PRAGMA(pop_macro(\"LOCAL_TMP\"))
int stay();
}
";

    // Bracket macro body containing a `push_macro` string literal target.
    let body_pragma_target = "\
namespace testing {
#define LOCAL_TMP inline const char* helper_fn() { return \"push_macro(\\\"OTHER\\\")\"; }
LOCAL_TMP
#undef LOCAL_TMP
int stay();
}
";

    // Non-inert `_Pragma("pack(push, 1)")` / `_Pragma("pack(pop)")` inside the bracket.
    let non_inert_u_pragma = "\
namespace testing {
#define LOCAL_TMP inline int helper_fn() { return 1; }
_Pragma(\"pack(push, 1)\")
LOCAL_TMP
_Pragma(\"pack(pop)\")
#undef LOCAL_TMP
int stay();
}
";

    // Non-inert `#ident` directive inside the bracket.
    let non_inert_ident_dir = "\
namespace testing {
#define LOCAL_TMP inline int helper_fn() { return 1; }
#ident \"x\"
LOCAL_TMP
#undef LOCAL_TMP
int stay();
}
";

    let cases = [
        ("#pragma push_macro/pop_macro around bracket", pragma_around),
        ("#pragma push_macro inside bracket + pop_macro after #undef", pragma_inside_pop_after),
        ("direct _Pragma push_macro/pop_macro", u_pragma_direct),
        ("helper-macro _Pragma push_macro/pop_macro", u_pragma_helper),
        ("bracket body with push_macro string target", body_pragma_target),
        ("non-inert _Pragma(pack) inside bracket", non_inert_u_pragma),
        ("non-inert #ident directive inside bracket", non_inert_ident_dir),
    ];

    for compat in COMPATS {
        for (label, src) in cases {
            let cut = before(src, "int stay();");
            with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Full, |u| {
                assert_eq!(
                    u.at(cut),
                    Err(R::UnknownText),
                    "{compat} fail-closed twin `{label}` must refuse as UnknownText"
                );
            });
        }
    }
}
