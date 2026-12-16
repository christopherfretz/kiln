//! WP-5334: shared complete-declaration boundary classification, macro-free
//! boundary arguments, and strictly nested closed `#define`/`#undef` bracket
//! helpers (spec/ast.md §4.3.1).

use super::R as PlacementReason;
use super::*;

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

fn assert_clean_cert(ev: &PlacementEvidence, compat: &str, label: &str) {
    assert_eq!(ev.assumptions, PlacementAssumptions::NONE, "{compat} {label}");
    assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::None, "{compat} {label}");
    assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{compat} {label}");
}

fn assert_refuses_cond_scope_all_modes(
    dir: &std::path::Path,
    extra: &[&str],
    src: &str,
    cut: usize,
    ns_name: &str,
    label: &str,
) {
    let opts_list = [
        ("off", PlacementOptions::off()),
        ("a6", PlacementOptions::with_a6()),
        ("a5+a6", PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true)),
    ];
    for compat in COMPATS {
        with_front_end(dir, compat, extra, src, PpRecordScope::Full, |u| {
            let ns = u.ns(ns_name);
            for (mode, opts) in &opts_list {
                let res_tu = u.at_opts(cut, opts);
                assert!(
                    matches!(res_tu, Err(PlacementReason::ConditionalArmChangesScope { .. })),
                    "{compat} {label} TU-wide ({mode}) must refuse with ConditionalArmChangesScope, got {res_tu:?}"
                );
                let res_sc = u.at_in_opts(cut, ns, opts);
                assert!(
                    matches!(res_sc, Err(PlacementReason::ConditionalArmChangesScope { .. })),
                    "{compat} {label} scoped ({mode}) must refuse with ConditionalArmChangesScope, got {res_sc:?}"
                );
            }
        });
    }
}

/// WP-5334: the `ScaledNumber.h` single-level (`SCALED_NUMBER_BOP`) and
/// two-level strictly nested (`SCALED_NUMBER_COMPARE_TO_TYPE` +
/// `SCALED_NUMBER_COMPARE_TO`) closed `#define`/`#undef` bracket helpers
/// certify cleanly at compat 19 and 22 (both TU-wide and scoped, under default
/// options and A5/A6, across `Structure` and `Full` scopes), including when a
/// conditional boundary check follows an invocation and when the helper body
/// references a non-hot transparent platform macro (`static_assert`).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5334_scaled_number_nested_bracket_helpers_certify() {
    let dir = scratch::scratch("wp5334-scaled-number");
    let sys_dir = dir.join("sys_inc");
    std::fs::create_dir_all(&sys_dir).unwrap();
    std::fs::write(
        sys_dir.join("plat_assert.h"),
        "#if !defined(__cplusplus)\n#define static_assert _Static_assert\n#endif\n",
    )
    .unwrap();
    let isys = format!("-isystem{}", sys_dir.display());
    let flags = ["-std=c++20", isys.as_str()];

    let src_clean = "\
namespace num {
template <class DigitsT> struct ScaledNumber {
  DigitsT v;
  constexpr ScaledNumber(DigitsT x = 0) : v(x) {}
  constexpr ScaledNumber &operator+=(const ScaledNumber &R) { v += R.v; return *this; }
  constexpr ScaledNumber &operator-=(const ScaledNumber &R) { v -= R.v; return *this; }
  constexpr ScaledNumber &operator*=(const ScaledNumber &R) { v *= R.v; return *this; }
  constexpr ScaledNumber &operator/=(const ScaledNumber &R) { v /= R.v; return *this; }
  constexpr int compareTo(unsigned long long R) const { return v < R ? -1 : (v > R ? 1 : 0); }
  constexpr int compareTo(long long R) const { return static_cast<long long>(v) < R ? -1 : 0; }
};

#define SCALED_NUMBER_BOP(op, base)                                            \\
  template <class DigitsT>                                                     \\
  ScaledNumber<DigitsT> operator op(const ScaledNumber<DigitsT> &L,            \\
                                    const ScaledNumber<DigitsT> &R) {          \\
    return ScaledNumber<DigitsT>(L) base R;                                    \\
  }
SCALED_NUMBER_BOP(+, += )
SCALED_NUMBER_BOP(-, -= )
SCALED_NUMBER_BOP(*, *= )
SCALED_NUMBER_BOP(/, /= )
#undef SCALED_NUMBER_BOP
#ifndef ALT
;
#endif

#define SCALED_NUMBER_COMPARE_TO_TYPE(op, T1, T2)                              \\
  template <class DigitsT>                                                     \\
  bool operator op(const ScaledNumber<DigitsT> &L, T1 R) {                     \\
    return L.compareTo(T2(R)) op 0;                                            \\
  }                                                                            \\
  template <class DigitsT>                                                     \\
  bool operator op(T1 L, const ScaledNumber<DigitsT> &R) {                     \\
    return 0 op R.compareTo(T2(L));                                            \\
  }
#define SCALED_NUMBER_COMPARE_TO(op)                                           \\
  SCALED_NUMBER_COMPARE_TO_TYPE(op, unsigned long long, unsigned long long)    \\
  SCALED_NUMBER_COMPARE_TO_TYPE(op, unsigned int, unsigned long long)          \\
  SCALED_NUMBER_COMPARE_TO_TYPE(op, long long, long long)                      \\
  SCALED_NUMBER_COMPARE_TO_TYPE(op, int, long long)
SCALED_NUMBER_COMPARE_TO(< )
SCALED_NUMBER_COMPARE_TO(> )
SCALED_NUMBER_COMPARE_TO(== )
SCALED_NUMBER_COMPARE_TO(!= )
SCALED_NUMBER_COMPARE_TO(<= )
SCALED_NUMBER_COMPARE_TO(>= )
#undef SCALED_NUMBER_COMPARE_TO
#undef SCALED_NUMBER_COMPARE_TO_TYPE
#ifndef ALT2
;
#endif

