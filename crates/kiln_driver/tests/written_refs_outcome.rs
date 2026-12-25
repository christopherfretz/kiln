//! Substitution key outcome subset vs. attempt evidence tests (spec/ast.md
//! §18.14.12, WP-5479).
//!
//! Pins cross-image `Eq + Ord` equality of `SubstKeyOutcome` across all 9
//! keyed substitution kinds, `NoViableCallee` coalescing in both 0 <-> >=1
//! directions (with `fail_diagnostic` evidence), `OutcomeDecl` namespace
//! identity (unnamed, inline, nested-inline, reopened), memo-order invariance
//! (cold vs. warm), PCH snapshot and BMI module image round-trips, and all
//! delegation writer sites.

#![forbid(unsafe_code)]

mod scratch;

use std::cmp::Ordering;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::{
    DelegationRole, KeyOutcomeMembership, OutcomeDecl, OutcomeFail, OutcomeFailReason,
    OutcomeResolution, OutcomeRootSlot, OutcomeRoute, OutcomeRouteKind, OutcomeRouteStep,
    OutcomeRoutes, OutcomeRow, PlaceIncomplete, RefRole, SelectionPlace, SkipReason,
    SubstKeyIdentity, SubstKeyOutcome, SubstKeyOwner, SubstKind, SubstOutcome,
};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_source::Span;
use scratch::scratch;

const COMMON_HDR: &str = r"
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
";

fn kiln_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_kiln"))
}

fn parse_with_keys_args<T: Send>(
    name: &str,
    src: &str,
    extra_args: &[String],
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    let dir = scratch(name);
    let path = dir.join("unit.cpp");
    fs::write(&path, src).unwrap();
    let mut args = vec![
        "--target=aarch64-unknown-linux-gnu".to_owned(),
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
    ];
    args.extend_from_slice(extra_args);
    args.push(path.to_str().unwrap().to_owned());
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = true;
    let report = run_front_end("kiln++", &args, opts, check).unwrap();
    assert_eq!(report.errors, 0, "{:?} in {name}", report.first_error);
    report.value.unwrap()
}

fn parse_with_keys<T: Send>(
    name: &str,
    src: &str,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    parse_with_keys_args(name, src, &[], check)
}

fn parse_with_keys_expect_errors<T: Send>(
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
    assert!(report.errors > 0, "expected at least one error in {name}");
    report.value.unwrap()
}

fn dump_of(name: &str, src: &str) -> String {
    parse_with_keys(name, src, |fe| fe.ast.written_refs.dump(fe.ast, fe.sm, fe.main_file))
}

fn rename_str(s: &str, from: &str, to: &str) -> String {
    s.replace(from, to)
}

fn rename_key_id(id: &SubstKeyIdentity, from: &str, to: &str) -> SubstKeyIdentity {
    let mut out = id.clone();
    out.header = rename_str(&out.header, from, to);
    out
}

fn rename_decl(d: &OutcomeDecl, from: &str, to: &str) -> OutcomeDecl {
    let mut out = d.clone();
    out.name = rename_str(&out.name, from, to);
    out
}

fn rename_step(s: &OutcomeRouteStep, from: &str, to: &str) -> OutcomeRouteStep {
    match s {
        OutcomeRouteStep::Udir { target, pos } => {
            let mut out = s.clone();
            if let OutcomeRouteStep::Udir { target: t, pos: p } = &mut out {
                *t = target.as_ref().map(|d| rename_decl(d, from, to));
                *p = pos.clone();
            }
            out
        }
        OutcomeRouteStep::Inline(d) => {
            let mut out = s.clone();
            if let OutcomeRouteStep::Inline(ns) = &mut out {
                *ns = rename_decl(d, from, to);
            }
            out
        }
        OutcomeRouteStep::AnonRecord(d) => {
            let mut out = s.clone();
            if let OutcomeRouteStep::AnonRecord(rec) = &mut out {
                *rec = rename_decl(d, from, to);
            }
            out
        }
        _ => s.clone(),
    }
}

fn rename_route(r: &OutcomeRoute, from: &str, to: &str) -> OutcomeRoute {
    let mut out = r.clone();
    out.found = rename_decl(&out.found, from, to);
    match &mut out.kind {
        OutcomeRouteKind::Ordinary { scope, udir, steps } => {
            *scope = rename_decl(scope, from, to);
            *udir = udir.iter().map(|s| rename_step(s, from, to)).collect();
            *steps = steps.iter().map(|s| rename_step(s, from, to)).collect();
        }
        OutcomeRouteKind::AdlNamespace { ns } => *ns = rename_decl(ns, from, to),
        OutcomeRouteKind::AdlFriend { class } | OutcomeRouteKind::Member { class } => {
            *class = rename_decl(class, from, to);
        }
        OutcomeRouteKind::Qualified { ns, steps } => {
            *ns = rename_decl(ns, from, to);
            *steps = steps.iter().map(|s| rename_step(s, from, to)).collect();
        }
        _ => {}
    }
    out
}

fn rename_row(row: &OutcomeRow, from: &str, to: &str) -> OutcomeRow {
    let mut out = row.clone();
    if let OutcomeResolution::Entity(d) = &mut out.resolution {
        *d = rename_decl(d, from, to);
    }
    out.found = out.found.as_ref().map(|d| rename_decl(d, from, to));
    out.naming_class = out.naming_class.as_ref().map(|d| rename_decl(d, from, to));
    if let Some(OutcomeRoutes::Selected(rs)) = &mut out.routes {
        *rs = rs.iter().map(|r| rename_route(r, from, to)).collect();
        rs.sort();
        rs.dedup();
    }
    out
}

fn rename_outcome(o: &SubstKeyOutcome, from: &str, to: &str) -> SubstKeyOutcome {
    let mut out = o.clone();
    out.identity = rename_key_id(&out.identity, from, to);
    out.converted_args = rename_str(&out.converted_args, from, to);
    out.deduced_args = out.deduced_args.as_ref().map(|s| rename_str(s, from, to));
    for slot in &mut out.root {
        match slot {
            OutcomeRootSlot::Args(s) | OutcomeRootSlot::Type(s) | OutcomeRootSlot::Expr(s) => {
                *s = rename_str(s, from, to);
            }
            _ => {}
        }
    }
    if let Some(OutcomeFail { child, .. }) = &mut out.fail {
        *child = child.as_ref().map(|c| rename_key_id(c, from, to));
    }
    out.rows = out.rows.iter().map(|r| rename_row(r, from, to)).collect();
    out.rows.sort();
    out.rows.dedup();
    out.produced_delegations =
        out.produced_delegations.iter().map(|d| rename_key_id(d, from, to)).collect();
    out.produced_delegations.sort();
    out.produced_delegations.dedup();
    out
}

fn assert_outcome_eq(label: &str, a: &SubstKeyOutcome, b: &SubstKeyOutcome) {
    assert_eq!(a, b, "SubstKeyOutcome Eq mismatch for {label}");
    assert_eq!(a.cmp(b), Ordering::Equal, "SubstKeyOutcome Ord mismatch for {label}");
}

fn assert_pure_rename_equal(case: &str, body_template: &str) {
    let pre = format!("{COMMON_HDR}{}", body_template.replace("{NS}", "old_root"));
    let ctrl = format!("{COMMON_HDR}{}", body_template.replace("{NS}", "ren_root"));
    let d_pre = dump_of(&format!("{case}_pre_dump"), &pre);
    let d_ctrl = dump_of(&format!("{case}_ctrl_dump"), &ctrl);
    assert_eq!(
        d_pre.replace("old_root", "ren_root"),
        d_ctrl,
        "pure-rename control dump must be 100% equal for {case}"
    );
    let o_pre = all_outcomes(&format!("{case}_pre_o"), &pre);
    let o_ctrl = all_outcomes(&format!("{case}_ctrl_o"), &ctrl);
    let mut o_pre_ren: Vec<_> =
        o_pre.iter().map(|o| rename_outcome(o, "old_root", "ren_root")).collect();
    o_pre_ren.sort();
    assert_eq!(o_pre_ren, o_ctrl, "pure-rename control outcomes must be 100% equal for {case}");
}

fn all_outcomes(name: &str, src: &str) -> Vec<SubstKeyOutcome> {
    parse_with_keys(name, src, |fe| {
        let wr = &fe.ast.written_refs;
        let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
        let mut outs: Vec<_> = wr
            .subst_keys()
            .map(|(id, _)| {
                let via_ctx = ctx.key_outcome(id);
                let single = wr.subst_key_outcome(id, fe.ast, fe.sm, fe.main_file);
                assert_eq!(via_ctx, single, "context vs single-key outcome mismatch");
                via_ctx
            })
            .collect();
        outs.sort();
        outs
    })
}

struct KeySnapshot {
    outcome: SubstKeyOutcome,
    raw_delegations: usize,
    attempts: Vec<SubstKeyIdentity>,
    fail_diag: Option<&'static str>,
    fail_child_raw: Option<u16>,
    place_incomplete: Option<PlaceIncomplete>,
}

fn key_snapshot_for(name: &str, src: &str, kind: SubstKind, tmpl_name: &str) -> KeySnapshot {
    parse_with_keys(name, src, |fe| {
        let wr = &fe.ast.written_refs;
        let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
        let matches: Vec<_> = wr
            .subst_keys()
            .filter(|(_, k)| {
                k.kind == kind
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == tmpl_name)
            })
            .collect();
        assert_eq!(
            matches.len(),
            1,
            "expected exactly one {kind:?} key for {tmpl_name} in {name}, found {}",
            matches.len()
        );
        let id = matches[0].0;
        KeySnapshot {
            outcome: ctx.key_outcome(id),
            raw_delegations: wr.subst_delegations(id).len(),
            attempts: ctx.key_attempts(id),
            fail_diag: ctx.fail_diagnostic(id),
            fail_child_raw: wr.subst_fail(id).map(|f| f.child),
            place_incomplete: wr.subst_place_incomplete(id),
        }
    })
}

fn partial_snapshot(name: &str, src: &str, outcome: SubstOutcome) -> KeySnapshot {
    parse_with_keys(name, src, |fe| {
        let wr = &fe.ast.written_refs;
        let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
        let (id, _) = wr
            .subst_keys()
            .find(|(_, k)| k.kind == SubstKind::PartialMatch && k.outcome == outcome)
            .expect("expected PartialMatch key");
        KeySnapshot {
            outcome: ctx.key_outcome(id),
            raw_delegations: wr.subst_delegations(id).len(),
            attempts: ctx.key_attempts(id),
            fail_diag: ctx.fail_diagnostic(id),
            fail_child_raw: wr.subst_fail(id).map(|f| f.child),
            place_incomplete: wr.subst_place_incomplete(id),
        }
    })
}

/// Canonical outcome of record for a succeeded function-template deduction:
/// the selecting call row's resolved specialization `entity` (§18.14.12).
fn selected_call_entity(name: &str, src: &str, callee: &str) -> OutcomeDecl {
    parse_with_keys(name, src, |fe| {
        let wr = &fe.ast.written_refs;
        let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
        let (_, r) = wr
            .iter()
            .find(|(_, r)| {
                r.role == RefRole::Expr
                    && r.entity.is_some()
                    && fe.sm.span_text(r.range) == Some(callee)
            })
            .unwrap_or_else(|| panic!("no resolved call row for '{callee}' in {name}"));
        ctx.outcome_decl(r.entity.unwrap())
    })
}

/// Case 1: stream-printer shape (outer deduction fails, fallback chosen).
#[test]
fn outcome_1_stream_printer_outer_fails() {
    let body = r"
namespace {NS} {
struct X {};
}
template <class T>
auto PrintValue(lib::ostream& os, const T& x) -> decltype(os << x, void());
void PrintValue(lib::ostream& os, ...);
void use(lib::ostream& os, {NS}::X x) {
    PrintValue(os, x);
}
";
    assert_pure_rename_equal("o1", body);
    let pre = format!("{COMMON_HDR}{}", body.replace("{NS}", "old_root"));
    let post = format!("{COMMON_HDR}{}", body.replace("{NS}", "new_root"));
    let s_pre = key_snapshot_for("o1_pre", &pre, SubstKind::Deduction, "PrintValue");
    let s_post = key_snapshot_for("o1_post", &post, SubstKind::Deduction, "PrintValue");
    // Raw delegations differ (0 vs 1), but SubstKeyOutcome is 100% equal!
    assert_eq!(s_pre.raw_delegations, 0);
    assert_eq!(s_post.raw_delegations, 1);
    assert_eq!(s_pre.attempts.len(), 0);
    assert_eq!(s_post.attempts.len(), 1);
    assert_outcome_eq(
        "case1",
        &rename_outcome(&s_pre.outcome, "old_root", "new_root"),
        &s_post.outcome,
    );
}

/// Case 2: stream-printer variant where outer succeeds (imperfect match via base B).
#[test]
fn outcome_2_stream_printer_outer_succeeds() {
    let call_body = r"
namespace {NS} {
struct X : base_ns::B {};
}
template <class T>
auto PrintValue(lib::ostream& os, const T& x) -> decltype(os << x, void());
void PrintValue(lib::ostream& os, ...);
void use(lib::ostream& os, {NS}::X x) {
    PrintValue(os, x);
}
";
    assert_pure_rename_equal("o2a", call_body);
    let pre_call = format!("{COMMON_HDR}{}", call_body.replace("{NS}", "old_root"));
    let post_call = format!("{COMMON_HDR}{}", call_body.replace("{NS}", "new_root"));
    // Outcome of record for succeeded function template deduction is the
    // selecting call row's resolved specialization entity.
    let e_pre = selected_call_entity("o2a_pre", &pre_call, "PrintValue");
    let e_post = selected_call_entity("o2a_post", &post_call, "PrintValue");
    assert_eq!(rename_decl(&e_pre, "old_root", "new_root"), e_post);

    let keyed_body = r"
namespace {NS} {
struct X : base_ns::B {};
}
template <class T>
using StreamOf = decltype(declval<lib::ostream&>() << declval<const T&>());
using R = StreamOf<{NS}::X>;
";
    assert_pure_rename_equal("o2b", keyed_body);
    let pre_keyed = format!("{COMMON_HDR}{}", keyed_body.replace("{NS}", "old_root"));
    let post_keyed = format!("{COMMON_HDR}{}", keyed_body.replace("{NS}", "new_root"));
    let s_pre = key_snapshot_for("o2b_pre", &pre_keyed, SubstKind::Alias, "StreamOf");
    let s_post = key_snapshot_for("o2b_post", &post_keyed, SubstKind::Alias, "StreamOf");
    assert_eq!(s_pre.attempts.len(), 0);
    assert_eq!(s_post.attempts.len(), 1);
    assert_outcome_eq(
        "case2b",
        &rename_outcome(&s_pre.outcome, "old_root", "new_root"),
        &s_post.outcome,
    );
}

/// Case 3: failed deduction with `NoViableCallee` in BOTH 0 -> >=1 AND >=1 -> 0
/// directions (plus call-operator analogue) and `SubstFail::child` index shift
/// (`0 -> 1`) resolved by identity.
#[test]
fn outcome_3_failed_deduction_no_viable_callee_both_directions_and_child_identity() {
    // 3a: 0 -> >=1 (pre has 0 candidates, post has >=1 non-viable ADL candidate)
    // AND >=1 -> 0 (reversed: pre has >=1, post has 0).
    let standalone = r"
namespace {NS} {
struct X {};
}
template <class T>
auto probe(const T& x) -> decltype(helper(x));
int probe(...);
int use({NS}::X x) {
    return probe(x);
}
";
    assert_pure_rename_equal("o3a", standalone);
    let zero_src = format!("{COMMON_HDR}{}", standalone.replace("{NS}", "old_root"));
    let one_src = format!("{COMMON_HDR}{}", standalone.replace("{NS}", "new_root"));
    let s_zero = key_snapshot_for("o3a_zero", &zero_src, SubstKind::Deduction, "probe");
    let s_one = key_snapshot_for("o3a_one", &one_src, SubstKind::Deduction, "probe");
    // Exact diagnostic spellings differ and remain readable as evidence:
    assert_eq!(s_zero.fail_diag, Some("sema_undeclared_var_use"));
    assert_eq!(s_one.fail_diag, Some("sema_ovl_no_viable_function_in_call"));
    // Coarse fail reason collapses both to NoViableCallee:
    assert_eq!(s_zero.outcome.fail.as_ref().unwrap().reason, OutcomeFailReason::NoViableCallee);
    assert_eq!(s_one.outcome.fail.as_ref().unwrap().reason, OutcomeFailReason::NoViableCallee);
    // Direction 1 (0 -> >=1) AND Direction 2 (>=1 -> 0) both compare EQUAL!
    let zero_as_new = rename_outcome(&s_zero.outcome, "old_root", "new_root");
    let one_as_old = rename_outcome(&s_one.outcome, "new_root", "old_root");
    assert_outcome_eq("case3a_0_to_1", &zero_as_new, &s_one.outcome);
    assert_outcome_eq("case3a_1_to_0", &one_as_old, &s_zero.outcome);

    // 3a-op: call operator 0 vs >=1 non-viable candidates also coalesce to NoViableCallee.
    let call_op_zero = r"
struct X {};
template <class T> auto invoke(T x) -> decltype(x(1));
void invoke(...);
void u(X x) { invoke(x); }
";
    let call_op_one = r"
struct X { void operator()(int, int); };
template <class T> auto invoke(T x) -> decltype(x(1));
void invoke(...);
void u(X x) { invoke(x); }
";
    let op0 = key_snapshot_for("o3op_0", call_op_zero, SubstKind::Deduction, "invoke");
    let op1 = key_snapshot_for("o3op_1", call_op_one, SubstKind::Deduction, "invoke");
    assert_eq!(op0.fail_diag, Some("sema_no_call_operator"));
    assert_eq!(op1.fail_diag, Some("sema_ovl_no_viable_object_call"));
    assert_eq!(op0.outcome.fail.as_ref().unwrap().reason, OutcomeFailReason::NoViableCallee);
    assert_eq!(op1.outcome.fail.as_ref().unwrap().reason, OutcomeFailReason::NoViableCallee);
    assert_outcome_eq("case3a_call_op", &op0.outcome, &op1.outcome);

    // 3b: SubstFail::child index shifts 0 -> 1, but OutcomeFail::child and
    // SubstKeyOutcome are 100% equal!
    let child_shift = r"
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
";
    assert_pure_rename_equal("o3b", child_shift);
    let pre_c = format!("{COMMON_HDR}{}", child_shift.replace("{NS}", "old_root"));
    let post_c = format!("{COMMON_HDR}{}", child_shift.replace("{NS}", "new_root"));
    let sc_pre = key_snapshot_for("o3b_pre", &pre_c, SubstKind::Deduction, "probe2");
    let sc_post = key_snapshot_for("o3b_post", &post_c, SubstKind::Deduction, "probe2");
    assert_eq!(sc_pre.fail_child_raw, Some(0));
    assert_eq!(sc_post.fail_child_raw, Some(1));
    assert_eq!(sc_pre.attempts.len(), 0);
    assert_eq!(sc_post.attempts.len(), 1);
    assert_eq!(sc_pre.outcome.produced_delegations.len(), 1);
    assert_eq!(sc_post.outcome.produced_delegations.len(), 1);
    assert_outcome_eq(
        "case3b_child_shift",
        &rename_outcome(&sc_pre.outcome, "old_root", "new_root"),
        &sc_post.outcome,
    );
}

/// Case 4: partial-specialization match (matched AND failed), staying
/// place-incomplete through a type/NNS name.
#[test]
fn outcome_4_partial_match_matched_and_failed() {
    let matched = r"
namespace {NS} {
struct X : base_ns::B {};
}
template <class T, class = void> struct HasStream { static constexpr bool value = false; };
template <class T>
struct HasStream<T, void_t<decltype(declval<lib::ostream&>() << declval<const T&>())>> {
    static constexpr bool value = true;
};
static_assert(HasStream<{NS}::X>::value);
";
    assert_pure_rename_equal("o4a", matched);
    let pre_m = format!("{COMMON_HDR}{}", matched.replace("{NS}", "old_root"));
    let post_m = format!("{COMMON_HDR}{}", matched.replace("{NS}", "new_root"));
    let sm_pre = partial_snapshot("o4a_pre", &pre_m, SubstOutcome::Substituted);
    let sm_post = partial_snapshot("o4a_post", &post_m, SubstOutcome::Substituted);
    assert_eq!(sm_pre.place_incomplete, Some(PlaceIncomplete::UnrecordedSelection));
    assert_eq!(sm_post.place_incomplete, Some(PlaceIncomplete::UnrecordedSelection));
    assert_eq!(sm_pre.attempts.len(), 0);
    assert_eq!(sm_post.attempts.len(), 1);
    assert_outcome_eq(
        "case4a",
        &rename_outcome(&sm_pre.outcome, "old_root", "new_root"),
        &sm_post.outcome,
    );

    let failed = r"
namespace {NS} {
struct X {};
}
template <class T, class = void> struct HasStream { static constexpr bool value = false; };
template <class T>
struct HasStream<T, void_t<decltype(declval<lib::ostream&>() << declval<const T&>())>> {
    static constexpr bool value = true;
};
static_assert(!HasStream<{NS}::X>::value);
";
    assert_pure_rename_equal("o4b", failed);
    let pre_f = format!("{COMMON_HDR}{}", failed.replace("{NS}", "old_root"));
    let post_f = format!("{COMMON_HDR}{}", failed.replace("{NS}", "new_root"));
    let fail_pre = partial_snapshot("o4b_pre", &pre_f, SubstOutcome::Failed);
    let fail_post = partial_snapshot("o4b_post", &post_f, SubstOutcome::Failed);
    assert_eq!(fail_pre.place_incomplete, Some(PlaceIncomplete::UnrecordedSelection));
    assert_eq!(fail_post.place_incomplete, Some(PlaceIncomplete::UnrecordedSelection));
    assert_eq!(fail_pre.attempts.len(), 0);
    assert_eq!(fail_post.attempts.len(), 1);
    assert_outcome_eq(
        "case4b",
        &rename_outcome(&fail_pre.outcome, "old_root", "new_root"),
        &fail_post.outcome,
    );
}

/// Case 5: alias template (succeeded AND failed).
#[test]
fn outcome_5_alias_template() {
    let ok = r"
namespace {NS} {
struct X : base_ns::B {};
}
template <class T>
using StreamRes = decltype(declval<lib::ostream&>() << declval<const T&>());
void use(StreamRes<{NS}::X>);
";
    assert_pure_rename_equal("o5a", ok);
    let pre_ok = format!("{COMMON_HDR}{}", ok.replace("{NS}", "old_root"));
    let post_ok = format!("{COMMON_HDR}{}", ok.replace("{NS}", "new_root"));
    let s_pre = key_snapshot_for("o5a_pre", &pre_ok, SubstKind::Alias, "StreamRes");
    let s_post = key_snapshot_for("o5a_post", &post_ok, SubstKind::Alias, "StreamRes");
    assert_eq!(s_pre.attempts.len(), 0);
    assert_eq!(s_post.attempts.len(), 1);
    assert_outcome_eq(
        "case5a",
        &rename_outcome(&s_pre.outcome, "old_root", "new_root"),
        &s_post.outcome,
    );

    let fail = r"
namespace {NS} {
struct X {};
}
template <class T>
using StreamRes = decltype(declval<lib::ostream&>() << declval<const T&>());
template <class T> int check(StreamRes<T>*);
template <class T> int check(...);
int v = check<{NS}::X>(0);
";
    assert_pure_rename_equal("o5b", fail);
    let pre_fail = format!("{COMMON_HDR}{}", fail.replace("{NS}", "old_root"));
    let post_fail = format!("{COMMON_HDR}{}", fail.replace("{NS}", "new_root"));
    let fail_pre = key_snapshot_for("o5b_pre", &pre_fail, SubstKind::Alias, "StreamRes");
    let fail_post = key_snapshot_for("o5b_post", &post_fail, SubstKind::Alias, "StreamRes");
    assert_eq!(fail_pre.attempts.len(), 0);
    assert_eq!(fail_post.attempts.len(), 1);
    assert_outcome_eq(
        "case5b",
        &rename_outcome(&fail_pre.outcome, "old_root", "new_root"),
        &fail_post.outcome,
    );
}

/// Case 6: default template arguments of class, variable, and alias templates.
#[test]
fn outcome_6_default_template_args() {
    let cases = [
        (
            "o6a_ok",
            "ClassDef",
            r"
namespace {NS} { struct X : base_ns::B {}; }
template <class T, class R = decltype(declval<lib::ostream&>() << declval<const T&>())>
struct ClassDef { using type = R; };
ClassDef<{NS}::X> cd;
",
        ),
        (
            "o6a_fail",
            "ClassDef",
            r"
namespace {NS} { struct X {}; }
template <class T, class R = decltype(declval<lib::ostream&>() << declval<const T&>())>
struct ClassDef { using type = R; };
template <class T> int check(ClassDef<T>*);
template <class T> int check(...);
int v = check<{NS}::X>(0);
",
        ),
        (
            "o6b_ok",
            "VarDef",
            r"
namespace {NS} { struct X : base_ns::B {}; }
template <class T, class R = decltype(declval<lib::ostream&>() << declval<const T&>())>
constexpr int VarDef = 1;
static_assert(VarDef<{NS}::X> == 1);
",
        ),
        (
            "o6b_fail",
            "VarDef",
            r"
namespace {NS} { struct X {}; }
template <class T, class R = decltype(declval<lib::ostream&>() << declval<const T&>())>
constexpr int VarDef = 1;
template <class T> auto check(int) -> decltype(VarDef<T>);
template <class T> int check(...);
int v = check<{NS}::X>(0);
",
        ),
        (
            "o6c_ok",
            "AliasDef",
            r"
namespace {NS} { struct X : base_ns::B {}; }
template <class T, class R = decltype(declval<lib::ostream&>() << declval<const T&>())>
using AliasDef = R;
void use(AliasDef<{NS}::X>);
",
        ),
        (
            "o6c_fail",
            "AliasDef",
            r"
namespace {NS} { struct X {}; }
template <class T, class R = decltype(declval<lib::ostream&>() << declval<const T&>())>
using AliasDef = R;
template <class T> int check(AliasDef<T>*);
template <class T> int check(...);
int v = check<{NS}::X>(0);
",
        ),
    ];
    for (tag, tmpl, body) in cases {
        assert_pure_rename_equal(tag, body);
        let pre = format!("{COMMON_HDR}{}", body.replace("{NS}", "old_root"));
        let post = format!("{COMMON_HDR}{}", body.replace("{NS}", "new_root"));
        let s_pre = key_snapshot_for(&format!("{tag}_pre"), &pre, SubstKind::DefaultArg, tmpl);
        let s_post = key_snapshot_for(&format!("{tag}_post"), &post, SubstKind::DefaultArg, tmpl);
        assert_eq!(s_pre.attempts.len(), 0);
        assert_eq!(s_post.attempts.len(), 1);
        assert_outcome_eq(
            tag,
            &rename_outcome(&s_pre.outcome, "old_root", "new_root"),
            &s_post.outcome,
        );
    }
}

/// Case 7: default function argument (template AND non-template).
#[test]
fn outcome_7_default_function_arg() {
    let templ = r"
namespace {NS} { struct X : base_ns::B {}; }
template <class T>
int fn_def(const T& x, int k = helper(T{})) { return k; }
int use({NS}::X x) { return fn_def(x); }
";
    assert_pure_rename_equal("o7a", templ);
    let pre_t = format!("{COMMON_HDR}{}", templ.replace("{NS}", "old_root"));
    let post_t = format!("{COMMON_HDR}{}", templ.replace("{NS}", "new_root"));
    let e_pre = selected_call_entity("o7a_pre", &pre_t, "fn_def");
    let e_post = selected_call_entity("o7a_post", &post_t, "fn_def");
    assert_eq!(rename_decl(&e_pre, "old_root", "new_root"), e_post);

    let nontempl = r"
namespace {NS} { struct X : base_ns::B {}; }
int fn_def(const {NS}::X& x, int k = helper({NS}::X{})) { return k; }
int use({NS}::X x) { return fn_def(x); }
";
    assert_pure_rename_equal("o7b", nontempl);
    let pre_n = format!("{COMMON_HDR}{}", nontempl.replace("{NS}", "old_root"));
    let post_n = format!("{COMMON_HDR}{}", nontempl.replace("{NS}", "new_root"));
    let h_pre = selected_call_entity("o7b_pre", &pre_n, "helper");
    let h_post = selected_call_entity("o7b_post", &post_n, "helper");
    assert_eq!(h_pre, h_post);
}

