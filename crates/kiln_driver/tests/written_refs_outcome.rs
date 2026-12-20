//! Substitution key outcome subset vs. attempt evidence tests (spec/ast.md
//! §18.14.12, WP-5479).
//!
//! Commit 1 baseline: pins today's mixed behavior where `subst_delegations`
//! combines produced sub-substitutions and candidate attempts, `SubstFail::child`
//! shifts when an attempt edge precedes the failing child, unresolved rows carry
//! candidate routes, and succeeded-deduction handoffs depend on memo order.

#![forbid(unsafe_code)]

mod scratch;

use std::fs;

use kiln_ast::written_refs::{PlaceIncomplete, SubstFail, SubstKind, SubstOutcome};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use scratch::scratch;

const COMMON_HDR: &str = r#"
namespace lib {
struct ostream {};
}
template <class T> T&& declval();
template <class...> using void_t = void;
namespace base_ns {
struct B {};
lib::ostream& operator<<(lib::ostream&, const B&);
int helper(const B&);
}
namespace new_root {
struct Other {};
lib::ostream& operator<<(lib::ostream&, const Other&);
template <class T>
auto operator<<(lib::ostream&, const T&) -> typename T::no_stream_tag;
int helper(const Other&);
template <class T>
auto helper(const T&) -> typename T::no_helper_tag;
}
"#;