int tail();
}
";
    let src_plat = format!(
        "#include <plat_assert.h>\n{}",
        src_clean.replace(
            "return L.compareTo(T2(R)) op 0;",
            "static_assert(sizeof(DigitsT) > 0, \"non-empty\"); return L.compareTo(T2(R)) op 0;",
        )
    );
    let cut_clean = before(src_clean, "int tail();");
    let cut_plat = before(&src_plat, "int tail();");
    for compat in COMPATS {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &["-std=c++20"], src_clean, scope, |u| {
                let ns = u.ns("num");
                let ev_tu = u
                    .at_ev(cut_clean)
                    .unwrap_or_else(|e| panic!("scaled_number {compat} {scope:?} TU-wide: {e:?}"));
                assert_clean_cert(&ev_tu, compat, "scaled_number TU-wide");
                assert_eq!(ev_tu.placement.opening, ns);

                let ev_sc = u
                    .at_in_ev(cut_clean, ns)
                    .unwrap_or_else(|e| panic!("scaled_number {compat} {scope:?} scoped: {e:?}"));
                assert_clean_cert(&ev_sc, compat, "scaled_number scoped");
                assert_eq!(ev_sc.placement.opening, ns);
            });
            with_front_end(dir.as_ref(), compat, &flags, &src_plat, scope, |u| {
                let ns = u.ns("num");
                let ev_tu = u
                    .at_ev(cut_plat)
                    .unwrap_or_else(|e| panic!("scaled_plat {compat} {scope:?} TU-wide: {e:?}"));
                assert_eq!(ev_tu.placement.opening, ns);
                assert_eq!(ev_tu.assumed_external_macros, AssumedExternalMacros::None);
                assert_eq!(ev_tu.assumed_observed_arms, AssumedObservedArms::None);

                let ev_sc = u
                    .at_in_ev(cut_plat, ns)
                    .unwrap_or_else(|e| panic!("scaled_plat {compat} {scope:?} scoped: {e:?}"));
                assert_eq!(ev_sc.placement.opening, ns);
                assert_eq!(ev_sc.assumed_external_macros, AssumedExternalMacros::None);
                assert_eq!(ev_sc.assumed_observed_arms, AssumedObservedArms::None);
            });
        }
    }
}

/// WP-5334: valid complete-declaration function-definition heads (including
/// `const noexcept`, trailing return `->`, `decltype(0)` return type,
/// `operator()`, `operator[]`, `extern "C" { ... }`, and a 3-level nested
/// closed-bracket helper chain) certify cleanly across conditional boundaries.
#[test]
fn wp5334_valid_complete_declaration_heads_and_deep_nesting_certify() {
    let dir = scratch::scratch("wp5334-valid-heads");
    let src = "\
namespace num {
#define FN_NOEXCEPT(name) inline auto name(int x) noexcept(true) -> int { return x; }
FN_NOEXCEPT(f_nx)
#undef FN_NOEXCEPT
#ifndef ALT0
;
#endif

#define FN_DECLTYPE(name) inline decltype(0) name() noexcept { return 1; }
FN_DECLTYPE(f_dt)
#undef FN_DECLTYPE
#ifndef ALT1
;
#endif

#define FN_TRAIL(name) inline auto name() -> int { return 2; }
FN_TRAIL(f_tr)
#undef FN_TRAIL
#ifndef ALT2
;
#endif

#define EXTERN_BLK(name) extern \"C\" { int name(); }
EXTERN_BLK(f_ext)
#undef EXTERN_BLK
#ifndef ALT3
;
#endif

#define L0(name) inline int name() { return 1; }
#define L1(name) L0(name)
#define L2(name) L1(name)
L2(deep_ok)
#undef L2
#undef L1
#undef L0
#ifndef ALT4
;
#endif

int tail();
}
";
    let cut = before(src, "int tail();");
    for compat in COMPATS {
        with_front_end(dir.as_ref(), compat, &["-std=c++20"], src, PpRecordScope::Full, |u| {
            let ns = u.ns("num");
            let ev_tu = u.at_ev(cut).unwrap_or_else(|e| panic!("valid heads {compat}: {e:?}"));
            assert_clean_cert(&ev_tu, compat, "valid heads TU-wide");
            let ev_sc = u
                .at_in_ev(cut, ns)
                .unwrap_or_else(|e| panic!("valid heads scoped {compat}: {e:?}"));
            assert_clean_cert(&ev_sc, compat, "valid heads scoped");
        });
    }
}