/// Case 8: satisfaction check (satisfied AND unsatisfied).
#[test]
fn outcome_8_satisfaction() {
    let sat = r"
namespace {NS} { struct X : base_ns::B {}; }
template <class T>
concept Streamable = requires(lib::ostream& os, const T& x) { os << x; };
static_assert(Streamable<{NS}::X>);
";
    assert_pure_rename_equal("o8a", sat);
    let pre_s = format!("{COMMON_HDR}{}", sat.replace("{NS}", "old_root"));
    let post_s = format!("{COMMON_HDR}{}", sat.replace("{NS}", "new_root"));
    let s_pre = key_snapshot_for("o8a_pre", &pre_s, SubstKind::Satisfaction, "Streamable");
    let s_post = key_snapshot_for("o8a_post", &post_s, SubstKind::Satisfaction, "Streamable");
    assert_eq!(s_pre.attempts.len(), 0);
    assert_eq!(s_post.attempts.len(), 1);
    assert_outcome_eq(
        "case8a",
        &rename_outcome(&s_pre.outcome, "old_root", "new_root"),
        &s_post.outcome,
    );

    let unsat = r"
namespace {NS} { struct X {}; }
template <class T>
concept Streamable = requires(lib::ostream& os, const T& x) { os << x; };
static_assert(!Streamable<{NS}::X>);
";
    assert_pure_rename_equal("o8b", unsat);
    let pre_u = format!("{COMMON_HDR}{}", unsat.replace("{NS}", "old_root"));
    let post_u = format!("{COMMON_HDR}{}", unsat.replace("{NS}", "new_root"));
    let unsat_pre = key_snapshot_for("o8b_pre", &pre_u, SubstKind::Satisfaction, "Streamable");
    let unsat_post = key_snapshot_for("o8b_post", &post_u, SubstKind::Satisfaction, "Streamable");
    assert_eq!(unsat_pre.attempts.len(), 0);
    assert_eq!(unsat_post.attempts.len(), 1);
    assert_outcome_eq(
        "case8b",
        &rename_outcome(&unsat_pre.outcome, "old_root", "new_root"),
        &unsat_post.outcome,
    );
}

/// Case 9: clean CTAD deduction guide selection (succeeds AND fails -> fallback).
#[test]
fn outcome_9_ctad() {
    let ok = r"
namespace {NS} { struct X : base_ns::B {}; }
template <class T> struct Box { Box(const {NS}::X&) {} };
template <class T>
Box(const T&) -> Box<decltype(declval<lib::ostream&>() << declval<const T&>())>;
void use({NS}::X x) { Box b(x); (void)b; }
";
    assert_pure_rename_equal("o9a", ok);
    let pre_ok = format!("{COMMON_HDR}{}", ok.replace("{NS}", "old_root"));
    let post_ok = format!("{COMMON_HDR}{}", ok.replace("{NS}", "new_root"));
    let box_entity = |tag: &str, src: &str| {
        parse_with_keys(tag, src, |fe| {
            let wr = &fe.ast.written_refs;
            let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
            let var_b = fe
                .ast
                .decls
                .ids()
                .find(|&id| {
                    fe.ast.decls.get(id).kind() == DeclKind::Var
                        && fe
                            .ast
                            .decls
                            .get(id)
                            .name()
                            .as_ident()
                            .is_some_and(|s| s.as_str(fe.ast.symbols()) == "b")
                })
                .expect("expected VarDecl b");
            let ty = fe.ast.decls.get(var_b).ty().expect("b has deduced type");
            let rec = fe.ast.types.as_record(ty).expect("b has Box<...> record type");
            assert!(fe.ast.spec_info(rec).is_some(), "b must be a Box specialization");
            ctx.outcome_decl(rec)
        })
    };
    assert_eq!(
        rename_decl(&box_entity("o9a_pre", &pre_ok), "old_root", "new_root"),
        box_entity("o9a_post", &post_ok)
    );

    let fail = r"
namespace {NS} { struct X {}; }
template <class T> struct Box { Box(const {NS}::X&) {} };
template <class T>
Box(const T&) -> Box<decltype(declval<lib::ostream&>() << declval<const T&>())>;
Box(const {NS}::X&) -> Box<int>;
void use({NS}::X x) { Box b(x); (void)b; }
";
    assert_pure_rename_equal("o9b", fail);
    let pre_f = format!("{COMMON_HDR}{}", fail.replace("{NS}", "old_root"));
    let post_f = format!("{COMMON_HDR}{}", fail.replace("{NS}", "new_root"));
    let guide_snap = |tag: &str, src: &str| {
        parse_with_keys(tag, src, |fe| {
            let wr = &fe.ast.written_refs;
            let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
            let (id, _) = wr
                .subst_keys()
                .find(|(_, k)| {
                    k.kind == SubstKind::Deduction
                        && fe.ast.decls.get(k.template).name().kind()
                            == kiln_ast::names::DeclNameKind::DeductionGuide
                })
                .unwrap();
            (ctx.key_outcome(id), ctx.key_attempts(id))
        })
    };
    let (outcome_pre, attempts_pre) = guide_snap("o9b_pre", &pre_f);
    let (outcome_post, attempts_post) = guide_snap("o9b_post", &post_f);
    assert_eq!(attempts_pre.len(), 0);
    assert_eq!(attempts_post.len(), 1);
    assert_outcome_eq(
        "case9b",
        &rename_outcome(&outcome_pre, "old_root", "new_root"),
        &outcome_post,
    );
}

/// Hard case: cold vs. warm `Outer<X>` memo order for succeeded-deduction
/// handoffs (`hand_off_deduction`), and losing viable candidate leaking an
/// `Alias` delegation. `SubstKeyOutcome` is 100% equal in both orders, while
/// `key_attempts` differs (2 in cold vs. 0 in warm), pinning the spec's
/// memo-order non-guarantee for attempts.
#[test]
fn outcome_hard_cold_vs_warm_and_losing_viable_candidate() {
    let base = r"
template <class T> T&& declval();
struct X { using win_t = int; using lose_t = int; };
template <class T> using WinAlias = typename T::win_t;
template <class T> using LoseAlias = typename T::lose_t;
template <class T> auto f(const T&, int) -> WinAlias<T>;
template <class T> auto f(const T&, double) -> LoseAlias<T>;
template <class T> using Outer = decltype(f(declval<const T&>(), 0));
";
    let cold = format!("{base}\nusing R = Outer<X>;\nvoid warm_after(X x) {{ f(x, 0); }}\n");
    let warm = format!("{base}\nvoid warm_before(X x) {{ f(x, 0); }}\nusing R = Outer<X>;\n");
    let s_cold = key_snapshot_for("hard_cold", &cold, SubstKind::Alias, "Outer");
    let s_warm = key_snapshot_for("hard_warm", &warm, SubstKind::Alias, "Outer");
    // Raw delegations / attempts differ across memo order (2 vs 0):
    assert_eq!(s_cold.attempts.len(), 2);
    assert_eq!(s_warm.attempts.len(), 0);
    // Produced delegations and full SubstKeyOutcome are 100% equal!
    assert!(s_cold.outcome.produced_delegations.is_empty());
    assert!(s_warm.outcome.produced_delegations.is_empty());
    assert_outcome_eq("hard_cold_vs_warm", &s_cold.outcome, &s_warm.outcome);
}

/// Pins `OutcomeDecl` namespace identity end-to-end across unnamed namespaces,
/// inline namespaces, namespaces nested in inline namespaces, and reopened
/// namespaces (`pos == None` for every namespace).
#[test]
fn outcome_unnamed_and_inline_namespaces() {
    let src = r"
namespace outer {
namespace {
struct AnonS {};
int adl_tag(AnonS);
}
inline namespace v1 {
struct InlS {};
int adl_tag(InlS);
namespace inner {
struct NestS {};
int adl_tag(NestS);
}
}
}
template <class T> using TagOf = decltype(adl_tag(T{}));
using R1 = TagOf<outer::AnonS>;
using R2 = TagOf<outer::v1::InlS>;
using R3 = TagOf<outer::v1::inner::NestS>;
";
    parse_with_keys("ns_ident", src, |fe| {
        let wr = &fe.ast.written_refs;
        let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
        let mut adl_ns_decls: Vec<OutcomeDecl> = Vec::new();
        for (id, k) in wr.subst_keys() {
            if k.kind != SubstKind::Alias {
                continue;
            }
            let out = ctx.key_outcome(id);
            for row in &out.rows {
                if let Some(OutcomeRoutes::Selected(rs)) = &row.routes {
                    for r in rs {
                        if let OutcomeRouteKind::AdlNamespace { ns } = &r.kind {
                            adl_ns_decls.push(ns.clone());
                        }
                    }
                }
            }
        }
        adl_ns_decls.sort();
        adl_ns_decls.dedup();
        let pairs: Vec<(&str, bool)> =
            adl_ns_decls.iter().map(|d| (d.name.as_str(), d.pos.is_none())).collect();
        assert_eq!(
            pairs,
            vec![
                ("outer::(anonymous namespace)", true),
                ("outer::v1", true),
                ("outer::v1::inner", true),
            ]
        );
        // Every namespace decl in the AST also carries `pos: None`.
        for id in fe.ast.decls.ids() {
            if matches!(
                fe.ast.decls.get(id).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            ) {
                assert_eq!(ctx.outcome_decl(id).pos, None);
            }
        }
    });
}

type HandlesSummary = (
    SubstKind,
    SubstOutcome,
    bool,                              // specialization.is_some()
    usize,                             // rows.len()
    Vec<bool>,                         // routes_in_outcome
    usize,                             // produced_delegations.len()
    Option<(OutcomeFailReason, bool)>, // (reason, child.is_some())
);
type KeyOutcomeRow = (
    SubstKeyOutcome,
    Vec<DelegationRole>,
    Vec<SubstKeyIdentity>,
    KeyOutcomeMembership,
    DelegationRole,
    Vec<(u8, DelegationRole)>,
    HandlesSummary,
);
type AstOutcomeSnapshot = (Vec<KeyOutcomeRow>, Vec<Vec<SubstKeyIdentity>>);

fn owner_summary(owners: &[(SubstKeyOwner, DelegationRole)]) -> Vec<(u8, DelegationRole)> {
    let mut v: Vec<(u8, DelegationRole)> = owners
        .iter()
        .map(|&(o, r)| {
            let tag = match o {
                SubstKeyOwner::Key(_) => 0,
                SubstKeyOwner::Place(SelectionPlace::Written(_)) => 1,
                SubstKeyOwner::Place(SelectionPlace::Spec(_)) => 2,
                SubstKeyOwner::Place(SelectionPlace::TokenLess(_)) => 3,
                SubstKeyOwner::Place(SelectionPlace::Subst(_)) => 4,
                SubstKeyOwner::Place(SelectionPlace::SpecEntry { .. }) => 5,
                _ => 6,
            };
            (tag, r)
        })
        .collect();
    v.sort();
    v
}

fn handles_summary(
    ast: &kiln_ast::Ast,
    sm: &kiln_source::SourceManager,
    id: kiln_ast::written_refs::SubstKeyId,
) -> HandlesSummary {
    let h = ast.subst_key_outcome_handles(id, sm);
    (
        h.kind,
        h.outcome,
        h.specialization.is_some(),
        h.rows.len(),
        h.rows.iter().map(|r| r.routes_in_outcome).collect(),
        h.produced_delegations.len(),
        h.fail.map(|f| (f.reason, f.child.is_some())),
    )
}

fn collect_ast_outcome_snapshot(
    ast: &kiln_ast::Ast,
    sm: &kiln_source::SourceManager,
    main_file: Option<kiln_source::FileId>,
) -> AstOutcomeSnapshot {
    let wr = &ast.written_refs;
    let ctx = wr.subst_outcome_context(ast, sm, main_file);
    let mut per_key: Vec<_> = wr
        .subst_keys()
        .map(|(id, _)| {
            (
                ctx.key_outcome(id),
                wr.subst_delegation_roles(id).to_vec(),
                ctx.key_attempts(id),
                ctx.key_membership(id),
                ctx.key_role(id),
                owner_summary(ctx.key_owners(id)),
                handles_summary(ast, sm, id),
            )
        })
        .collect();
    per_key.sort();
    let mut per_place: Vec<_> = wr
        .iter()
        .filter_map(|(w, _)| {
            let atts = ctx.place_attempts(SelectionPlace::Written(w));
            (!atts.is_empty()).then_some(atts)
        })
        .collect();
    per_place.sort();
    (per_key, per_place)
}

fn run_pch_dump_cli(hdr: &Path, pch: &Path, main: &Path, use_pch: bool) -> String {
    let mut cmd = Command::new(kiln_bin());
    cmd.args(["--target=aarch64-unknown-linux-gnu", "-std=c++20", "-fsyntax-only"]);
    if use_pch {
        cmd.args(["-fkiln-pch-snapshot=load", "-include-pch", pch.to_str().unwrap()]);
    } else {
        cmd.args(["-include", hdr.to_str().unwrap()]);
    }
    let out = cmd
        .args([
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            main.to_str().unwrap(),
        ])
        .env("KILN_SNAP_TIMING", "1")
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "kiln CLI failed (use_pch={use_pch}):\n{stderr}");
    if use_pch {
        assert!(stderr.contains("snapshot-timing: restore"), "PCH did not restore:\n{stderr}");
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.contains(" discarded-only=") && !l.starts_with("census-discarded-only-"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Pins PCH snapshot carriage (`FORMAT_VERSION = 352`, policy `"6"`):
/// `DelegationRole`, `SubstKeyOutcome`, `key_attempts`, and `place_attempts`
/// restored from a PCH snapshot match a plain `-include` parse identically.
#[test]
fn outcome_pch_snapshot_round_trip() {
    let dir = scratch("pch_rt");
    let hdr = dir.join("h.h");
    let pch = dir.join("h.pch");
    let main = dir.join("main.cpp");
    let hdr_src = format!(
        r"{COMMON_HDR}
namespace new_root {{
struct X : base_ns::B {{}};
}}
template <class T> using BadAlias = typename T::missing_member;
template <class T>
auto probe2(const T& x) -> decltype(helper(x), BadAlias<T>{{}});
int probe2(...);
template <class T>
using StreamOf = decltype(declval<lib::ostream&>() << declval<const T&>());
inline int pre_use(new_root::X x) {{
    using R = StreamOf<new_root::X>;
    static_assert(sizeof(R) > 0);
    return probe2(x);
}}
"
    );
    let main_src = "\nint post_use(new_root::X x) { return pre_use(x); }\n";
    fs::write(&hdr, &hdr_src).unwrap();
    fs::write(&main, main_src).unwrap();

    let build = Command::new(kiln_bin())
        .args([
            "--target=aarch64-unknown-linux-gnu",
            "-std=c++20",
            "-x",
            "c++-header",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            hdr.to_str().unwrap(),
            "-o",
            pch.to_str().unwrap(),
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "PCH build failed:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );

    assert_eq!(
        run_pch_dump_cli(&hdr, &pch, &main, false),
        run_pch_dump_cli(&hdr, &pch, &main, true),
        "PCH restored dump must match -include"
    );

    parse_with_keys_args(
        "pch_sec_rt",
        main_src,
        &["-include".to_owned(), hdr.to_str().unwrap().to_owned()],
        |fe| {
            let before = collect_ast_outcome_snapshot(fe.ast, fe.sm, fe.main_file);
            assert!(
                before.0.iter().any(|r| r.1.contains(&DelegationRole::Produced))
                    && before.0.iter().any(|r| r.1.contains(&DelegationRole::Attempt)),
                "PCH snapshot test must exercise both Produced and Attempt roles"
            );
            assert!(
                before.0.iter().any(|r| r.3 == KeyOutcomeMembership::InOutcome)
                    && before.0.iter().any(|r| r.3 == KeyOutcomeMembership::EvidenceOnly),
                "PCH snapshot test must exercise both InOutcome and EvidenceOnly memberships"
            );
            let ast_bytes = kiln_snap::to_bytes(fe.ast);
            let mut w = kiln_snap::Writer::new();
            fe.ast.put_written_refs(&mut w);
            let ref_bytes = w.into_bytes();
            let mut restored_ast: kiln_ast::Ast =
                kiln_snap::from_bytes(&ast_bytes).expect("Ast snapshot decode");
            let mut rd = kiln_snap::Reader::new(&ref_bytes);
            restored_ast
                .get_written_refs(&mut rd, (true, true), 0)
                .expect("WrittenRefsSection restore");
            let after = collect_ast_outcome_snapshot(&restored_ast, fe.sm, fe.main_file);
            assert_eq!(
                before, after,
                "PCH WrittenRefsSection round-trip must preserve roles/outcomes/attempts"
            );
        },
    );
}

/// Pins native BMI module declaration image carriage (`IMAGE_VERSION`,
/// `DELEG_ATTEMPT = 0x40`): `DelegationRole`, `SubstKeyOutcome`, and
/// `key_attempts` imported from a `.pcm` match the producer parse identically.
#[test]
fn outcome_bmi_module_image_round_trip() {
    let dir = scratch("bmi_rt");
    let mod_path = dir.join("m.cppm");
    let pcm_path = dir.join("m.pcm");
    let main_path = dir.join("main.cpp");

    let mod_body = format!(
        r"{COMMON_HDR}
namespace new_root {{
struct X : base_ns::B {{}};
}}
template <class T> using BadAlias = typename T::missing_member;
template <class T>
auto probe2(const T& x) -> decltype(helper(x), BadAlias<T>{{}});
int probe2(...);
template <class T>
using StreamOf = decltype(declval<lib::ostream&>() << declval<const T&>());
export int exported_use(new_root::X x) {{
    using R = StreamOf<new_root::X>;
    static_assert(sizeof(R) > 0);
    return probe2(x);
}}
"
    );
    let mod_src = format!("export module m;\n{mod_body}");
    fs::write(&mod_path, &mod_src).unwrap();
    fs::write(&main_path, "import m;\nint run() { return exported_use({}); }\n").unwrap();

    let precompile = Command::new(kiln_bin())
        .args([
            "--target=aarch64-unknown-linux-gnu",
            "-std=c++20",
            "--precompile",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            mod_path.to_str().unwrap(),
            "-o",
            pcm_path.to_str().unwrap(),
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        precompile.status.success(),
        "BMI precompile failed:\n{}",
        String::from_utf8_lossy(&precompile.stderr)
    );

    let snapshot_file = |path: &Path, extra: &[String]| {
        let mut args = vec![
            "--target=aarch64-unknown-linux-gnu".to_owned(),
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
        ];
        args.extend_from_slice(extra);
        args.push(path.to_str().unwrap().to_owned());
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.written_ref_keys = true;
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let wr = &fe.ast.written_refs;
            let ctx = wr.subst_outcome_context(fe.ast, fe.sm, None);
            let mut rows: Vec<KeyOutcomeRow> = wr
                .subst_keys()
                .map(|(id, _)| {
                    (
                        ctx.key_outcome(id),
                        wr.subst_delegation_roles(id).to_vec(),
                        ctx.key_attempts(id),
                        ctx.key_membership(id),
                        ctx.key_role(id),
                        owner_summary(ctx.key_owners(id)),
                        handles_summary(fe.ast, fe.sm, id),
                    )
                })
                .collect();
            rows.sort();
            rows
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        report.value.unwrap()
    };

    let producer = snapshot_file(&mod_path, &[]);
    let imported =
        snapshot_file(&main_path, &[format!("-fmodule-file=m={}", pcm_path.to_str().unwrap())]);
    assert!(
        producer.iter().any(|r| r.1.contains(&DelegationRole::Produced))
            && producer.iter().any(|r| r.1.contains(&DelegationRole::Attempt)),
        "BMI test must exercise both Produced and Attempt roles"
    );
    assert!(
        producer.iter().any(|r| r.3 == KeyOutcomeMembership::InOutcome)
            && producer.iter().any(|r| r.3 == KeyOutcomeMembership::EvidenceOnly),
        "BMI test must exercise both InOutcome and EvidenceOnly memberships"
    );
    assert_eq!(
        producer, imported,
        "BMI imported outcomes, handles, DelegationRoles, memberships, and owners must match producer"
    );
}

/// Writer-site matrix part 1: `NttpType`, `DefaultArg`, dependent `Alias`
/// cache hit, and failed alias memo miss.
#[test]
fn outcome_writer_sites_nttp_default_and_alias_memo() {
    let nttp_and_alias = r"
template <class T> struct Wrap { using type = T; };
template <class T> using Id = typename Wrap<T>::type;
template <class T> using Bad = typename T::nope;
template <class T, Id<T> V = sizeof(T)> struct NttpHolder { static constexpr auto v = V; };
template <class T> using UseNttp = NttpHolder<T>;
static_assert(UseNttp<int>::v == sizeof(int));
template <class T> using WrapDep = Id<T>;
template <class T> using WrapDep2 = WrapDep<T>;
using W = WrapDep2<int>;
template <class T> int f1(Bad<T>*);
template <class T> int f1(...);
template <class T> int f2(Bad<T>*);
template <class T> int f2(...);
int memo_a = f1<int>(0) + f2<int>(0);
";
    parse_with_keys("ws_nttp_alias", nttp_and_alias, |fe| {
        let wr = &fe.ast.written_refs;
        // UseNttp delegates to NttpType and DefaultArg as Produced.
        let (use_nttp_id, _) = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "UseNttp")
            })
            .expect("UseNttp key");
        assert!(
            wr.subst_produced_delegations(use_nttp_id).any(|d| d.kind == SubstKind::NttpType),
            "UseNttp must delegate to NttpType as Produced"
        );
        assert!(
            wr.subst_produced_delegations(use_nttp_id).any(|d| d.kind == SubstKind::DefaultArg),
            "UseNttp must delegate to DefaultArg as Produced"
        );
        // NttpType itself delegates to Id<int> as Produced.
        let (nttp_id, _) =
            wr.subst_keys().find(|(_, k)| k.kind == SubstKind::NttpType).expect("NttpType key");
        assert!(
            wr.subst_produced_delegations(nttp_id).any(|d| d.kind == SubstKind::Alias),
            "NttpType must delegate to Alias as Produced (delegs={:?})",
            wr.subst_delegations_with_roles(nttp_id).collect::<Vec<_>>()
        );
        // Both f1 and f2 Deduction keys fail via CHILD pointing to Produced Bad<int>.
        let mut bad_child_count = 0;
        for (id, k) in wr.subst_keys() {
            if k.kind == SubstKind::Deduction
                && let Some(c) = wr.subst_fail_child(id)
                && c.kind == SubstKind::Alias
            {
                assert!(wr.subst_produced_delegations(id).any(|d| d == c));
                bad_child_count += 1;
            }
        }
        assert!(bad_child_count >= 2, "expected both f1 and f2 to delegate failed Bad<int>");
    });
}

/// Writer-site matrix part 2: `Satisfaction` (`check_concept`, `check_constraints`,
/// `satisfy_partial_mapping`), `partial_constraints_ok`, and deduction
/// associated constraints (`templ/deduce_call.rs`).
#[test]
fn outcome_writer_sites_concepts_and_deduction_constraints() {
    let concepts_src = r"
template <class T> struct Wrap { using type = T; };
template <class T> using Id = typename Wrap<T>::type;
template <class T> concept IsInt = __is_same(T, int);
template <class T> concept Good = IsInt<T> && sizeof(T) > 0;
template <class T> struct Sel { static constexpr int v = 0; };
template <IsInt T> struct Sel<T> { static constexpr int v = 1; };
template <Good T> struct Sel<T> { static constexpr int v = 2; };
static_assert(Sel<int>::v == 2);
static_assert(Sel<long>::v == 0);
template <class T, class U = Id<T>> requires Good<T> int constrained_fn(T) { return 1; }
int constrained_fn(...) { return 0; }
int c1 = constrained_fn(1) + constrained_fn(1L);
";
    parse_with_keys("ws_concepts", concepts_src, |fe| {
        let wr = &fe.ast.written_refs;
        // Good<int> Satisfaction delegates to IsInt<int> as Produced.
        let (good_sat, _) = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Satisfaction
                    && k.outcome == SubstOutcome::Substituted
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "Good")
            })
            .expect("Good<int> Satisfaction");
        assert!(
            wr.subst_produced_delegations(good_sat).any(|d| d.kind == SubstKind::Satisfaction),
            "Good<int> must delegate to IsInt<int> as Produced"
        );
        // Deduction failure on constrained_fn(1L) delegates to Satisfaction as Produced.
        let (ded_id, _) = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Deduction
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "constrained_fn")
            })
            .expect("constrained_fn failed Deduction");
        assert!(
            wr.subst_produced_delegations(ded_id).any(|d| d.kind == SubstKind::Satisfaction),
            "constrained_fn deduction must delegate to Satisfaction as Produced"
        );
    });
}

/// Writer-site matrix part 3: variable-template partial specialization selection
/// (`var_partial_selection_charges`: selected `PartialMatch` = `Produced`,
/// failed `PartialMatch` = `Attempt`).
#[test]
fn outcome_writer_sites_var_partial_selection() {
    let var_partial_src = r"
template <class T> T&& declval();
template <class...> using void_t = void;
template <class T, class = void> constexpr int VP = 0;
template <class T> constexpr int VP<T, void_t<decltype(*declval<T>())>> = 1;
template <class T> using ReadVP = int[VP<T> + 1];
using R_ptr = ReadVP<int*>;
using R_int = ReadVP<int>;
";
    parse_with_keys("ws_var_partial", var_partial_src, |fe| {
        let wr = &fe.ast.written_refs;
        let read_vp_keys: Vec<_> = wr
            .subst_keys()
            .filter(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "ReadVP")
            })
            .map(|(id, _)| id)
            .collect();
        assert_eq!(read_vp_keys.len(), 2, "expected ReadVP<int*> and ReadVP<int>");
        let mut saw_prod_pm = false;
        let mut saw_att_pm = false;
        for read_vp in read_vp_keys {
            for (d, role) in wr.subst_delegations_with_roles(read_vp) {
                if d.kind == SubstKind::PartialMatch {
                    let target_outcome =
                        wr.subst_delegation_key(d).map(|k| wr.subst_key(k).outcome);
                    if target_outcome == Some(SubstOutcome::Substituted) {
                        assert_eq!(
                            role,
                            DelegationRole::Produced,
                            "selected PartialMatch must be Produced"
                        );
                        saw_prod_pm = true;
                    } else if target_outcome == Some(SubstOutcome::Failed) {
                        assert_eq!(
                            role,
                            DelegationRole::Attempt,
                            "failed PartialMatch must be Attempt"
                        );
                        saw_att_pm = true;
                    }
                }
            }
        }
        assert!(saw_prod_pm, "expected Produced selected PartialMatch on ReadVP<int*>");
        assert!(saw_att_pm, "expected Attempt failed PartialMatch on ReadVP<int>");
    });
}

/// Writer-site matrix part 4: `ConstexprBody` (`Produced`),
/// `end_deduced_default_attempt` (`Attempt`), `inst_caller_events` replay
/// (`Attempt`), `VarInit` + `BaseClause` (`Produced`), and cached deduction
/// replay `CHILD` (`Produced`).
#[test]
fn outcome_writer_sites_extents_and_caller_event_replays() {
    let extent_and_default = r"
template <bool B, class X> constexpr bool ce_h(X) { return B; }
template <class U> concept ReadCe = ce_h<(sizeof(U) > 0)>(U{});
static_assert(ReadCe<int>);

template <class T, class U = typename T::tag>
int ded_def(T, U* = 0);
int ded_def(...);
struct HasTag { using tag = int; };
template <class T> using CallDedDef = decltype(ded_def(T{}));
using R_dd = CallDedDef<HasTag>;
";
    parse_with_keys("ws_extent_def", extent_and_default, |fe| {
        let wr = &fe.ast.written_refs;
        let (read_ce, _) = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Satisfaction
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "ReadCe")
            })
            .expect("ReadCe Satisfaction key");
        assert!(
            wr.subst_produced_delegations(read_ce).any(|d| d.kind == SubstKind::ConstexprBody),
            "ReadCe must delegate to ConstexprBody as Produced"
        );
        // CallDedDef<HasTag> succeeded deduction with default template argument:
        // default template arg handoff is Attempt, not Produced!
        let (call_dd, _) = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "CallDedDef")
            })
            .expect("CallDedDef Alias key");
        assert!(
            wr.subst_produced_delegations(call_dd).next().is_none(),
            "succeeded-deduction default-arg handoff must be Attempt, not Produced"
        );
    });
}