fn parse_with_keys<T: Send>(
    name: &str,
    src: &str,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    let dir = scratch(name);
    let path = dir.join("unit.cpp");
    fs::write(&path, src).unwrap();
    let args = vec![
        "--target=aarch64-unknown-linux-gnu".to_owned(),
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        path.to_str().unwrap().to_owned(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = true;
    let report = run_front_end("kiln++", &args, opts, check).unwrap();
    assert_eq!(report.errors, 0, "{:?} in {name}", report.first_error);
    report.value.unwrap()
}

fn dump_of(name: &str, src: &str) -> String {
    parse_with_keys(name, src, |fe| fe.ast.written_refs.dump(fe.ast, fe.sm, fe.main_file))
}

fn assert_pure_rename_equal(case: &str, body_template: &str) {
    let pre = format!("{COMMON_HDR}{}", body_template.replace("{NS}", "old_root"));
    let ctrl = format!("{COMMON_HDR}{}", body_template.replace("{NS}", "ren_root"));
    let d_pre = dump_of(&format!("{case}_pre"), &pre);
    let d_ctrl = dump_of(&format!("{case}_ctrl"), &ctrl);
    assert_eq!(
        d_pre.replace("old_root", "ren_root"),
        d_ctrl,
        "pure-rename control must be 100% equal for {case}"
    );
}

fn delegation_count_for(name: &str, src: &str, kind: SubstKind, tmpl_name: &str) -> usize {
    parse_with_keys(name, src, |fe| {
        let wr = &fe.ast.written_refs;
        let matches: Vec<_> = wr
            .subst_keys()
            .filter(|(_, k)| {
                k.kind == kind
                    && fe.ast.decls.get(k.template).name().as_ident().is_some_and(|s| {
                        s.as_str(fe.ast.symbols()) == tmpl_name
                    })
            })
            .collect();
        assert_eq!(
            matches.len(),
            1,
            "expected exactly one {kind:?} key for {tmpl_name} in {name}, found {}",
            matches.len()
        );
        wr.subst_delegations(matches[0].0).len()
    })
}

fn partial_delegation_count_and_place(
    name: &str,
    src: &str,
    outcome: SubstOutcome,
) -> (usize, Option<PlaceIncomplete>) {
    parse_with_keys(name, src, |fe| {
        let wr = &fe.ast.written_refs;
        let (id, _) = wr
            .subst_keys()
            .find(|(_, k)| k.kind == SubstKind::PartialMatch && k.outcome == outcome)
            .expect("expected PartialMatch key");
        (wr.subst_delegations(id).len(), wr.subst_place_incomplete(id))
    })
}

/// Case 1: stream-printer shape (outer deduction fails, fallback chosen).
#[test]
fn baseline_1_stream_printer_outer_fails() {
    let body = r#"
namespace {NS} {
struct X {};
}
template <class T>
auto PrintValue(lib::ostream& os, const T& x) -> decltype(os << x, void());
void PrintValue(lib::ostream& os, ...);
void use(lib::ostream& os, {NS}::X x) {
    PrintValue(os, x);
}
"#;
    assert_pure_rename_equal("b1", body);
    let pre = format!("{COMMON_HDR}{}", body.replace("{NS}", "old_root"));
    let post = format!("{COMMON_HDR}{}", body.replace("{NS}", "new_root"));
    // Baseline: raw subst_delegations mixes attempt edge in post (0 -> 1).
    assert_eq!(delegation_count_for("b1_pre_n", &pre, SubstKind::Deduction, "PrintValue"), 0);
    assert_eq!(delegation_count_for("b1_post_n", &post, SubstKind::Deduction, "PrintValue"), 1);
}

/// Case 2: stream-printer variant where outer succeeds (imperfect match via base B).
#[test]
fn baseline_2_stream_printer_outer_succeeds() {
    let call_body = r#"
namespace {NS} {
struct X : base_ns::B {};
}
template <class T>
auto PrintValue(lib::ostream& os, const T& x) -> decltype(os << x, void());
void PrintValue(lib::ostream& os, ...);
void use(lib::ostream& os, {NS}::X x) {
    PrintValue(os, x);
}
"#;
    assert_pure_rename_equal("b2a", call_body);
    let pre_call = format!("{COMMON_HDR}{}", call_body.replace("{NS}", "old_root"));
    let post_call = format!("{COMMON_HDR}{}", call_body.replace("{NS}", "new_root"));
    // Succeeded call commits no Deduction key; post adds a failed operator<< attempt key.
    let pre_keys = parse_with_keys("b2a_pre_k", &pre_call, |fe| fe.ast.written_refs.subst_key_len());
    let post_keys =
        parse_with_keys("b2a_post_k", &post_call, |fe| fe.ast.written_refs.subst_key_len());
    assert_eq!(pre_keys, 0);
    assert_eq!(post_keys, 1);

    let keyed_body = r#"
namespace {NS} {
struct X : base_ns::B {};
}
template <class T>
using StreamOf = decltype(declval<lib::ostream&>() << declval<const T&>());
using R = StreamOf<{NS}::X>;
"#;
    assert_pure_rename_equal("b2b", keyed_body);
    let pre_keyed = format!("{COMMON_HDR}{}", keyed_body.replace("{NS}", "old_root"));
    let post_keyed = format!("{COMMON_HDR}{}", keyed_body.replace("{NS}", "new_root"));
    assert_eq!(delegation_count_for("b2b_pre_n", &pre_keyed, SubstKind::Alias, "StreamOf"), 0);
    assert_eq!(delegation_count_for("b2b_post_n", &post_keyed, SubstKind::Alias, "StreamOf"), 1);
}

/// Case 3: standalone failed deduction (0 <-> >=1 diagnostic shift) and
/// `SubstFail::child` index shift (`0 -> 1`).
#[test]
fn baseline_3_failed_deduction_and_child_index_shift() {
    let standalone = r#"
namespace {NS} {
struct X {};
}
template <class T>
auto probe(const T& x) -> decltype(helper(x));
int probe(...);
int use({NS}::X x) {
    return probe(x);
}
"#;
    assert_pure_rename_equal("b3a", standalone);
    let pre_s = format!("{COMMON_HDR}{}", standalone.replace("{NS}", "old_root"));
    let post_s = format!("{COMMON_HDR}{}", standalone.replace("{NS}", "new_root"));
    let pre_reason = parse_with_keys("b3a_pre_r", &pre_s, |fe| {
        let wr = &fe.ast.written_refs;
        let (id, _) = wr.subst_keys().next().unwrap();
        wr.subst_fail(id).unwrap().reason.spelling()
    });
    let post_reason = parse_with_keys("b3a_post_r", &post_s, |fe| {
        let wr = &fe.ast.written_refs;
        let (id, _) = wr
            .subst_keys()
            .find(|(_, k)| {
                fe.ast.decls.get(k.template).name().as_ident().is_some_and(|s| {
                    s.as_str(fe.ast.symbols()) == "probe"
                })
            })
            .unwrap();
        wr.subst_fail(id).unwrap().reason.spelling()
    });
    assert_eq!(pre_reason, "sema_undeclared_var_use");
    assert_eq!(post_reason, "sema_ovl_no_viable_function_in_call");

    let child_shift = r#"
namespace {NS} {
struct X : base_ns::B {};
}
template <class T> using BadAlias = typename T::missing_member;
template <class T>
auto probe2(const T& x) -> decltype(helper(x), BadAlias<T>{});
int probe2(...);
int use({NS}::X x) {
    return probe2(x);
}
"#;
    assert_pure_rename_equal("b3b", child_shift);
    let pre_c = format!("{COMMON_HDR}{}", child_shift.replace("{NS}", "old_root"));
    let post_c = format!("{COMMON_HDR}{}", child_shift.replace("{NS}", "new_root"));
    let fail_child_idx = |tag: &str, src: &str| {
        parse_with_keys(tag, src, |fe| {
            let wr = &fe.ast.written_refs;
            let (id, _) = wr
                .subst_keys()
                .find(|(_, k)| {
                    k.kind == SubstKind::Deduction
                        && fe.ast.decls.get(k.template).name().as_ident().is_some_and(|s| {
                            s.as_str(fe.ast.symbols()) == "probe2"
                        })
                })
                .unwrap();
            let f = wr.subst_fail(id).unwrap();
            assert_ne!(f.child, SubstFail::NO_CHILD);
            (f.child, wr.subst_delegations(id).len())
        })
    };
    // Baseline: SubstFail::child raw index shifts from 0 to 1 in post!
    assert_eq!(fail_child_idx("b3b_pre_f", &pre_c), (0, 1));
    assert_eq!(fail_child_idx("b3b_post_f", &post_c), (1, 2));
}

/// Case 4: partial-specialization match (matched AND failed), staying place-incomplete
/// through a type/NNS name.
#[test]
fn baseline_4_partial_match_matched_and_failed() {
    let matched = r#"
namespace {NS} {
struct X : base_ns::B {};
}
template <class T, class = void> struct HasStream { static constexpr bool value = false; };
template <class T>
struct HasStream<T, void_t<decltype(declval<lib::ostream&>() << declval<const T&>())>> {
    static constexpr bool value = true;
};
static_assert(HasStream<{NS}::X>::value);
"#;
    assert_pure_rename_equal("b4a", matched);
    let pre_m = format!("{COMMON_HDR}{}", matched.replace("{NS}", "old_root"));
    let post_m = format!("{COMMON_HDR}{}", matched.replace("{NS}", "new_root"));
    // `subst_delegations` includes the trivial `void_t` alias delegation (1 in pre, 2 in post).
    assert_eq!(
        partial_delegation_count_and_place("b4a_pre_n", &pre_m, SubstOutcome::Substituted),
        (1, Some(PlaceIncomplete::UnrecordedSelection))
    );
    assert_eq!(
        partial_delegation_count_and_place("b4a_post_n", &post_m, SubstOutcome::Substituted),
        (2, Some(PlaceIncomplete::UnrecordedSelection))
    );

    let failed = r#"
namespace {NS} {
struct X {};
}
template <class T, class = void> struct HasStream { static constexpr bool value = false; };
template <class T>
struct HasStream<T, void_t<decltype(declval<lib::ostream&>() << declval<const T&>())>> {
    static constexpr bool value = true;
};
static_assert(!HasStream<{NS}::X>::value);
"#;
    assert_pure_rename_equal("b4b", failed);
    let pre_f = format!("{COMMON_HDR}{}", failed.replace("{NS}", "old_root"));
    let post_f = format!("{COMMON_HDR}{}", failed.replace("{NS}", "new_root"));
    assert_eq!(
        partial_delegation_count_and_place("b4b_pre_n", &pre_f, SubstOutcome::Failed),
        (0, Some(PlaceIncomplete::UnrecordedSelection))
    );
    assert_eq!(
        partial_delegation_count_and_place("b4b_post_n", &post_f, SubstOutcome::Failed),
        (1, Some(PlaceIncomplete::UnrecordedSelection))
    );
}

/// Case 5: alias template (succeeded AND failed).
#[test]
fn baseline_5_alias_template() {
    let ok = r#"
namespace {NS} {
struct X : base_ns::B {};
}
template <class T>
using StreamRes = decltype(declval<lib::ostream&>() << declval<const T&>());
void use(StreamRes<{NS}::X>);
"#;
    assert_pure_rename_equal("b5a", ok);
    let pre_ok = format!("{COMMON_HDR}{}", ok.replace("{NS}", "old_root"));
    let post_ok = format!("{COMMON_HDR}{}", ok.replace("{NS}", "new_root"));
    assert_eq!(delegation_count_for("b5a_pre_n", &pre_ok, SubstKind::Alias, "StreamRes"), 0);
    assert_eq!(delegation_count_for("b5a_post_n", &post_ok, SubstKind::Alias, "StreamRes"), 1);

    let fail = r#"
namespace {NS} {
struct X {};
}
template <class T>
using StreamRes = decltype(declval<lib::ostream&>() << declval<const T&>());
template <class T> int check(StreamRes<T>*);
template <class T> int check(...);
int v = check<{NS}::X>(0);
"#;
    assert_pure_rename_equal("b5b", fail);
    let pre_fail = format!("{COMMON_HDR}{}", fail.replace("{NS}", "old_root"));
    let post_fail = format!("{COMMON_HDR}{}", fail.replace("{NS}", "new_root"));
    assert_eq!(delegation_count_for("b5b_pre_n", &pre_fail, SubstKind::Alias, "StreamRes"), 0);
    assert_eq!(delegation_count_for("b5b_post_n", &post_fail, SubstKind::Alias, "StreamRes"), 1);
}

/// Case 6: default template arguments of class, variable, and alias templates.
#[test]
fn baseline_6_default_template_args() {
    let cases = [
        (
            "b6a_ok",
            "ClassDef",
            r#"
namespace {NS} { struct X : base_ns::B {}; }
template <class T, class R = decltype(declval<lib::ostream&>() << declval<const T&>())>
struct ClassDef { using type = R; };
ClassDef<{NS}::X> cd;
"#,
        ),
        (
            "b6a_fail",
            "ClassDef",
            r#"
namespace {NS} { struct X {}; }
template <class T, class R = decltype(declval<lib::ostream&>() << declval<const T&>())>
struct ClassDef { using type = R; };
template <class T> int check(ClassDef<T>*);
template <class T> int check(...);
int v = check<{NS}::X>(0);
"#,
        ),
        (
            "b6b_ok",
            "VarDef",
            r#"
namespace {NS} { struct X : base_ns::B {}; }
template <class T, class R = decltype(declval<lib::ostream&>() << declval<const T&>())>
constexpr int VarDef = 1;
static_assert(VarDef<{NS}::X> == 1);
"#,
        ),
        (
            "b6b_fail",
            "VarDef",
            r#"
namespace {NS} { struct X {}; }
template <class T, class R = decltype(declval<lib::ostream&>() << declval<const T&>())>
constexpr int VarDef = 1;
template <class T> auto check(int) -> decltype(VarDef<T>);
template <class T> int check(...);
int v = check<{NS}::X>(0);
"#,
        ),
        (
            "b6c_ok",
            "AliasDef",
            r#"
namespace {NS} { struct X : base_ns::B {}; }
template <class T, class R = decltype(declval<lib::ostream&>() << declval<const T&>())>
using AliasDef = R;
void use(AliasDef<{NS}::X>);
"#,
        ),
        (
            "b6c_fail",
            "AliasDef",
            r#"
namespace {NS} { struct X {}; }
template <class T, class R = decltype(declval<lib::ostream&>() << declval<const T&>())>
using AliasDef = R;
template <class T> int check(AliasDef<T>*);
template <class T> int check(...);
int v = check<{NS}::X>(0);
"#,
        ),
    ];
    for (tag, tmpl, body) in cases {
        assert_pure_rename_equal(tag, body);
        let pre = format!("{COMMON_HDR}{}", body.replace("{NS}", "old_root"));
        let post = format!("{COMMON_HDR}{}", body.replace("{NS}", "new_root"));
        assert_eq!(delegation_count_for(&format!("{tag}_pre"), &pre, SubstKind::DefaultArg, tmpl), 0);
        assert_eq!(
            delegation_count_for(&format!("{tag}_post"), &post, SubstKind::DefaultArg, tmpl),
            1
        );
    }
}

/// Case 7: default function argument (template AND non-template).
#[test]
fn baseline_7_default_function_arg() {
    let templ = r#"
namespace {NS} { struct X : base_ns::B {}; }
template <class T>
int fn_def(const T& x, int k = helper(T{})) { return k; }
int use({NS}::X x) { return fn_def(x); }
"#;
    assert_pure_rename_equal("b7a", templ);
    let pre_t = format!("{COMMON_HDR}{}", templ.replace("{NS}", "old_root"));
    let post_t = format!("{COMMON_HDR}{}", templ.replace("{NS}", "new_root"));
    assert_eq!(parse_with_keys("b7a_pre_k", &pre_t, |fe| fe.ast.written_refs.subst_key_len()), 0);
    assert_eq!(parse_with_keys("b7a_post_k", &post_t, |fe| fe.ast.written_refs.subst_key_len()), 1);

    let nontempl = r#"
namespace {NS} { struct X : base_ns::B {}; }
int fn_def(const {NS}::X& x, int k = helper({NS}::X{})) { return k; }
int use({NS}::X x) { return fn_def(x); }
"#;
    assert_pure_rename_equal("b7b", nontempl);
    let pre_n = format!("{COMMON_HDR}{}", nontempl.replace("{NS}", "old_root"));
    let post_n = format!("{COMMON_HDR}{}", nontempl.replace("{NS}", "new_root"));
    assert_eq!(parse_with_keys("b7b_pre_k", &pre_n, |fe| fe.ast.written_refs.subst_key_len()), 0);
    assert_eq!(parse_with_keys("b7b_post_k", &post_n, |fe| fe.ast.written_refs.subst_key_len()), 1);
}

/// Case 8: satisfaction check (satisfied AND unsatisfied).
#[test]
fn baseline_8_satisfaction() {
    let sat = r#"
namespace {NS} { struct X : base_ns::B {}; }
template <class T>
concept Streamable = requires(lib::ostream& os, const T& x) { os << x; };
static_assert(Streamable<{NS}::X>);
"#;
    assert_pure_rename_equal("b8a", sat);
    let pre_s = format!("{COMMON_HDR}{}", sat.replace("{NS}", "old_root"));
    let post_s = format!("{COMMON_HDR}{}", sat.replace("{NS}", "new_root"));
    assert_eq!(delegation_count_for("b8a_pre_n", &pre_s, SubstKind::Satisfaction, "Streamable"), 0);
    assert_eq!(delegation_count_for("b8a_post_n", &post_s, SubstKind::Satisfaction, "Streamable"), 1);

    let unsat = r#"
namespace {NS} { struct X {}; }
template <class T>
concept Streamable = requires(lib::ostream& os, const T& x) { os << x; };
static_assert(!Streamable<{NS}::X>);
"#;
    assert_pure_rename_equal("b8b", unsat);
    let pre_u = format!("{COMMON_HDR}{}", unsat.replace("{NS}", "old_root"));
    let post_u = format!("{COMMON_HDR}{}", unsat.replace("{NS}", "new_root"));
    assert_eq!(delegation_count_for("b8b_pre_n", &pre_u, SubstKind::Satisfaction, "Streamable"), 0);
    assert_eq!(delegation_count_for("b8b_post_n", &post_u, SubstKind::Satisfaction, "Streamable"), 1);
}

/// Case 9: clean CTAD deduction guide selection (succeeds AND fails -> fallback).
#[test]
fn baseline_9_ctad() {
    let ok = r#"
namespace {NS} { struct X : base_ns::B {}; }
template <class T> struct Box { Box(const {NS}::X&) {} };
template <class T>
Box(const T&) -> Box<decltype(declval<lib::ostream&>() << declval<const T&>())>;
void use({NS}::X x) { Box b(x); (void)b; }
"#;
    assert_pure_rename_equal("b9a", ok);
    let pre_ok = format!("{COMMON_HDR}{}", ok.replace("{NS}", "old_root"));
    let post_ok = format!("{COMMON_HDR}{}", ok.replace("{NS}", "new_root"));
    assert_eq!(parse_with_keys("b9a_pre_k", &pre_ok, |fe| fe.ast.written_refs.subst_key_len()), 0);
    assert_eq!(parse_with_keys("b9a_post_k", &post_ok, |fe| fe.ast.written_refs.subst_key_len()), 1);

    let fail = r#"
namespace {NS} { struct X {}; }
template <class T> struct Box { Box(const {NS}::X&) {} };
template <class T>
Box(const T&) -> Box<decltype(declval<lib::ostream&>() << declval<const T&>())>;
Box(const {NS}::X&) -> Box<int>;
void use({NS}::X x) { Box b(x); (void)b; }
"#;
    assert_pure_rename_equal("b9b", fail);
    let pre_f = format!("{COMMON_HDR}{}", fail.replace("{NS}", "old_root"));
    let post_f = format!("{COMMON_HDR}{}", fail.replace("{NS}", "new_root"));
    let guide_delegs = |tag: &str, src: &str| {
        parse_with_keys(tag, src, |fe| {
            let wr = &fe.ast.written_refs;
            let (id, _) = wr
                .subst_keys()
                .find(|(_, k)| {
                    k.kind == SubstKind::Deduction
                        && fe.ast.decls.get(k.template).name().kind()
                            == kiln_ast::names::DeclNameKind::DeductionGuide
                })
                .unwrap();
            wr.subst_delegations(id).len()
        })
    };
    assert_eq!(guide_delegs("b9b_pre_n", &pre_f), 0);
    assert_eq!(guide_delegs("b9b_post_n", &post_f), 1);
}

/// Hard case: cold vs warm `Outer<X>` memo order for succeeded-deduction handoffs,
/// and losing viable candidate leaking an `Alias` delegation into raw `subst_delegations`.
#[test]
fn baseline_hard_cold_vs_warm_and_losing_viable_candidate() {
    let base = r#"
template <class T> T&& declval();
struct X { using win_t = int; using lose_t = int; };
template <class T> using WinAlias = typename T::win_t;
template <class T> using LoseAlias = typename T::lose_t;
template <class T> auto f(const T&, int) -> WinAlias<T>;
template <class T> auto f(const T&, double) -> LoseAlias<T>;
template <class T> using Outer = decltype(f(declval<const T&>(), 0));
"#;
    let cold = format!("{base}\nusing R = Outer<X>;\nvoid warm_after(X x) {{ f(x, 0); }}\n");
    let warm = format!("{base}\nvoid warm_before(X x) {{ f(x, 0); }}\nusing R = Outer<X>;\n");
    // Baseline: raw subst_delegations differs cold (2) vs warm (0)!
    assert_eq!(delegation_count_for("hard_cold", &cold, SubstKind::Alias, "Outer"), 2);
    assert_eq!(delegation_count_for("hard_warm", &warm, SubstKind::Alias, "Outer"), 0);
}