/// WP-5334: braced-initialized variable declarations (`decltype(0) n {}`,
/// `int (n) {}`, `const int (n) {}`, `MyType (n) {}`, `ns::MyType (n) {}`,
/// `int (*n)() {}`, `int n = { 0 }`, `auto lam = []() { return 0; }`,
/// `int a[1] { 0 }`) and type definitions (`struct S { int x; }`,
/// `enum E { a }`) MUST NOT classify as ending a complete declaration at `}`,
/// whether defined as a closed `#define`/`#undef` bracket, a Fixed macro
/// without `#undef`, a static-paste macro, or a conditional live-only A6 macro.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5334_braced_init_and_type_def_macros_refuse() {
    let dir = scratch::scratch("wp5334-braced-init-refuse");
    let cases: &[(&str, &str)] = &[
        ("decltype braced init", "#define BI(n) decltype(0) n {}\nBI(va)\n"),
        ("int parenthesized declarator braced init", "#define BI(n) int (n) {}\nBI(va)\n"),
        (
            "const int parenthesized declarator braced init",
            "#define BI(n) const int (n) {}\nBI(va)\n",
        ),
        (
            "unsigned int parenthesized declarator braced init",
            "#define BI(n) unsigned int (n) {}\nBI(va)\n",
        ),
        (
            "typedef parenthesized declarator braced init",
            "using MyType = int;\n#define BI(n) MyType (n) {}\nBI(va)\n",
        ),
        (
            "qualified typedef parenthesized declarator braced init",
            "namespace q { using MyType = int; }\n#define BI(n) q::MyType (n) {}\nBI(va)\n",
        ),
        ("fn-ptr braced init", "#define BI(n) int (*n)() {}\nBI(va)\n"),
        ("copy-list init with =", "#define BI(n) int n = { 0 }\nBI(va)\n"),
        ("lambda initializer", "#define BI(n) auto n = []() { return 0; }\nBI(va)\n"),
        ("array braced init", "#define BI(n) int n[1] { 0 }\nBI(va)\n"),
        ("struct def without semi", "#define BI(n) struct n { int x; }\nBI(va)\n"),
        ("enum def without semi", "#define BI(n) enum n { a }\nBI(va)\n"),
        ("alignas(8) braced init", "#define BI(n) int n alignas(8) {}\nBI(va)\n"),
        ("alignas(int) braced init", "#define BI(n) int n alignas(int) {1}\nBI(va)\n"),
        ("asm label braced init", "#define BI(n) int n asm(\"n_sym\") {}\nBI(va)\n"),
        ("__asm__ label braced init", "#define BI(n) int n __asm__(\"n_sym2\") {}\nBI(va)\n"),
        (
            "__VA_OPT__ lambda init",
            "#define BI(n, ...) auto n __VA_OPT__(= []) { return 0; }\nBI(va, x)\n",
        ),
        (
            "macro-aliased alignas braced init",
            "#define AL alignas\n#define BI(n) int n AL(8) {}\nBI(va)\n",
        ),
        ("param-passed alignas braced init", "#define BI(n, A) int n A(8) {}\nBI(va, alignas)\n"),
        (
            "transparent-macro-dropped paren braced init",
            "#define DROP(x)\n#define BI(n) int n DROP(8) {}\nBI(va)\n",
        ),
    ];

    for &(label, body) in cases {
        for mode in ["undef_before_cond", "undef_after_cond", "no_undef"] {
            let (u_before, u_after) = match mode {
                "undef_before_cond" => ("#undef BI\n", ""),
                "undef_after_cond" => ("", "#undef BI\n"),
                _ => ("", ""),
            };
            let src = format!(
                "\
namespace num {{
{body}{u_before}#ifndef ALT
;
#endif
;
int tail();
{u_after}}}
"
            );
            let cut = before(&src, ";\nint tail();");
            let tag = format!("{label} ({mode})");
            assert_refuses_cond_scope_all_modes(
                dir.as_ref(),
                &["-std=c++20"],
                &src,
                cut,
                "num",
                &tag,
            );
        }
    }

    // Static-paste braced-init (`decltype(0) v_##n {}`): closed-bracket and
    // Fixed forms refuse with ConditionalArmChangesScope; an unclosed bracket
    // wrapping `#ifndef ALT` refuses earlier with UnknownText.
    for mode in ["undef_before_cond", "no_undef"] {
        let u_before = if mode == "undef_before_cond" { "#undef BI\n" } else { "" };
        let src = format!(
            "\
namespace num {{
#define BI(n) decltype(0) v_##n {{}}
BI(va)
{u_before}#ifndef ALT
;
#endif
;
int tail();
}}
"
        );
        let cut = before(&src, ";\nint tail();");
        assert_refuses_cond_scope_all_modes(
            dir.as_ref(),
            &["-std=c++20"],
            &src,
            cut,
            "num",
            &format!("static-paste decltype braced init ({mode})"),
        );
    }

    // Also pin the A6 live_first_canon fallback path on a conditional braced-init macro.
    let cond_braced_src = "\
namespace num {
#ifdef LIVE_BI
#define BI(n) decltype(0) n {}
#else
#define BI(n) int n = 0
#endif
BI(va)
#ifndef ALT
;
#endif
;
int tail();
}
";
    let cut = before(cond_braced_src, ";\nint tail();");
    assert_refuses_cond_scope_all_modes(
        dir.as_ref(),
        &["-std=c++20", "-DLIVE_BI"],
        cond_braced_src,
        cut,
        "num",
        "conditional live_first_canon decltype braced init",
    );
}

/// WP-5334: macro mentions and declaration-head hazards (`=`, `[` `]`, nested
/// `(` `)`) inside outer or nested helper call arguments MUST refuse boundary
/// classification (both WITH and WITHOUT `#undef`, and across `off()`, A6,
/// and A5+A6, both TU-wide and scoped, at compat 19 and 22).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5334_macro_and_hazard_in_call_args_refuse() {
    let dir = scratch::scratch("wp5334-arg-hazards-refuse");
    let sys_dir = dir.join("sys_inc");
    std::fs::create_dir_all(&sys_dir).unwrap();
    std::fs::write(
        sys_dir.join("plat_assert.h"),
        "#if !defined(__cplusplus)\n#define static_assert _Static_assert\n#endif\n",
    )
    .unwrap();
    let isys = format!("-isystem{}", sys_dir.display());
    let flags = ["-std=c++20", isys.as_str()];

    let cases: &[(&str, &str, &str)] = &[
        // Exact single-param macro-hidden `=` lambda repro.
        (
            "single-param WC(auto lam EQ [])",
            "\
#define EQ =
#define WC(head) head () { return 0; }
WC(auto lam EQ [])
",
            "#undef WC\n",
        ),
        // Two-param macro-hidden `=` lambda repro: body has 2 tokens before `()`,
        // isolating argument scanning.
        (
            "two-param WC2(auto, lam EQ [])",
            "\
#define EQ =
#define WC2(ret, head) ret head () { return 0; }
WC2(auto, lam EQ [])
",
            "#undef WC2\n",
        ),
        // Pure macro-in-argument isolation: raw call args have NO `=`, NO `[`,
        // NO `]`, NO nested `(` — ONLY `has_macro_mention` catches `EQ_LAM`!
        (
            "macro-only in outer arg WC2(auto, lam EQ_LAM)",
            "\
#define EQ_LAM = []
#define WC2(ret, head) ret head () { return 0; }
WC2(auto, lam EQ_LAM)
",
            "#undef WC2\n",
        ),
        // Pure direct `=` + `[]` in outer arg (zero macros in args).
        (
            "direct = and [] in outer arg WC2(auto, lam = [])",
            "\
#define WC2(ret, head) ret head () { return 0; }
WC2(auto, lam = [])
",
            "#undef WC2\n",
        ),
        // Pure nested parens in outer arg (zero macros, zero `=`, zero `[]`):
        // expands to `int (*fp)() {}` (a braced-init function pointer variable).
        (
            "nested parens in outer arg MK(int, (*fp))",
            "\
#define MK(ret, decl) ret decl() {}
MK(int, (*fp))
",
            "#undef MK\n",
        ),
        // Macro mention inside nested helper call arguments (zero outer args!):
        // isolates `nested_call_args_clean` macro check.
        (
            "macro-only in nested helper arg OUTER() -> INNER(auto, lam EQ_LAM)",
            "\
#define EQ_LAM = []
#define INNER(ret, head) ret head () { return 0; }
#define OUTER() INNER(auto, lam EQ_LAM)
OUTER()
",
            "#undef OUTER\n#undef INNER\n",
        ),
        // Direct `=` + `[]` inside nested helper call arguments (zero macros in args).
        (
            "direct = and [] in nested helper arg OUTER() -> INNER(auto, lam = [])",
            "\
#define INNER(ret, head) ret head () { return 0; }
#define OUTER() INNER(auto, lam = [])
OUTER()
",
            "#undef OUTER\n#undef INNER\n",
        ),
        // Guaranteed-boundary path (`is_unstable == true` via platform
        // `static_assert` in body, `unstable_local == false`) with pure
        // macro-in-arg `EQ_LAM`.
        (
            "guaranteed_boundary macro-only arg WC2P(auto, lam EQ_LAM)",
            "\
#define EQ_LAM = []
#define WC2P(ret, head) ret head () { static_assert(1, \"\"); return 0; }
WC2P(auto, lam EQ_LAM)
",
            "#undef WC2P\n",
        ),
    ];

    for &(label, body, undef_block) in cases {
        for mode in ["undef_before_cond", "undef_after_cond", "no_undef"] {
            let (u_before, u_after) = match mode {
                "undef_before_cond" => (undef_block, ""),
                "undef_after_cond" => ("", undef_block),
                _ => ("", ""),
            };
            let src = format!(
                "\
#include <plat_assert.h>
namespace num {{
{body}{u_before}#ifndef ALT
;
#endif
;
int tail();
{u_after}}}
"
            );
            let cut = before(&src, ";\nint tail();");
            let tag = format!("{label} ({mode})");
            assert_refuses_cond_scope_all_modes(dir.as_ref(), &flags, &src, cut, "num", &tag);
        }
    }

    // Isolated `=` and `;` argument hazards (zero brackets `()[]{}`, zero
    // macros, zero hazard keywords) on both closed-bracket (`#undef` before
    // conditional) and Fixed (no `#undef`) paths, for both outer call arguments
    // and nested helper call arguments.
    let punct_only_cases: &[(&str, &str, &str)] = &[
        (
            "equal-only in outer arg FN(fn_eq, x = 1)",
            "\
#define FN(a, b) inline int a(int b) { return 0; }
FN(fn_eq, x = 1)
",
            "#undef FN\n",
        ),
        (
            "semi-only in outer arg FN(fn_semi, ;)",
            "\
#define FN(a, s) inline int a() { s return 0; }
FN(fn_semi, ;)
",
            "#undef FN\n",
        ),
        (
            "equal-only in nested helper arg OUTER() -> INNER(fn_eq, x = 1)",
            "\
#define INNER(a, b) inline int a(int b) { return 0; }
#define OUTER() INNER(fn_eq, x = 1)
OUTER()
",
            "#undef OUTER\n#undef INNER\n",
        ),
        (
            "semi-only in nested helper arg OUTER() -> INNER(fn_semi, ;)",
            "\
#define INNER(a, s) inline int a() { s return 0; }
#define OUTER() INNER(fn_semi, ;)
OUTER()
",
            "#undef OUTER\n#undef INNER\n",
        ),
    ];
    for &(label, body, undef_block) in punct_only_cases {
        for (mode, u_before) in [("closed_bracket", undef_block), ("fixed", "")] {
            let src = format!(
                "\
namespace num {{
{body}{u_before}#ifndef ALT
;
#endif
;
int tail();
}}
"
            );
            let cut = before(&src, ";\nint tail();");
            let tag = format!("{label} ({mode})");
            assert_refuses_cond_scope_all_modes(
                dir.as_ref(),
                &["-std=c++20"],
                &src,
                cut,
                "num",
                &tag,
            );
        }
    }
}