/// Writer-site matrix part 5: `inst_caller_events` replay (`Attempt`),
/// `VarInit` + `BaseClause` (`Produced`), and cached deduction replay `CHILD`
/// (`Produced`).
#[test]
fn outcome_writer_sites_var_base_and_caller_replay() {
    let inst_replay_body = r"
namespace {NS} {
struct X : base_ns::B {};
}
template <class T> struct Holder {
    static constexpr int v = sizeof(declval<lib::ostream&>() << declval<const T&>());
};
static_assert(Holder<{NS}::X>::v > 0);
template <class T> using ReuseHolder = int[Holder<T>::v];
using R_reuse = ReuseHolder<{NS}::X>;
";
    let ir_pre = format!("{COMMON_HDR}{}", inst_replay_body.replace("{NS}", "old_root"));
    let ir_post = format!("{COMMON_HDR}{}", inst_replay_body.replace("{NS}", "new_root"));
    let s_ir_pre = key_snapshot_for("ws_ir_pre", &ir_pre, SubstKind::Alias, "ReuseHolder");
    let s_ir_post = key_snapshot_for("ws_ir_post", &ir_post, SubstKind::Alias, "ReuseHolder");
    assert_eq!(s_ir_pre.attempts.len(), 0);
    assert!(
        !s_ir_post.attempts.is_empty(),
        "reused Holder<new_root::X> must replay caller-event edge as Attempt"
    );
    assert_outcome_eq(
        "inst_caller_events_replay",
        &rename_outcome(&s_ir_pre.outcome, "old_root", "new_root"),
        &s_ir_post.outcome,
    );

    // 6. VarInit + BaseClause (Produced) and cached deduction replay CHILD (Produced).
    let var_base_and_replay = r"
template <int N> struct IntBox { static constexpr int v = N; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <class T> struct B1 { static constexpr int val = 1; };
struct B2 { static constexpr int val = 2; };
template <bool B, class A, class C> struct PickB { using type = A; };
template <class A, class C> struct PickB<false, A, C> { using type = C; };
template <class T> struct D1 : PickB<noexcept(W<T>()), B1<T>, B2>::type {};
template <class T> constexpr int VarT = B1<T>::val;
template <class T> using ReadVar = IntBox<VarT<T>>;
template <class T, int V = T::val> struct ReadBase { static constexpr int value = V; };
using R_var = ReadVar<int>;
constexpr int zv = sizeof(D1<long>);
using R_bc = ReadBase<D1<long>>;

template <class T> using FailAlias = typename T::missing;
template <class T> auto try_call(T) -> FailAlias<T>;
int try_call(...);
template <class T> using Outer1 = decltype(try_call(T{}));
template <class T> using Outer2 = decltype(try_call(T{}));
struct Empty {};
using E1 = Outer1<Empty>;
using E2 = Outer2<Empty>;
";
    parse_with_keys("ws_var_base_replay", var_base_and_replay, |fe| {
        let wr = &fe.ast.written_refs;
        let (read_var, _) = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "ReadVar")
            })
            .expect("ReadVar Alias key");
        assert!(
            wr.subst_produced_delegations(read_var).any(|d| d.kind == SubstKind::VarInit),
            "ReadVar must delegate to VarInit as Produced"
        );
        let (read_bc, _) = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::DefaultArg
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "ReadBase")
            })
            .expect("ReadBase DefaultArg key");
        assert!(
            wr.subst_produced_delegations(read_bc).any(|d| d.kind == SubstKind::BaseClause),
            "ReadBase must delegate to BaseClause as Produced"
        );
        // Both Outer1<Empty> and Outer2<Empty> record the failed Deduction as Attempt,
        // and the failed Deduction key itself has Produced CHILD -> FailAlias<Empty>.
        let (ded_id, _) = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Deduction
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "try_call")
            })
            .expect("try_call failed Deduction");
        let child = wr.subst_fail_child(ded_id).expect("try_call CHILD failure");
        assert!(wr.subst_produced_delegations(ded_id).any(|d| d == child));
    });
}

/// Exercises `SubstOutcomeContext` whole-unit projection over three
/// representative conformance units and verifies `key_outcome` invariants
/// (`Produced` subset, `CHILD` identity membership, `Eq + Ord` reflexivity).
#[test]
fn outcome_context_scans_conformance_units() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let units = [
        "tests/conformance/written_refs/extent-holder-totality.cpp",
        "tests/conformance/written_refs/extent-namespace-read-coverage.cpp",
        "tests/conformance/written_refs/subst-partial-requires-false.cpp",
    ];
    for rel in units {
        let path = root.join(rel);
        let args = vec![
            "--target=aarch64-unknown-linux-gnu".to_owned(),
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            path.to_str().unwrap().to_owned(),
        ];
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.written_ref_keys = true;
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let wr = &fe.ast.written_refs;
            let t0 = std::time::Instant::now();
            let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
            let mut outcomes = Vec::with_capacity(wr.subst_key_len());
            let mut total_produced = 0usize;
            let mut total_attempts = 0usize;
            for (id, _) in wr.subst_keys() {
                let out = ctx.key_outcome(id);
                let atts = ctx.key_attempts(id);
                assert_eq!(out, out);
                assert_eq!(out.cmp(&out), Ordering::Equal);
                if let Some(f) = &out.fail
                    && let Some(c) = &f.child
                {
                    assert!(
                        out.produced_delegations.contains(c),
                        "failed child must be in produced_delegations in {rel}"
                    );
                }
                total_produced += out.produced_delegations.len();
                total_attempts += atts.len();
                outcomes.push(out);
            }
            let elapsed = t0.elapsed();
            (outcomes.len(), total_produced, total_attempts, elapsed)
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?} in {rel}", report.first_error);
        let (keys, produced, attempts, elapsed) = report.value.unwrap();
        assert!(keys > 0, "expected committed keys in {rel}");
        eprintln!(
            "outcome_scan {rel}: keys={keys} produced_edges={produced} attempt_edges={attempts} scan={:.3}ms",
            elapsed.as_secs_f64() * 1000.0
        );
    }
}

/// Pins partial-concept NTTP-type delegation role (`Produced`) when a concept-id
/// with a later hole still converts an earlier dependent NTTP parameter.
#[test]
fn outcome_writer_site_partial_concept_nttp_type() {
    let src = r"
struct Base {};
long g(...);
template <class T> T mk();
namespace n {
struct A : Base {};
int g(Base);
}
namespace detail {
template <class T, decltype(g(mk<T>())) N, class U>
concept Early = sizeof(N) == sizeof(int) || sizeof(U) == 0;
}
template <class T> concept BeforeHole = detail::Early<T, 0, typename T::missing>;
static_assert(BeforeHole<n::A>);
";
    parse_with_keys("ws_partial_nttp", src, |fe| {
        let wr = &fe.ast.written_refs;
        let (sat_id, _) = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Satisfaction
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "BeforeHole")
            })
            .expect("BeforeHole Satisfaction key");
        assert!(
            wr.subst_produced_delegations(sat_id).any(|d| d.kind == SubstKind::NttpType),
            "BeforeHole must delegate to NttpType as Produced"
        );
        assert!(
            !wr.subst_attempt_delegations(sat_id).any(|d| d.kind == SubstKind::NttpType),
            "BeforeHole NttpType delegation must not be Attempt"
        );
    });
}

/// Pins cached deduction-replay delegation role (`Produced` at
/// `close_deduction_key`): a deduced call rejects at `#post/e0` (caching the
/// specialization), and a second call with an explicit template argument and
/// default-arg evidence hits the cached specialization with a different `extra`
/// (`#post/e1`), delegating to the `#post/e0` key as `Produced`.
#[test]
fn outcome_writer_site_cached_deduction_replay_child() {
    let src = r"
template <class T> struct Wrap { using type = T; };
template <class T> using Id = typename Wrap<T>::type;
template <class T, class U = Id<T>>
auto try_post(T) { return 0; }
template <class T>
double try_post(T);
void use() {
    double (*p1)(int) = &try_post;
    double (*p2)(int) = &try_post<int>;
    (void)p1;
    (void)p2;
}
";
    parse_with_keys("ws_ded_replay_child", src, |fe| {
        let wr = &fe.ast.written_refs;
        let ded_keys: Vec<_> = wr
            .subst_keys()
            .filter(|(_, k)| {
                k.kind == SubstKind::Deduction
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "try_post")
            })
            .map(|(id, _)| id)
            .collect();
        let replay = ded_keys
            .into_iter()
            .find(|&id| wr.subst_delegations(id).iter().any(|d| d.kind == SubstKind::Deduction))
            .unwrap_or_else(|| {
                panic!(
                    "no replay Deduction delegation; dump:\n{}",
                    wr.dump(fe.ast, fe.sm, fe.main_file)
                )
            });
        assert!(
            wr.subst_produced_delegations(replay).any(|d| d.kind == SubstKind::Deduction),
            "cached deduction replay delegation must be Produced"
        );
        assert!(
            !wr.subst_attempt_delegations(replay).any(|d| d.kind == SubstKind::Deduction),
            "cached deduction replay delegation must not be Attempt"
        );
    });
}

/// Pins atomic-constraint memo replay (`replay_keyed_atom`) preserving BOTH
/// `Produced` and `Attempt` delegation roles when a second `Satisfaction` key
/// (`AtomBox<X>::Inner<long>`) replays the cached atomic constraint from
/// `AtomBox<X>::Inner<int>`.
#[test]
fn outcome_writer_site_replay_keyed_atom_preserves_roles() {
    let src = format!(
        r"{COMMON_HDR}
namespace new_root {{
struct X : base_ns::B {{ using value_type = int; }};
}}
template <class T> struct Wrap {{ using type = T; }};
template <class T> using Id = typename Wrap<T>::type;
template <class T> struct AtomBox {{
    template <class U>
    requires (requires(lib::ostream& os, const T& x) {{
        typename Id<T>::value_type;
        os << x;
    }})
    struct Inner {{ using type = int; }};
}};
template <class T> using AtomA1 = typename AtomBox<T>::template Inner<int>::type;
template <class T> using AtomA2 = typename AtomBox<T>::template Inner<long>::type;
using ak1 = AtomA1<new_root::X>;
using ak2 = AtomA2<new_root::X>;
"
    );
    parse_with_keys("ws_replay_atom", &src, |fe| {
        let wr = &fe.ast.written_refs;
        let sat_keys: Vec<_> = wr
            .subst_keys()
            .filter(|(_, k)| {
                k.kind == SubstKind::Satisfaction
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "Inner")
            })
            .map(|(id, _)| id)
            .collect();
        assert_eq!(sat_keys.len(), 2, "expected Inner<int> and Inner<long> Satisfaction keys");
        for id in sat_keys {
            assert!(
                wr.subst_produced_delegations(id).any(|d| d.kind == SubstKind::Alias),
                "Inner Satisfaction key must preserve Produced Alias across atom_cache replay"
            );
            assert!(
                wr.subst_attempt_delegations(id).any(|d| d.kind == SubstKind::Deduction),
                "Inner Satisfaction key must preserve Attempt Deduction across atom_cache replay"
            );
        }
    });
}

/// Pins charged placed-child delegation (`delegate_charged_placed_children`):
/// an `Alias` key selecting a charged constrained partial specialization carries
/// that accounting edge as `Attempt`, not `Produced`.
#[test]
fn outcome_writer_site_charged_placed_child_is_attempt() {
    let src = r"
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <class T> concept Cw = !noexcept(W<long>()) && sizeof(T) > 0;
template <class T, class Tag> struct Q { static constexpr int value = 2; };
template <class T> requires Cw<T> struct Q<T, int> { static constexpr int value = 1; };
template <class T> using ReadQ = int[Q<T, int>::value];
using R = ReadQ<int>;
";
    parse_with_keys("ws_charged_placed", src, |fe| {
        let wr = &fe.ast.written_refs;
        let (id, _) = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "ReadQ")
            })
            .expect("ReadQ Alias key");
        assert!(
            wr.subst_attempt_delegations(id).any(|d| d.kind == SubstKind::PartialMatch),
            "charged placed PartialMatch child must be Attempt"
        );
        assert!(
            !wr.subst_produced_delegations(id).any(|d| d.kind == SubstKind::PartialMatch),
            "charged placed PartialMatch child must not be Produced"
        );
    });
}

/// Pins withheld `ConstexprBody` forwarding inside a `Deduction` attempt:
/// an attempt edge inside an uncommitted `ConstexprBody` is forwarded to the
/// enclosing `Deduction` caller as `Attempt`, keeping `SubstKeyOutcome` clean.
#[test]
fn outcome_writer_site_withheld_constexpr_body_forwards_attempt() {
    let src = format!(
        r"{COMMON_HDR}
namespace new_root {{
struct X : base_ns::B {{}};
}}
template <class T> constexpr int ce_probe() {{
    return static_cast<int>(sizeof(declval<lib::ostream&>() << declval<const T&>()));
}}
template <int N> struct IntC {{}};
template <class T>
auto call_ce(T) -> decltype(IntC<ce_probe<T>()>{{}}, typename T::missing{{}});
int call_ce(...);
int r = call_ce(new_root::X{{}});
"
    );
    parse_with_keys("ws_withheld_ce", &src, |fe| {
        let wr = &fe.ast.written_refs;
        let (ded_id, _) = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Deduction
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "call_ce")
            })
            .expect("call_ce Deduction key");
        assert!(
            wr.subst_attempt_delegations(ded_id).any(|d| d.kind == SubstKind::Deduction),
            "withheld ConstexprBody must forward nested Deduction attempt as Attempt"
        );
        assert!(
            !wr.subst_produced_delegations(ded_id).any(|d| d.kind == SubstKind::Deduction),
            "forwarded attempt must not appear as Produced"
        );
    });
}

/// Pins `SubstKeyOutcomeHandles::specialization == Some(selecting_row.entity)`
/// for specialization-producing kinds (selected `PartialMatch`, `BaseClause`,
/// `VarInit`, `ConstexprBody`) and `None` for unselected/failed `PartialMatch`
/// and non-entity-producing kinds (`Alias`, `DefaultArg`, `Satisfaction`,
/// `Deduction`).
#[test]
#[allow(clippy::too_many_lines, reason = "pins specialization handles across all SubstKind cases")]
fn outcome_handles_specialization_equals_selecting_row_entity() {
    let src = r"
template <class T> struct B1 { static constexpr int val = 1; };
template <class T, bool V> struct IC { static constexpr bool value = V; };
template <class T> struct W { W() noexcept(sizeof(T) > 0); };
template <class T> struct Der : IC<bool, noexcept(W<T>())> {};
template <class T> struct Box { static constexpr int tag = 0; };
template <class T> struct Box<T*> { static constexpr int tag = 1; };
template <class T> struct Box<T**> { static constexpr int tag = 2; };
template <class T> requires __is_same(T, double) struct Box<T*> { static constexpr int tag = 3; };
template <class T> using Id = T;
template <class T, class U = Id<T>> struct DefWrap { using type = U; };
template <class T> concept IsInt = __is_same(T, int);
template <class T> constexpr int v_init = B1<T>::val;
template <bool B, class X> constexpr bool ce_fn(X) { return B; }
template <class T> auto fail_ded(T) -> typename T::nope;
int fail_ded(...);

Der<int> der_use;
Box<int**> box_use;
DefWrap<int> def_use;
static_assert(Box<int**>::tag == 2);
static_assert(IsInt<int>);
static_assert(v_init<int> == 1);
static_assert(ce_fn<true>(0));
int fd = fail_ded(0);
";
    parse_with_keys("handles_spec", src, |fe| {
        let wr = &fe.ast.written_refs;
        let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);

        // Selecting row entities:
        // - For `ce_fn(4)`, the call WrittenRef's `entity` is the function specialization `ce_fn<int>`.
        // - For `v_init<int>`, the variable-template WrittenRef's `entity` is `v_init<int>` (or its specialization via `find_spec`).
        // - For `Box<int**>` and `Der<int>`, the formed record type of `box_use` / `der_use` is the class specialization.
        let find_var_record_spec = |var_name: &str| {
            let var_decl = (1..=fe.ast.decls.len())
                .map(|i| kiln_ast::DeclId::new(i as u32))
                .find(|&d| {
                    fe.ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == var_name)
                })
                .unwrap_or_else(|| panic!("expected var `{var_name}`"));
            let ty = fe.ast.decls.get(var_decl).ty().expect("var type");
            let rec = match fe.ast.types.canonical_view(ty) {
                kiln_ast::types::TypeView::Record(d) => d,
                other => panic!("expected record type for `{var_name}`, got {other:?}"),
            };
            fe.ast.first(rec)
        };
        let box_spec = find_var_record_spec("box_use");
        let der_spec = find_var_record_spec("der_use");

        let find_selecting_row_spec = |name: &str| {
            wr.iter()
                .find_map(|(_, r)| {
                    let e = r.entity?;
                    let first = fe.ast.first(e);
                    (fe.ast.spec_info(first).is_some()
                        && fe
                            .ast
                            .decls
                            .get(first)
                            .name()
                            .as_ident()
                            .is_some_and(|s| s.as_str(fe.ast.symbols()) == name))
                    .then_some(first)
                })
                .unwrap_or_else(|| panic!("expected selecting row specialization `{name}`"))
        };
        let ce_fn_spec = find_selecting_row_spec("ce_fn");
        let v_init_spec = find_selecting_row_spec("v_init");

        let mut saw_selected_pm = false;
        let mut saw_unselected_pm = false;
        let mut saw_failed_pm = false;
        let mut saw_base_clause = false;
        let mut saw_var_init = false;
        let mut saw_constexpr = false;
        let mut saw_non_entity_kind = false;

        for (id, k) in wr.subst_keys() {
            let h = ctx.key_outcome_handles(id);
            assert_eq!(h, fe.ast.subst_key_outcome_handles(id, fe.sm));
            assert_eq!(h.key, id);
            assert_eq!(h.kind, k.kind);
            assert_eq!(h.template, k.template);
            assert_eq!(h.outcome, k.outcome);
            assert_eq!(h.converted_args, k.args);
            assert_eq!(h.deduced_args, k.deduced());
            assert_eq!(h.root(wr), wr.subst_root(id));

            match k.kind {
                SubstKind::PartialMatch => {
                    if ctx.key_membership(id) == KeyOutcomeMembership::InOutcome {
                        assert_eq!(
                            h.specialization,
                            Some(box_spec),
                            "selected PartialMatch must equal selecting row's entity"
                        );
                        saw_selected_pm = true;
                    } else if k.outcome == SubstOutcome::Substituted {
                        assert_eq!(
                            h.specialization, None,
                            "unselected matching PartialMatch must have specialization == None"
                        );
                        saw_unselected_pm = true;
                    } else {
                        assert_eq!(h.specialization, None);
                        saw_failed_pm = true;
                    }
                }
                SubstKind::BaseClause => {
                    assert_eq!(
                        h.specialization,
                        Some(der_spec),
                        "BaseClause specialization must equal Der<int> entity"
                    );
                    saw_base_clause = true;
                }
                SubstKind::VarInit => {
                    assert_eq!(
                        h.specialization,
                        Some(v_init_spec),
                        "VarInit specialization must equal v_init<int> entity"
                    );
                    saw_var_init = true;
                }
                SubstKind::ConstexprBody => {
                    assert_eq!(
                        h.specialization,
                        Some(ce_fn_spec),
                        "ConstexprBody specialization must equal ce_fn<int> entity"
                    );
                    saw_constexpr = true;
                }
                SubstKind::Alias
                | SubstKind::DefaultArg
                | SubstKind::NttpType
                | SubstKind::Satisfaction
                | SubstKind::Deduction => {
                    assert_eq!(h.specialization, None);
                    saw_non_entity_kind = true;
                }
            }
        }
        assert!(saw_selected_pm, "expected selected PartialMatch");
        assert!(saw_unselected_pm, "expected unselected Substituted PartialMatch");
        assert!(saw_failed_pm, "expected failed PartialMatch");
        assert!(saw_base_clause, "expected BaseClause");
        assert!(saw_var_init, "expected VarInit");
        assert!(saw_constexpr, "expected ConstexprBody");
        assert!(saw_non_entity_kind, "expected non-entity SubstKind");
    });
}

/// Pins the two non-derivable place-role counterexamples and recursive
/// `KeyOutcomeMembership`:
/// 1. Two matching `Substituted` `PartialMatch` keys at one `Written` place
///    (winner = `Produced`/`InOutcome`, less-specialized loser = `Attempt`/`EvidenceOnly`,
///    failed partial = `Attempt`/`EvidenceOnly`).
/// 2. `Unsatisfied` `Satisfaction` at a `Written` place:
///    - `static_assert(!OnlyInt<long>)` -> `Produced` / `InOutcome`
///    - non-template constrained member overload losing at `s.pick(1L)` ->
///      `Attempt` / `EvidenceOnly` (when checked only as a losing candidate).
#[test]
#[allow(clippy::too_many_lines, reason = "pins both non-derivable place-role counterexamples")]
fn outcome_membership_non_derivable_place_role_counterexamples() {
    let src = r"
template <class T> struct Pick { static constexpr int v = 0; };
template <class T> struct Pick<T*> { static constexpr int v = 1; };
template <class T> struct Pick<T**> { static constexpr int v = 2; };
template <class T> requires __is_same(T, double) struct Pick<T*> { static constexpr int v = 3; };
static_assert(Pick<int**>::v == 2);

template <class T> constexpr int vpick = 0;
template <class T> constexpr int vpick<T*> = 1;
template <class T> constexpr int vpick<T**> = 2;
template <class T> requires __is_same(T, double) constexpr int vpick<T*> = 3;
static_assert(vpick<int**> == 2);

struct OnlyIntTag {};
int tag_of(OnlyIntTag);
template <class T> concept DirectConcept = requires(T x) { tag_of(x); };
template <class T> concept CandConcept = requires(T x) { tag_of(x); };
static_assert(!DirectConcept<long>);

template <class T> struct Holder {
    int pick(T) requires CandConcept<T> { return 1; }
    int pick(long) { return 2; }
};
int call_holder(Holder<long> h) { return h.pick(1L); }
";
    parse_with_keys("place_roles_ce", src, |fe| {
        let wr = &fe.ast.written_refs;
        let idx = wr.subst_outcome_index();

        // Counterexample 1a: class partial through NNS (`Pick<int**>::v`) —
        // winner is Produced/InOutcome; unselected & failed partials carry
        // Attempt + PlaceIncomplete::UnrecordedSelection -> Unplaced(UnrecordedSelection).
        // Counterexample 1b: variable template partial with a recorded
        // selection place (`vpick<int**>`) — winner is Produced/InOutcome;
        // unselected & failed partials have no PlaceIncomplete -> EvidenceOnly.
        let mut class_prod_pm = 0;
        let mut class_att_sub_pm = 0;
        let mut class_att_fail_pm = 0;
        let mut var_prod_pm = 0;
        let mut var_att_sub_pm = 0;
        let mut var_att_fail_pm = 0;
        for (id, k) in wr.subst_keys() {
            if k.kind != SubstKind::PartialMatch {
                continue;
            }
            let name =
                fe.ast.decls.get(k.template).name().as_ident().map(|s| s.as_str(fe.ast.symbols()));
            let places: Vec<_> = wr.subst_attempt_places_with_roles(id).collect();
            assert!(!places.is_empty(), "PartialMatch should have a place attachment");
            let is_var = name == Some("vpick");
            if k.outcome == SubstOutcome::Substituted
                && places.iter().any(|&(_, r)| r == DelegationRole::Produced)
            {
                assert_eq!(idx.key_membership(id), KeyOutcomeMembership::InOutcome);
                assert!(idx.key_in_outcome(id));
                if is_var {
                    var_prod_pm += 1;
                } else {
                    class_prod_pm += 1;
                }
            } else if k.outcome == SubstOutcome::Substituted {
                assert!(places.iter().all(|&(_, r)| r == DelegationRole::Attempt));
                if is_var {
                    assert_eq!(wr.subst_place_incomplete(id), None);
                    assert_eq!(idx.key_membership(id), KeyOutcomeMembership::EvidenceOnly);
                    var_att_sub_pm += 1;
                } else {
                    assert_eq!(
                        wr.subst_place_incomplete(id),
                        Some(PlaceIncomplete::UnrecordedSelection)
                    );
                    assert_eq!(
                        idx.key_membership(id),
                        KeyOutcomeMembership::Unplaced(PlaceIncomplete::UnrecordedSelection)
                    );
                    class_att_sub_pm += 1;
                }
                assert!(!idx.key_in_outcome(id));
            } else {
                assert!(places.iter().all(|&(_, r)| r == DelegationRole::Attempt));
                if is_var {
                    assert_eq!(wr.subst_place_incomplete(id), None);
                    assert_eq!(idx.key_membership(id), KeyOutcomeMembership::EvidenceOnly);
                    var_att_fail_pm += 1;
                } else {
                    assert_eq!(
                        wr.subst_place_incomplete(id),
                        Some(PlaceIncomplete::UnrecordedSelection)
                    );
                    assert_eq!(
                        idx.key_membership(id),
                        KeyOutcomeMembership::Unplaced(PlaceIncomplete::UnrecordedSelection)
                    );
                    class_att_fail_pm += 1;
                }
            }
        }
        assert_eq!(class_prod_pm, 1, "winning class PartialMatch is Produced/InOutcome");
        assert_eq!(
            class_att_sub_pm, 1,
            "unselected class PartialMatch with UnrecordedSelection is Unplaced(UnrecordedSelection)"
        );
        assert_eq!(
            class_att_fail_pm, 1,
            "failed class PartialMatch with UnrecordedSelection is Unplaced(UnrecordedSelection)"
        );
        assert_eq!(var_prod_pm, 1, "winning var PartialMatch is Produced/InOutcome");
        assert_eq!(var_att_sub_pm, 1, "unselected var PartialMatch is Attempt/EvidenceOnly");
        assert_eq!(var_att_fail_pm, 1, "failed var PartialMatch is Attempt/EvidenceOnly");

        // Counterexample 2: both DirectConcept<long> and CandConcept<long> are Unsatisfied
        // Satisfaction keys attached to Written places, with opposite roles and memberships.
        let find_sat = |name: &str| {
            wr.subst_keys()
                .find(|(_, k)| {
                    k.kind == SubstKind::Satisfaction
                        && fe
                            .ast
                            .decls
                            .get(k.template)
                            .name()
                            .as_ident()
                            .is_some_and(|s| s.as_str(fe.ast.symbols()) == name)
                })
                .map_or_else(|| panic!("expected Satisfaction key `{name}`"), |(id, _)| id)
        };
        let direct_sat = find_sat("DirectConcept");
        assert_eq!(wr.subst_key(direct_sat).outcome, SubstOutcome::Unsatisfied);
        assert_eq!(idx.key_role(direct_sat), DelegationRole::Produced);
        assert_eq!(idx.key_membership(direct_sat), KeyOutcomeMembership::InOutcome);

        // `Holder<long>::pick`'s trailing requires-clause Satisfaction key is
        // Unsatisfied and attached directly to `Written(h.pick)` as Attempt
        // (non-viable overload candidate) -> EvidenceOnly!
        let pick_sat = find_sat("pick");
        assert_eq!(wr.subst_key(pick_sat).outcome, SubstOutcome::Unsatisfied);
        assert!(
            idx.key_owners(pick_sat)
                .iter()
                .any(|&(o, r)| matches!(o, SubstKeyOwner::Place(SelectionPlace::Written(_)))
                    && r == DelegationRole::Attempt),
            "losing overload's Unsatisfied Satisfaction must attach at Written as Attempt"
        );
        assert_eq!(idx.key_role(pick_sat), DelegationRole::Attempt);
        assert_eq!(idx.key_membership(pick_sat), KeyOutcomeMembership::EvidenceOnly);

        // Its delegated child `CandConcept<long>` has local role Produced (from
        // `pick_sat`) yet recursive membership EvidenceOnly!
        let cand_sat = find_sat("CandConcept");
        assert_eq!(wr.subst_key(cand_sat).outcome, SubstOutcome::Unsatisfied);
        assert_eq!(idx.key_role(cand_sat), DelegationRole::Produced);
        assert_eq!(idx.key_membership(cand_sat), KeyOutcomeMembership::EvidenceOnly);
    });
}

/// Pins the concrete lost-ADL `Printer::PrintValue` pair:
/// - In `pre`, `old_root::operator<<` is a failing `Deduction` attempt whose
///   `Produced` child `my_enable_if_t<false, ...>` has local `key_role == Produced`
///   yet recursive `KeyOutcomeMembership::EvidenceOnly`.
/// - When the SAME `my_enable_if_t` key is also reached for real at a `Written`
///   place, its membership becomes `KeyOutcomeMembership::InOutcome`.
/// - Moving `X` and `operator<<(ostream&, const Base&)`'s caller from `old_root`
///   to `new_root` leaves the set of `InOutcome` keys equal pre vs. post
///   (at both handle-level summary and printed `SubstKeyOutcome` level).
#[test]
#[allow(clippy::too_many_lines, reason = "pins Printer::PrintValue pair and real-use promotion")]
fn outcome_membership_printer_pair_and_attempt_subkey_promotion() {
    let make_printer = |in_old_root: bool, reach_enable_if_for_real: bool| {
        let x_decl = if in_old_root {
            r"namespace old_root {
struct Base {};
struct X : Base {};
inline lib::ostream& operator<<(lib::ostream& o, const Base&) { return o; }
}"
        } else {
            r"namespace new_root {
struct Base {};
struct X : Base {};
inline lib::ostream& operator<<(lib::ostream& o, const Base&) { return o; }
}"
        };
        let x_ty = if in_old_root { "old_root::X" } else { "new_root::X" };
        let real_use = if reach_enable_if_for_real {
            "using RealHit = my_enable_if_t<false, lib::ostream&>;\n"
        } else {
            ""
        };
        format!(
            r"
namespace lib {{ struct ostream {{}}; }}
template <class T> T&& declval();
template <bool B, class T = void> struct my_enable_if {{}};
template <class T> struct my_enable_if<true, T> {{ using type = T; }};
template <bool B, class T = void> using my_enable_if_t = typename my_enable_if<B, T>::type;
template <class T> struct is_ref {{ static constexpr bool value = false; }};
template <class T> struct is_ref<T&> {{ static constexpr bool value = true; }};
template <class B, class D> struct is_base {{ static constexpr bool value = __is_base_of(B, D); }};

namespace old_root {{
struct stream {{}};
template <class OStream, class T>
my_enable_if_t<!is_ref<OStream>::value && is_base<stream, OStream>::value, OStream&&>
operator<<(OStream&& os, const T&);
}}
{x_decl}
struct Printer {{
    template <class T, class = decltype((void)(declval<lib::ostream&>() << declval<const T&>()))>
    static void PrintValue(const T& v, lib::ostream* os) {{ *os << v; }}
}};
void use(lib::ostream& o) {{ Printer::PrintValue({x_ty}{{}}, &o); }}
{real_use}
"
        )
    };

    let collect_in_outcome = |tag: &str, src: &str, norm_from: &str| {
        let mut out_printed = Vec::new();
        let mut non_ev_printed = Vec::new();
        let mut out_handles_kinds = Vec::new();
        let mut enable_if_info: Option<(DelegationRole, KeyOutcomeMembership)> = None;
        let mut var_init_info: Option<KeyOutcomeMembership> = None;
        let mut ded_info: Option<KeyOutcomeMembership> = None;
        parse_with_keys(tag, src, |fe| {
            let wr = &fe.ast.written_refs;
            let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
            for (id, k) in wr.subst_keys() {
                let name = fe
                    .ast
                    .decls
                    .get(k.template)
                    .name()
                    .as_ident()
                    .map(|s| s.as_str(fe.ast.symbols()));
                if name == Some("my_enable_if_t") {
                    enable_if_info = Some((ctx.key_role(id), ctx.key_membership(id)));
                }
                if k.kind == SubstKind::VarInit {
                    var_init_info = Some(ctx.key_membership(id));
                }
                if k.kind == SubstKind::Deduction {
                    ded_info = Some(ctx.key_membership(id));
                }
                let mem = ctx.key_membership(id);
                if mem != KeyOutcomeMembership::EvidenceOnly {
                    let mut o = ctx.key_outcome(id);
                    if !norm_from.is_empty() {
                        o = rename_outcome(&o, norm_from, "new_root");
                    }
                    non_ev_printed.push(o.clone());
                    if mem == KeyOutcomeMembership::InOutcome {
                        out_printed.push(o);
                        let h = ctx.key_outcome_handles(id);
                        out_handles_kinds.push((
                            h.kind,
                            h.outcome,
                            h.specialization.is_some(),
                            h.rows.len(),
                            h.produced_delegations.len(),
                        ));
                    }
                }
            }
        });
        out_printed.sort();
        non_ev_printed.sort();
        out_handles_kinds.sort();
        (out_printed, non_ev_printed, out_handles_kinds, enable_if_info, var_init_info, ded_info)
    };

    let (pre_out, pre_non_ev, pre_h, pre_en, pre_vi, pre_ded) =
        collect_in_outcome("printer_pre", &make_printer(true, false), "old_root");
    let (post_out, post_non_ev, post_h, post_en, post_vi, post_ded) =
        collect_in_outcome("printer_post", &make_printer(false, false), "");

    assert_eq!(pre_ded, Some(KeyOutcomeMembership::EvidenceOnly));
    assert_eq!(post_ded, None, "post loses the old_root::operator<< ADL attempt");
    assert_eq!(
        pre_en,
        Some((DelegationRole::Produced, KeyOutcomeMembership::EvidenceOnly)),
        "my_enable_if_t produced ONLY under an Attempt holder has local role Produced but membership EvidenceOnly"
    );
    assert_eq!(post_en, None);
    assert_eq!(
        pre_vi,
        Some(KeyOutcomeMembership::EvidenceOnly),
        "VarInit used only under the failed ADL operator<< attempt must read EvidenceOnly"
    );
    assert_eq!(post_vi, None);
    assert_eq!(pre_out, post_out, "InOutcome SubstKeyOutcome sets must be identical pre vs post");
    assert_eq!(
        pre_non_ev, post_non_ev,
        "InOutcome union Unplaced (!= EvidenceOnly) SubstKeyOutcome sets must be identical pre vs post"
    );
    assert_eq!(pre_h, post_h, "InOutcome handle-level summaries must be identical pre vs post");

    // Same my_enable_if_t key ALSO reached for real from a Written place -> InOutcome!
    // (Use a well-formed instantiation `my_enable_if_t<true, int>` shared with a failed deduction.)
    let promo_src = r"
template <bool B, class T> struct my_en { using type = T; };
template <bool B, class T> using my_en_t = typename my_en<B, T>::type;
template <class T> auto try_f(T, my_en_t<true, T>*) -> typename T::nope;
int try_f(...);
int a = try_f(0, (int*)0);
using Real = my_en_t<true, int>;
";
    parse_with_keys("printer_promo", promo_src, |fe| {
        let wr = &fe.ast.written_refs;
        let idx = wr.subst_outcome_index();
        let (en_id, _) = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "my_en_t")
            })
            .expect("my_en_t Alias key");
        assert_eq!(idx.key_membership(en_id), KeyOutcomeMembership::InOutcome);
        assert!(idx.key_in_outcome(en_id));
        assert!(
            idx.key_owners(en_id)
                .iter()
                .any(|&(o, r)| matches!(o, SubstKeyOwner::Place(SelectionPlace::Written(_)))
                    && r == DelegationRole::Produced),
            "promoted key must have a Produced Written place owner"
        );
    });
}

/// Pins `KeyOutcomeMembership::Unplaced(PlaceIncomplete::ClassDefinition)` for
/// unattached member-class `BaseClause` keys — including a `discarded-only`
/// member-class `base-clause` instantiated inside a discarded overload trial
/// (proving it stays `Unplaced(ClassDefinition)`, NOT `EvidenceOnly`), while
/// top-level class template specialization `BaseClause` keys are placed at
/// their completion sites (`InOutcome` for live uses, `EvidenceOnly` when only
/// reached inside a discarded SFINAE trial).
#[test]
fn outcome_membership_unplaced_class_definition_including_discarded_only() {
    let src = r"
template <class T, bool V> struct IC { static constexpr bool value = V; };
template <class T> struct W { W() noexcept(sizeof(T) > 0); };
template <class T> struct LiveDer : IC<bool, noexcept(W<T>())> {};
template <class T> struct DiscardedDer : IC<bool, noexcept(W<T>())> {};
template <class T> struct LiveWrap { struct LiveMem : IC<bool, noexcept(W<T>())> {}; };
template <class T> struct DiscardedWrap { struct DiscardedMem : IC<bool, noexcept(W<T>())> {}; };

template <class T>
auto try_only(T) -> typename DiscardedDer<T>::missing;
template <class T>
auto try_mem(T) -> typename DiscardedWrap<T>::DiscardedMem::missing;
int try_only(...);
int try_mem(...);

LiveDer<int> live_obj;
LiveWrap<int>::LiveMem live_mem;
int r1 = try_only(0);
int r2 = try_mem(0);
";
    parse_with_keys("unplaced_class_def", src, |fe| {
        let wr = &fe.ast.written_refs;
        let idx = wr.subst_outcome_index();

        let find_base_clause = |name: &str| {
            wr.subst_keys()
                .find(|(_, k)| {
                    k.kind == SubstKind::BaseClause
                        && fe
                            .ast
                            .decls
                            .get(k.template)
                            .name()
                            .as_ident()
                            .is_some_and(|s| s.as_str(fe.ast.symbols()) == name)
                })
                .map_or_else(|| panic!("expected BaseClause key `{name}`"), |(id, _)| id)
        };

        let live_bc = find_base_clause("LiveDer");
        assert_eq!(idx.key_membership(live_bc), KeyOutcomeMembership::InOutcome);
        assert!(idx.key_in_outcome(live_bc));

        let disc_bc = find_base_clause("DiscardedDer");
        assert_eq!(idx.key_membership(disc_bc), KeyOutcomeMembership::EvidenceOnly);
        assert!(!idx.key_in_outcome(disc_bc));

        let live_mem_bc = find_base_clause("LiveMem");
        assert!(idx.key_owners(live_mem_bc).is_empty());
        assert_eq!(
            idx.key_membership(live_mem_bc),
            KeyOutcomeMembership::Unplaced(PlaceIncomplete::ClassDefinition)
        );
        assert!(!idx.key_in_outcome(live_mem_bc));

        let disc_mem_bc = find_base_clause("DiscardedMem");
        assert!(idx.key_owners(disc_mem_bc).is_empty());
        assert_eq!(
            idx.key_membership(disc_mem_bc),
            KeyOutcomeMembership::Unplaced(PlaceIncomplete::ClassDefinition),
            "discarded-only member-class ClassDefinition base-clause must read Unplaced(ClassDefinition), not EvidenceOnly"
        );
        assert!(!idx.key_in_outcome(disc_mem_bc));
    });
}

/// Pins 3-valued least-fixed-point propagation (`InOutcome > Unplaced > EvidenceOnly`)
/// in real C++:
/// - An `Alias` produced ONLY under an unattached member-class `ClassDefinition`
///   `base-clause` key reads `Unplaced(PlaceIncomplete::ClassDefinition)` (not
///   `EvidenceOnly`).
/// - An `Alias` produced under an unattached member-class `ClassDefinition`
///   `base-clause` key AND also reached from a real `Written` place reads
///   `InOutcome`.
#[test]
fn outcome_membership_three_valued_unplaced_propagation_and_precedence() {
    let src = r"
template <class T, bool V> struct IC { static constexpr bool value = V; };
template <class T> struct W { W() noexcept(sizeof(T) > 0); };
template <class T> struct Box { using type = IC<bool, noexcept(W<T>())>; };
template <class T> using OnlyInBase = typename Box<T>::type;
template <class T> using SharedWithReal = typename Box<T>::type;

template <class T> struct Outer1 { struct Der1 : OnlyInBase<T> {}; };
template <class T> struct Outer2 { struct Der2 : SharedWithReal<T> {}; };

Outer1<int>::Der1 d1;
Outer2<int>::Der2 d2;
using RealUse = SharedWithReal<int>;
";
    parse_with_keys("three_val_prop", src, |fe| {
        let wr = &fe.ast.written_refs;
        let idx = wr.subst_outcome_index();

        let find_alias = |name: &str| {
            wr.subst_keys()
                .find(|(_, k)| {
                    k.kind == SubstKind::Alias
                        && fe
                            .ast
                            .decls
                            .get(k.template)
                            .name()
                            .as_ident()
                            .is_some_and(|s| s.as_str(fe.ast.symbols()) == name)
                })
                .map_or_else(|| panic!("expected Alias key `{name}`"), |(id, _)| id)
        };

        let only_base = find_alias("OnlyInBase");
        assert!(
            !idx.key_owners(only_base).is_empty(),
            "OnlyInBase has its BaseClause holder as a Produced owner"
        );
        assert_eq!(
            idx.key_membership(only_base),
            KeyOutcomeMembership::Unplaced(PlaceIncomplete::ClassDefinition),
            "key produced under an unattached ClassDefinition BaseClause must propagate to Unplaced(ClassDefinition)"
        );
        assert!(!idx.key_in_outcome(only_base));

        let shared = find_alias("SharedWithReal");
        assert_eq!(
            idx.key_membership(shared),
            KeyOutcomeMembership::InOutcome,
            "Unplaced-reachable key also reached from a real Written seed must read InOutcome"
        );
        assert!(idx.key_in_outcome(shared));
    });
}

/// Pins the convertible-function-ref overload pair: moving the unused overload
/// `int begin(ref<Meta()>);` out of `namespace a` into `namespace b` removes a
/// failed constructor-template conversion attempt whose `base-clause` key
/// (`is_convertible<Str, Meta>`) must read `EvidenceOnly` in pre (owned by the
/// failed constructor deduction's `Subst` place), leaving the non-evidence
/// (`InOutcome` union `Unplaced`) outcome sets identical pre vs. post.
#[test]
fn outcome_membership_convertible_ref_overload_pair() {
    let common = r"
template <bool B> struct bool_constant { static constexpr bool value = B; };
template <class F, class T> struct is_convertible : bool_constant<__is_convertible(F, T)> {};
template <class A, class B> struct is_same : bool_constant<false> {};
template <class A> struct is_same<A, A> : bool_constant<true> {};
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <class T> T &&declval();
template <class T> struct remove_ref { using type = T; };
template <class T> struct remove_ref<T &> { using type = T; };
struct Str { Str(const char *); };
struct Meta { Str d; };
template <class F> struct ref;
template <class R> struct ref<R()> {
  template <class C>
  ref(C &&c,
      typename enable_if<!is_same<typename remove_ref<C>::type, ref>::value>::type * = nullptr,
      typename enable_if<is_convertible<decltype(declval<C>()()), R>::value>::type * = nullptr) {}
  Str operator()() const;
};
";
    let pre = format!(
        "{common}\nnamespace a {{ int begin(ref<Str()>); int begin(ref<Meta()>); }}\nint use(ref<Str()> d) {{ return a::begin(d); }}\n"
    );
    let post = format!(
        "{common}\nnamespace a {{ int begin(ref<Str()>); }}\nnamespace b {{ int begin(ref<Meta()>); }}\nint use(ref<Str()> d) {{ return a::begin(d); }}\n"
    );

    let collect = |tag: &str, src: &str| {
        let mut non_ev = Vec::new();
        let mut bc_info: Option<(KeyOutcomeMembership, Vec<SubstKind>)> = None;
        parse_with_keys(tag, src, |fe| {
            let wr = &fe.ast.written_refs;
            let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
            for (id, k) in wr.subst_keys() {
                if k.kind == SubstKind::BaseClause
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "is_convertible")
                {
                    let holder_kinds: Vec<SubstKind> = ctx
                        .key_owners(id)
                        .iter()
                        .filter_map(|&(o, _)| match o {
                            SubstKeyOwner::Place(SelectionPlace::Subst(h)) => {
                                Some(wr.subst_key(h).kind)
                            }
                            _ => None,
                        })
                        .collect();
                    bc_info = Some((ctx.key_membership(id), holder_kinds));
                }
                if ctx.key_membership(id) != KeyOutcomeMembership::EvidenceOnly {
                    non_ev.push(ctx.key_outcome(id));
                }
            }
        });
        non_ev.sort();
        (non_ev, bc_info)
    };

    let (pre_non_ev, pre_bc) = collect("conv_ref_pre", &pre);
    let (post_non_ev, post_bc) = collect("conv_ref_post", &post);

    let (mem, holder_kinds) =
        pre_bc.expect("pre must record base-clause:is_convertible<Str, Meta>");
    assert_eq!(
        mem,
        KeyOutcomeMembership::EvidenceOnly,
        "base-clause:is_convertible<Str, Meta> must read EvidenceOnly in pre"
    );
    assert!(
        holder_kinds.contains(&SubstKind::Deduction),
        "base-clause:is_convertible<Str, Meta> must be owned by Subst of the failed constructor deduction, got {holder_kinds:?}"
    );
    assert!(post_bc.is_none(), "post must not instantiate is_convertible<Str, Meta>");
    assert_eq!(
        pre_non_ev, post_non_ev,
        "InOutcome union Unplaced (!= EvidenceOnly) sets must be identical pre vs post"
    );
}

const USE_SITE_PRELUDE: &str = r"
template<bool, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template<class T> struct Wrap { using type = T; };
template<class T> using Id = typename Wrap<T>::type;
template<class A, class B> struct is_base {
  static constexpr bool value = __is_base_of(A, B);
};
template<class A, class B> inline constexpr bool is_base_v = __is_base_of(A, B);
struct A {};
struct B {};
template<class T, class = enable_if_t<is_base<A, T>::value>> int f(T);
int f(...);
template<class T, bool V> struct Tag {};
template<class T> struct D : Tag<Id<T>, __is_base_of(A, T)> {};
template<class T, class = enable_if_t<sizeof(D<T>) == 0>> int q(T);
int q(...);
";

fn collect_key_memberships_by_header(
    tag: &str,
    src: &str,
) -> Vec<(SubstKind, String, KeyOutcomeMembership)> {
    parse_with_keys(tag, src, |fe| {
        let wr = &fe.ast.written_refs;
        let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
        let mut out: Vec<(SubstKind, String, KeyOutcomeMembership)> = wr
            .subst_keys()
            .map(|(id, k)| {
                let o = ctx.key_outcome(id);
                (k.kind, o.identity.header, ctx.key_membership(id))
            })
            .collect();
        out.sort();
        out
    })
}

/// Pins `VarInit` use-site placement and order independence across static data
/// members, variable templates, alias templates, function template bodies, and
/// explicit instantiation triggers with no reference.
#[test]
fn outcome_membership_var_init_use_site_order_independence() {
    // Attempt-only static data member VarInit: EvidenceOnly, and deleting template f
    // gives the exact same non-evidence outcome set.
    let attempt_only = format!("{USE_SITE_PRELUDE}\nint r = f(B{{}});\n");
    let no_tmpl = r"
template<bool, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template<class T> struct Wrap { using type = T; };
template<class T> using Id = typename Wrap<T>::type;
template<class A, class B> struct is_base {
  static constexpr bool value = __is_base_of(A, B);
};
template<class A, class B> inline constexpr bool is_base_v = __is_base_of(A, B);
struct A {};
struct B {};
int f(...);
int r = f(B{});
";
    let only_m = collect_key_memberships_by_header("vi_attempt_only", &attempt_only);
    let vi_only = only_m
        .iter()
        .find(|(k, _, _)| *k == SubstKind::VarInit)
        .expect("expected VarInit key for is_base::value");
    assert_eq!(vi_only.2, KeyOutcomeMembership::EvidenceOnly);

    let non_ev_of = |tag: &str, src: &str| {
        let mut v = Vec::new();
        parse_with_keys(tag, src, |fe| {
            let wr = &fe.ast.written_refs;
            let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
            for (id, _) in wr.subst_keys() {
                if ctx.key_membership(id) != KeyOutcomeMembership::EvidenceOnly {
                    v.push(ctx.key_outcome(id));
                }
            }
        });
        v.sort();
        v
    };
    assert_eq!(
        non_ev_of("vi_only_nonev", &attempt_only),
        non_ev_of("vi_notmpl_nonev", no_tmpl),
        "deleting the failing SFINAE template must leave InOutcome union Unplaced identical"
    );

    // Static data member VarInit + plain static_assert in both orders.
    let order_a =
        format!("{USE_SITE_PRELUDE}\nint r = f(B{{}});\nstatic_assert(!is_base<A, B>::value);\n");
    let order_b =
        format!("{USE_SITE_PRELUDE}\nstatic_assert(!is_base<A, B>::value);\nint r = f(B{{}});\n");
    let ma = collect_key_memberships_by_header("vi_order_a", &order_a);
    let mb = collect_key_memberships_by_header("vi_order_b", &order_b);
    assert_eq!(ma, mb, "VarInit memberships must match key-by-key in both orders");
    let vi_a = ma.iter().find(|(k, _, _)| *k == SubstKind::VarInit).expect("VarInit key");
    assert_ne!(vi_a.2, KeyOutcomeMembership::EvidenceOnly);

    // Variable template VarInit + plain static_assert in both orders.
    let vt_prelude = r"
template<bool, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template<class A, class B> inline constexpr bool is_base_v = __is_base_of(A, B);
struct A {};
struct B {};
template<class T, class = enable_if_t<is_base_v<A, T>>> int fv(T);
int fv(...);
";
    let var_tmpl_a =
        format!("{vt_prelude}\nint r = fv(B{{}});\nstatic_assert(!is_base_v<A, B>);\n");
    let var_tmpl_b =
        format!("{vt_prelude}\nstatic_assert(!is_base_v<A, B>);\nint r = fv(B{{}});\n");
    let vma = collect_key_memberships_by_header("vt_order_a", &var_tmpl_a);
    let vmb = collect_key_memberships_by_header("vt_order_b", &var_tmpl_b);
    assert_eq!(vma, vmb, "variable-template VarInit memberships must match in both orders");
    let v_vi = vma.iter().find(|(k, _, _)| *k == SubstKind::VarInit).expect("VarInit key");
    assert_ne!(v_vi.2, KeyOutcomeMembership::EvidenceOnly);

    // Alias template reading VarInit after failed SFINAE attempt -> InOutcome.
    let alias_use = format!(
        "{USE_SITE_PRELUDE}\nint r = f(B{{}});\ntemplate<class T> using Sel = enable_if_t<!is_base<A, T>::value, int>;\nSel<B> x;\n"
    );
    let am = collect_key_memberships_by_header("vi_alias_use", &alias_use);
    let vi_alias = am.iter().find(|(k, _, _)| *k == SubstKind::VarInit).expect("VarInit key");
    assert_eq!(vi_alias.2, KeyOutcomeMembership::InOutcome);

    // Function template body reading VarInit after failed SFINAE attempt -> never EvidenceOnly.
    let fn_use = format!(
        "{USE_SITE_PRELUDE}\ntemplate<class T> int g(T) {{ return is_base<A, T>::value ? 1 : 2; }}\nint r1 = f(B{{}});\nint r2 = g(B{{}});\n"
    );
    let fm = collect_key_memberships_by_header("vi_fn_use", &fn_use);
    let vi_fn = fm.iter().find(|(k, _, _)| *k == SubstKind::VarInit).expect("VarInit key");
    assert_ne!(vi_fn.2, KeyOutcomeMembership::EvidenceOnly);

    // Explicit instantiation trigger with no reference after failed SFINAE attempt -> never EvidenceOnly.
    let expl_src = format!(
        "{USE_SITE_PRELUDE}\ntemplate<class T> struct S {{ static const bool v; }};\ntemplate<class T> const bool S<T>::v = __is_base_of(A, T);\ntemplate<class T, class = enable_if_t<S<T>::v>> int s(T);\nint s(...);\nint r = s(B{{}});\ntemplate struct S<B>;\n"
    );
    let em = collect_key_memberships_by_header("vi_expl_inst", &expl_src);
    let vi_s = em
        .iter()
        .find(|(k, h, _)| *k == SubstKind::VarInit && h.contains("S::v"))
        .expect("VarInit key for S::v");
    assert_ne!(
        vi_s.2,
        KeyOutcomeMembership::EvidenceOnly,
        "explicit instantiation trigger with no reference must never leave S<B>::v EvidenceOnly"
    );
}

/// Pins `ConstexprBody` use-site placement: attempt-only reads `EvidenceOnly`,
/// and attempt + real `static_assert` matches in both orders and never reads
/// `EvidenceOnly`.
#[test]
fn outcome_membership_constexpr_body_use_site_order_independence() {
    let hdr = format!(
        "{USE_SITE_PRELUDE}\nstruct HasT {{ using type = int; }};\ntemplate<class T> constexpr int cf() {{ return __is_same(T, int) ? 0 : 4; }}\ntemplate<class T, int N = cf<T>(), class = enable_if_t<N == 0>> int k(T);\nint k(...);\n"
    );
    let only = format!("{hdr}\nint r = k(HasT{{}});\n");
    let order_a = format!("{hdr}\nint r = k(HasT{{}});\nstatic_assert(cf<HasT>() == 4);\n");
    let order_b = format!("{hdr}\nstatic_assert(cf<HasT>() == 4);\nint r = k(HasT{{}});\n");

    let m_only = collect_key_memberships_by_header("ce_only", &only);
    let ce_only =
        m_only.iter().find(|(k, _, _)| *k == SubstKind::ConstexprBody).expect("ConstexprBody key");
    assert_eq!(ce_only.2, KeyOutcomeMembership::EvidenceOnly);

    let ma = collect_key_memberships_by_header("ce_a", &order_a);
    let mb = collect_key_memberships_by_header("ce_b", &order_b);
    assert_eq!(ma, mb, "ConstexprBody memberships must match in both orders");
    let ce_a = ma.iter().find(|(k, _, _)| *k == SubstKind::ConstexprBody).expect("ConstexprBody");
    assert_ne!(ce_a.2, KeyOutcomeMembership::EvidenceOnly);
}

/// Pins `BaseClause` completion and ADL-only base-read placement: attempt-only
/// reads `EvidenceOnly`, real completion matches in both orders and never reads
/// `EvidenceOnly`, and ADL walking bases of a warmed complete class never
/// leaves its `BaseClause` `EvidenceOnly`.
#[test]
fn outcome_membership_base_clause_completion_and_adl_order_independence() {
    let only = format!("{USE_SITE_PRELUDE}\nint r = q(1);\n");
    let order_a = format!("{USE_SITE_PRELUDE}\nint r = q(1);\nD<int> d;\n");
    let order_b = format!("{USE_SITE_PRELUDE}\nD<int> d;\nint r = q(1);\n");

    let m_only = collect_key_memberships_by_header("bc_only", &only);
    let bc_only = m_only
        .iter()
        .find(|(k, h, _)| *k == SubstKind::BaseClause && h.contains(":D@"))
        .expect("BaseClause key for D<int>");
    assert_eq!(bc_only.2, KeyOutcomeMembership::EvidenceOnly);

    let ma = collect_key_memberships_by_header("bc_a", &order_a);
    let mb = collect_key_memberships_by_header("bc_b", &order_b);
    assert_eq!(ma, mb, "BaseClause memberships must match in both orders");
    let bc_a = ma
        .iter()
        .find(|(k, h, _)| *k == SubstKind::BaseClause && h.contains(":D@"))
        .expect("BaseClause key for D<int>");
    assert_ne!(bc_a.2, KeyOutcomeMembership::EvidenceOnly);

    // ADL-only base read of a class warmed inside a failed SFINAE attempt.
    let adl_src = format!(
        "{USE_SITE_PRELUDE}\nnamespace n {{ template<class T, bool V> struct Tg {{ friend int adl(Tg*) {{ return 0; }} }}; }}\ntemplate<class T> struct E : n::Tg<Id<T>, __is_base_of(A, T)> {{}};\ntemplate<class T, class = enable_if_t<sizeof(E<T>) == 0>> int w(T);\nint w(...);\nint r = w(1);\nE<int>* p = nullptr;\nint s = adl(p);\n"
    );
    let madl = collect_key_memberships_by_header("bc_adl", &adl_src);
    let bc_e = madl
        .iter()
        .find(|(k, h, _)| *k == SubstKind::BaseClause && h.contains(":E@"))
        .expect("BaseClause key for E<int>");
    assert_ne!(
        bc_e.2,
        KeyOutcomeMembership::EvidenceOnly,
        "ADL walking bases of E<int> must never leave base-clause:E<int> EvidenceOnly"
    );
}