/// WP-5334: every guard on strictly nested closed-bracket helpers MUST fail
/// closed with exact `PlacementReason::UnknownText` at compat 19 and 22.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5334_nested_bracket_helper_guards_refuse() {
    let dir = scratch::scratch("wp5334-nested-bracket-guards");

    // 1. Inverted nesting: referrer `M` wraps `H` instead of being strictly inside `H`.
    let inverted_nesting = "\
namespace num {
#define M(x) H(x)
#define H(x) inline int x() { return 1; }
M(f1)
#undef H
#undef M
int tail();
}
";
    // 2. Right-overlapping brackets: `H` defined first, `M` defined inside `H`, `H` undef'd before `M`.
    let overlapping_brackets = "\
namespace num {
#define H(x) inline int x() { return 1; }
#define M(x) H(x)
M(f1)
#undef H
#undef M
int tail();
}
";
    // 2b. Left-overlapping brackets: `M` defined before `H`, `M` undef'd before `H` (`m_def < h_def < m_undef < h_undef`).
    let left_overlapping_brackets = "\
namespace num {
#define M(x) H(x)
#define H(x) inline int x() { return 1; }
M(f1)
#undef M
#undef H
int tail();
}
";
    // 3. Disjoint brackets: `H` closed before `M` opens.
    let disjoint_brackets = "\
namespace num {
#define H(x) inline int x() { return 1; }
H(f0)
#undef H
#define M(x) H(x)
#undef M
int tail();
}
";
    // 4. Multi-bracket referrer with a second bracket outside `H`.
    let second_bracket_outside = "\
namespace num {
#define H(x) inline int x() { return 1; }
#define M(x) H(x)
M(f1)
#undef M
#undef H
#define M(x) H(x)
#undef M
int tail();
}
";
    // 5. Helper with differing definitions across two brackets (`has_differing_defs`).
    let differing_helper_defs = "\
namespace num {
#define H(x) inline int x() { return 1; }
#define M(x) H(x)
M(f1)
#undef M
#undef H
#define H(x) inline int x() { return 2; }
H(f2)
#undef H
int tail();
}
";
    // 6. Strictly nested referrer fails `local_bracket_closed` in `finalize`
    //    (breaks Rule B1 via unbalanced `{`), which must prune `H` too.
    let referrer_breaks_rule_b = "\
namespace num {
#define H(x) inline int x() { return 1; }
#define M(x) H(x) namespace bad {
H(f1)
#undef M
#undef H
int tail();
}
";
    // 7. Non-bracket referrer (no `#undef` on `M`).
    let non_bracket_referrer = "\
namespace num {
#define M(x) H(x)
#define H(x) inline int x() { return 1; }
H(f1)
#undef H
int tail();
}
";
    // 8. Nesting depth exceeding `MAX_LOCAL_BRACKET_NESTING` (9 levels: H0..H9).
    let depth_exceeded = "\
namespace num {
#define H0(x) inline int x() { return 1; }
#define H1(x) H0(x)
#define H2(x) H1(x)
#define H3(x) H2(x)
#define H4(x) H3(x)
#define H5(x) H4(x)
#define H6(x) H5(x)
#define H7(x) H6(x)
#define H8(x) H7(x)
#define H9(x) H8(x)
H9(f1)
#undef H9
#undef H8
#undef H7
#undef H6
#undef H5
#undef H4
#undef H3
#undef H2
#undef H1
#undef H0
int tail();
}
";

    let cases: &[(&str, &str)] = &[
        ("inverted nesting", inverted_nesting),
        ("right-overlapping brackets", overlapping_brackets),
        ("left-overlapping brackets", left_overlapping_brackets),
        ("disjoint brackets", disjoint_brackets),
        ("second bracket outside helper", second_bracket_outside),
        ("differing helper definitions", differing_helper_defs),
        ("nested referrer breaks Rule B1", referrer_breaks_rule_b),
        ("non-bracket referrer", non_bracket_referrer),
        ("nesting depth > MAX_LOCAL_BRACKET_NESTING", depth_exceeded),
    ];

    for compat in COMPATS {
        for &(label, src) in cases {
            let cut = before(src, "int tail();");
            with_front_end(dir.as_ref(), compat, &["-std=c++20"], src, PpRecordScope::Full, |u| {
                let ns = u.ns("num");
                assert_eq!(
                    u.at(cut),
                    Err(PlacementReason::UnknownText),
                    "{compat} {label} TU-wide must refuse with UnknownText"
                );
                assert_eq!(
                    u.at_in(cut, ns),
                    Err(PlacementReason::UnknownText),
                    "{compat} {label} scoped must refuse with UnknownText"
                );
            });
        }
    }
}