/// Pins function-specialization signature key replay on memo hits across:
/// - warmed inside a failed SFINAE attempt then called for real (order A == order B,
///   `InOutcome` with a `Produced` `Written` owner),
/// - attempt-only (`EvidenceOnly`),
/// - losing overload candidate first then winning explicit-arg call (`InOutcome`,
///   and `EvidenceOnly` without the winning call),
/// - second reach only inside another failed SFINAE attempt (`EvidenceOnly`).
#[test]
fn outcome_membership_fn_spec_memo_replay_order_independence() {
    let prelude = r"
template<bool, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template<class T> struct Wrap { using type = T; };
template<class T> using Id = typename Wrap<T>::type;
template<class T> Id<T> h(T);
template<class T> auto g(T t) -> decltype(h(t), enable_if_t<sizeof(T) == 1, int>());
int g(...);
";
    let order_a = format!("{prelude}\nint r1 = g(1);\nint r2 = h(2);\n");
    let order_b = format!("{prelude}\nint r2 = h(2);\nint r1 = g(1);\n");
    let only = format!("{prelude}\nint r1 = g(1);\n");

    let check_id_alias = |tag: &str, src: &str| {
        parse_with_keys(tag, src, |fe| {
            let wr = &fe.ast.written_refs;
            let idx = wr.subst_outcome_index();
            let (id, _) = wr
                .subst_keys()
                .find(|(_, k)| {
                    k.kind == SubstKind::Alias
                        && fe
                            .ast
                            .decls
                            .get(k.template)
                            .name()
                            .as_ident()
                            .is_some_and(|s| s.as_str(fe.ast.symbols()) == "Id")
                })
                .expect("expected Alias key Id<int>");
            let has_written_prod = idx.key_owners(id).iter().any(|&(o, r)| {
                matches!(o, SubstKeyOwner::Place(SelectionPlace::Written(_)))
                    && r == DelegationRole::Produced
            });
            (idx.key_membership(id), has_written_prod)
        })
    };

    let (mem_a, wp_a) = check_id_alias("fn_memo_a", &order_a);
    let (mem_b, wp_b) = check_id_alias("fn_memo_b", &order_b);
    assert_eq!(mem_a, KeyOutcomeMembership::InOutcome);
    assert_eq!(mem_b, KeyOutcomeMembership::InOutcome);
    assert!(wp_a, "order A must attach alias:Id<int> to a Produced Written place from h(2)");
    assert!(wp_b, "order B must attach alias:Id<int> to a Produced Written place from h(2)");

    let (mem_only, _) = check_id_alias("fn_memo_only", &only);
    assert_eq!(
        mem_only,
        KeyOutcomeMembership::EvidenceOnly,
        "without h(2), alias:Id<int> warmed only inside failing g(1) must be EvidenceOnly"
    );

    // First deduced for a candidate that loses a plain call, then wins a real call.
    let lose_hdr = r"
template<class T> struct Wrap { using type = T; };
template<class T> using Id = typename Wrap<T>::type;
template<class T> Id<T> pick(T, long);
int pick(int, long);
";
    let lose_only = format!("{lose_hdr}\nint a = pick(1, 1);\n");
    let lose_then_win = format!("{lose_hdr}\nint a = pick(1, 1);\nint b = pick<int>(2, 2L);\n");
    assert_eq!(
        check_id_alias("fn_memo_lose_only", &lose_only).0,
        KeyOutcomeMembership::EvidenceOnly
    );
    let (mem_win, wp_win) = check_id_alias("fn_memo_lose_win", &lose_then_win);
    assert_eq!(mem_win, KeyOutcomeMembership::InOutcome);
    assert!(wp_win, "winning call hitting memoized pick<int> must attach a Produced Written place");

    // Second reach of h<int> only inside another failed SFINAE attempt -> stays EvidenceOnly.
    let two_failed = format!(
        "{prelude}\ntemplate<class T> auto g2(T t) -> decltype(h(t), enable_if_t<sizeof(T) == 2, int>());\nint g2(...);\nint r1 = g(1);\nint r2 = g2(1);\n"
    );
    assert_eq!(
        check_id_alias("fn_memo_two_failed", &two_failed).0,
        KeyOutcomeMembership::EvidenceOnly,
        "second reach inside another failed attempt must leave alias:Id<int> EvidenceOnly"
    );
}

/// Pins cross-TU PCH snapshot (`-include-pch`) and C++20 module image
/// (`-fkiln-bmi-image` / `-fmodule-file`) parity when a failed SFINAE attempt
/// warms `VarInit`, `BaseClause`, and a memoized function specialization
/// signature (`alias:Id<int>`) in the PCH/module and the real use runs in the
/// main translation unit.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "exercises PCH and BMI cross-TU promotion for VarInit, BaseClause, and fn_sig_keys"
)]
fn outcome_membership_pch_and_bmi_cross_tu_use_site_promotion() {
    let dir = scratch("pch_bmi_cross_tu_promo");
    let hdr = dir.join("pre.h");
    let pch = dir.join("pre.pch");
    let main_pch = dir.join("main_pch.cpp");
    let mod_path = dir.join("m.cppm");
    let pcm = dir.join("m.pcm");

    let shared_decls = r"
template<bool, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template<class T> struct Wrap { using type = T; };
template<class T> using Id = typename Wrap<T>::type;
template<class A, class B> struct is_base {
  static constexpr bool value = __is_base_of(A, B);
};
struct A {};
struct B {};
template<class T, class = enable_if_t<is_base<A, T>::value>> int f(T);
int f(...);
template<class T, bool V> struct Tag {};
template<class T> struct D : Tag<Id<T>, __is_base_of(A, T)> {};
template<class T, class = enable_if_t<sizeof(D<T>) == 0>> int q(T);
int q(...);
template<class T> Id<T> h(T);
template<class T> auto g(T t) -> decltype(h(t), enable_if_t<sizeof(T) == 1, int>());
int g(...);
inline int warmed_f = f(B{});
inline int warmed_q = q(1);
inline int warmed_g = g(1);
";
    let main_body = r"
static_assert(!is_base<A, B>::value);
D<int> real_d;
int real_h = h(2);
";

    fs::write(&hdr, shared_decls).unwrap();
    fs::write(&main_pch, main_body).unwrap();
    let mod_src = format!("export module m;\nexport {{\n{shared_decls}\n}}\n");
    fs::write(&mod_path, &mod_src).unwrap();

    // Build PCH snapshot.
    let build_pch = Command::new(kiln_bin())
        .args([
            "--target=aarch64-unknown-linux-gnu",
            "-std=c++20",
            "-x",
            "c++-header",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            hdr.to_str().unwrap(),
            "-o",
            pch.to_str().unwrap(),
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        build_pch.status.success(),
        "PCH build failed:\n{}",
        String::from_utf8_lossy(&build_pch.stderr)
    );

    // Precompile C++20 module interface BMI image.
    let build_bmi = Command::new(kiln_bin())
        .args([
            "--target=aarch64-unknown-linux-gnu",
            "-std=c++20",
            "--precompile",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-bmi-image",
            mod_path.to_str().unwrap(),
            "-o",
            pcm.to_str().unwrap(),
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        build_bmi.status.success(),
        "BMI precompile failed:\n{}",
        String::from_utf8_lossy(&build_bmi.stderr)
    );

    let assert_promoted = |ast: &kiln_ast::Ast, label: &str| {
        let wr = &ast.written_refs;
        let idx = wr.subst_outcome_index();
        let find_key = |kind: SubstKind, name: &str| {
            wr.subst_keys()
                .find(|(_, k)| {
                    k.kind == kind
                        && ast
                            .decls
                            .get(k.template)
                            .name()
                            .as_ident()
                            .is_some_and(|s| s.as_str(ast.symbols()) == name)
                })
                .map_or_else(|| panic!("{label}: missing {kind:?} key `{name}`"), |(id, _)| id)
        };
        let vi = find_key(SubstKind::VarInit, "value");
        let bc = find_key(SubstKind::BaseClause, "D");
        let id_alias = find_key(SubstKind::Alias, "Id");
        assert_ne!(
            idx.key_membership(vi),
            KeyOutcomeMembership::EvidenceOnly,
            "{label}: VarInit must never read EvidenceOnly after real static_assert use"
        );
        assert_eq!(
            idx.key_membership(bc),
            KeyOutcomeMembership::InOutcome,
            "{label}: BaseClause must promote to InOutcome"
        );
        assert_eq!(
            idx.key_membership(id_alias),
            KeyOutcomeMembership::InOutcome,
            "{label}: fn-spec memo alias:Id<int> must promote to InOutcome"
        );
        idx.key_membership(vi)
    };

    // 1. PCH consumer: `-include-pch` dump matches `-include` byte-for-byte
    //    (proving all three keys link to the main-file Written places after
    //    snapshot restore), and WrittenRefsSection round-trip preserves
    //    `fn_sig_keys` and all three memberships identically.
    let inc_dump = run_pch_dump_cli(&hdr, &pch, &main_pch, false);
    let pch_dump = run_pch_dump_cli(&hdr, &pch, &main_pch, true);
    assert_eq!(inc_dump, pch_dump, "PCH consumer dump must match -include byte-for-byte");
    let textual_vi_mem = parse_with_keys_args(
        "cross_tu_pch_rt",
        main_body,
        &["-include".to_owned(), hdr.to_str().unwrap().to_owned()],
        |fe| {
            let m = assert_promoted(fe.ast, "textual -include");
            assert!(
                !fe.ast.written_refs.sorted_fn_sig_keys().is_empty(),
                "h<int> must record fn_sig_keys"
            );
            let ast_bytes = kiln_snap::to_bytes(fe.ast);
            let mut w = kiln_snap::Writer::new();
            fe.ast.put_written_refs(&mut w);
            let ref_bytes = w.into_bytes();
            let mut restored: kiln_ast::Ast =
                kiln_snap::from_bytes(&ast_bytes).expect("Ast snapshot decode");
            let mut rd = kiln_snap::Reader::new(&ref_bytes);
            restored
                .get_written_refs(&mut rd, (true, true), 0)
                .expect("WrittenRefsSection restore");
            assert_eq!(
                fe.ast.written_refs.sorted_fn_sig_keys(),
                restored.written_refs.sorted_fn_sig_keys(),
                "PCH WrittenRefsSection must preserve fn_sig_keys"
            );
            let m_rt = assert_promoted(&restored, "PCH WrittenRefsSection");
            assert_eq!(m, m_rt, "PCH WrittenRefsSection must preserve VarInit membership");
            m
        },
    );

    // 2. C++20 module BMI consumer.
    let bmi_main = format!("import m;\n{main_body}");
    parse_with_keys_args(
        "cross_tu_bmi",
        &bmi_main,
        &["-fkiln-bmi-image".to_owned(), format!("-fmodule-file=m={}", pcm.to_str().unwrap())],
        |fe| {
            let m_bmi = assert_promoted(fe.ast, "BMI");
            assert_eq!(m_bmi, textual_vi_mem, "BMI consumer must match textual VarInit membership");
        },
    );
}

const DERIVED_TO_BASE_PRELUDE: &str = r"
template<bool, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
struct A {};
template<class T> struct Tag { int x = 0; virtual ~Tag() {} };
template<class T, bool> struct SelTag { using type = Tag<T>; };
template<class T> struct D : SelTag<T, __is_base_of(A, T)>::type {};
template<class T, class = enable_if_t<sizeof(D<T>) == 0>> int q(T);
int q(...);
";

/// Pins `BaseClause` outcome membership and order independence when an
/// already-complete class template specialization's bases are read through
/// derived-to-base pointer conversions, reference bindings, slicing, casts
/// (including `static_cast` member-pointer upcasts), conditional/comparison
/// conversions, exception handlers, and base-relation traits.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "exercises derived-to-base conversions, casts, catch, and traits in both orders"
)]
fn outcome_membership_base_clause_derived_to_base_conversions() {
    let assert_pair = |label: &str, decls: &str, stmt_attempt: &str, stmt_real: &str| {
        let src_a = format!(
            "{DERIVED_TO_BASE_PRELUDE}\n{decls}\nvoid use_case(bool c) {{\n  (void)c;\n  {stmt_attempt}\n  {stmt_real}\n}}\n"
        );
        let src_b = format!(
            "{DERIVED_TO_BASE_PRELUDE}\n{decls}\nvoid use_case(bool c) {{\n  (void)c;\n  {stmt_real}\n  {stmt_attempt}\n}}\n"
        );
        let ma = collect_key_memberships_by_header(&format!("{label}_a"), &src_a);
        let mb = collect_key_memberships_by_header(&format!("{label}_b"), &src_b);
        assert_eq!(ma, mb, "{label}: memberships must match key-by-key in both orders");
        let bc = ma
            .iter()
            .find(|(k, _, _)| *k == SubstKind::BaseClause)
            .unwrap_or_else(|| panic!("{label}: expected BaseClause key"));
        assert_ne!(
            bc.2,
            KeyOutcomeMembership::EvidenceOnly,
            "{label}: BaseClause must never read EvidenceOnly when real code reads bases"
        );
    };

    // Derived-to-base pointer conversion.
    assert_pair("ptr_conv", "", "int r = q(1);", "D<int>* dp = nullptr; Tag<int>* tp = dp;");

    // Reference binding (variable initialization and qualified function call).
    assert_pair(
        "ref_bind_var",
        "",
        "int r = q(1);",
        "D<int>* dp = nullptr; const Tag<int>& tr = *dp;",
    );
    assert_pair(
        "ref_bind_call",
        "namespace ns { void take(const Tag<int>&); }",
        "int r = q(1);",
        "D<int>* dp = nullptr; D<int>& dr = *dp; ns::take(dr);",
    );

    // Slicing copy-initialization of a base object from a derived object.
    assert_pair("slicing_copy", "", "int r = q(1);", "D<int>* dp = nullptr; Tag<int> b = *dp;");

    // Explicit casts: static_cast ref upcast, ptr downcast, member-pointer
    // upcast (direct and via typedef), and dynamic_cast upcast.
    assert_pair(
        "static_cast_ref_up",
        "",
        "int r = q(1);",
        "D<int>* dp = nullptr; Tag<int>& tr = static_cast<Tag<int>&>(*dp);",
    );
    assert_pair(
        "static_cast_ptr_down",
        "",
        "int r = q(1);",
        "Tag<int>* tp = nullptr; D<int>* dp = static_cast<D<int>*>(tp);",
    );
    assert_pair(
        "static_cast_mp_up",
        "",
        "int r = q(1);",
        "int D<int>::* pm = nullptr; int Tag<int>::* bm = static_cast<int Tag<int>::*>(pm);",
    );
    assert_pair(
        "static_cast_mp_up_typedef",
        "using BaseMP = int Tag<int>::*;",
        "int r = q(1);",
        "int D<int>::* pm = nullptr; BaseMP bm = static_cast<BaseMP>(pm);",
    );
    assert_pair(
        "dynamic_cast_up",
        "",
        "int r = q(1);",
        "D<int>* dp = nullptr; Tag<int>* tp = dynamic_cast<Tag<int>*>(dp);",
    );

    // Conditional operator, pointer comparison, and base-to-derived
    // pointer-to-member conversion.
    assert_pair(
        "cond_op",
        "",
        "int r = q(1);",
        "D<int>* dp = nullptr; Tag<int>* tp = nullptr; auto* res = c ? dp : tp; (void)res;",
    );
    assert_pair(
        "ptr_cmp",
        "",
        "int r = q(1);",
        "D<int>* dp = nullptr; Tag<int>* tp = nullptr; bool eq = (dp == tp); (void)eq;",
    );
    assert_pair(
        "mp_base_to_derived",
        "",
        "int r = q(1);",
        "int Tag<int>::* bm = &Tag<int>::x; int D<int>::* dm = bm; (void)dm;",
    );

    // Exception handler matching.
    assert_pair("catch_ref", "", "int r = q(1);", "try { throw D<int>{}; } catch (Tag<int>&) {}");

    // Base-relation type traits.
    assert_pair(
        "trait_is_base_of",
        "",
        "int r = q(1);",
        "static_assert(__is_base_of(Tag<int>, D<int>));",
    );
    assert_pair(
        "trait_is_convertible",
        "",
        "int r = q(1);",
        "static_assert(__is_convertible(D<int>*, Tag<int>*));",
    );
}

/// Pins `BaseClause` placement for template argument deduction from a base
/// (both orders, including a deduction-only path where no subsequent
/// derived-to-base conversion runs) and confirms a failed SFINAE attempt
/// performing the derived-to-base conversion keeps `BaseClause` `EvidenceOnly`.
#[test]
fn outcome_membership_base_clause_deduction_from_base_and_failed_attempt() {
    // 1. Template argument deduction from a base in a real call (both orders).
    let call_a = format!(
        "{DERIVED_TO_BASE_PRELUDE}\nnamespace ns {{ template<class U> int tb(Tag<U>*); }}\nvoid f() {{ int r = q(1); D<int>* dp = nullptr; int s = ns::tb(dp); (void)r; (void)s; }}\n"
    );
    let call_b = format!(
        "{DERIVED_TO_BASE_PRELUDE}\nnamespace ns {{ template<class U> int tb(Tag<U>*); }}\nvoid f() {{ D<int>* dp = nullptr; int s = ns::tb(dp); int r = q(1); (void)r; (void)s; }}\n"
    );
    let ma = collect_key_memberships_by_header("deduce_base_call_a", &call_a);
    let mb = collect_key_memberships_by_header("deduce_base_call_b", &call_b);
    assert_eq!(ma, mb, "deduction-from-base call memberships must match in both orders");
    let bc = ma.iter().find(|(k, _, _)| *k == SubstKind::BaseClause).expect("BaseClause key");
    assert_eq!(bc.2, KeyOutcomeMembership::InOutcome);

    // 2. Deduction from a base where an earlier parameter fails ICS so only
    //    `deduce_from_bases` reads `D<int>`'s base list: both orders must
    //    record the exact same `Subst(CanTb<D<int>>)` owner on `BaseClause`.
    let concept_owners = |tag: &str, src: &str| {
        parse_with_keys(tag, src, |fe| {
            let wr = &fe.ast.written_refs;
            let idx = wr.subst_outcome_index();
            let bc = wr
                .subst_keys()
                .find(|(_, k)| k.kind == SubstKind::BaseClause)
                .expect("BaseClause key")
                .0;
            let mut owner_kinds: Vec<(SubstKind, DelegationRole)> = idx
                .key_owners(bc)
                .iter()
                .filter_map(|&(o, role)| match o {
                    SubstKeyOwner::Place(SelectionPlace::Subst(h)) => {
                        Some((wr.subst_key(h).kind, role))
                    }
                    _ => None,
                })
                .collect();
            owner_kinds.sort();
            owner_kinds
        })
    };
    let conc_a = format!(
        "{DERIVED_TO_BASE_PRELUDE}\nnamespace ns {{ template<class U> int tb(int, Tag<U>*); }}\ntemplate<class T> concept CanTb = requires (T* dp) {{ ns::tb(\"bad\", dp); }};\nint r = q(1);\nstatic_assert(!CanTb<D<int>>);\n"
    );
    let conc_b = format!(
        "{DERIVED_TO_BASE_PRELUDE}\nnamespace ns {{ template<class U> int tb(int, Tag<U>*); }}\ntemplate<class T> concept CanTb = requires (T* dp) {{ ns::tb(\"bad\", dp); }};\nstatic_assert(!CanTb<D<int>>);\nint r = q(1);\n"
    );
    let oa = concept_owners("deduce_base_concept_a", &conc_a);
    let ob = concept_owners("deduce_base_concept_b", &conc_b);
    assert_eq!(
        oa, ob,
        "deduce_from_bases must record the same BaseClause owners whether D<int> was warmed first or not"
    );
    assert!(
        oa.iter().any(|&(k, _)| k == SubstKind::Satisfaction),
        "deduce_from_bases must attach BaseClause to the Satisfaction key, got {oa:?}"
    );

    // 3. A failed SFINAE attempt performing the D<int>* -> Tag<int>* conversion
    //    (qualified call so ADL does not walk D<int>'s bases): BaseClause stays
    //    EvidenceOnly.
    for (label, sig) in [
        (
            "failed_conv_static_cast",
            "template<class T> auto try_conv(D<T>* p) -> decltype((void)static_cast<Tag<T>*>(p), enable_if_t<sizeof(T) == 99, int>());",
        ),
        (
            "failed_conv_implicit",
            "void sink_tag(Tag<int>*);\ntemplate<class T> auto try_conv(D<T>* p) -> decltype(sink_tag(p), enable_if_t<sizeof(T) == 99, int>());",
        ),
    ] {
        let src = format!(
            "{DERIVED_TO_BASE_PRELUDE}\nnamespace ns {{\n  {sig}\n  int try_conv(...);\n}}\nvoid f() {{ D<int>* dp = nullptr; int r = ns::try_conv(dp); (void)r; }}\n"
        );
        let m = collect_key_memberships_by_header(label, &src);
        let bc = m.iter().find(|(k, _, _)| *k == SubstKind::BaseClause).expect("BaseClause key");
        assert_eq!(
            bc.2,
            KeyOutcomeMembership::EvidenceOnly,
            "{label}: BaseClause used only inside a failing SFINAE conversion must stay EvidenceOnly"
        );
    }
}

/// Cross-TU PCH and C++20 module BMI pin: when a failed attempt in a PCH prefix
/// or module interface completes `D<int>`, a derived-to-base pointer conversion
/// and `static_cast` member-pointer upcast in the main TU promote `BaseClause`
/// out of `EvidenceOnly`.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "exercises PCH and BMI cross-TU promotion for derived-to-base conversions"
)]
fn outcome_membership_base_clause_derived_to_base_cross_tu_pch_and_bmi() {
    let dir = scratch("derived_base_cross_tu");
    let hdr = dir.join("shared.hpp");
    let pch = dir.join("shared.pch");
    let main_ptr = dir.join("main_ptr.cpp");
    let main_mp = dir.join("main_mp.cpp");
    let mod_path = dir.join("mb.cppm");
    let pcm = dir.join("mb.pcm");

    let shared_decls = format!("{DERIVED_TO_BASE_PRELUDE}\ninline int warmed_q = q(1);\n");
    let ptr_body = "void use_ptr() { D<int>* dp = nullptr; Tag<int>* tp = dp; (void)tp; }\n";
    let mp_body = "void use_mp() { int D<int>::* pm = nullptr; int Tag<int>::* bm = static_cast<int Tag<int>::*>(pm); (void)bm; }\n";

    fs::write(&hdr, &shared_decls).unwrap();
    fs::write(&main_ptr, ptr_body).unwrap();
    fs::write(&main_mp, mp_body).unwrap();
    let mod_src = format!("export module mb;\nexport {{\n{shared_decls}\n}}\n");
    fs::write(&mod_path, &mod_src).unwrap();

    let build_pch = Command::new(kiln_bin())
        .args([
            "--target=aarch64-unknown-linux-gnu",
            "-std=c++20",
            "-x",
            "c++-header",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            hdr.to_str().unwrap(),
            "-o",
            pch.to_str().unwrap(),
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        build_pch.status.success(),
        "PCH build failed:\n{}",
        String::from_utf8_lossy(&build_pch.stderr)
    );

    let build_bmi = Command::new(kiln_bin())
        .args([
            "--target=aarch64-unknown-linux-gnu",
            "-std=c++20",
            "--precompile",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-bmi-image",
            mod_path.to_str().unwrap(),
            "-o",
            pcm.to_str().unwrap(),
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        build_bmi.status.success(),
        "BMI precompile failed:\n{}",
        String::from_utf8_lossy(&build_bmi.stderr)
    );

    for (tag, main_file, body) in
        [("cross_tu_ptr_conv", &main_ptr, ptr_body), ("cross_tu_mp_upcast", &main_mp, mp_body)]
    {
        // PCH consumer dump matches textual -include byte-for-byte.
        let inc_dump = run_pch_dump_cli(&hdr, &pch, main_file, false);
        let pch_dump = run_pch_dump_cli(&hdr, &pch, main_file, true);
        assert_eq!(inc_dump, pch_dump, "{tag}: PCH dump must match -include byte-for-byte");

        let assert_not_ev = |ast: &kiln_ast::Ast, label: &str| {
            let wr = &ast.written_refs;
            let idx = wr.subst_outcome_index();
            let bc = wr
                .subst_keys()
                .find(|(_, k)| k.kind == SubstKind::BaseClause)
                .unwrap_or_else(|| panic!("{label}: missing BaseClause key"))
                .0;
            let mem = idx.key_membership(bc);
            assert_ne!(
                mem,
                KeyOutcomeMembership::EvidenceOnly,
                "{label}: BaseClause must not read EvidenceOnly"
            );
            mem
        };

        let textual_mem = parse_with_keys_args(
            &format!("{tag}_pch"),
            body,
            &["-include".to_owned(), hdr.to_str().unwrap().to_owned()],
            |fe| assert_not_ev(fe.ast, &format!("{tag} textual")),
        );

        let bmi_src = format!("import mb;\n{body}");
        parse_with_keys_args(
            &format!("{tag}_bmi"),
            &bmi_src,
            &["-fkiln-bmi-image".to_owned(), format!("-fmodule-file=mb={}", pcm.to_str().unwrap())],
            |fe| {
                let bmi_mem = assert_not_ev(fe.ast, &format!("{tag} BMI"));
                assert_eq!(bmi_mem, textual_mem, "{tag}: BMI must match textual membership");
            },
        );
    }
}

/// Address-of overload resolution (`[over.over]/5`, WP-5479): a template
/// candidate deduced during address resolution and then eliminated (by a
/// matching non-template or by a more specialized template via partial
/// ordering) demotes its signature and constraint keys to `EvidenceOnly`,
/// matching the call form of the same overload set. Controls where the
/// template is selected (`&g<int>`, or only the template matches) stay
/// `InOutcome`.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins every [over.over] address-of form and its call-form parity"
)]
fn outcome_address_of_eliminated_template_candidates_are_evidence_only() {
    let base_hdr = "\
template <bool B, class T> struct en3 { using type = T; };
template <bool B, class T> using en3_t = typename en3<B, T>::type;
";

    let check_membership =
        |tag: &str, src: &str, kind: SubstKind, name: &str, want: KeyOutcomeMembership| {
            parse_with_keys(tag, src, |fe| {
                let wr = &fe.ast.written_refs;
                let idx = wr.subst_outcome_index();
                let key_id = wr
                    .subst_keys()
                    .find(|(_, k)| {
                        k.kind == kind
                            && fe
                                .ast
                                .decls
                                .get(k.template)
                                .name()
                                .as_ident()
                                .is_some_and(|s| s.as_str(fe.ast.symbols()) == name)
                    })
                    .unwrap_or_else(|| {
                        panic!(
                            "{tag}: expected {kind:?} key `{name}`\ndump:\n{}",
                            wr.dump(fe.ast, fe.sm, fe.main_file)
                        )
                    })
                    .0;
                assert_eq!(
                    idx.key_membership(key_id),
                    want,
                    "{tag}: wrong membership for {kind:?} `{name}`\ndump:\n{}",
                    wr.dump(fe.ast, fe.sm, fe.main_file)
                );
            });
        };

    let check_call_not_in_outcome = |tag: &str, src: &str, kind: SubstKind, name: &str| {
        parse_with_keys(tag, src, |fe| {
            let wr = &fe.ast.written_refs;
            let idx = wr.subst_outcome_index();
            if let Some((key_id, _)) = wr.subst_keys().find(|(_, k)| {
                k.kind == kind
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == name)
            }) {
                assert_eq!(
                    idx.key_membership(key_id),
                    KeyOutcomeMembership::EvidenceOnly,
                    "{tag}: call-form eliminated {kind:?} `{name}` must read EvidenceOnly\ndump:\n{}",
                    wr.dump(fe.ast, fe.sm, fe.main_file)
                );
            }
        });
    };

    // Call-form parity baseline: `g(0)` selects `int g(int)` and leaves
    // `alias:en3_t<true, int>` absent or `EvidenceOnly` (never in outcome).
    let free_set = format!(
        "{base_hdr}\
         template <class T> en3_t<true, T> g(T);\n\
         int g(int);\n"
    );
    check_call_not_in_outcome(
        "addr_call_baseline",
        &format!("{free_set}int r = g(0);\n"),
        SubstKind::Alias,
        "en3_t",
    );

    // Every free-function address-of form where `int g(int)` eliminates the template.
    let free_forms = [
        ("addr_init_amp", "int (*real)(int) = &g;\n"),
        ("addr_init_bare", "int (*real)(int) = g;\n"),
        ("addr_static_cast", "auto real = static_cast<int (*)(int)>(g);\n"),
        ("addr_fn_arg", "void take(int (*)(int));\nvoid u() { take(g); }\n"),
        ("addr_nttp", "template <int (*F)(int)> struct H {};\nH<&g> h;\n"),
        ("addr_return", "using Fp = int (*)(int);\nFp ret() { return &g; }\n"),
    ];
    for (tag, tail) in free_forms {
        check_membership(
            tag,
            &format!("{free_set}{tail}"),
            SubstKind::Alias,
            "en3_t",
            KeyOutcomeMembership::EvidenceOnly,
        );
    }

    // Member function `&M::g` (non-static and static), plus implicit member
    // inside `M`, compared against the member call form.
    let member_set = format!(
        "{base_hdr}\
         struct M {{\n\
           template <class T> en3_t<true, T> g(T);\n\
           int g(int);\n\
           template <class T> static en3_t<true, T> s(T);\n\
           static int s(int);\n\
           static int (*implicit_addr())(int) {{ return s; }}\n\
         }};\n"
    );
    check_call_not_in_outcome(
        "addr_member_call_baseline",
        &format!("{member_set}int u(M &m) {{ return m.g(0); }}\n"),
        SubstKind::Alias,
        "en3_t",
    );
    check_membership(
        "addr_member_ptr",
        &format!("{member_set}int (M::*real)(int) = &M::g;\n"),
        SubstKind::Alias,
        "en3_t",
        KeyOutcomeMembership::EvidenceOnly,
    );
    check_membership(
        "addr_static_member_ptr",
        &format!("{member_set}int (*real)(int) = &M::s;\n"),
        SubstKind::Alias,
        "en3_t",
        KeyOutcomeMembership::EvidenceOnly,
    );

    // Satisfaction variant: constrained template eliminated by non-template;
    // `Satisfaction` key reads `EvidenceOnly` in address-of and is absent or
    // `EvidenceOnly` in call form.
    let sat_set = "\
template <class T> concept IsInt = __is_same(T, int);
template <class T> requires IsInt<T> int g(T);
int g(int);
";
    check_call_not_in_outcome(
        "addr_sat_call_baseline",
        &format!("{sat_set}int r = g(0);\n"),
        SubstKind::Satisfaction,
        "g",
    );
    check_membership(
        "addr_sat_eliminated",
        &format!("{sat_set}int (*real)(int) = &g;\n"),
        SubstKind::Satisfaction,
        "g",
        KeyOutcomeMembership::EvidenceOnly,
    );

    // Partial ordering: both `g(T)` and `g(T*)` match `int*(*)(int*)`; `g(T*)`
    // beats `g(T)` by partial ordering, so `en3_t<true, int*>` reads
    // `EvidenceOnly` and `en3_t<false, int*>` reads `InOutcome` in both call
    // and address-of forms.
    let po_set = format!(
        "{base_hdr}\
         template <class T> en3_t<true, T> g(T);\n\
         template <class T> en3_t<false, T *> g(T *);\n"
    );
    parse_with_keys(
        "addr_po_call_baseline",
        &format!("{po_set}int *r = g(static_cast<int *>(nullptr));\n"),
        |fe| {
            let wr = &fe.ast.written_refs;
            let idx = wr.subst_outcome_index();
            let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
            for (kid, k) in wr.subst_keys() {
                if k.kind != SubstKind::Alias {
                    continue;
                }
                let hdr =
                    wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file).key_identity(kid).header;
                if hdr.contains("en3_t") && hdr.contains("<true,") {
                    assert_eq!(
                        idx.key_membership(kid),
                        KeyOutcomeMembership::EvidenceOnly,
                        "addr_po_call_baseline: loser en3_t<true, int*> must read EvidenceOnly\n{dump}"
                    );
                } else if hdr.contains("en3_t") && hdr.contains("<false,") {
                    assert_eq!(
                        idx.key_membership(kid),
                        KeyOutcomeMembership::InOutcome,
                        "addr_po_call_baseline: winner en3_t<false, int*> must read InOutcome\n{dump}"
                    );
                }
            }
        },
    );
    parse_with_keys("addr_po_eliminated", &format!("{po_set}int *(*real)(int *) = &g;\n"), |fe| {
        let wr = &fe.ast.written_refs;
        let idx = wr.subst_outcome_index();
        let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        let mut saw_loser = false;
        let mut saw_winner = false;
        for (kid, k) in wr.subst_keys() {
            if k.kind != SubstKind::Alias {
                continue;
            }
            let hdr = ctx.key_identity(kid).header;
            if hdr.contains("en3_t") && hdr.contains("<true,") {
                saw_loser = true;
                assert_eq!(
                    idx.key_membership(kid),
                    KeyOutcomeMembership::EvidenceOnly,
                    "addr_po_eliminated: loser en3_t<true, int*> must read EvidenceOnly\n{dump}"
                );
            } else if hdr.contains("en3_t") && hdr.contains("<false,") {
                saw_winner = true;
                assert_eq!(
                    idx.key_membership(kid),
                    KeyOutcomeMembership::InOutcome,
                    "addr_po_eliminated: winner en3_t<false, int*> must read InOutcome\n{dump}"
                );
            }
        }
        assert!(saw_loser && saw_winner, "addr_po_eliminated: expected both en3_t keys\n{dump}");
    });

    // Controls where the template IS selected: `&g<int>` and only-template-matches.
    check_membership(
        "addr_control_explicit_targ",
        &format!("{free_set}int (*real)(int) = &g<int>;\n"),
        SubstKind::Alias,
        "en3_t",
        KeyOutcomeMembership::InOutcome,
    );
    check_membership(
        "addr_control_only_template",
        &format!("{base_hdr}template <class T> en3_t<true, T> g(T);\nint (*real)(int) = &g;\n"),
        SubstKind::Alias,
        "en3_t",
        KeyOutcomeMembership::InOutcome,
    );
}

/// Regression test (WP-5479): keeping `BaseClause` keys out of
/// `spec_partial_keys` ensures a partial specialization whose own `BaseClause`
/// key has a miss does not poison `collect_accepted_partial_delegation` for an
/// enclosing class template's `BaseClause` key — the outer key keeps
/// `unaccounted=0` and its `delegation=base-clause:...` edge.
#[test]
fn outcome_base_clause_delegation_preserved_when_child_has_miss() {
    let src = "\
template <bool V> struct bc { using type = bc<V>; static constexpr bool value = V; };
struct S { ~S() noexcept(false); };
template <class T> struct helper {
  static bc<noexcept(static_cast<T*>(nullptr)->~T())> probe(int);
  static bc<false> probe(...);
  using type = decltype(probe(0));
};
template <class T, bool = false> struct inner;
template <class T> struct inner<T, false> : helper<T>::type {};
template <class T> struct outer : inner<T>::type {};
static_assert(!outer<S>::value);
";
    parse_with_keys("base_clause_child_miss_delegation", src, |fe| {
        let wr = &fe.ast.written_refs;
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        let outer_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::BaseClause
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "outer")
            })
            .unwrap_or_else(|| panic!("missing BaseClause key for outer<S>\n{dump}"))
            .0;
        let inner_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::BaseClause
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "inner")
            })
            .unwrap_or_else(|| panic!("missing BaseClause key for inner<S, false>\n{dump}"))
            .0;
        assert_eq!(
            wr.subst_key(outer_k).unaccounted(),
            Some(0),
            "outer<S> BaseClause must remain unaccounted=0:\n{dump}"
        );
        let delegates_to_inner = wr
            .subst_delegations(outer_k)
            .iter()
            .any(|&d| wr.subst_delegation_key(d) == Some(inner_k));
        assert!(
            delegates_to_inner,
            "outer<S> BaseClause must delegate to inner<S, false> BaseClause:\n{dump}"
        );
    });
}

/// Entity-part key placed under a `ClassDefinition`-unplaced parent (WP-5479):
/// `base-clause:Trait<int>` is placed at `subst:default:Elem<int>#1` (no own
/// `place_incomplete`), while `default:Elem<int>#1` carries
/// `PlaceIncomplete::ClassDefinition`, so `base-clause:Trait<int>` counts as
/// `NestedPlaceEnd::Reason` and keeps `KeyOutcomeMembership::Unplaced(ClassDefinition)`
/// at both compat 19 and 22.
#[test]
fn outcome_entity_part_under_class_definition_parent_is_nested_reason() {
    let src = "\
template <bool B> struct bc { static constexpr bool value = B; };
template <class T> struct Trait : bc<__is_final(T)> {};
template <class T, bool = Trait<T>::value> struct Elem {};
template <class T> struct Box { Elem<T> e; };
Box<int> b;
";
    for compat in [19u32, 22u32] {
        let compat_flag = format!("-fclang-compat={compat}");
        parse_with_keys_args(
            &format!("entity_part_nested_reason_c{compat}"),
            src,
            &[compat_flag],
            |fe| {
                let wr = &fe.ast.written_refs;
                let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
                let trait_k = wr
                    .subst_keys()
                    .find(|(_, k)| {
                        k.kind == SubstKind::BaseClause
                            && fe
                                .ast
                                .decls
                                .get(k.template)
                                .name()
                                .as_ident()
                                .is_some_and(|s| s.as_str(fe.ast.symbols()) == "Trait")
                    })
                    .unwrap_or_else(|| panic!("compat={compat}: missing Trait BaseClause\n{dump}"))
                    .0;
                let elem_k = wr
                    .subst_keys()
                    .find(|(_, k)| {
                        k.kind == SubstKind::DefaultArg
                            && fe
                                .ast
                                .decls
                                .get(k.template)
                                .name()
                                .as_ident()
                                .is_some_and(|s| s.as_str(fe.ast.symbols()) == "Elem")
                    })
                    .unwrap_or_else(|| panic!("compat={compat}: missing Elem DefaultArg\n{dump}"))
                    .0;

                assert_eq!(
                    wr.subst_attempt_places_with_roles(trait_k).collect::<Vec<_>>(),
                    vec![(SelectionPlace::Subst(elem_k), DelegationRole::Produced)],
                    "compat={compat}: Trait<int> must be placed under default:Elem<int>#1\n{dump}"
                );
                assert_eq!(
                    wr.subst_place_incomplete(trait_k),
                    None,
                    "compat={compat}: Trait<int> has no own place_incomplete\n{dump}"
                );
                assert_eq!(
                    wr.subst_place_incomplete(elem_k),
                    Some(PlaceIncomplete::ClassDefinition),
                    "compat={compat}: Elem<int>#1 must carry ClassDefinition\n{dump}"
                );
                let ends = wr.nested_place_ends();
                assert_eq!(
                    ends[trait_k.index()],
                    Some(kiln_ast::written_refs::NestedPlaceEnd::Reason),
                    "compat={compat}: Trait<int> must count as nested-place Reason\n{dump}"
                );
                let idx = wr.subst_outcome_index();
                assert_eq!(
                    idx.key_membership(trait_k),
                    KeyOutcomeMembership::Unplaced(PlaceIncomplete::ClassDefinition),
                    "compat={compat}: Trait<int> membership must propagate ClassDefinition\n{dump}"
                );
            },
        );
    }
}

/// Pins partial-ordering elimination in address-of template resolution
/// (`address_template_candidates`): both `g(T)` and `g(T*)` match `int*(*)(int*)`;
/// the less specialized `g(T)`'s `en3_t<true, int*>` reads `EvidenceOnly` and
/// the selected `g(T*)`'s `en3_t<false, int*>` reads `InOutcome`, matching call form.
#[test]
fn outcome_address_of_partial_ordering_demotes_loser() {
    let set = "\
template <bool B, class T> struct en3 { using type = T; };
template <bool B, class T> using en3_t = typename en3<B, T>::type;
template <class T> en3_t<true, T> g(T);
template <class T> en3_t<false, T *> g(T *);
";
    for (tag, tail) in [
        ("po_call", "int *r = g(static_cast<int *>(nullptr));\n"),
        ("po_addr", "int *(*p)(int *) = &g;\n"),
    ] {
        parse_with_keys(tag, &format!("{set}{tail}"), |fe| {
            let wr = &fe.ast.written_refs;
            let idx = wr.subst_outcome_index();
            let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
            let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
            let mut saw_loser = false;
            let mut saw_winner = false;
            for (kid, k) in wr.subst_keys() {
                if k.kind != SubstKind::Alias {
                    continue;
                }
                let hdr = ctx.key_identity(kid).header;
                if hdr.contains("en3_t") && hdr.contains("<true,") {
                    saw_loser = true;
                    assert_eq!(
                        idx.key_membership(kid),
                        KeyOutcomeMembership::EvidenceOnly,
                        "{tag}: loser en3_t<true, int*> must read EvidenceOnly\n{dump}"
                    );
                } else if hdr.contains("en3_t") && hdr.contains("<false,") {
                    saw_winner = true;
                    assert_eq!(
                        idx.key_membership(kid),
                        KeyOutcomeMembership::InOutcome,
                        "{tag}: winner en3_t<false, int*> must read InOutcome\n{dump}"
                    );
                }
            }
            assert!(saw_winner, "{tag}: missing winner en3_t<false, int*>\n{dump}");
            if tag == "po_addr" {
                assert!(saw_loser, "{tag}: missing loser en3_t<true, int*>\n{dump}");
            }
        });
    }
}

/// Pins constraint-subsumption elimination of a non-template overload in
/// address-of resolution (`prefer_non_templates`): the less constrained `C1`
/// overload's `Satisfaction` key reads `EvidenceOnly` while the winning `C2`
/// overload's reads `InOutcome`, matching the call form.
#[test]
fn outcome_address_of_beaten_constrained_nontemplate_demotes_loser() {
    let set = "\
template <class T> concept C1 = sizeof(T) > 0;
template <class T> concept C2 = C1<T> && sizeof(T) >= 1;
template <class T> struct W {
  static int g(int) requires C1<T>;
  static int g(int) requires C2<T>;
};
";
    for (tag, tail) in [
        ("subsumed_call", "int r = W<int>::g(0);\n"),
        ("subsumed_addr", "int (*p)(int) = &W<int>::g;\n"),
    ] {
        parse_with_keys(tag, &format!("{set}{tail}"), |fe| {
            let wr = &fe.ast.written_refs;
            let idx = wr.subst_outcome_index();
            let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
            let mut sats: Vec<_> = wr
                .subst_keys()
                .filter(|(_, k)| {
                    k.kind == SubstKind::Satisfaction
                        && fe
                            .ast
                            .decls
                            .get(k.template)
                            .name()
                            .as_ident()
                            .is_some_and(|s| s.as_str(fe.ast.symbols()) == "g")
                })
                .map(|(kid, k)| {
                    (fe.sm.line_col(fe.ast.decls.get(k.template).loc()).unwrap().line, kid)
                })
                .collect();
            sats.sort_unstable_by_key(|&(line, _)| line);
            assert_eq!(sats.len(), 2, "{tag}: expected 2 Satisfaction keys for W<int>::g\n{dump}");
            assert_eq!(
                idx.key_membership(sats[0].1),
                KeyOutcomeMembership::EvidenceOnly,
                "{tag}: beaten C1 overload Satisfaction must read EvidenceOnly\n{dump}"
            );
            assert_eq!(
                idx.key_membership(sats[1].1),
                KeyOutcomeMembership::InOutcome,
                "{tag}: winning C2 overload Satisfaction must read InOutcome\n{dump}"
            );
        });
    }
}

/// Pins elimination of an unsatisfied constrained non-template overload in
/// address-of resolution (`prefer_non_templates`) when a template wins: the
/// unsatisfied non-template's `Satisfaction` key reads `EvidenceOnly` and the
/// winning template's `en3_t` key reads `InOutcome`, matching the call form.
#[test]
fn outcome_address_of_unsatisfied_constrained_nontemplate_demotes_loser() {
    let set = "\
template <bool B, class T> struct en3 { using type = T; };
template <bool B, class T> using en3_t = typename en3<B, T>::type;
template <class T> concept IsChar = __is_same(T, char);
template <class T> struct W {
  static int g(int) requires IsChar<T>;
  template <class U> static en3_t<true, U> g(U);
};
";
    for (tag, tail) in [
        ("unsat_nt_call", "int r = W<int>::g(0);\n"),
        ("unsat_nt_addr", "int (*p)(int) = &W<int>::g;\n"),
    ] {
        parse_with_keys(tag, &format!("{set}{tail}"), |fe| {
            let wr = &fe.ast.written_refs;
            let idx = wr.subst_outcome_index();
            let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
            let sat_k = wr
                .subst_keys()
                .find(|(_, k)| {
                    k.kind == SubstKind::Satisfaction
                        && fe
                            .ast
                            .decls
                            .get(k.template)
                            .name()
                            .as_ident()
                            .is_some_and(|s| s.as_str(fe.ast.symbols()) == "g")
                })
                .unwrap_or_else(|| panic!("{tag}: missing Satisfaction key for W<int>::g\n{dump}"))
                .0;
            let alias_k = wr
                .subst_keys()
                .find(|(_, k)| {
                    k.kind == SubstKind::Alias
                        && fe
                            .ast
                            .decls
                            .get(k.template)
                            .name()
                            .as_ident()
                            .is_some_and(|s| s.as_str(fe.ast.symbols()) == "en3_t")
                })
                .unwrap_or_else(|| panic!("{tag}: missing Alias key for en3_t\n{dump}"))
                .0;
            assert_eq!(
                idx.key_membership(sat_k),
                KeyOutcomeMembership::EvidenceOnly,
                "{tag}: unsatisfied non-template Satisfaction must read EvidenceOnly\n{dump}"
            );
            assert_eq!(
                idx.key_membership(alias_k),
                KeyOutcomeMembership::InOutcome,
                "{tag}: winning template en3_t must read InOutcome\n{dump}"
            );
        });
    }
}

/// Pins failed template deduction / unsatisfied template constraint in
/// address-of resolution (`address_template_candidates`): when `K<long>` is
/// false and non-template `g(long)` wins, the template's `Satisfaction` key
/// reads `EvidenceOnly`, matching the call form.
#[test]
fn outcome_address_of_unsatisfied_template_constraint_demotes_loser() {
    let set = "\
template <class T> concept K = __is_same(T, int);
template <class T> requires K<T> int g(T);
int g(long);
";
    // Call form may skip deducing the template when non-template `g(long)` is
    // an exact match or may record the template's Satisfaction as EvidenceOnly.
    parse_with_keys("unsat_tmpl_call", &format!("{set}int r = g(0L);\n"), |fe| {
        let wr = &fe.ast.written_refs;
        let idx = wr.subst_outcome_index();
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        if let Some((sat_k, _)) = wr.subst_keys().find(|(_, k)| {
            k.kind == SubstKind::Satisfaction
                && fe
                    .ast
                    .decls
                    .get(k.template)
                    .name()
                    .as_ident()
                    .is_some_and(|s| s.as_str(fe.ast.symbols()) == "g")
        }) {
            assert_eq!(
                idx.key_membership(sat_k),
                KeyOutcomeMembership::EvidenceOnly,
                "unsat_tmpl_call: unsatisfied template Satisfaction must read EvidenceOnly\n{dump}"
            );
        }
    });
    parse_with_keys("unsat_tmpl_addr", &format!("{set}int (*p)(long) = &g;\n"), |fe| {
        let wr = &fe.ast.written_refs;
        let idx = wr.subst_outcome_index();
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        let sat_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Satisfaction
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "g")
            })
            .unwrap_or_else(|| panic!("unsat_tmpl_addr: missing Satisfaction key for g\n{dump}"))
            .0;
        assert_eq!(
            idx.key_membership(sat_k),
            KeyOutcomeMembership::EvidenceOnly,
            "unsat_tmpl_addr: unsatisfied template Satisfaction must read EvidenceOnly\n{dump}"
        );
    });
}

/// Pins explicit template-id loser demotion in targetless/early address-of
/// resolution (`single_template_spec_counted`): `&g<int>` selects the more
/// specialized `g(T, int)` (`en3_t<false, int>` -> `InOutcome`) and demotes the
/// less specialized `g(T, U)` (`en3_t<true, int>` -> `EvidenceOnly`), matching
/// the call form.
#[test]
fn outcome_address_of_explicit_template_id_less_specialized_demotes_loser() {
    let set = "\
template <bool B, class T> struct en3 { using type = T; };
template <bool B, class T> using en3_t = typename en3<B, T>::type;
template <class T, class U = int> en3_t<true, T> g(T, U);
template <class T> en3_t<false, T> g(T, int);
";
    for (tag, tail) in [
        ("expl_po_call", "int r = g<int>(0, 0);\n"),
        ("expl_po_addr", "using P = decltype(&g<int>);\n"),
    ] {
        parse_with_keys(tag, &format!("{set}{tail}"), |fe| {
            let wr = &fe.ast.written_refs;
            let idx = wr.subst_outcome_index();
            let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
            let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
            let mut saw_loser = false;
            let mut saw_winner = false;
            for (kid, k) in wr.subst_keys() {
                if k.kind != SubstKind::Alias {
                    continue;
                }
                let hdr = ctx.key_identity(kid).header;
                if hdr.contains("en3_t") && hdr.contains("<true,") {
                    saw_loser = true;
                    assert_eq!(
                        idx.key_membership(kid),
                        KeyOutcomeMembership::EvidenceOnly,
                        "{tag}: less specialized g<int>(T, U) en3_t<true, int> must read EvidenceOnly\n{dump}"
                    );
                } else if hdr.contains("en3_t") && hdr.contains("<false,") {
                    saw_winner = true;
                    assert_eq!(
                        idx.key_membership(kid),
                        KeyOutcomeMembership::InOutcome,
                        "{tag}: winning g<int>(T, int) en3_t<false, int> must read InOutcome\n{dump}"
                    );
                }
            }
            assert!(saw_winner, "{tag}: missing winner en3_t<false, int>\n{dump}");
            if tag == "expl_po_addr" {
                assert!(saw_loser, "{tag}: missing loser en3_t<true, int>\n{dump}");
            }
        });
    }
}

/// Pins explicit template-id failed constraint demotion in targetless
/// address-of resolution (`single_template_spec_counted`): `&g<long>` drops
/// the unsatisfied `K<long>` template (`EvidenceOnly`) while the unconstrained
/// overload wins (`InOutcome`), matching the call form.
#[test]
fn outcome_address_of_explicit_template_id_unsatisfied_demotes_loser() {
    let set = "\
template <bool B, class T> struct en3 { using type = T; };
template <bool B, class T> using en3_t = typename en3<B, T>::type;
template <class T> concept K = __is_same(T, int);
template <class T> requires K<T> int g(T);
template <class T> en3_t<true, T> g(T, int);
";
    // Call form may skip checking `g(T)` due to arity mismatch or record its
    // Satisfaction as EvidenceOnly; winning `en3_t` is InOutcome in both.
    parse_with_keys("expl_unsat_call", &format!("{set}long r = g<long>(0L, 0);\n"), |fe| {
        let wr = &fe.ast.written_refs;
        let idx = wr.subst_outcome_index();
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        if let Some((sat_k, _)) = wr.subst_keys().find(|(_, k)| {
            k.kind == SubstKind::Satisfaction
                && fe
                    .ast
                    .decls
                    .get(k.template)
                    .name()
                    .as_ident()
                    .is_some_and(|s| s.as_str(fe.ast.symbols()) == "g")
        }) {
            assert_eq!(
                idx.key_membership(sat_k),
                KeyOutcomeMembership::EvidenceOnly,
                "expl_unsat_call: unsatisfied g<long> Satisfaction must read EvidenceOnly\n{dump}"
            );
        }
        let alias_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "en3_t")
            })
            .unwrap_or_else(|| panic!("expl_unsat_call: missing Alias key for en3_t\n{dump}"))
            .0;
        assert_eq!(
            idx.key_membership(alias_k),
            KeyOutcomeMembership::InOutcome,
            "expl_unsat_call: winning g<long>(long, int) en3_t must read InOutcome\n{dump}"
        );
    });
    parse_with_keys("expl_unsat_addr", &format!("{set}long (*p)(long, int) = &g<long>;\n"), |fe| {
        let wr = &fe.ast.written_refs;
        let idx = wr.subst_outcome_index();
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        let sat_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Satisfaction
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "g")
            })
            .unwrap_or_else(|| panic!("expl_unsat_addr: missing Satisfaction key for g\n{dump}"))
            .0;
        let alias_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "en3_t")
            })
            .unwrap_or_else(|| panic!("expl_unsat_addr: missing Alias key for en3_t\n{dump}"))
            .0;
        assert_eq!(
            idx.key_membership(sat_k),
            KeyOutcomeMembership::EvidenceOnly,
            "expl_unsat_addr: unsatisfied g<long> Satisfaction must read EvidenceOnly\n{dump}"
        );
        assert_eq!(
            idx.key_membership(alias_k),
            KeyOutcomeMembership::InOutcome,
            "expl_unsat_addr: winning g<long>(long, int) en3_t must read InOutcome\n{dump}"
        );
    });
}

/// Pins ambiguous constrained non-template set demotion in address-of
/// resolution (`prefer_non_templates`): neither `C1` nor `C2` subsumes the
/// other, so both `Satisfaction` keys read `EvidenceOnly`, matching the
/// ambiguous call form.
#[test]
fn outcome_address_of_ambiguous_constrained_nontemplates_demotes_all() {
    let set = "\
template <class T> concept C1 = sizeof(T) > 0;
template <class T> concept C2 = alignof(T) > 0;
template <class T> struct W {
  static int g(int) requires C1<T>;
  static int g(int) requires C2<T>;
};
";
    for (tag, tail) in [
        ("amb_nt_call", "int r = W<int>::g(0);\n"),
        ("amb_nt_addr", "int (*p)(int) = &W<int>::g;\n"),
    ] {
        parse_with_keys_expect_errors(tag, &format!("{set}{tail}"), |fe| {
            let wr = &fe.ast.written_refs;
            let idx = wr.subst_outcome_index();
            let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
            let sats: Vec<_> = wr
                .subst_keys()
                .filter(|(_, k)| {
                    k.kind == SubstKind::Satisfaction
                        && fe
                            .ast
                            .decls
                            .get(k.template)
                            .name()
                            .as_ident()
                            .is_some_and(|s| s.as_str(fe.ast.symbols()) == "g")
                })
                .map(|(kid, _)| kid)
                .collect();
            assert_eq!(sats.len(), 2, "{tag}: expected 2 Satisfaction keys for W<int>::g\n{dump}");
            for kid in sats {
                assert_eq!(
                    idx.key_membership(kid),
                    KeyOutcomeMembership::EvidenceOnly,
                    "{tag}: ambiguous constrained non-template Satisfaction must read EvidenceOnly\n{dump}"
                );
            }
        });
    }
}

/// Pins ambiguous template set demotion in address-of resolution
/// (`prefer_non_templates` when `kept_direct` is empty and `templates.len() > 1`):
/// both matching templates' `en3_t` and `Satisfaction` keys read `EvidenceOnly`,
/// matching the ambiguous call form.
#[test]
fn outcome_address_of_ambiguous_templates_demotes_all() {
    let set = "\
template <bool B, class T> struct en3 { using type = T; };
template <bool B, class T> using en3_t = typename en3<B, T>::type;
template <class T> concept C1 = sizeof(T) > 0;
template <class T> concept C2 = alignof(T) > 0;
template <class T> requires C1<T> en3_t<true, T> g(T);
template <class T> requires C2<T> en3_t<false, T> g(T);
";
    for (tag, tail) in
        [("amb_tmpl_call", "int r = g(0);\n"), ("amb_tmpl_addr", "int (*p)(int) = &g;\n")]
    {
        parse_with_keys_expect_errors(tag, &format!("{set}{tail}"), |fe| {
            let wr = &fe.ast.written_refs;
            let idx = wr.subst_outcome_index();
            let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
            let aliases: Vec<_> = wr
                .subst_keys()
                .filter(|(_, k)| {
                    k.kind == SubstKind::Alias
                        && fe
                            .ast
                            .decls
                            .get(k.template)
                            .name()
                            .as_ident()
                            .is_some_and(|s| s.as_str(fe.ast.symbols()) == "en3_t")
                })
                .map(|(kid, _)| kid)
                .collect();
            assert_eq!(aliases.len(), 2, "{tag}: expected 2 en3_t keys\n{dump}");
            for kid in aliases {
                assert_eq!(
                    idx.key_membership(kid),
                    KeyOutcomeMembership::EvidenceOnly,
                    "{tag}: ambiguous template en3_t must read EvidenceOnly\n{dump}"
                );
            }
        });
    }
}

/// Pins no-match diagnostic-note demotion in address-of resolution
/// (`addr_no_match_notes`): when no overload matches the target function type,
/// re-probing templates to produce diagnostic notes must not upgrade their
/// signature keys to `InOutcome`; `en3_t<true, int>` stays `EvidenceOnly`.
#[test]
fn outcome_address_of_no_match_notes_demotes_reprobed_template() {
    let src = "\
template <bool B, class T> struct en3 { using type = T; };
template <bool B, class T> using en3_t = typename en3<B, T>::type;
template <class T> en3_t<true, T> g(T);
double (*p)(int) = &g;
";
    parse_with_keys_expect_errors("no_match_addr", src, |fe| {
        let wr = &fe.ast.written_refs;
        let idx = wr.subst_outcome_index();
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        let alias_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "en3_t")
            })
            .unwrap_or_else(|| panic!("no_match_addr: missing en3_t key\n{dump}"))
            .0;
        assert_eq!(
            idx.key_membership(alias_k),
            KeyOutcomeMembership::EvidenceOnly,
            "no_match_addr: re-probed template en3_t must remain EvidenceOnly\n{dump}"
        );
    });
}