/// WP-5334: unmatched-`}` Fixed macros (`#define CLOSE_INIT 3 }`,
/// `#define CLOSE_BRACE }`, `#define SEMI_END ; }`), un-invoked function-like
/// boundary macros (`num_groups == 0`, both live and inside a skipped header),
/// and nested `EndsAtBoundary` helper calls after a non-empty head prefix
/// (`auto n = [] INNER(,)`) MUST refuse with `ConditionalArmChangesScope` at
/// compat 19 and 22.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5334_unmatched_rbrace_uninvoked_and_dirty_head_nested_refuse() {
    let dir = scratch::scratch("wp5334-rbrace-uninvoked-dirty-head");

    // 1. Unmatched closing `}` Fixed macros closing an aggregate initializer or
    //    struct definition without a terminating `;`.
    let rbrace_cases: &[(&str, &str)] = &[
        (
            "Fixed CLOSE_INIT 3 }",
            "\
namespace num {
#define CLOSE_INIT 3 }
int arr[] = { 1, 2,
CLOSE_INIT
#ifndef ALT
;
#endif
;
int tail();
}
",
        ),
        (
            "Fixed pure CLOSE_BRACE }",
            "\
namespace num {
#define CLOSE_BRACE }
int arr[] = { 1, 2,
CLOSE_BRACE
#ifndef ALT
;
#endif
;
int tail();
}
",
        ),
        (
            "Fixed SEMI_END ; }",
            "\
namespace num {
#define SEMI_END ; }
struct S { int x
SEMI_END
#ifndef ALT
;
#endif
;
int tail();
}
",
        ),
    ];
    for &(label, src) in rbrace_cases {
        let cut = before(src, ";\nint tail();");
        assert_refuses_cond_scope_all_modes(dir.as_ref(), &["-std=c++20"], src, cut, "num", label);
    }

    // 2. Un-invoked function-like boundary macro (`num_groups == 0`) in live
    //    text, both closed-bracket (`#undef`) and Fixed (no `#undef`).
    for (mode, undef_line) in [("closed_bracket", "#undef BI\n"), ("fixed", "")] {
        let src = format!(
            "\
namespace num {{
#define BI(n) inline int n() {{ return 0; }}
int BI
{undef_line}#ifndef ALT
;
#endif
;
int tail();
}}
"
        );
        let cut = before(&src, ";\nint tail();");
        assert_refuses_cond_scope_all_modes(
            dir.as_ref(),
            &["-std=c++20"],
            &src,
            cut,
            "num",
            &format!("un-invoked function-like BI ({mode})"),
        );
    }

    // 2b. Un-invoked Fixed function-like boundary macro inside a skipped header
    //     (exercises `scan_skipped_file`'s `num_groups != 1` guard).
    std::fs::write(dir.join("uninvoked_fn_macro.h"), "int BI\n").unwrap();
    let skipped_uninvoked = "\
namespace num {
#define BI(n) inline int n() { return 0; }
#ifdef SKIP_HDR
#include \"uninvoked_fn_macro.h\"
#endif
int tail();
}
";
    let cut_skipped = before(skipped_uninvoked, "int tail();");
    for compat in COMPATS {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++20", "-USKIP_HDR"],
            skipped_uninvoked,
            PpRecordScope::Full,
            |u| {
                let ns = u.ns("num");
                let res_tu = u.at(cut_skipped);
                assert!(
                    matches!(res_tu, Err(PlacementReason::ConditionalArmChangesScope { .. })),
                    "{compat} skipped-header un-invoked BI TU-wide must refuse with ConditionalArmChangesScope, got {res_tu:?}"
                );
                let res_sc = u.at_in(cut_skipped, ns);
                assert!(
                    matches!(res_sc, Err(PlacementReason::ConditionalArmChangesScope { .. })),
                    "{compat} skipped-header un-invoked BI scoped must refuse with ConditionalArmChangesScope, got {res_sc:?}"
                );
            },
        );
    }

    // 3. Nested `EndsAtBoundary` helper called after a non-empty head prefix
    //    (`auto n = [] INNER(,)`), both closed-bracket (`#undef`) and Fixed.
    for (mode, undef_lines) in [("closed_bracket", "#undef OUTER\n#undef INNER\n"), ("fixed", "")] {
        let src = format!(
            "\
namespace num {{
#define INNER(a, b) a b() {{ return 0; }}
#define OUTER(n) auto n = [] INNER(,)
OUTER(lam)
{undef_lines}#ifndef ALT
;
#endif
;
int tail();
}}
"
        );
        let cut = before(&src, ";\nint tail();");
        assert_refuses_cond_scope_all_modes(
            dir.as_ref(),
            &["-std=c++20"],
            &src,
            cut,
            "num",
            &format!("nested EndsAtBoundary after dirty head ({mode})"),
        );
    }

    // 4. Brace-carrying Fixed macro expanded inside a function-definition body
    //    block (`{ X }` / `{ X(q) }`) MUST fail closed (`NonBoundary`) on both
    //    closed-bracket (`#undef`) and Fixed (no `#undef`) paths.
    let nested_brace_macro_cases: &[(&str, &str)] = &[
        (
            "fn-like BI(n) with body brace macro X -> int q",
            "#define X } int q {\n#define BI(n) int n() { X }\nBI(va)\n",
        ),
        (
            "obj-like BI with body brace macro X -> int q",
            "#define X } int q {\n#define BI int fn() { X }\nBI\n",
        ),
        (
            "fn-like BI(n) with body brace macro X -> struct Q",
            "#define X } struct Q {\n#define BI(n) int n() { X }\nBI(va)\n",
        ),
        (
            "fn-like BI(n) with fn-like body brace macro X(a)",
            "#define X(a) } int a {\n#define BI(n) int n() { X(q) }\nBI(va)\n",
        ),
    ];
    for &(label, body) in nested_brace_macro_cases {
        for (mode, undef_line) in [("closed_bracket", "#undef BI\n"), ("fixed", "")] {
            let src = format!(
                "\
namespace num {{
{body}{undef_line}#ifndef ALT
;
#endif
;
int tail();
}}
"
            );
            let cut = before(&src, ";\nint tail();");
            assert_refuses_cond_scope_all_modes(
                dir.as_ref(),
                &["-std=c++20"],
                &src,
                cut,
                "num",
                &format!("{label} ({mode})"),
            );
        }
    }

    // 4b. Transitive brace-breaking wrappers (`#define CL ECL` / `#define ECL }`
    //     and `#define OP EOP` / `#define EOP {`) inside a `{ ... }` body have
    //     `breaks_b() == false` on `CL`/`OP` but `hot_a5 == true` via callee
    //     propagation; all 4 forms (Fixed, closed-bracket `#undef`, and live A6
    //     `#ifdef ALT2` function-like & object-like chains) MUST refuse with
    //     `ConditionalArmChangesScope` across `off`, `a6`, and `a5+a6`.
    let transitive_brace_cases: &[(&str, &str)] = &[
        (
            "transitive brace-breaker Fixed BI(n) (no undef)",
            "\
namespace num {
#define ECL }
#define EOP {
#define CL ECL
#define OP EOP
#define BI(n) inline int n() { return 0; CL auto q = [] OP return 0; }
BI(va)
#ifndef ALT
;
#endif
int tail();
}
",
        ),
        (
            "transitive brace-breaker closed-bracket BI(n) (with undef)",
            "\
namespace num {
#define ECL }
#define EOP {
#define CL ECL
#define OP EOP
#define BI(n) inline int n() { return 0; CL auto q = [] OP return 0; }
BI(va)
#undef BI
#ifndef ALT
;
#endif
int tail();
}
",
        ),
        (
            "transitive brace-breaker conditional fn-like BI(n)",
            "\
namespace num {
#define ECL }
#define EOP {
#define CL ECL
#define OP EOP
#ifdef ALT2
#define BI(n) int n;
#else
#define BI(n) inline int n() { return 0; CL auto q = [] OP return 0; }
#endif
BI(va)
#ifndef ALT
;
#endif
int tail();
}
",
        ),
        (
            "transitive brace-breaker conditional obj-like BI",
            "\
namespace num {
#define ECL }
#define EOP {
#define CL ECL
#define OP EOP
#ifdef ALT2
#define BI int va;
#else
#define BI inline int va() { return 0; CL auto q = [] OP return 0; }
#endif
BI
#ifndef ALT
;
#endif
int tail();
}
",
        ),
        (
            "rescan-formed brace-breaker call CF (0) / COP (0)",
            "\
namespace num {
#define F(x) }
#define OP(x) {
#define CF F
#define COP OP
#define BI(n) inline int n() { return 0; CF (0) auto q = [] COP (0) return 0; }
BI(va)
#ifndef ALT
;
#endif
int tail();
}
",
        ),
    ];
    for &(label, src) in transitive_brace_cases {
        let cut = before(src, "int tail();");
        assert_refuses_cond_scope_all_modes(dir.as_ref(), &["-std=c++20"], src, cut, "num", label);
    }

    // 4c. Mis-nested `(`/`{` and `)`/`}` inside a top-level `{ ... }` body
    //     (via `DROP({)`/`DROP(})`, `STR({)`/`STR(})`, `__VA_OPT__({)`/
    //     `__VA_OPT__(})`, and the A6 live-only fallback) MUST fail closed
    //     with `ConditionalArmChangesScope` across `off`, `a6`, and `a5+a6`.
    let misnested_body_cases: &[(&str, &str)] = &[
        (
            "mis-nested DROP({) / DROP(})",
            "\
namespace num {
#define DROP(x)
#define BO inline int f() { DROP({) return 0; } auto q = [] { DROP(}) return 0; }
BO
#ifndef ALT
;
#endif
int tail();
}
",
        ),
        (
            "mis-nested STR({) / STR(})",
            "\
namespace num {
#define STR(x) #x
#define BO inline int f() { (void)STR({); return 0; } auto q = [] { (void)STR(}); return 0; }
BO
#ifndef ALT
;
#endif
int tail();
}
",
        ),
        (
            "mis-nested __VA_OPT__({) / __VA_OPT__(})",
            "\
namespace num {
#define BO(...) inline int f() { __VA_OPT__({) return 0; } auto q = [] { __VA_OPT__(}) return 0; }
BO()
#ifndef ALT
;
#endif
int tail();
}
",
        ),
        (
            "mis-nested DROP({) / DROP(}) via A6 live-only fallback",
            "\
namespace num {
#define DROP(x)
#ifdef ALT2
#define BO int va;
#else
#define BO inline int f() { DROP({) return 0; } auto q = [] { DROP(}) return 0; }
#endif
BO
#ifndef ALT
;
#endif
int tail();
}
",
        ),
    ];
    for &(label, src) in misnested_body_cases {
        let cut = before(src, "int tail();");
        assert_refuses_cond_scope_all_modes(dir.as_ref(), &["-std=c++20"], src, cut, "num", label);
    }

    // Positive control: a function body with properly nested lambda/paren groups
    // (`([](int x) { return x; }(1))`) still certifies cleanly across a
    // conditional boundary.
    let nested_lambda_ok = "\
namespace num {
#define FN_LAM(name) inline int name() { return ([](int x) { return x; }(1)); }
FN_LAM(ok_fn)
#undef FN_LAM
#ifndef ALT
;
#endif
int tail();
}
";
    let cut_lam = before(nested_lambda_ok, "int tail();");
    for compat in COMPATS {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++20"],
            nested_lambda_ok,
            PpRecordScope::Full,
            |u| {
                let ns = u.ns("num");
                let ev_tu = u
                    .at_ev(cut_lam)
                    .unwrap_or_else(|e| panic!("nested_lambda_ok {compat} TU-wide: {e:?}"));
                assert_clean_cert(&ev_tu, compat, "nested_lambda_ok TU-wide");
                assert_eq!(ev_tu.placement.opening, ns);
                let ev_sc = u
                    .at_in_ev(cut_lam, ns)
                    .unwrap_or_else(|e| panic!("nested_lambda_ok {compat} scoped: {e:?}"));
                assert_clean_cert(&ev_sc, compat, "nested_lambda_ok scoped");
                assert_eq!(ev_sc.placement.opening, ns);
            },
        );
    }

    // 4d. An object-like macro directly followed by a `(` group in running text
    //     never establishes or preserves a declaration boundary (both live text
    //     and skipped-header walkers).
    let obj_followed_by_paren_live = "\
namespace num {
#define ID(x) x
#define BO inline int f() { return 0; ID
BO (} auto q = [] { return 0; })
#ifndef ALT
;
#endif
int tail();
}
";
    let cut_obj_live = before(obj_followed_by_paren_live, "int tail();");
    assert_refuses_cond_scope_all_modes(
        dir.as_ref(),
        &["-std=c++20"],
        obj_followed_by_paren_live,
        cut_obj_live,
        "num",
        "object-like BO followed by paren group in live text",
    );

    // Direct walker-isolation twins for both `analyze_instance` (inactive arm)
    // and `scan_skipped_file` (skipped header) across Transparent (`#define BO`)
    // and EndsAtBoundary (`#define BO ;`) object-like macros followed by `(1)`.
    for (label, macro_def, arm_body) in [
        ("analyze_instance transparent obj-like BO (1)", "#define BO", "BO (1)"),
        ("analyze_instance boundary obj-like BO (1)", "#define BO ;", "int broken\nBO (1)"),
    ] {
        let src = format!(
            "\
namespace num {{
{macro_def}
#ifdef ALT
{arm_body}
#endif
int tail();
}}
"
        );
        let cut = before(&src, "int tail();");
        for compat in COMPATS {
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++20", "-UALT"],
                &src,
                PpRecordScope::Full,
                |u| {
                    let ns = u.ns("num");
                    let res_tu = u.at(cut);
                    assert!(
                        matches!(res_tu, Err(PlacementReason::ConditionalArmChangesScope { .. })),
                        "{compat} {label} TU-wide must refuse with ConditionalArmChangesScope, got {res_tu:?}"
                    );
                    let res_sc = u.at_in(cut, ns);
                    assert!(
                        matches!(res_sc, Err(PlacementReason::ConditionalArmChangesScope { .. })),
                        "{compat} {label} scoped must refuse with ConditionalArmChangesScope, got {res_sc:?}"
                    );
                },
            );
        }
    }

    for (fname, label, macro_def, hdr_body) in [
        (
            "skipped_obj_paren_transparent.h",
            "scan_skipped_file transparent obj-like BO (1)",
            "#define BO",
            "BO (1)\n",
        ),
        (
            "skipped_obj_paren_boundary.h",
            "scan_skipped_file boundary obj-like BO (1)",
            "#define BO ;",
            "int broken\nBO (1)\n",
        ),
    ] {
        std::fs::write(dir.join(fname), hdr_body).unwrap();
        let src = format!(
            "\
namespace num {{
{macro_def}
#ifdef SKIP_HDR
#include \"{fname}\"
#endif
int tail();
}}
"
        );
        let cut = before(&src, "int tail();");
        for compat in COMPATS {
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++20", "-USKIP_HDR"],
                &src,
                PpRecordScope::Full,
                |u| {
                    let ns = u.ns("num");
                    let res_tu = u.at(cut);
                    assert!(
                        matches!(res_tu, Err(PlacementReason::ConditionalArmChangesScope { .. })),
                        "{compat} {label} TU-wide must refuse with ConditionalArmChangesScope, got {res_tu:?}"
                    );
                    let res_sc = u.at_in(cut, ns);
                    assert!(
                        matches!(res_sc, Err(PlacementReason::ConditionalArmChangesScope { .. })),
                        "{compat} {label} scoped must refuse with ConditionalArmChangesScope, got {res_sc:?}"
                    );
                },
            );
        }
    }

    // 5. Rule-B-clean macro expanding an unmatched `>` inside template `< ... >`
    //    brackets (`auto n() -> S<X> { return {}; }`) MUST fail closed
    //    (`NonBoundary`) across nested brackets, one-level closed brackets, and
    //    Fixed macros, while plain types (`S<int>`) and macro parameters
    //    (`S<T>`) keep certifying.
    let template_escape_cases: &[(&str, &str)] = &[
        (
            "nested OUTER->INNER with Fixed X inside S<X>",
            "\
namespace num {
template <class T> struct S {};
#define X int> { return {}; } auto q = [] () -> S<int
#define INNER(n) auto n() -> S<X> { return {}; }
#define OUTER(n) INNER(n)
OUTER(va)
#undef OUTER
#undef INNER
#ifndef ALT
;
#endif
;
int tail();
}
",
        ),
        (
            "nested OUTER->INNER with bracketed X inside S<X>",
            "\
namespace num {
template <class T> struct S {};
#define X int> { return {}; } auto q = [] () -> S<int
#define INNER(n) auto n() -> S<X> { return {}; }
#define OUTER(n) INNER(n)
OUTER(va)
#undef OUTER
#undef INNER
#undef X
#ifndef ALT
;
#endif
;
int tail();
}
",
        ),
        (
            "closed-bracket BI with bracketed X inside S<X>",
            "\
namespace num {
template <class T> struct S {};
#define X int> { return {}; } auto q = [] () -> S<int
#define BI(n) auto n() -> S<X> { return {}; }
BI(va)
#undef BI
#undef X
#ifndef ALT
;
#endif
;
int tail();
}
",
        ),
        (
            "fixed BI with Fixed X inside S<X>",
            "\
namespace num {
template <class T> struct S {};
#define X int> { return {}; } auto q = [] () -> S<int
#define BI(n) auto n() -> S<X> { return {}; }
BI(va)
#ifndef ALT
;
#endif
;
int tail();
}
",
        ),
    ];
    for &(label, src) in template_escape_cases {
        let cut = before(src, ";\nint tail();");
        assert_refuses_cond_scope_all_modes(dir.as_ref(), &["-std=c++20"], src, cut, "num", label);
    }

    // Positive controls: `S<int>` (non-macro type) and `S<T>` (macro parameter)
    // certify cleanly at compat 19 and 22 (TU-wide and scoped).
    let template_positive_cases: &[(&str, &str)] = &[
        (
            "positive S<int> closed-bracket BI",
            "\
namespace num {
template <class T> struct S {};
#define BI(n) auto n() -> S<int> { return {}; }
BI(va)
#undef BI
#ifndef ALT
;
#endif
;
int tail();
}
",
        ),
        (
            "positive S<T> parameter closed-bracket BI",
            "\
namespace num {
template <class T> struct S {};
#define BI(n, T) auto n() -> S<T> { return {}; }
BI(va, int)
#undef BI
#ifndef ALT
;
#endif
;
int tail();
}
",
        ),
    ];
    for compat in COMPATS {
        for &(label, src) in template_positive_cases {
            let cut = before(src, ";\nint tail();");
            with_front_end(dir.as_ref(), compat, &["-std=c++20"], src, PpRecordScope::Full, |u| {
                let ns = u.ns("num");
                let ev_tu =
                    u.at_ev(cut).unwrap_or_else(|e| panic!("{label} {compat} TU-wide: {e:?}"));
                assert_clean_cert(&ev_tu, compat, label);
                assert_eq!(ev_tu.placement.opening, ns);

                let ev_sc = u
                    .at_in_ev(cut, ns)
                    .unwrap_or_else(|e| panic!("{label} {compat} scoped: {e:?}"));
                assert_clean_cert(&ev_sc, compat, label);
                assert_eq!(ev_sc.placement.opening, ns);
            });
        }
    }
}