/// Pins promoted charged-child delegation edges in `subst_delegations`
/// (§18.14.12):
/// 1. Path (ii): when a recording key scope with `unaccounted == 0` reuses a
///    memoized function specialization whose captured signature key has a
///    charged closure (here, `TA<int>` delegates to a failed deduction),
///    closing the scope promotes `TA<int>` into `subst_delegations(caller)`
///    with `DelegationRole::Attempt` (not in `subst_produced_delegations`),
///    while `TA<int>`'s row-linked `SelectionPlace::Spec` place link inside
///    `CleanCaller<int>` keeps `DelegationRole::Produced` (and no
///    `SelectionPlace::Subst(caller)` link exists).
/// 2. Path (i): when a recording key scope sheds a key-homed non-attempt
///    `Satisfaction` key whose closure is charged (e.g. a constrained
///    constructor checked under `__is_constructible`), closing the scope
///    promotes that key into `subst_delegations(caller)` with
///    `DelegationRole::Attempt`, while its `SelectionPlace::Subst(caller)`
///    place link retains its stamped role.
/// 3. Path (iii): when a recording key scope with `unaccounted == 0` places a
///    charged `VarInit` entity-part key at a use inside `k`
///    (`note_part_key_use`), closing the scope promotes that `VarInit` key
///    into `subst_delegations(k)` with `DelegationRole::Attempt`, while its
///    `SelectionPlace::Subst(k)` place link keeps `DelegationRole::Produced`
///    and its `key_membership` stays `KeyOutcomeMembership::InOutcome`.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins replay, shed, and entity-part promoted delegation paths"
)]
fn outcome_promoted_charged_child_adds_attempt_delegation_edge() {
    // Part 1: receiving key has unaccounted == 0, reuses memoized `sigf<int>`
    // whose signature key `TA<int>` is charged by a failed deduction child.
    let src_replay = "\
template <class U> void probe(U, typename U::missing *);
int probe(...);
template <class T> using TA = decltype(probe(T{}, nullptr));
template <class T> TA<T> sigf(T);
using warm = decltype(sigf(0));
template <class T> using CleanCaller = decltype(sigf(T{}));
using r = CleanCaller<int>;
";
    parse_with_keys("promoted_replay_unaccounted_zero", src_replay, |fe| {
        let wr = &fe.ast.written_refs;
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        let caller_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "CleanCaller")
            })
            .unwrap_or_else(|| panic!("missing CleanCaller key\n{dump}"))
            .0;
        let ta_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "TA")
            })
            .unwrap_or_else(|| panic!("missing TA key\n{dump}"))
            .0;
        assert_eq!(
            wr.subst_key(caller_k).unaccounted(),
            Some(0),
            "CleanCaller<int> itself must have unaccounted == 0\n{dump}"
        );
        let role_in_deleg = wr
            .subst_delegations_with_roles(caller_k)
            .find(|&(d, _)| wr.subst_delegation_key(d) == Some(ta_k))
            .map(|(_, role)| role);
        assert_eq!(
            role_in_deleg,
            Some(DelegationRole::Attempt),
            "CleanCaller<int> must gain a promoted DelegationRole::Attempt edge to TA<int>\n{dump}"
        );
        assert!(
            wr.subst_attempt_places_with_roles(ta_k).any(|(p, r)| matches!(
                p,
                SelectionPlace::Spec(_)
            ) && r
                == DelegationRole::Produced),
            "Spec call-row place link for TA<int> inside CleanCaller<int> must remain Produced\n{dump}"
        );
        assert!(
            !wr.subst_attempt_places_with_roles(ta_k)
                .any(|(p, _)| p == SelectionPlace::Subst(caller_k)),
            "TA<int> must have no Subst(CleanCaller<int>) link (only the Spec call-row link)\n{dump}"
        );
        assert!(
            !wr.subst_produced_delegations(caller_k)
                .any(|d| wr.subst_delegation_key(d) == Some(ta_k)),
            "promoted Attempt edge to TA<int> must not appear in subst_produced_delegations\n{dump}"
        );
    });

    // Part 2: receiving key sheds a key-homed charged Satisfaction key inside
    // `__is_constructible(VC<long>)` and promotes it with DelegationRole::Attempt.
    let src_shed = "\
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> constexpr bool dc = __is_constructible(T);
template <class T> struct VC : TrB<T>::type {
  using own = T;
  VC() requires dc<own> && __is_convertible(VC *, Meta *) = default;
};
template <class X> using DC = IC<bool, __is_constructible(X)>;
constexpr int z = sizeof(VC<long>);
using r = DC<VC<long>>;
";
    parse_with_keys("promoted_shed_satisfaction", src_shed, |fe| {
        let wr = &fe.ast.written_refs;
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        let dc_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "DC")
            })
            .unwrap_or_else(|| panic!("missing DC key\n{dump}"))
            .0;
        let sat_k = wr
            .subst_keys()
            .find(|(_, k)| k.kind == SubstKind::Satisfaction)
            .unwrap_or_else(|| panic!("missing Satisfaction key for VC<long>::VC\n{dump}"))
            .0;
        let role_in_deleg = wr
            .subst_delegations_with_roles(dc_k)
            .find(|&(d, _)| wr.subst_delegation_key(d) == Some(sat_k))
            .map(|(_, role)| role);
        assert_eq!(
            role_in_deleg,
            Some(DelegationRole::Attempt),
            "DC<VC<long>> must gain a promoted DelegationRole::Attempt edge to sat:VC<long>::VC\n{dump}"
        );
        assert!(
            wr.subst_attempt_places_with_roles(sat_k)
                .any(|(p, r)| p == SelectionPlace::Subst(dc_k) && r == DelegationRole::Attempt),
            "shed Satisfaction key must retain its Subst(DC) place link\n{dump}"
        );
    });

    // Part 3: path (iii) — a charged `VarInit` entity-part key newly placed at
    // a use inside `UseWarm<Missing>` (`unaccounted == 0`) via
    // `note_part_key_use` gains a promoted `DelegationRole::Attempt` edge while
    // its `SelectionPlace::Subst(UseWarm)` place link retains
    // `DelegationRole::Produced` and its `key_membership` stays `InOutcome`.
    let src_var_init = "\
template <class T, T> struct SameType;
template <class T> struct fp {};
struct Missing {};
template <class T> class has_fp {
 public:
  typedef void (*Sig)(const T &);
  template <class U> static char test(SameType<Sig, &U::format> *);
  template <class U> static double test(...);
  static bool const value = (sizeof(test<fp<T>>(0)) == 1);
};
static_assert(!has_fp<Missing>::value);
template <class T> using UseWarm = decltype(has_fp<T>::value);
using r = UseWarm<Missing>;
";
    parse_with_keys("promoted_var_init_entity_part", src_var_init, |fe| {
        let wr = &fe.ast.written_refs;
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
        let use_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "UseWarm")
            })
            .unwrap_or_else(|| panic!("missing UseWarm key\n{dump}"))
            .0;
        let var_init_k = wr
            .subst_keys()
            .find(|(_, k)| k.kind == SubstKind::VarInit)
            .unwrap_or_else(|| panic!("missing VarInit key\n{dump}"))
            .0;
        assert_eq!(
            wr.subst_key(use_k).unaccounted(),
            Some(0),
            "UseWarm<Missing> must have unaccounted == 0\n{dump}"
        );
        let role_in_deleg = wr
            .subst_delegations_with_roles(use_k)
            .find(|&(d, _)| wr.subst_delegation_key(d) == Some(var_init_k))
            .map(|(_, role)| role);
        assert_eq!(
            role_in_deleg,
            Some(DelegationRole::Attempt),
            "UseWarm<Missing> must gain a promoted DelegationRole::Attempt edge to var-init\n{dump}"
        );
        assert!(
            !wr.subst_produced_delegations(use_k)
                .any(|d| wr.subst_delegation_key(d) == Some(var_init_k)),
            "promoted Attempt edge to var-init must not appear in subst_produced_delegations\n{dump}"
        );
        assert!(
            wr.subst_attempt_places_with_roles(var_init_k).any(|(p, r)| {
                p == SelectionPlace::Subst(use_k) && r == DelegationRole::Produced
            }),
            "Subst(UseWarm) place link for var-init must retain DelegationRole::Produced\n{dump}"
        );
        assert_eq!(
            ctx.key_membership(var_init_k),
            KeyOutcomeMembership::InOutcome,
            "var-init placed with Produced role must remain KeyOutcomeMembership::InOutcome\n{dump}"
        );
    });
}

/// Two halves of one route (§18.14.12). A receiving key `CleanCaller<M>`
/// gains a promoted `DelegationRole::Attempt` edge to `var-init:v<M>`, which
/// is placed only at `SelectionPlace::Spec`. And a key whose own account is 0
/// (`TA<M>`) has no certificate when a key it reads has none, without another
/// change of its lines: here a default argument whose concept left an operand
/// unchecked that counts (WP-5745).
#[test]
#[allow(clippy::too_many_lines, reason = "pins the edge, the certified flip and its control")]
fn outcome_promoted_edge_and_uncertified_child_flip() {
    let named = |fe: &FrontEnd<'_, '_>, kind: SubstKind, name: &str, dump: &str| {
        fe.ast
            .written_refs
            .subst_keys()
            .find(|(_, k)| {
                k.kind == kind
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == name)
            })
            .unwrap_or_else(|| panic!("missing {name} key\n{dump}"))
            .0
    };

    let src_edge = "\
template <class T, T> struct SameType;
template <class T> struct fp {};
struct M {};
template <class T> class has_fp {
 public:
  typedef void (*Sig)(const T &);
  template <class U> static char test(SameType<Sig, &U::format> *);
  template <class U> static double test(...);
  static bool const value = (sizeof(test<fp<T>>(0)) == 1);
};
template <class T> constexpr bool v = has_fp<T>::value;
static_assert(!v<M>);
template <class T> decltype(v<T>) *g(T);
using warm_g = decltype(g(M{}));
template <class T> using CleanCaller = decltype(g(T{}));
using r = CleanCaller<M>;
";
    parse_with_keys("promoted_edge_to_var_init", src_edge, |fe| {
        let wr = &fe.ast.written_refs;
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        let caller_k = named(fe, SubstKind::Alias, "CleanCaller", &dump);
        let v_k = named(fe, SubstKind::VarInit, "v", &dump);
        assert_eq!(wr.subst_key(caller_k).unaccounted(), Some(0), "{dump}");
        let role = wr
            .subst_delegations_with_roles(caller_k)
            .find(|&(d, _)| wr.subst_delegation_key(d) == Some(v_k))
            .map(|(_, role)| role);
        assert_eq!(role, Some(DelegationRole::Attempt), "CleanCaller<M> -> var-init:v<M>\n{dump}");
        assert!(
            wr.subst_attempt_places_with_roles(v_k).any(|(p, r)| {
                matches!(p, SelectionPlace::Spec(_)) && r == DelegationRole::Produced
            }),
            "var-init:v<M> must retain its Spec call-row place link with Produced role\n{dump}"
        );
        assert!(
            !wr.subst_attempt_places_with_roles(v_k)
                .any(|(p, _)| p == SelectionPlace::Subst(caller_k)),
            "var-init:v<M> must not carry a Subst(CleanCaller<M>) link\n{dump}"
        );
        let cert = wr.subst_certified(fe.ast);
        assert!(cert[caller_k.index()] && cert[v_k.index()], "{dump}");
    });

    // The control differs in the operand that is not checked.
    let block = |tag: &str, either: &str, certified: bool| -> Vec<String> {
        let source = format!(
            "\
struct M {{}};
template <class T> concept Any = sizeof(T) > 0;
template <class T> concept Either = {either};
template <class T, bool B = Either<T>> struct Box {{ using type = int; }};
template <class T> using TA = typename Box<T>::type;
using r = TA<M>;
"
        );
        parse_with_keys(tag, &source, |fe| {
            let wr = &fe.ast.written_refs;
            let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
            let ta_k = named(fe, SubstKind::Alias, "TA", &dump);
            assert_eq!(wr.subst_key(ta_k).unaccounted(), Some(0), "{dump}");
            assert_eq!(wr.subst_certified(fe.ast)[ta_k.index()], certified, "{dump}");
            let child = wr
                .subst_delegations(ta_k)
                .iter()
                .find_map(|&d| wr.subst_delegation_key(d))
                .unwrap_or_else(|| panic!("TA<M> reads no key\n{dump}"));
            assert_eq!(wr.subst_certified(fe.ast)[child.index()], certified, "{dump}");
            dump.lines()
                .filter(|l| l.starts_with("keys  key=alias:TA@") && !l.contains(" skipped="))
                .map(str::to_owned)
                .collect()
        })
    };
    let flip = block("uncertified_child_flip", "sizeof(T *) > 0 || Any<T>", false);
    let control = block("uncertified_child_control", "sizeof(T *) > 0", true);
    let (Some(a), Some(b)) = (flip[0].strip_suffix("cert=0"), control[0].strip_suffix("cert=1"))
    else {
        panic!("{flip:?}\n{control:?}")
    };
    assert_eq!((a, &flip[1..]), (b, &control[1..]));
}

/// Pins the remaining §18.14.12 promoted-edge clauses (WP-5519):
/// 1. `Failed` `Deduction` close (`close_deduction_key_inner`): a failing
///    function-template deduction that reuses a memoized specialization whose
///    signature key `TA<int>` is charged gains a promoted
///    `DelegationRole::Attempt` edge to `TA<int>` AND records a
///    `SelectionPlace::Subst(ded_k)` place link (with `DelegationRole::Produced`)
///    for the `sfinae_attempt_keys` child because the owner closes `Failed`.
/// 2. `SelectionPlace::TokenLess` link: reusing a memoized converting
///    constructor template whose signature key `TA<int>` is charged links
///    `TA<int>` at a fresh `SelectionPlace::TokenLess` row (retaining
///    `DelegationRole::Produced`) and promotes `TA<int>` with
///    `DelegationRole::Attempt` into the receiving `unaccounted == 0` key.
/// 3. Already-reachable exclusion: when `TA<int>` is already transitively
///    reachable (2 hops via `Mid<int>`) from the receiving key's existing
///    delegations, replaying `sigf(T{})` adds no direct `Attempt` edge to
///    `TA<int>`.
/// 4. Non-`BaseClause` exclusion: a placed `BaseClause` child key whose
///    closure is charged is never promoted into a `DelegationRole::Attempt`
///    edge on a non-reading caller.
/// 5. `Rejected` `Deduction` close + `sfinae_attempt_keys` `Subst(k)` link:
///    when a function template's default template argument replays a memoized
///    specialization with a charged signature key and a subsequent parameter
///    cannot be deduced, closing the `Deduction` key `Rejected` promotes a
///    `DelegationRole::Attempt` edge to the charged child and links it at
///    `SelectionPlace::Subst(ded_k)` with role `Produced` (while the cold
///    control without the warming specialization forms `TA<int>` directly
///    inside the rejected deduction as `EvidenceOnly` with no prior `Written`
///    place, so its `Attempt` edge does not depend on promotion).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins Failed/Rejected Deduction-close, TokenLess, 2-hop BFS dedup, and BaseClause exclusion"
)]
fn outcome_promoted_edge_deduction_tokenless_dedup_and_base_clause() {
    // 1. Failed Deduction close + sfinae_attempt_keys Subst(k) link.
    let src_ded_failed = "\
template <class U> void probe(U, typename U::missing *);
int probe(...);
template <class T> using TA = decltype(probe(T{}, nullptr));
template <class T> TA<T> sigf(T);
using warm = decltype(sigf(0));
template <class T> int try_ded(T, decltype(sigf(T{})) * = nullptr, typename T::nonexistent * = nullptr);
int try_ded(...);
using r = decltype(try_ded(0));
";
    parse_with_keys("promoted_failed_deduction_close", src_ded_failed, |fe| {
        let wr = &fe.ast.written_refs;
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        let ta_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "TA")
            })
            .unwrap_or_else(|| panic!("missing TA key\n{dump}"))
            .0;
        let ded_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Deduction
                    && k.outcome == SubstOutcome::Failed
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "try_ded")
            })
            .unwrap_or_else(|| panic!("missing Failed Deduction key for try_ded\n{dump}"))
            .0;
        let role_in_deleg = wr
            .subst_delegations_with_roles(ded_k)
            .find(|&(d, _)| wr.subst_delegation_key(d) == Some(ta_k))
            .map(|(_, role)| role);
        assert_eq!(
            role_in_deleg,
            Some(DelegationRole::Attempt),
            "Failed Deduction key try_ded<int> must gain promoted Attempt edge to TA<int>\n{dump}"
        );
        assert!(
            !wr.subst_produced_delegations(ded_k).any(|d| wr.subst_delegation_key(d) == Some(ta_k)),
            "promoted Attempt edge on Failed Deduction must not appear in subst_produced_delegations\n{dump}"
        );
        assert!(
            wr.subst_attempt_places_with_roles(ta_k).any(|(p, r)| {
                p == SelectionPlace::Subst(ded_k) && r == DelegationRole::Produced
            }),
            "sfinae_attempt_keys child TA<int> must gain Subst(ded_k) link with Produced role when ded_k closes Failed\n{dump}"
        );
    });

    // 2. SelectionPlace::TokenLess promoted child (reused converting constructor template).
    let src_tokenless = "\
template <class U> void probe(U, typename U::missing *);
int probe(...);
template <class T> using TA = decltype(probe(T{}, nullptr));
struct Dst {
  template <class T, class = TA<T>> Dst(T);
};
void take_dst(Dst);
using warm = decltype(take_dst(0));
template <class T> using CleanConv = decltype(take_dst(T{}));
using r = CleanConv<int>;
";
    parse_with_keys("promoted_tokenless_converting_ctor", src_tokenless, |fe| {
        let wr = &fe.ast.written_refs;
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        let ta_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "TA")
            })
            .unwrap_or_else(|| panic!("missing TA key\n{dump}"))
            .0;
        let conv_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "CleanConv")
            })
            .unwrap_or_else(|| panic!("missing CleanConv key\n{dump}"))
            .0;
        assert_eq!(wr.subst_key(conv_k).unaccounted(), Some(0), "CleanConv unaccounted\n{dump}");
        let role_in_deleg = wr
            .subst_delegations_with_roles(conv_k)
            .find(|&(d, _)| wr.subst_delegation_key(d) == Some(ta_k))
            .map(|(_, role)| role);
        assert_eq!(
            role_in_deleg,
            Some(DelegationRole::Attempt),
            "CleanConv<int> must gain promoted Attempt edge to TA<int>\n{dump}"
        );
        assert!(
            wr.subst_attempt_places_with_roles(ta_k).any(|(p, r)| {
                matches!(p, SelectionPlace::TokenLess(_)) && r == DelegationRole::Produced
            }),
            "TA<int> must be linked at a fresh SelectionPlace::TokenLess row with Produced role\n{dump}"
        );
    });

    // 3. Already-reachable exclusion (BFS): when `TA<int>` is already reachable
    // transitively (2 hops via `Mid<int>`) from the receiving key's existing
    // delegations, replaying `sigf(T{})` adds no direct `Attempt` edge to
    // `TA<int>`.
    let src_already_reached = "\
template <class U> void probe(U, typename U::missing *);
int probe(...);
template <class T> using TA = decltype(probe(T{}, nullptr));
template <class T> using Mid = TA<T>;
template <class T> TA<T> sigf(T);
using warm = decltype(sigf(0));
template <class T> using AlreadyHas = decltype((void)sizeof(Mid<T>), sigf(T{}));
using r = AlreadyHas<int>;
";
    parse_with_keys("promoted_already_reachable_no_dup", src_already_reached, |fe| {
        let wr = &fe.ast.written_refs;
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        let ta_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "TA")
            })
            .unwrap_or_else(|| panic!("missing TA key\n{dump}"))
            .0;
        let mid_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "Mid")
            })
            .unwrap_or_else(|| panic!("missing Mid key\n{dump}"))
            .0;
        let has_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "AlreadyHas")
            })
            .unwrap_or_else(|| panic!("missing AlreadyHas key\n{dump}"))
            .0;
        assert!(
            wr.subst_delegations(has_k).iter().any(|&d| wr.subst_delegation_key(d) == Some(mid_k)),
            "AlreadyHas<int> must delegate directly to Mid<int>\n{dump}"
        );
        assert!(
            wr.subst_delegations(mid_k).iter().any(|&d| wr.subst_delegation_key(d) == Some(ta_k)),
            "Mid<int> must delegate directly to TA<int>\n{dump}"
        );
        let direct_to_ta: Vec<DelegationRole> = wr
            .subst_delegations_with_roles(has_k)
            .filter(|&(d, _)| wr.subst_delegation_key(d) == Some(ta_k))
            .map(|(_, role)| role)
            .collect();
        assert!(
            direct_to_ta.is_empty(),
            "transitively reachable TA<int> (via Mid<int>) must gain no direct promoted edge on AlreadyHas<int>, got {direct_to_ta:?}\n{dump}"
        );
    });

    // 4. Non-BaseClause exclusion: a placed charged BaseClause child key is
    // never promoted into an Attempt delegation edge when the caller does not
    // read its bases.
    let src_base_clause = "\
template <class U> void probe(U, typename U::missing *);
int probe(...);
template <class T> struct Tag { using type = decltype(probe(T{}, nullptr)); };
template <class T> struct EmptyBase {};
template <class T> struct Derived : EmptyBase<typename Tag<T>::type> { int x; };
template <class T> using ReadSize = decltype(sizeof(Derived<T>));
using r = ReadSize<long>;
";
    parse_with_keys("promoted_base_clause_not_promoted", src_base_clause, |fe| {
        let wr = &fe.ast.written_refs;
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        let read_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "ReadSize")
            })
            .unwrap_or_else(|| panic!("missing ReadSize key\n{dump}"))
            .0;
        let bc_k = wr
            .subst_keys()
            .find(|(_, k)| k.kind == SubstKind::BaseClause)
            .unwrap_or_else(|| panic!("missing BaseClause key\n{dump}"))
            .0;
        assert!(
            wr.subst_attempt_places(bc_k).contains(&SelectionPlace::Subst(read_k)),
            "BaseClause key must be placed at Subst(ReadSize)\n{dump}"
        );
        assert!(
            !wr.subst_delegations(read_k).iter().any(|&d| wr.subst_delegation_key(d) == Some(bc_k)),
            "placed BaseClause key must not be promoted into subst_delegations(ReadSize)\n{dump}"
        );
    });

    // 5. Rejected Deduction close + sfinae_attempt_keys Subst(k) link + cold control.
    let src_ded_rejected = "\
template <class U> void probe(U, typename U::missing *);
int probe(...);
template <class T> using TA = decltype(probe(T{}, nullptr));
template <class T> TA<T> sigf(T);
using warm = decltype(sigf(0));
template <class T, class D = decltype(sigf(T{})), class N> int try_rej(T);
int try_rej(...);
using r = decltype(try_rej(0));
";
    parse_with_keys("promoted_rejected_deduction_close", src_ded_rejected, |fe| {
        let wr = &fe.ast.written_refs;
        let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
        let ta_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Alias
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "TA")
            })
            .unwrap_or_else(|| panic!("missing TA key\n{dump}"))
            .0;
        let ded_k = wr
            .subst_keys()
            .find(|(_, k)| {
                k.kind == SubstKind::Deduction
                    && k.outcome == SubstOutcome::Rejected
                    && fe
                        .ast
                        .decls
                        .get(k.template)
                        .name()
                        .as_ident()
                        .is_some_and(|s| s.as_str(fe.ast.symbols()) == "try_rej")
            })
            .unwrap_or_else(|| panic!("missing Rejected Deduction key for try_rej\n{dump}"))
            .0;
        let role_in_deleg = wr
            .subst_delegations_with_roles(ded_k)
            .find(|&(d, _)| wr.subst_delegation_key(d) == Some(ta_k))
            .map(|(_, role)| role);
        assert_eq!(
            role_in_deleg,
            Some(DelegationRole::Attempt),
            "Rejected Deduction key try_rej<int> must gain promoted Attempt edge to TA<int>\n{dump}"
        );
        assert!(
            !wr.subst_produced_delegations(ded_k).any(|d| wr.subst_delegation_key(d) == Some(ta_k)),
            "promoted Attempt edge on Rejected Deduction must not appear in subst_produced_delegations\n{dump}"
        );
        assert!(
            wr.subst_attempt_places_with_roles(ta_k).any(|(p, r)| {
                p == SelectionPlace::Subst(ded_k) && r == DelegationRole::Produced
            }),
            "sfinae_attempt_keys child TA<int> must gain Subst(ded_k) link with Produced role when ded_k closes Rejected\n{dump}"
        );
        let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
        assert_eq!(
            ctx.key_membership(ta_k),
            KeyOutcomeMembership::InOutcome,
            "warm TA<int> stays InOutcome\n{dump}"
        );
    });

    // Cold control (without `warm`): TA<int> is formed directly inside the
    // Rejected deduction (never replayed from a prior memoized specialization),
    // so `TA<int>` has only the `Subst(ded_k)` place (no prior `Written` place),
    // is `EvidenceOnly`, and `ded_k` records its direct `Attempt` edge without
    // needing promotion.
    let src_ded_rejected_cold = "\
template <class U> void probe(U, typename U::missing *);
int probe(...);
template <class T> using TA = decltype(probe(T{}, nullptr));
template <class T> TA<T> sigf(T);
template <class T, class D = decltype(sigf(T{})), class N> int try_rej(T);
int try_rej(...);
using r = decltype(try_rej(0));
";
    parse_with_keys(
        "promoted_rejected_deduction_close_cold_control",
        src_ded_rejected_cold,
        |fe| {
            let wr = &fe.ast.written_refs;
            let dump = wr.dump(fe.ast, fe.sm, fe.main_file);
            let ta_k = wr
                .subst_keys()
                .find(|(_, k)| {
                    k.kind == SubstKind::Alias
                        && fe
                            .ast
                            .decls
                            .get(k.template)
                            .name()
                            .as_ident()
                            .is_some_and(|s| s.as_str(fe.ast.symbols()) == "TA")
                })
                .unwrap_or_else(|| panic!("missing TA key in cold control\n{dump}"))
                .0;
            let ded_k = wr
                .subst_keys()
                .find(|(_, k)| {
                    k.kind == SubstKind::Deduction
                        && k.outcome == SubstOutcome::Rejected
                        && fe
                            .ast
                            .decls
                            .get(k.template)
                            .name()
                            .as_ident()
                            .is_some_and(|s| s.as_str(fe.ast.symbols()) == "try_rej")
                })
                .unwrap_or_else(|| {
                    panic!("missing Rejected Deduction key for try_rej in cold control\n{dump}")
                })
                .0;
            let role_in_deleg = wr
                .subst_delegations_with_roles(ded_k)
                .find(|&(d, _)| wr.subst_delegation_key(d) == Some(ta_k))
                .map(|(_, role)| role);
            assert_eq!(
                role_in_deleg,
                Some(DelegationRole::Attempt),
                "cold control without warm still records direct Attempt edge to TA<int>\n{dump}"
            );
            let cold_places: Vec<_> = wr.subst_attempt_places_with_roles(ta_k).collect();
            assert_eq!(
                cold_places,
                vec![(SelectionPlace::Subst(ded_k), DelegationRole::Produced)],
                "cold control TA<int> must be placed solely at Subst(ded_k) with no prior Written place\n{dump}"
            );
            let ctx = wr.subst_outcome_context(fe.ast, fe.sm, fe.main_file);
            assert_eq!(
                ctx.key_membership(ta_k),
                KeyOutcomeMembership::EvidenceOnly,
                "cold control TA<int> must be EvidenceOnly\n{dump}"
            );
        },
    );
}

/// The rows of the qualifier of a destructor name that the object's class
/// supplies, `p->N::W<int>::~W<int>()`, in the key of a deduction that fails
/// after it: each component names its own part, `N` what the class calls `N`
/// (WP-6189).
#[test]
fn failed_deduction_keys_each_qualifier_component_of_a_destructor_name() {
    let src = r"
template <class T> T dv() noexcept;
struct Z {};
namespace N {
template <class X> struct W {};
namespace M { template <class X> struct W {}; }
}
struct S : Z {
  struct N {
    template <class X> using W = Z;
    struct M { template <class X> using W = Z; };
  };
};
template <class T> auto two(int) -> decltype(dv<T *>()->N::template W<int>::~W<int>(), T::nope);
template <class T> char two(...);
template <class T>
auto three(int) -> decltype(dv<T *>()->N::M::template W<int>::~W<int>(), T::nope);
template <class T> char three(...);
static_assert(sizeof(two<S>(0)) == 1 && sizeof(three<S>(0)) == 1);
";
    parse_with_keys("failed_deduction_dtor_qualifier", src, |fe| {
        let ast = fe.ast;
        let wr = &ast.written_refs;
        let name = |d| match ast.decls.get(d).name().as_ident() {
            Some(s) => s.as_str(ast.symbols()).to_owned(),
            None => String::new(),
        };
        let rows = |function: &str| {
            let (id, _) = wr
                .subst_keys()
                .find(|(_, k)| k.kind == SubstKind::Deduction && name(k.template) == function)
                .unwrap_or_else(|| panic!("no deduction key of {function}"));
            let mut rows: Vec<_> = wr
                .subst_rows(id)
                .iter()
                .filter(|r| matches!(wr.get(r.entry).role, RefRole::Nns | RefRole::Type))
                .map(|r| {
                    let e = wr.get(r.entry);
                    let mut path = r.entity.map(name).unwrap_or_default();
                    let mut up = r.entity.and_then(|d| ast.semantic_parent(d));
                    while let Some(p) = up.filter(|&p| !name(p).is_empty()) {
                        path = format!("{}::{path}", name(p));
                        up = ast.semantic_parent(p);
                    }
                    (e.range.lo, format!("{} -> {path}", fe.sm.span_text(e.range).unwrap()))
                })
                .collect();
            rows.sort();
            rows.into_iter().map(|(_, r)| r).collect::<Vec<_>>()
        };
        assert_eq!(rows("two"), ["N -> S::N", "W -> S::N::W", "W -> S::N::W"]);
        assert_eq!(
            rows("three"),
            ["N -> S::N", "M -> S::N::M", "W -> S::N::M::W", "W -> S::N::M::W"]
        );
    });
}

/// `p.N::W<int>::~W<int>()` and `p.N::M::B::~B()` in a constraint and in a
/// return type, where the lookup in the object's class fails, before the class
/// gets the names and after: the answer changes, so the key of the first unit
/// must name the `S::N` that the lookup searched and the name that failed in it
/// (WP-6274). No row says something else about the same name.
#[test]
#[allow(clippy::too_many_lines, reason = "pins four constraints and a return type by one reader")]
fn keys_name_the_class_scope_where_a_destructor_name_lookup_fails() {
    let unit = |members: &str, ret: usize| {
        format!(
            r"
template <class T> T dv() noexcept;
namespace N {{
struct B {{}};
template <class> struct W {{}};
namespace M {{ struct B {{}}; }}
namespace K {{}}
}}
struct S {{ struct N {{ {members} }}; }};
template <class T> requires (noexcept(dv<T &>().N::B::~B())) char (&last(int))[2];
template <class T> char last(...);
template <class T>
requires (noexcept(dv<T &>().N::template W<int>::~W<int>())) char (&id(int))[2];
template <class T> char id(...);
template <class T> requires (noexcept(dv<T &>().N::M::B::~B())) char (&middle(int))[2];
template <class T> char middle(...);
template <class T> requires (noexcept(dv<T &>().N::K::~B())) char (&type(int))[2];
template <class T> char type(...);
template <class T> auto ret(int)
    -> decltype(dv<T &>().N::template W<int>::~W<int>(), *(char (*)[2])0);
template <class T> char ret(...);
static_assert(sizeof(last<S>(0)) == {ret} && sizeof(id<S>(0)) == {ret});
static_assert(sizeof(type<S>(0)) == {ret});
static_assert(sizeof(middle<S>(0)) == {ret} && sizeof(ret<S>(0)) == {ret});
"
        )
    };
    let after = "template <class> using W = S; typedef S B, K; struct M { typedef S B; };";
    for level in ["22", "19"] {
        let args = [format!("-fclang-compat={level}")];
        for (members, size) in [("", 1), (after, 2)] {
            let what = if size == 1 { "before" } else { "after" };
            let name = format!("dtor_lookup_fails_{what}_{level}");
            parse_with_keys_args(&name, &unit(members, size), &args, |fe| {
                let ast = fe.ast;
                let wr = &ast.written_refs;
                let certified = wr.subst_certified(ast);
                let name = |d| match ast.decls.get(d).name().as_ident() {
                    Some(s) => s.as_str(ast.symbols()).to_owned(),
                    None => String::new(),
                };
                let path = |d: Option<_>| {
                    let mut path = d.map_or("(unresolved)".to_owned(), name);
                    let mut up = d.and_then(|d| ast.semantic_parent(d));
                    while let Some(p) = up.filter(|&p| !name(p).is_empty()) {
                        path = format!("{}::{path}", name(p));
                        up = ast.semantic_parent(p);
                    }
                    path
                };
                let rows = |kind, function: &str| {
                    let (id, _) = wr
                        .subst_keys()
                        .find(|(_, k)| k.kind == kind && name(k.template) == function)
                        .unwrap_or_else(|| panic!("no {kind:?} key of {function}"));
                    let mut rows: Vec<_> = wr
                        .subst_rows(id)
                        .iter()
                        .filter(|r| matches!(wr.get(r.entry).role, RefRole::Nns | RefRole::Type))
                        .map(|r| {
                            let range = wr.get(r.entry).range;
                            let text = fe.sm.span_text(range).unwrap();
                            (range.lo, format!("{text} -> {}", path(r.entity)))
                        })
                        .collect();
                    rows.sort();
                    rows.dedup();
                    (certified[id.index()], rows.into_iter().map(|(_, r)| r).collect::<Vec<_>>())
                };
                let sat = |function| rows(SubstKind::Satisfaction, function);
                let ded = |function| rows(SubstKind::Deduction, function);
                // The skipped places of a constraint's key: the text from its
                // name `dv` up to the place, and the reason.
                let skipped = |function: &str| {
                    let (id, _) = wr
                        .subst_keys()
                        .find(|(_, k)| {
                            k.kind == SubstKind::Satisfaction && name(k.template) == function
                        })
                        .unwrap();
                    let text = |e| fe.sm.span_text(wr.get(e).range);
                    let dv = wr
                        .subst_rows(id)
                        .iter()
                        .find(|r| text(r.entry) == Some("dv"))
                        .map(|r| wr.get(r.entry).range.lo)
                        .unwrap();
                    let places = wr.subst_skipped_names(id).iter();
                    let places = places.map(|n| {
                        let front = fe.sm.span_text(Span::new(dv, n.at)).unwrap();
                        (front.to_owned(), n.reason)
                    });
                    places.collect::<Vec<_>>()
                };
                if size == 1 {
                    // `~Q` is looked up first.
                    let want = |names: &[&str]| names.iter().map(|&s| s.to_owned()).collect();
                    let n = "N -> S::N";
                    // Every name that was looked up has its row, and still no
                    // certificate: since WP-5745 the `T` of `dv<T &>` inside
                    // `noexcept(...)` is charged as a skipped place, although
                    // the row of `dv` shows that it was substituted (WP-6305).
                    assert_eq!(sat("last"), (false, want(&[n, "B -> (unresolved)"])));
                    assert_eq!(sat("id"), (false, want(&[n, "W -> (unresolved)"])));
                    assert_eq!(sat("middle"), (false, want(&[n, "M -> (unresolved)"])));
                    for function in ["last", "id", "middle"] {
                        let at_t = [("dv<".to_owned(), SkipReason::Unknown)];
                        assert_eq!(skipped(function), at_t, "{function}");
                    }
                    // `B` is not reached, and not accounted for: no certificate.
                    assert_eq!(sat("type"), (false, want(&[n, "K -> (unresolved)"])));
                    assert_eq!(ded("ret").1, want(&[n, "W -> (unresolved)"]) as Vec<String>);
                } else {
                    // `ret` succeeds and has no key of a failed deduction.
                    for (_, rows) in [sat("last"), sat("id"), sat("middle"), sat("type")] {
                        assert_eq!(rows[0], "N -> S::N");
                        assert!(rows.iter().all(|r| !r.ends_with("(unresolved)")), "{rows:?}");
                    }
                }
            });
        }
    }
}

/// The class `S` of the object inherits the first name of the qualifier, from
/// one or two bases up. Each key names `S` as the class that was searched
/// (`naming_class`), not only the base that has the name: a member of that name
/// added to `S` hides it and changes the answer (WP-6274).
#[test]
fn keys_name_the_object_class_when_a_base_has_the_name_of_a_destructor_qualifier() {
    let good = "template <class> using W = S; typedef S B; struct M { typedef S B; };";
    for (bases, class) in [
        ("struct E { struct N {}; struct Self {}; };", "struct S : E"),
        ("struct F { struct N {}; struct Self {}; }; struct E : F {};", "struct S : E"),
        (
            "struct E { struct N {}; struct Self {}; }; struct F { struct N; struct Self; };",
            "struct S : E, F",
        ),
    ] {
        // Two bases have the name: a using-declaration selects one.
        let using = if class.ends_with('F') { "using E::N; using E::Self;" } else { "" };
        for edited in [false, true] {
            let members = if edited {
                format!("struct N {{ {good} }}; struct Self {{ {good} }};")
            } else {
                using.to_owned()
            };
            let ret = if edited { 2 } else { 1 };
            let names = [
                "dv<T &>().N::B::~B()",
                "dv<T *>()->N::B::~B()",
                "dv<T &>().N::template W<int>::~W<int>()",
                "dv<T *>()->N::template W<int>::~W<int>()",
                "dv<T &>().N::M::B::~B()",
                "dv<T &>().Self::B::~B()",
                "dv<T *>()->Self::M::B::~B()",
                "dv<T &>().Self::template W<int>::~W()",
            ];
            let mut src = format!(
                r"
template <class T> T dv() noexcept;
namespace N {{ struct B {{}}; template <class> struct W {{}}; namespace M {{ struct B {{}}; }} }}
struct S;
{bases}
{class} {{ {members} }};
"
            );
            for (i, name) in names.iter().enumerate() {
                let _ = write!(
                    src,
                    r"
template <class T> using A{i} = decltype({name});
template <class T> char (&alias{i}(A{i}<T> *))[2];
template <class T> char alias{i}(...);
template <class T> auto ret{i}(int) -> decltype({name}, *(char (*)[2])0);
template <class T> char ret{i}(...);
static_assert(sizeof(alias{i}<S>(0)) == {ret} && sizeof(ret{i}<S>(0)) == {ret});
"
                );
            }
            for level in ["-fclang-compat=22", "-fclang-compat=19"] {
                let what = format!("{class} edited={edited} {level}");
                parse_with_keys_args("dtor_inherited", &src, &[level.to_owned()], |fe| {
                    let ast = fe.ast;
                    let wr = &ast.written_refs;
                    let name = |d| match ast.decls.get(d).name().as_ident() {
                        Some(s) => s.as_str(ast.symbols()).to_owned(),
                        None => String::new(),
                    };
                    let mut searched = 0;
                    for (id, key) in wr.subst_keys() {
                        let first: Vec<_> = wr
                            .subst_rows(id)
                            .iter()
                            .filter(|r| {
                                let w = wr.get(r.entry);
                                let text = fe.sm.span_text(w.range).unwrap();
                                w.role == RefRole::Nns && (text == "N" || text == "Self")
                            })
                            .map(|r| r.naming_class.map(name))
                            .collect();
                        let of = name(key.template);
                        if key.kind == SubstKind::Alias || of.starts_with("ret") {
                            assert_eq!(first, [Some("S".to_owned())], "{what}: {of}");
                            searched += 1;
                        }
                    }
                    // A deduction that succeeds has no key of its own.
                    let keys = if edited { names.len() } else { 2 * names.len() };
                    assert_eq!(searched, keys, "{what}");
                });
            }
        }
    }
}

/// The class `S` of the object is no template argument: `T::s` has it, and the
/// key's header names only `H`. The row of the inherited `N` is then the only
/// place that names `S`, where an added member `N` changes the answer
/// (WP-6274).
#[test]
fn keys_name_an_object_class_that_is_no_template_argument() {
    for edited in [false, true] {
        let member = if edited { "struct N { typedef S B; };" } else { "" };
        let ret = if edited { 2 } else { 1 };
        let src = format!(
            r"
namespace N {{ struct B {{}}; }}
struct E {{ struct N {{}}; }};
struct S : E {{ {member} }};
struct H {{ static S s; static S *p; }};
template <class T> using A = decltype(T::s.N::B::~B());
template <class T> char (&alias(A<T> *))[2];
template <class T> char alias(...);
template <class T> auto dot(int) -> decltype(T::s.N::B::~B(), *(char (*)[2])0);
template <class T> char dot(...);
template <class T> auto arrow(int) -> decltype(T::p->N::B::~B(), *(char (*)[2])0);
template <class T> char arrow(...);
static_assert(sizeof(alias<H>(0)) == {ret} && sizeof(dot<H>(0)) == {ret});
static_assert(sizeof(arrow<H>(0)) == {ret});
"
        );
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let what = format!("edited={edited} {level}");
            parse_with_keys_args("dtor_hidden_class", &src, &[level.to_owned()], |fe| {
                let ast = fe.ast;
                let wr = &ast.written_refs;
                let name = |d| match ast.decls.get(d).name().as_ident() {
                    Some(s) => s.as_str(ast.symbols()).to_owned(),
                    None => String::new(),
                };
                let mut searched = Vec::new();
                for (id, key) in wr.subst_keys() {
                    let of = name(key.template);
                    if !["A", "dot", "arrow"].contains(&of.as_str()) {
                        continue;
                    }
                    let first: Vec<_> = wr
                        .subst_rows(id)
                        .iter()
                        .filter(|r| {
                            let w = wr.get(r.entry);
                            w.role == RefRole::Nns && fe.sm.span_text(w.range).unwrap() == "N"
                        })
                        .map(|r| r.naming_class.map(name))
                        .collect();
                    assert_eq!(first, [Some("S".to_owned())], "{what}: {of}");
                    searched.push(of);
                }
                searched.sort_unstable();
                // A deduction that succeeds has no key of its own.
                let keys: &[&str] = if edited { &["A"] } else { &["A", "arrow", "dot"] };
                assert_eq!(searched, keys, "{what}");
            });
        }
    }
}

/// `S` has no `N`, and the namespace `N` that the definition found has no
/// `Only`. The key says that `S` was searched, but no row of it names the
/// namespace, where a new `Only` changes the answer: it must not be certified
/// (WP-6274). What keeps it so are the names after `N`, which were not reached.
#[test]
fn no_certificate_where_the_namespace_of_a_member_qualifier_lacks_the_next_name() {
    for edited in [false, true] {
        let only = if edited { "using Only = ::S;" } else { "" };
        let ret = if edited { "sizeof(int *)" } else { "1" };
        let src = format!(
            r"
struct S {{ int m(); }};
namespace N {{ {only} }}
template <class T> T &dv();
template <class T> auto call(int) -> decltype(dv<T>().N::Only::m()) *;
template <class T> char call(...);
template <class T> auto dtor(int) -> decltype(dv<T>().N::Only::~Only()) *;
template <class T> char dtor(...);
template <class T, class = decltype(dv<T>().N::Only::~Only())> int *arg(int);
template <class T> char arg(...);
static_assert(sizeof(call<S>(0)) == {ret} && sizeof(dtor<S>(0)) == {ret});
static_assert(sizeof(arg<S>(0)) == {ret});
"
        );
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let what = format!("edited={edited} {level}");
            parse_with_keys_args("qualifier_namespace", &src, &[level.to_owned()], |fe| {
                let ast = fe.ast;
                let wr = &ast.written_refs;
                let certified = wr.subst_certified(ast);
                let mut keys = Vec::new();
                for (id, key) in wr.subst_keys() {
                    let Some(name) = ast.decls.get(key.template).name().as_ident() else {
                        continue;
                    };
                    let name = name.as_str(ast.symbols());
                    if ["call", "dtor", "arg"].contains(&name) {
                        assert!(!certified[id.index()], "{what}: {name}");
                        keys.push(name.to_owned());
                    }
                }
                keys.sort_unstable();
                // A deduction that succeeds has no key of its own.
                let expected: &[&str] = if edited { &[] } else { &["arg", "call", "dtor"] };
                assert_eq!(keys, expected, "{what}");
            });
        }
    }
}

/// `t.Self::B::~B()` where the class has no `Self`, two of them, or one without
/// the next name: the failed attempt has a key, which names the class that was
/// searched if a certificate stands on it, and the dump goes through (WP-6274).
#[test]
fn a_failed_first_name_of_a_destructor_qualifier_has_a_key() {
    for (class, found) in [
        ("struct S {};", ""),
        ("struct E { struct Self {}; }; struct F { struct Self {}; }; struct S : E, F {};", "Self"),
        ("struct S { typedef int Self; };", "Self"),
        ("struct S { struct Self {}; };", ""),
    ] {
        for name in ["Self::B::~B()", "Self::M::B::~B()"] {
            let src = format!(
                r"
template <class T> T dv() noexcept;
{class}
template <class T> auto ret(int) -> decltype(dv<T *>()->{name}, 0);
template <class T> char ret(...);
template <class T, class = decltype(dv<T &>().{name})> int def(int);
template <class T> char def(...);
template <class T, class = void> struct Partial {{ static const int v = 1; }};
template <class T> struct Partial<T, decltype(dv<T &>().{name})> {{ static const int v = 2; }};
static_assert(sizeof(ret<S>(0)) == 1 && sizeof(def<S>(0)) == 1 && Partial<S>::v == 1);
"
            );
            for level in ["-fclang-compat=22", "-fclang-compat=19"] {
                let what = format!("{class} {name} {level}");
                parse_with_keys_args("dtor_first_fails", &src, &[level.to_owned()], |fe| {
                    let ast = fe.ast;
                    let wr = &ast.written_refs;
                    let certified = wr.subst_certified(ast);
                    let name = |d| match ast.decls.get(d).name().as_ident() {
                        Some(s) => s.as_str(ast.symbols()).to_owned(),
                        None => String::new(),
                    };
                    let mut keys = 0;
                    for (id, _) in wr.subst_keys().filter(|(_, k)| {
                        ["ret", "def", "Partial"].contains(&name(k.template).as_str())
                            && k.kind != SubstKind::Satisfaction
                    }) {
                        let first = wr.subst_rows(id).iter().find(|r| {
                            let text = fe.sm.span_text(wr.get(r.entry).range).unwrap();
                            wr.get(r.entry).role == RefRole::Nns && text == "Self"
                        });
                        let Some(r) = first else {
                            assert!(!certified[id.index()], "{what}");
                            continue;
                        };
                        assert_eq!(r.naming_class.map(name).as_deref(), Some("S"), "{what}");
                        if r.entity.is_none() {
                            assert_eq!(r.found.map_or(String::new(), name), found, "{what}");
                        }
                        keys += 1;
                    }
                    assert_eq!(keys, 3, "{what}");
                });
            }
        }
    }
}

/// The keys of [`keys_name_the_class_scope_where_a_destructor_name_lookup_fails`]
/// are the same, row for row, if the templates come from a precompiled header's
/// snapshot or from module files of kind 1 and 2 (WP-6274). No declaration
/// image is written for such an interface with keys: the names stand outside
/// of a body.
#[test]
fn failed_destructor_name_keys_are_the_same_by_every_route() {
    let templates = r"
template <class T> T dv() noexcept;
namespace N {
struct B {};
template <class> struct W {};
namespace M { struct B {}; }
}
template <class T> requires (noexcept(dv<T &>().N::B::~B())) char (&last(int))[2];
template <class T> char last(...);
template <class T> requires (noexcept(dv<T &>().N::M::B::~B())) char (&middle(int))[2];
template <class T> char middle(...);
template <class T> auto ret(int)
    -> decltype(dv<T &>().N::template W<int>::~W<int>(), *(char (*)[2])0);
template <class T> char ret(...);
template <class T, class = decltype(dv<T &>().N::B::~B())> char (&def(int))[2];
template <class T> char def(...);
template <class T, class = void> struct Partial { static const int v = 1; };
template <class T> struct Partial<T, decltype(dv<T &>().N::B::~B())> { static const int v = 2; };
";
    let uses = r"
struct S { struct N {}; };
static_assert(sizeof(last<S>(0)) == 1 && sizeof(middle<S>(0)) == 1);
static_assert(sizeof(ret<S>(0)) == 1 && sizeof(def<S>(0)) == 1);
static_assert(Partial<S>::v == 1);
struct Other { struct N { typedef S B; }; };
static_assert(sizeof(def<Other>(0)) == 1 && Partial<Other>::v == 1);
";
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let dir = scratch(&format!("dtor_lookup_routes_{}", &level[15..]));
        let run = |args: &[&str]| {
            let out = Command::new(kiln_bin())
                .current_dir(&dir)
                .args(["--target=aarch64-unknown-linux-gnu", "-std=c++20", level])
                .arg("-fkiln-written-ref-keys")
                .args(args)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(out.status.success(), "{level} {args:?}\n{stderr}");
            (String::from_utf8_lossy(&out.stdout).into_owned(), stderr)
        };
        // The failed keys' rows, their account and certificate.
        let keys = |route: &str, args: &[&str], note: &str| {
            let dump = ["-v", "-fkiln-dump-written-refs", "-fsyntax-only"];
            let (out, stderr) = run(&[&dump[..], args].concat());
            assert!(stderr.contains(note), "{level} {route}: not used\n{stderr}");
            let mut lines: Vec<_> = out
                .lines()
                .filter(|l| {
                    l.contains(" key=") && (l.contains("  nns  ") || l.contains("  type  "))
                        || l.contains(" cert=")
                        || l.contains(" skipped-at=")
                })
                .map(|l| l.replace("m.cppm:", "h.h:").replace("@m", ""))
                .collect();
            lines.sort();
            lines
        };
        fs::write(dir.join("h.h"), templates).unwrap();
        fs::write(dir.join("use.cpp"), uses).unwrap();
        fs::write(dir.join("m.cppm"), format!("export module m; export {{{templates}}}\n"))
            .unwrap();
        fs::write(dir.join("import.cpp"), format!("import m;{uses}")).unwrap();
        run(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
        for (kind, file) in [("-fkiln-bmi-kind=1", "m1.pcm"), ("-fkiln-bmi-kind=2", "m2.pcm")] {
            run(&[kind, "--precompile", "m.cppm", "-o", file]);
        }
        let textual = keys("textual", &["-include", "h.h", "use.cpp"], "");
        for name in
            ["'N' -> S::N@", "'B' -> (unresolved)", "'M' -> (unresolved)", "'W' -> (unresolved)"]
        {
            assert!(textual.iter().any(|l| l.contains(name)), "{level} {name}\n{textual:#?}");
        }
        // The two constraints have no certificate since WP-5745: the `T` of
        // `dv<T &>` inside `noexcept(...)` is charged as a skipped place
        // (WP-6305). Nothing else is charged.
        let charged = |what: &str| {
            let lines = textual.iter().filter(|l| l.contains(what) && !l.contains("needs-failed"));
            lines.map(|l| l.split(['@', ':']).nth(1).unwrap()).collect::<Vec<_>>()
        };
        assert_eq!(charged(" cert=0"), ["last", "middle"], "{level}\n{textual:#?}");
        assert_eq!(charged(" skipped-at="), ["last", "middle"], "{level}\n{textual:#?}");
        for (function, line) in [("last", 8), ("middle", 10)] {
            let at_t = format!("skipped-at=h.h:{line}:42 reason=unknown");
            let key = format!("key=sat:{function}@");
            assert!(textual.iter().any(|l| l.contains(&key) && l.ends_with(&at_t)), "{textual:#?}");
        }
        let pch = ["-include-pch", "h.pch", "use.cpp"];
        assert_eq!(keys("snapshot", &pch, "matches; restoring it"), textual, "{level}");
        for module in ["-fmodule-file=m=m1.pcm", "-fmodule-file=m=m2.pcm"] {
            assert_eq!(keys(module, &[module, "import.cpp"], ""), textual, "{level} {module}");
        }
    }
}

/// A constraint of `S` whose own qualifier fails, of a type or of a template
/// name, has the same key whether or not `t.N::B::~B()` was looked up in `S`
/// before it, and whether that was in the unit's text, in a precompiled header's
/// snapshot or in a module file (WP-6274). `N` stands in `S` itself, so it is the component that the
/// destructor name found there.
#[test]
fn a_constraint_key_does_not_depend_on_an_earlier_destructor_name() {
    let templates = r"
template <class T> T dv() noexcept;
namespace N { struct B {}; }
struct S {
  struct N { template <class X> struct W { struct M {}; }; };
  template <class T> requires (sizeof(typename N::template W<T>::M::type) > 0) static int g(int);
  template <class T> static char g(...);
};
template <template <class> class> struct TT {};
template <class T> requires (sizeof(TT<T::N::template V>) > 0) int k(int);
template <class T> char k(...);
template <class T> concept HasDtor = noexcept(dv<T &>().N::B::~B());
";
    let earlier = "static_assert(!HasDtor<S>);\n";
    // On line 2 in both units: a key's `place=` names it.
    let uses = "\nstatic_assert(sizeof(S::g<int>(0)) == 1 && sizeof(k<S>(0)) == 1);\n";
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let dir = scratch(&format!("earlier_dtor_name_{}", &level[15..]));
        let run = |args: &[&str]| {
            let out = Command::new(kiln_bin())
                .current_dir(&dir)
                .args(["--target=aarch64-unknown-linux-gnu", "-std=c++20", level])
                .arg("-fkiln-written-ref-keys")
                .args(args)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(out.status.success(), "{level} {args:?}\n{stderr}");
            (String::from_utf8_lossy(&out.stdout).into_owned(), stderr)
        };
        let key = |route: &str, args: &[&str], note: &str| {
            let dump = ["-v", "-fkiln-dump-written-refs", "-fsyntax-only"];
            let (out, stderr) = run(&[&dump[..], args].concat());
            assert!(stderr.contains(note), "{level} {route}: not used\n{stderr}");
            let mut lines: Vec<_> = out
                .lines()
                .filter(|l| l.contains(" key=sat:S::g") || l.contains(" key=sat:k"))
                .filter(|l| !l.contains(" discarded-only="))
                .map(|l| l.replace("m.cppm:", "h.h:").replace("@m", ""))
                .collect();
            lines.sort();
            lines
        };
        fs::write(dir.join("use.cpp"), uses).unwrap();
        fs::write(dir.join("import.cpp"), format!("import m;{uses}")).unwrap();
        fs::write(dir.join("h.h"), templates).unwrap();
        let alone = key("alone", &["-include", "h.h", "use.cpp"], "");
        let row =
            |l: &String| (l.contains("'M' -> ") || l.contains("'N' -> ")) && !l.contains(" made=");
        assert!(!alone.iter().any(row), "{level}\n{alone:#?}");
        let certs = |c| alone.iter().filter(|l| l.contains(c)).count();
        assert_eq!((certs(" cert=0"), certs(" cert=1")), (2, 0), "{level}\n{alone:#?}");
        fs::write(dir.join("h.h"), format!("{templates}{earlier}")).unwrap();
        fs::write(
            dir.join("m.cppm"),
            format!("export module m; export {{{templates}}}\n{earlier}"),
        )
        .unwrap();
        run(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
        for (kind, file) in [("-fkiln-bmi-kind=1", "m1.pcm"), ("-fkiln-bmi-kind=2", "m2.pcm")] {
            run(&[kind, "--precompile", "m.cppm", "-o", file]);
        }
        assert_eq!(key("text", &["-include", "h.h", "use.cpp"], ""), alone, "{level}");
        let pch = ["-include-pch", "h.pch", "use.cpp"];
        assert_eq!(key("snapshot", &pch, "matches; restoring it"), alone, "{level}");
        for module in ["-fmodule-file=m=m1.pcm", "-fmodule-file=m=m2.pcm"] {
            assert_eq!(key(module, &[module, "import.cpp"], ""), alone, "{level} {module}");
        }
    }
}

/// Two deductions that need the same failed alias: the second attempt finds
/// the failure on record, and its key agrees with the first (WP-6274).
#[test]
fn a_repeated_failure_of_a_destructor_name_does_not_diverge() {
    let src = r"
template <class T> T dv() noexcept;
namespace N { template <class> struct W {}; }
struct S { struct N {}; };
template <class T> using AL = decltype(dv<T &>().N::template W<int>::~W<int>());
template <class T> int f1(AL<T> *);
template <class T> char f1(...);
template <class T> int f2(int, AL<T> *);
template <class T> char f2(...);
static_assert(sizeof(f1<S>(0)) == 1 && sizeof(f2<S>(0, 0)) == 1);
";
    for level in ["22", "19"] {
        let name = format!("dtor_lookup_repeat_{level}");
        parse_with_keys_args(&name, src, &[format!("-fclang-compat={level}")], |fe| {
            let wr = &fe.ast.written_refs;
            let certified = wr.subst_certified(fe.ast);
            let mut kinds: Vec<_> = wr
                .subst_keys()
                .map(|(id, k)| (k.kind, wr.subst_diverged(id), certified[id.index()]))
                .collect();
            kinds.sort_by_key(|k| k.0 as u8);
            assert_eq!(kinds.len(), 3, "{level} {kinds:?}");
            assert!(kinds.iter().all(|k| !k.1 && k.2), "{level} {kinds:?}");
        });
    }
}

/// An instantiation that fails for good keeps the rows of the qualifier that the
/// object's class supplied: `f<S>` names `S::N` and `S::N::W` (WP-6274).
#[test]
fn a_hard_failure_of_a_destructor_name_keeps_its_rows() {
    let src = r"
template <class T> T dv() noexcept;
namespace N { template <class> struct W {}; }
struct S { struct N { template <class> struct W {}; }; };
template <class T> void f() { dv<T &>().N::template W<int>::~W<int>(); }
template void f<S>();
";
    let dir = scratch("dtor_lookup_hard");
    fs::write(dir.join("a.cpp"), src).unwrap();
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let out = Command::new(kiln_bin())
            .current_dir(&dir)
            .args(["--target=aarch64-unknown-linux-gnu", "-std=c++20", level])
            .args(["-fkiln-written-ref-keys", "-fkiln-dump-written-refs", "-fsyntax-only", "a.cpp"])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(!out.status.success(), "{level}");
        let dump = String::from_utf8_lossy(&out.stdout);
        let rows =
            |s: &str| dump.lines().filter(|l| l.contains(s) && l.contains(" spec=f<S>")).count();
        let got =
            [rows("'N' -> S::N@"), rows("nns  'W' -> S::N::W@"), rows("type  'W' -> S::N::W@")];
        assert_eq!(got, [1, 1, 1], "{level}\n{dump}");
    }
}