/// WP-5334: consecutive `SCALED_NUMBER_BOP` and `SCALED_NUMBER_COMPARE_TO`
/// invocations and their pre-`#undef` boundaries certify cleanly across every
/// inter-invocation gap cut at compat 19 and 22 (TU-wide and scoped).
#[test]
fn wp5334_scaled_number_gap_cuts_certify() {
    let dir = scratch::scratch("wp5334-scaled-number-gaps");
    let src = "\
namespace num {
template <class DigitsT> struct ScaledNumber {
  DigitsT v;
  constexpr ScaledNumber(DigitsT x = 0) : v(x) {}
  constexpr ScaledNumber &operator+=(const ScaledNumber &R) { v += R.v; return *this; }
  constexpr ScaledNumber &operator-=(const ScaledNumber &R) { v -= R.v; return *this; }
  constexpr ScaledNumber &operator*=(const ScaledNumber &R) { v *= R.v; return *this; }
  constexpr ScaledNumber &operator/=(const ScaledNumber &R) { v /= R.v; return *this; }
  constexpr int compareTo(unsigned long long R) const { return v < R ? -1 : (v > R ? 1 : 0); }
  constexpr int compareTo(long long R) const { return static_cast<long long>(v) < R ? -1 : 0; }
};

#define SCALED_NUMBER_BOP(op, base)                                            \\
  template <class DigitsT>                                                     \\
  ScaledNumber<DigitsT> operator op(const ScaledNumber<DigitsT> &L,            \\
                                    const ScaledNumber<DigitsT> &R) {          \\
    return ScaledNumber<DigitsT>(L) base R;                                    \\
  }
SCALED_NUMBER_BOP(+, += )
SCALED_NUMBER_BOP(-, -= )
SCALED_NUMBER_BOP(*, *= )
SCALED_NUMBER_BOP(/, /= )
#undef SCALED_NUMBER_BOP

#define SCALED_NUMBER_COMPARE_TO_TYPE(op, T1, T2)                              \\
  template <class DigitsT>                                                     \\
  bool operator op(const ScaledNumber<DigitsT> &L, T1 R) {                     \\
    return L.compareTo(T2(R)) op 0;                                            \\
  }                                                                            \\
  template <class DigitsT>                                                     \\
  bool operator op(T1 L, const ScaledNumber<DigitsT> &R) {                     \\
    return 0 op R.compareTo(T2(L));                                            \\
  }
#define SCALED_NUMBER_COMPARE_TO(op)                                           \\
  SCALED_NUMBER_COMPARE_TO_TYPE(op, unsigned long long, unsigned long long)    \\
  SCALED_NUMBER_COMPARE_TO_TYPE(op, unsigned int, unsigned long long)          \\
  SCALED_NUMBER_COMPARE_TO_TYPE(op, long long, long long)                      \\
  SCALED_NUMBER_COMPARE_TO_TYPE(op, int, long long)
SCALED_NUMBER_COMPARE_TO(< )
SCALED_NUMBER_COMPARE_TO(> )
SCALED_NUMBER_COMPARE_TO(== )
SCALED_NUMBER_COMPARE_TO(!= )
SCALED_NUMBER_COMPARE_TO(<= )
SCALED_NUMBER_COMPARE_TO(>= )
#undef SCALED_NUMBER_COMPARE_TO
#undef SCALED_NUMBER_COMPARE_TO_TYPE
int tail();
}
";
    let gap_anchors: &[(&str, &str)] = &[
        ("before BOP -", "SCALED_NUMBER_BOP(-, -= )"),
        ("before BOP *", "SCALED_NUMBER_BOP(*, *= )"),
        ("before BOP /", "SCALED_NUMBER_BOP(/, /= )"),
        ("before #undef BOP", "#undef SCALED_NUMBER_BOP"),
        ("before COMPARE_TO >", "SCALED_NUMBER_COMPARE_TO(> )"),
        ("before COMPARE_TO ==", "SCALED_NUMBER_COMPARE_TO(== )"),
        ("before COMPARE_TO !=", "SCALED_NUMBER_COMPARE_TO(!= )"),
        ("before COMPARE_TO <=", "SCALED_NUMBER_COMPARE_TO(<= )"),
        ("before COMPARE_TO >=", "SCALED_NUMBER_COMPARE_TO(>= )"),
        ("before #undef COMPARE_TO", "#undef SCALED_NUMBER_COMPARE_TO"),
    ];
    for compat in COMPATS {
        with_front_end(dir.as_ref(), compat, &["-std=c++20"], src, PpRecordScope::Full, |u| {
            let ns = u.ns("num");
            for &(label, anchor) in gap_anchors {
                let cut = before(src, anchor);
                let ev_tu = u
                    .at_ev(cut)
                    .unwrap_or_else(|e| panic!("scaled_gap {label} {compat} TU-wide: {e:?}"));
                assert_clean_cert(&ev_tu, compat, label);
                assert_eq!(ev_tu.placement.opening, ns);

                let ev_sc = u
                    .at_in_ev(cut, ns)
                    .unwrap_or_else(|e| panic!("scaled_gap {label} {compat} scoped: {e:?}"));
                assert_clean_cert(&ev_sc, compat, label);
                assert_eq!(ev_sc.placement.opening, ns);
            }
        });
    }
}
