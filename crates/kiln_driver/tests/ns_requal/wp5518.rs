//! WP-5518. Unit-wide aggregate stringized-literal holder enumeration
//! (`stringized_literal_holders`, `stringized_literal_holders_at`), exactness
//! causes (`HoldersInexactReason`), and whole-literal verdict
//! ([cpp.stringize], [temp.dep.expr], [conv.array], [over.match]).
//!
//! Reduced from real code.

use std::sync::Arc;

use kiln_ast::decl::{DeclKind, TemplLinkKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::{Ast, DeclId, ExprId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::front_end::{FrontEnd, run_front_end};
use kiln_driver::{
    HoldersInexactReason, Io, SharedWriter, StringizedHolder, StringizedKind,
    stringized_literal_holders, stringized_literal_holders_at, stringized_literal_kind,
    stringized_literal_kind_in,
};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::target::Target;
use kiln_source::symbol::Interner;
use kiln_source::{Loc, SourceManager};

use super::{RequalSession, Scratch, ns, options};

const TARGET: &str = "--target=aarch64-unknown-linux-gnu";

fn parse_pinned<T: Send>(
    src: &str,
    compat: u8,
    keys: bool,
    allow_errors: bool,
    check: impl FnOnce(&FrontEnd<'_, '_>, &RequalSession<'_, '_>) -> T + Send,
) -> T {
    let full = format!("namespace wp5518_dummy {{}}\n{src}");
    let scratch = Scratch::new();
    let path = scratch.write("probe.cpp", &full);
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        TARGET.to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let mut opts = options();
    opts.written_ref_keys = keys;
    let report = run_front_end("kiln++", &args, opts, |fe| {
        let opening = ns(fe.ast, &["wp5518_dummy"]);
        let session = RequalSession::with_retained_openings(
            fe.ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &[opening],
            fe.ast.symbols().intern("acme"),
            &[],
        )
        .unwrap();
        check(fe, &session)
    })
    .unwrap();
    if !allow_errors {
        assert_eq!(
            report.errors, 0,
            "compat {compat} keys {keys}: {:?}\n{full}",
            report.first_error
        );
    }
    report.value.expect("no translation unit")
}

fn find_macro_literal_containing(ast: &Ast, needle: &str) -> ExprId {
    let reachable = ast.reachable_exprs();
    let mut found = Vec::new();
    for (idx, &is_reach) in reachable.iter().enumerate().take(ast.exprs.len() + 1).skip(1) {
        if !is_reach {
            continue;
        }
        let lit = ExprId::new(u32::try_from(idx).unwrap());
        if ast.exprs.get(lit).kind() == ExprKind::StringLiteral
            && ast.string_token_locs(lit).any(|l| !l.is_file())
        {
            let (_, bytes) = ast.strings.get(ast.exprs.string_lit(lit));
            let text = String::from_utf8_lossy(bytes);
            if text.contains(needle) {
                found.push(lit);
            }
        }
    }
    assert_eq!(
        found.len(),
        1,
        "expected 1 reachable macro StringLiteral containing {needle:?}, got {found:?}"
    );
    found[0]
}

fn first_macro_loc(ast: &Ast, lit: ExprId) -> Loc {
    ast.string_token_locs(lit).find(|l| !l.is_file()).expect("macro token loc")
}

fn find_fn_decls(ast: &Ast, name: &str) -> Vec<DeclId> {
    let sym = ast.symbols().intern(name);
    let want = kiln_ast::names::DeclName::ident(sym);
    ast.decls
        .ids()
        .filter(|&d| {
            ast.decls.function(d).is_some_and(|f| f.body.is_some())
                && ast.decls.get(d).name() == want
        })
        .collect()
}

fn is_pattern_fn(ast: &Ast, d: DeclId) -> bool {
    if ast.decls.function(d).is_some_and(|f| {
        matches!(
            f.templ.get(),
            Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _))
        )
    }) {
        return true;
    }
    let mut ctx = ast.decls.get(d).ctx();
    while let Some(c) = ctx {
        if ast.decls.get(c).kind() == DeclKind::ClassTemplatePartialSpecialization
            || ast.decls.record(c).is_some_and(|r| {
                matches!(
                    r.templ.get(),
                    Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _))
                )
            })
        {
            return true;
        }
        ctx = ast.decls.get(c).ctx();
    }
    false
}

fn assert_by_loc_matches(fe: &FrontEnd<'_, '_>, session: &RequalSession<'_, '_>, lit: ExprId) {
    let by_id = stringized_literal_holders(session, lit);
    let at = first_macro_loc(fe.ast, lit);
    let by_loc = stringized_literal_holders_at(session, at);
    assert_eq!(by_id, by_loc, "holders_at must match holders for unique delivered loc");
}

#[test]
fn repro_and_length_observed_twin_across_compat_and_keys() {
    let src = r#"
namespace lib { struct S { const char *p; S(const char *q) : p(q) {} }; }
int rep(const char *, int x) { return x; }
template <unsigned long N> int rep_arr(const char (&)[N], int x) { return int(N) + x; }
#define ONE(x) rep(#x, x)
#define TWIN(x) rep_arr(#x, x)
template <class HE> int hw(lib::S s) { return s.p[0]; }
template <class T> struct P { int run() { return ONE(hw<T>(lib::S("123"))); } };
template <class T> struct PTwin { int run_twin() { return TWIN(hw<T>(lib::S("456"))); } };
int use() { return P<int>().run() + PTwin<int>().run_twin(); }
"#;
    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            parse_pinned(src, compat, keys, false, |fe, session| {
                // Repro: P<T>::run (Deferred) + P<int>::run (Decays) -> exact, Deferred.
                let lit = find_macro_literal_containing(fe.ast, "hw<T>(lib::S(\"123\"))");
                let runs = find_fn_decls(fe.ast, "run");
                assert_eq!(runs.len(), 2, "compat {compat} keys {keys}");
                let pat = *runs.iter().find(|&&d| is_pattern_fn(fe.ast, d)).unwrap();
                let inst = *runs.iter().find(|&&d| !is_pattern_fn(fe.ast, d)).unwrap();

                let res = stringized_literal_holders(session, lit);
                assert!(res.exact, "compat {compat} keys {keys}: {res:?}");
                assert_eq!(res.inexact_reason, None);
                assert_eq!(res.verdict, StringizedKind::Deferred);
                assert_eq!(
                    res.holders,
                    vec![
                        StringizedHolder { holder: pat, kind: StringizedKind::Deferred },
                        StringizedHolder { holder: inst, kind: StringizedKind::Decays },
                    ]
                );
                assert_by_loc_matches(fe, session, lit);

                // Existing queries unchanged.
                assert_eq!(
                    stringized_literal_kind(session, first_macro_loc(fe.ast, lit)),
                    StringizedKind::Unknown
                );
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Deferred);
                assert_eq!(stringized_literal_kind_in(session, inst, lit), StringizedKind::Decays);

                // Twin: PTwin<T>::run_twin (Deferred) + PTwin<int>::run_twin (LengthObserved)
                // -> exact, LengthObserved.
                let lit_twin = find_macro_literal_containing(fe.ast, "hw<T>(lib::S(\"456\"))");
                let twin_runs = find_fn_decls(fe.ast, "run_twin");
                assert_eq!(twin_runs.len(), 2);
                let tpat = *twin_runs.iter().find(|&&d| is_pattern_fn(fe.ast, d)).unwrap();
                let tinst = *twin_runs.iter().find(|&&d| !is_pattern_fn(fe.ast, d)).unwrap();

                let tres = stringized_literal_holders(session, lit_twin);
                assert!(tres.exact);
                assert_eq!(tres.inexact_reason, None);
                assert_eq!(tres.verdict, StringizedKind::LengthObserved);
                assert_eq!(
                    tres.holders,
                    vec![
                        StringizedHolder { holder: tpat, kind: StringizedKind::Deferred },
                        StringizedHolder { holder: tinst, kind: StringizedKind::LengthObserved },
                    ]
                );
                assert_by_loc_matches(fe, session, lit_twin);
            });
        }
    }
}

#[allow(clippy::too_many_lines)]
#[test]
fn ordinary_uninstantiated_explicit_spec_and_multi_instantiations() {
    let src = r"
int rep(const char *, int x) { return x; }
int rep_ovl(const char *, int x) { return x; }
template <unsigned long N> int rep_ovl(const char (&)[N], long x) { return int(N) + int(x); }
int rep_mix(const char *, int x) { return x; }
template <class U> int rep_mix(const char *, U x) { return int(x); }
#define ONE(x) rep(#x, x)
#define OVL(x) rep_ovl(#x, x)
#define MIX(x) rep_mix(#x, x)

// Ordinary function: single holder, Decays.
int ord_fn(int ord_v) { return ONE(ord_v); }

// Uninstantiated pattern: [pattern Deferred], exact, Deferred.
template <class T> int uninst_fn(T uninst_v) { return ONE(uninst_v); }

// Two instantiations with different answers: Decays + LengthObserved -> LengthObserved.
template <class T> int two_obs(T obs_v) { return OVL(obs_v); }

// Two instantiations with Decays + Unknown -> Unknown.
template <class T> int two_unk(T unk_v) { return MIX(unk_v); }

// Explicit specialization has its own literal (not primary's).
template <class T> int with_expl(T expl_prim_v) { return ONE(expl_prim_v); }
template <> int with_expl<double>(double expl_spec_v) { return ONE(expl_spec_v); }

// Class template member instantiated for two args + member function template.
template <class T> struct Box {
    int mem(T box_mem_v) { return ONE(box_mem_v); }
    template <class U> int mfn(T box_mfn_a, U box_mfn_b) { return ONE(box_mfn_a + box_mfn_b); }
};

int driver() {
    Box<int> bi;
    Box<long> bl;
    return ord_fn(1)
        + two_obs(1) + two_obs(1L)
        + two_unk(1) + two_unk(1.0)
        + with_expl(1) + with_expl(1.0)
        + bi.mem(1) + bl.mem(2L)
        + bi.mfn(1, 2) + bi.mfn(1, 2L);
}
";
    for compat in [19u8, 22u8] {
        parse_pinned(src, compat, false, false, |fe, session| {
            // Ordinary function.
            let lit_ord = find_macro_literal_containing(fe.ast, "ord_v");
            let ord = find_fn_decls(fe.ast, "ord_fn");
            assert_eq!(ord.len(), 1);
            let res = stringized_literal_holders(session, lit_ord);
            assert!(res.exact);
            assert_eq!(res.verdict, StringizedKind::Decays);
            assert_eq!(
                res.holders,
                vec![StringizedHolder { holder: ord[0], kind: StringizedKind::Decays }]
            );
            assert_by_loc_matches(fe, session, lit_ord);

            // Uninstantiated pattern.
            let lit_uninst = find_macro_literal_containing(fe.ast, "uninst_v");
            let uninst = find_fn_decls(fe.ast, "uninst_fn");
            assert_eq!(uninst.len(), 1);
            let res = stringized_literal_holders(session, lit_uninst);
            assert!(res.exact);
            assert_eq!(res.verdict, StringizedKind::Deferred);
            assert_eq!(
                res.holders,
                vec![StringizedHolder { holder: uninst[0], kind: StringizedKind::Deferred }]
            );

            // Two instantiations: Decays + LengthObserved -> LengthObserved.
            let lit_obs = find_macro_literal_containing(fe.ast, "obs_v");
            let res = stringized_literal_holders(session, lit_obs);
            assert!(res.exact);
            assert_eq!(res.holders.len(), 3, "pattern + int + long: {res:?}");
            assert_eq!(res.verdict, StringizedKind::LengthObserved);
            assert!(res.holders.iter().any(|h| h.kind == StringizedKind::Deferred));
            assert!(res.holders.iter().any(|h| h.kind == StringizedKind::LengthObserved));

            // Two instantiations: Deferred + Unknown + Unknown (overloaded rep_mix) -> Unknown.
            let lit_unk = find_macro_literal_containing(fe.ast, "unk_v");
            let res = stringized_literal_holders(session, lit_unk);
            assert!(res.exact);
            assert_eq!(res.holders.len(), 3, "pattern + int + double: {res:?}");
            assert_eq!(res.verdict, StringizedKind::Unknown);
            assert!(res.holders.iter().any(|h| h.kind == StringizedKind::Unknown));

            // Explicit specialization has its own literal, disjoint from primary.
            let lit_prim = find_macro_literal_containing(fe.ast, "expl_prim_v");
            let lit_spec = find_macro_literal_containing(fe.ast, "expl_spec_v");
            assert_ne!(lit_prim, lit_spec);
            let res_prim = stringized_literal_holders(session, lit_prim);
            assert!(res_prim.exact);
            assert_eq!(res_prim.holders.len(), 2, "primary pattern + with_expl<int>");
            assert_eq!(res_prim.verdict, StringizedKind::Deferred);
            let res_spec = stringized_literal_holders(session, lit_spec);
            assert!(res_spec.exact);
            assert_eq!(res_spec.holders.len(), 1, "explicit specialization only");
            assert_eq!(res_spec.verdict, StringizedKind::Decays);
            assert!(
                !res_prim.holders.iter().any(|h| h.holder == res_spec.holders[0].holder),
                "explicit spec must not be listed for primary's literal"
            );

            // Class template member instantiated for two args.
            let lit_mem = find_macro_literal_containing(fe.ast, "box_mem_v");
            let res_mem = stringized_literal_holders(session, lit_mem);
            assert!(res_mem.exact);
            assert_eq!(res_mem.holders.len(), 3, "Box<T>::mem + Box<int>::mem + Box<long>::mem");
            assert_eq!(res_mem.verdict, StringizedKind::Deferred);
            assert_eq!(
                res_mem.holders.iter().filter(|h| h.kind == StringizedKind::Deferred).count(),
                1
            );
            assert_eq!(
                res_mem.holders.iter().filter(|h| h.kind == StringizedKind::Decays).count(),
                2
            );

            // Member function template inside a class template.
            let lit_mfn = find_macro_literal_containing(fe.ast, "box_mfn_a");
            let res_mfn = stringized_literal_holders(session, lit_mfn);
            assert!(res_mfn.exact);
            // Box<T>::mfn (pattern), Box<int>::mfn (pattern), Box<int>::mfn<int> (Decays),
            // Box<int>::mfn<long> (Decays) -> 4 holders total.
            assert!(res_mfn.holders.len() >= 3, "mfn holders: {res_mfn:?}");
            assert_eq!(res_mfn.verdict, StringizedKind::Deferred);
            assert_eq!(
                res_mfn.holders.iter().filter(|h| h.kind == StringizedKind::Decays).count(),
                2
            );
        });
    }
}

#[test]
fn generic_and_nested_lambdas_list_only_direct_call_operators() {
    let src = r"
int rep(const char *, int x) { return x; }
template <unsigned long N> int rep_arr(const char (&)[N], int x) { return int(N) + x; }
#define ONE(x) rep(#x, x)
#define ARR(x) rep_arr(#x, x)

// Generic lambda in an ordinary function (argument -> Unknown today; array -> LengthObserved).
int ord_with_glam() {
    auto g = [](auto glam_ord_x) { return ONE(glam_ord_x); };
    auto g2 = [](auto glam_arr_x) { return ARR(glam_arr_x); };
    return g(1) + g2(1);
}

// Generic lambda in a template.
template <class T> int tmpl_with_glam(T a) {
    auto g = [a](auto glam_tmpl_x) { return ONE(a + glam_tmpl_x); };
    return g(1);
}

// Nested generic lambda: only innermost lambda call-op pattern + specializations are listed.
int nested_glam() {
    auto outer = [](auto x) {
        auto inner = [x](auto nested_inner_y) { return ARR(x + nested_inner_y); };
        return inner(2);
    };
    return outer(1);
}

int run_lambdas() {
    return ord_with_glam() + tmpl_with_glam(1) + nested_glam();
}
";
    for compat in [19u8, 22u8] {
        parse_pinned(src, compat, false, false, |fe, session| {
            let ord_fn = find_fn_decls(fe.ast, "ord_with_glam")[0];
            let tmpl_fns = find_fn_decls(fe.ast, "tmpl_with_glam");
            let nested_fn = find_fn_decls(fe.ast, "nested_glam")[0];

            // Generic lambda in ordinary function with plain call arg:
            // call-op pattern (Deferred) + call-op<int> (Unknown); enclosing fn NOT listed.
            let lit_ord = find_macro_literal_containing(fe.ast, "glam_ord_x");
            let res_ord = stringized_literal_holders(session, lit_ord);
            assert!(res_ord.exact, "{res_ord:?}");
            assert_eq!(res_ord.holders.len(), 2, "{res_ord:?}");
            assert!(!res_ord.holders.iter().any(|h| h.holder == ord_fn));
            assert!(res_ord.holders.iter().all(|h| fe.ast.call_op_lambda(h.holder).is_some()));
            assert_eq!(res_ord.holders[0].kind, StringizedKind::Deferred);
            assert_eq!(res_ord.holders[1].kind, StringizedKind::Unknown);
            assert_eq!(res_ord.verdict, StringizedKind::Unknown);

            // Generic lambda in ordinary function with array-ref observer -> LengthObserved.
            let lit_arr = find_macro_literal_containing(fe.ast, "glam_arr_x");
            let res_arr = stringized_literal_holders(session, lit_arr);
            assert!(res_arr.exact, "{res_arr:?}");
            assert_eq!(res_arr.holders.len(), 2, "{res_arr:?}");
            assert!(!res_arr.holders.iter().any(|h| h.holder == ord_fn));
            assert_eq!(res_arr.holders[0].kind, StringizedKind::Deferred);
            assert_eq!(res_arr.holders[1].kind, StringizedKind::LengthObserved);
            assert_eq!(res_arr.verdict, StringizedKind::LengthObserved);

            // Generic lambda in a template: neither tmpl_with_glam pattern nor inst is listed.
            let lit_tmpl = find_macro_literal_containing(fe.ast, "glam_tmpl_x");
            let res_tmpl = stringized_literal_holders(session, lit_tmpl);
            assert!(res_tmpl.exact, "{res_tmpl:?}");
            assert!(res_tmpl.holders.len() >= 2, "{res_tmpl:?}");
            for &tf in &tmpl_fns {
                assert!(!res_tmpl.holders.iter().any(|h| h.holder == tf));
            }
            assert!(res_tmpl.holders.iter().all(|h| fe.ast.call_op_lambda(h.holder).is_some()));
            assert_eq!(res_tmpl.verdict, StringizedKind::Unknown);

            // Nested generic lambda: neither nested_glam nor outer lambda is listed;
            // only innermost call-op pattern + specialization(s) are listed.
            let lit_nested = find_macro_literal_containing(fe.ast, "nested_inner_y");
            let res_nested = stringized_literal_holders(session, lit_nested);
            assert!(res_nested.exact, "{res_nested:?}");
            assert!(!res_nested.holders.iter().any(|h| h.holder == nested_fn));
            assert!(res_nested.holders.len() >= 2, "{res_nested:?}");
            assert!(res_nested.holders.iter().all(|h| fe.ast.call_op_lambda(h.holder).is_some()));
            assert_eq!(res_nested.verdict, StringizedKind::LengthObserved);
        });
    }
}

#[allow(clippy::too_many_lines)]
#[test]
fn inexact_causes_non_body_disallowed_and_invalid_inputs() {
    let src = r#"
int rep(const char *, int x) { return x; }
template <unsigned long N> int rep_arr(const char (&)[N], int x) { return int(N) + x; }
#define S(x) #x
#define ONE(x) rep(#x, x)
#define ARR(x) rep_arr(#x, x)

// 1. Plain file-spelled literal (not macro-delivered).
int plain_lit_fn() { return rep("plain_file_literal", 1); }

// 2. NonBodyOccurrence shapes:
const char *ns_var_init = S(nb_ns_var);
struct HasStaticAndNsdmi {
    static inline const char *sm = S(nb_static_mem);
    const char *nsdmi = S(nb_nsdmi);
    const char *mi;
    HasStaticAndNsdmi() : mi(S(nb_ctor_init)) {}
};
void def_arg_fn(const char *p = S(nb_def_arg)) { (void)p; }
void use_def_arg() { def_arg_fn(); }
void noex_fn() noexcept(sizeof(S(nb_noexcept)) > 0) {}
struct ExplCtor { explicit(sizeof(S(nb_explicit)) > 0) ExplCtor(int) {} };
template <class T> requires (sizeof(S(nb_req_clause)) > 0) int req_fn(T x) { return x; }
int use_req_fn() { return req_fn(1); }
template <unsigned long N> struct Sz { static constexpr unsigned long v = N; };
int use_targ() { return int(Sz<sizeof(S(nb_targ))>::v); }
static_assert(sizeof(S(nb_static_assert)) > 0, "ok");
[[deprecated(S(nb_attr))]] void dep_fn() {}
int use_arr_bound() { int a[sizeof(S(nb_arr_bound))]; return int(sizeof(a)); }
bool use_in_body_noex(int nb_body_noex) { return noexcept(ONE(nb_body_noex)); }
bool use_in_body_req(int nb_body_req) { return requires { ONE(nb_body_req); }; }
int use_static_local() { static const char *p = S(nb_static_local); return p[0]; }

// 3. DisallowedHolder shapes:
constexpr int ce_fn(int ce_v) { return sizeof(S(dh_constexpr)) + ce_v; }
consteval int cv_fn(int cv_v) { return sizeof(S(dh_consteval)) + cv_v; }
int local_cls_fn(int dh_local_cls) {
    struct Local { int m(int dh_local_cls) { return ONE(dh_local_cls); } };
    return Local().m(dh_local_cls);
}
constexpr auto ce_lam = [] { return sizeof(S(dh_ce_lam)); };
struct StaticLamHolder {
    static inline auto lam = [](int dh_static_lam) { return ONE(dh_static_lam); };
};
template <class T> concept ReqLam = requires { [](int dh_req_lam) { return ONE(dh_req_lam); }; };
static_assert(ReqLam<int>);

// 4. Lower-bound preservation:
// - `lb_mixed_fn` is a template instantiated in an admitted function AND its
//   literal is also referenced inside a `noexcept(...)` expression inside a
//   template, or in a `constexpr` overload.
template <class T> int lb_fn(T lb_arg) { return ONE(lb_arg); }
template <class T> int lb_obs_fn(T lb_obs_arg) { return ARR(lb_obs_arg); }
template <class T> void lb_both(T lb_both_x) {
    (void)ONE(lb_both_x);
}
int use_lb() { return lb_fn(1) + lb_obs_fn(1); }
"#;
    for compat in [19u8, 22u8] {
        parse_pinned(src, compat, false, false, |fe, session| {
            // Out-of-range ExprId and non-StringLiteral ExprId -> InvalidOrNonStringLiteral.
            let oob = ExprId::new(u32::try_from(fe.ast.exprs.len() + 100).unwrap());
            let r_oob = stringized_literal_holders(session, oob);
            assert!(!r_oob.exact);
            assert_eq!(r_oob.inexact_reason, Some(HoldersInexactReason::InvalidOrNonStringLiteral));
            assert_eq!(r_oob.verdict, StringizedKind::Unknown);
            assert!(r_oob.holders.is_empty());

            let non_str = (1..=fe.ast.exprs.len())
                .map(|i| ExprId::new(u32::try_from(i).unwrap()))
                .find(|&e| fe.ast.exprs.get(e).kind() != ExprKind::StringLiteral)
                .unwrap();
            let r_nonstr = stringized_literal_holders(session, non_str);
            assert!(!r_nonstr.exact);
            assert_eq!(
                r_nonstr.inexact_reason,
                Some(HoldersInexactReason::InvalidOrNonStringLiteral)
            );
            assert_eq!(r_nonstr.verdict, StringizedKind::Unknown);
            assert!(r_nonstr.holders.is_empty());

            // Plain file-spelled StringLiteral -> InvalidOrNonStringLiteral.
            let plain_lit = (1..=fe.ast.exprs.len())
                .map(|i| ExprId::new(u32::try_from(i).unwrap()))
                .find(|&e| {
                    fe.ast.exprs.get(e).kind() == ExprKind::StringLiteral
                        && String::from_utf8_lossy(fe.ast.strings.get(fe.ast.exprs.string_lit(e)).1)
                            .contains("plain_file_literal")
                })
                .unwrap();
            let r_plain = stringized_literal_holders(session, plain_lit);
            assert!(!r_plain.exact);
            assert_eq!(
                r_plain.inexact_reason,
                Some(HoldersInexactReason::InvalidOrNonStringLiteral)
            );
            assert_eq!(r_plain.verdict, StringizedKind::Unknown);
            assert!(r_plain.holders.is_empty());

            // Invalid / file Loc for holders_at -> InvalidOrNonStringLiteral.
            assert_eq!(
                stringized_literal_holders_at(session, Loc::INVALID).inexact_reason,
                Some(HoldersInexactReason::InvalidOrNonStringLiteral)
            );
            assert_eq!(
                stringized_literal_holders_at(session, fe.ast.exprs.get(plain_lit).loc())
                    .inexact_reason,
                Some(HoldersInexactReason::InvalidOrNonStringLiteral)
            );

            // All NonBodyOccurrence shapes.
            for needle in [
                "nb_ns_var",
                "nb_static_mem",
                "nb_nsdmi",
                "nb_ctor_init",
                "nb_def_arg",
                "nb_noexcept",
                "nb_explicit",
                "nb_req_clause",
                "nb_targ",
                "nb_static_assert",
                "nb_attr",
                "nb_arr_bound",
                "nb_body_noex",
                "nb_body_req",
                "nb_static_local",
            ] {
                let lit = find_macro_literal_containing(fe.ast, needle);
                let r = stringized_literal_holders(session, lit);
                assert!(!r.exact, "compat {compat}: {needle} must be inexact, got {r:?}");
                assert_eq!(
                    r.inexact_reason,
                    Some(HoldersInexactReason::NonBodyOccurrence),
                    "compat {compat}: {needle}"
                );
                assert_eq!(r.verdict, StringizedKind::Unknown, "compat {compat}: {needle}");
                assert!(r.holders.is_empty(), "compat {compat}: {needle} holders={:?}", r.holders);
                assert_by_loc_matches(fe, session, lit);
            }

            // All DisallowedHolder shapes.
            for needle in [
                "dh_constexpr",
                "dh_consteval",
                "dh_local_cls",
                "dh_ce_lam",
                "dh_static_lam",
                "dh_req_lam",
            ] {
                let lit = find_macro_literal_containing(fe.ast, needle);
                let r = stringized_literal_holders(session, lit);
                assert!(!r.exact, "compat {compat}: {needle} must be inexact, got {r:?}");
                assert_eq!(
                    r.inexact_reason,
                    Some(HoldersInexactReason::DisallowedHolder),
                    "compat {compat}: {needle}"
                );
                assert_eq!(r.verdict, StringizedKind::Unknown, "compat {compat}: {needle}");
                assert_by_loc_matches(fe, session, lit);
            }
        });
    }

    // Invalid function holder -> DisallowedHolder (error-recovery unit), plus
    // mixed lower-bound preservation: when one specialization is valid and
    // another fails instantiation (INVALID -> DisallowedHolder), the valid
    // classified holders stay listed and `LengthObserved` still wins the verdict.
    let bad_src = r"
int rep(const char *, int x) { return x; }
template <unsigned long N> int rep_arr(const char (&)[N], int x) { return int(N) + x; }
#define ONE(x) rep(#x, x)
#define ARR(x) rep_arr(#x, x)
int invalid_fn(UnknownType u, int dh_invalid_fn) { (void)u; return ONE(dh_invalid_fn); }
struct NoInt {};
template <class T> int mix_ok_and_bad(T mix_v) { int mix_k1 = mix_v; return ONE(mix_k1); }
template <class T> int mix_obs_and_bad(T mix_obs_v) { int mix_k2 = mix_obs_v; return ARR(mix_k2); }
int call_mix() { return mix_ok_and_bad(1) + mix_ok_and_bad(NoInt{}) + mix_obs_and_bad(1) + mix_obs_and_bad(NoInt{}); }
";
    parse_pinned(bad_src, 22, false, true, |fe, session| {
        let lit = find_macro_literal_containing(fe.ast, "dh_invalid_fn");
        let r = stringized_literal_holders(session, lit);
        assert!(!r.exact);
        assert_eq!(r.inexact_reason, Some(HoldersInexactReason::DisallowedHolder));
        assert_eq!(r.verdict, StringizedKind::Unknown);

        // Pattern + valid <int> specialization stay listed even when <NoInt> fails (INVALID).
        let lit_mix = find_macro_literal_containing(fe.ast, "mix_k1");
        let r_mix = stringized_literal_holders(session, lit_mix);
        assert!(r_mix.holders.len() >= 2, "valid holders must stay listed: {r_mix:?}");
        if !r_mix.exact {
            assert_eq!(r_mix.inexact_reason, Some(HoldersInexactReason::DisallowedHolder));
            assert_eq!(r_mix.verdict, StringizedKind::Unknown);
        }

        let lit_obs = find_macro_literal_containing(fe.ast, "mix_k2");
        let r_obs = stringized_literal_holders(session, lit_obs);
        assert!(r_obs.holders.len() >= 2, "valid holders must stay listed: {r_obs:?}");
        assert_eq!(r_obs.verdict, StringizedKind::LengthObserved);
    });
}

#[test]
fn tentative_parse_ambiguities_stay_exact() {
    // Two distinct tentative-parse constructs holding stringized literals:
    // (1) declaration/expression ambiguity `T(ONE(x));` and `if`/`for` init;
    // (2) template-argument / less-than ambiguity `cmp_fn<1>(ONE(x))`.
    let src1 = r"
struct Wrap { int v; Wrap(int x) : v(x) {} };
int rep(const char *, int x) { return x; }
#define ONE(x) rep(#x, x)
int ambig_decl_expr(int tent_decl_expr, int tent_if_body, int tent_for_body) {
    Wrap(ONE(tent_decl_expr));
    if (int a = 0; a == 0) {
        ONE(tent_if_body);
    }
    for (int i = 0; i < 1; ++i) {
        ONE(tent_for_body);
    }
    return tent_decl_expr;
}
";
    let src2 = r"
int rep(const char *, int x) { return x; }
#define ONE(x) rep(#x, x)
template <int N> int cmp_fn(int x) { return N + x; }
int ambig_template_lt(int x, int tent_tmpl_lt, int tent_cond_lt) {
    return cmp_fn<1>(ONE(tent_tmpl_lt)) + (x < 2 ? ONE(tent_cond_lt) : 0);
}
";
    for compat in [19u8, 22u8] {
        parse_pinned(src1, compat, false, false, |fe, session| {
            for needle in ["tent_decl_expr", "tent_if_body", "tent_for_body"] {
                let lit = find_macro_literal_containing(fe.ast, needle);
                let r = stringized_literal_holders(session, lit);
                assert!(r.exact, "compat {compat} {needle}: {r:?}");
                assert_eq!(r.inexact_reason, None);
                assert_eq!(r.verdict, StringizedKind::Decays);
                assert_eq!(r.holders.len(), 1);
                assert_by_loc_matches(fe, session, lit);
            }
        });
        parse_pinned(src2, compat, false, false, |fe, session| {
            for needle in ["tent_tmpl_lt", "tent_cond_lt"] {
                let lit = find_macro_literal_containing(fe.ast, needle);
                let r = stringized_literal_holders(session, lit);
                assert!(r.exact, "compat {compat} {needle}: {r:?}");
                assert_eq!(r.inexact_reason, None);
                assert_eq!(r.verdict, StringizedKind::Decays);
                assert_eq!(r.holders.len(), 1);
                assert_by_loc_matches(fe, session, lit);
            }
        });
    }
}

#[allow(clippy::too_many_lines)]
#[test]
fn pch_snapshot_is_exact_and_bmi_module_and_header_unit_are_imported_unit() {
    let header_body = r#"
namespace wp5518_dummy {}
namespace lib { struct S { const char *p; S(const char *q) : p(q) {} }; }
int rep_dep(const char *, int x) { return x; }
template<unsigned long N> int rep_twin(const char (&)[N], int x) { return int(N) + x; }
#define ONE(x) rep_dep(#x, x)
#define TWIN(x) rep_twin(#x, x)
template<class HE> int hw(lib::S s) { return s.p[0]; }
template<class T> struct PDep { int run_dep() { return ONE(hw<T>(lib::S("pch_123"))); } };
template<class T> struct PTwin { int run_twin(T twin_arg) { return TWIN(twin_arg); } };
"#;
    let pch_consumer = r"
namespace wp5518_consumer_ns {}
int use_pch() {
    return PDep<int>().run_dep() + PTwin<int>().run_twin(1);
}
";
    let mod_src = "export module wp5518_mod;\n\
         namespace wp5518_iface_ns {}\n\
         export namespace wp5518_dummy {}\n\
         export namespace lib { struct S { const char *p; S(const char *q) : p(q) {} }; }\n\
         export int rep_dep(const char *, int x) { return x; }\n\
         export template<unsigned long N> int rep_twin(const char (&)[N], int x) { return int(N) + x; }\n\
         #define ONE(x) rep_dep(#x, x)\n\
         #define TWIN(x) rep_twin(#x, x)\n\
         export template<class HE> int hw(lib::S s) { return s.p[0]; }\n\
         export template<class T> struct PDep { int run_dep() { return ONE(hw<T>(lib::S(\"mod_123\"))); } };\n\
         export template<class T> struct PTwin { int run_twin(T mod_twin_arg) { return TWIN(mod_twin_arg); } };\n";
    let mod_consumer = r"
import wp5518_mod;
namespace wp5518_consumer_ns {}
#define LOCAL_ONE(x) rep_dep(#x, x)
int consumer_own(int local_arg) { return LOCAL_ONE(local_arg); }
int use_mod() {
    return PDep<int>().run_dep() + PTwin<int>().run_twin(1) + consumer_own(2);
}
";

    for compat in [19u8, 22u8] {
        // 1. PCH snapshot restore: exact answers identical to direct parse.
        {
            let scratch = Scratch::new();
            let hdr_path = scratch.write("wp5518.h", header_body);
            let pch_path = scratch.0.join("wp5518.pch");
            let main_path = scratch.write("use.cpp", pch_consumer);
            let pch_args = vec![
                "-std=c++20".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                "-fkiln-written-refs".to_owned(),
                "-fkiln-decl-extents".to_owned(),
                "-fkiln-pch-snapshot".to_owned(),
                "-x".to_owned(),
                "c++-header".to_owned(),
                hdr_path.to_str().unwrap().to_owned(),
                "-o".to_owned(),
                pch_path.to_str().unwrap().to_owned(),
            ];
            let code = kiln_driver::run(
                &pch_args,
                Io {
                    stdout: Box::new(std::io::sink()),
                    stderr: SharedWriter::new(std::io::sink()),
                    stdin: Box::new(std::io::empty()),
                },
            );
            assert_eq!(code, 0, "compat {compat} PCH build failed");

            let pch_bytes = std::fs::read(&pch_path).unwrap();
            let lay = kiln_driver::pch_fuzz::layout(&pch_bytes).expect("pch layout");
            let section = &pch_bytes[lay.snapshot().expect("snapshot section")];
            let roots_start =
                kiln_driver::pch_fuzz::lookup_log_range(section).expect("lookup log range").end;
            let mut reader = kiln_snap::Reader::new(&section[roots_start..]);
            let sm: SourceManager = reader.get().expect("SourceManager");
            let interner: Arc<Interner> = reader.get().expect("Interner");
            let mut engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
            engine.snap_restore(&mut reader).expect("DiagEngine");
            let mut pp_opts = PpOptions::new(Std::Cxx20);
            pp_opts.pp_record = true;
            let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
            pp.snap_restore(&mut reader).expect("Preprocessor");
            let mut popts = ParseOptions {
                std: Std::Cxx20,
                written_refs: true,
                decl_extents: true,
                ..ParseOptions::default()
            };
            popts.clang_compat = u32::from(compat);
            let target = Target::from_triple("aarch64-unknown-linux-gnu").expect("aarch64 target");
            let mut sema = kiln_parse::new_sema(
                Arc::clone(&interner),
                &engine,
                target.clone(),
                &popts,
                ConstexprLimits::default(),
            );
            sema.snap_restore(&mut reader).expect("Sema");
            sema.ast.written_refs.begin_ns_layout();
            let main_id = sm
                .add_virtual(&main_path.to_string_lossy(), pch_consumer.to_owned())
                .expect("main file");
            pp.enter_next_main_file(main_id).expect("enter main file");
            pp.record_directive_sites();
            let (tu, pp) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
            assert_eq!(engine.error_count(), 0, "compat {compat}: PCH consumer errors");

            let opening = ns(&tu.ast, &["wp5518_consumer_ns"]);
            let session = RequalSession::with_retained_openings(
                &tu.ast,
                &sm,
                pp.record().expect("pp record"),
                &[opening],
                tu.ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let lit_dep = find_macro_literal_containing(&tu.ast, "hw<T>(lib::S(\"pch_123\"))");
            let r_dep = stringized_literal_holders(&session, lit_dep);
            assert!(r_dep.exact, "pch compat {compat}: {r_dep:?}");
            assert_eq!(r_dep.inexact_reason, None);
            assert_eq!(r_dep.verdict, StringizedKind::Deferred);
            assert_eq!(r_dep.holders.len(), 2);

            let lit_twin = find_macro_literal_containing(&tu.ast, "twin_arg");
            let r_twin = stringized_literal_holders(&session, lit_twin);
            assert!(r_twin.exact, "pch compat {compat}: {r_twin:?}");
            assert_eq!(r_twin.verdict, StringizedKind::LengthObserved);
            assert_eq!(r_twin.holders.len(), 2);
        }

        // 2. C++20 module interface (exact in its own unit) + consumer (ImportedUnit for
        // imported literals, LengthObserved still wins, consumer's own literal stays exact).
        for keys in [false, true] {
            let scratch = Scratch::new();
            let cppm = scratch.write("wp5518_mod.cppm", mod_src);
            let pcm = scratch.0.join("wp5518_mod.pcm");
            let use_cpp = scratch.write("use_mod.cpp", mod_consumer);

            // Check interface's own unit first: exact, Deferred.
            let iface_args = [
                "-std=c++20".to_owned(),
                "-fsyntax-only".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                "-x".to_owned(),
                "c++-module".to_owned(),
                cppm.to_str().unwrap().to_owned(),
            ];
            let mut opts = options();
            opts.written_ref_keys = keys;
            let irep = run_front_end("kiln++", &iface_args, opts.clone(), |fe| {
                let opening = ns(fe.ast, &["wp5518_iface_ns"]);
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening],
                    fe.ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap();
                let lit_dep = find_macro_literal_containing(fe.ast, "hw<T>(lib::S(\"mod_123\"))");
                let r = stringized_literal_holders(&session, lit_dep);
                assert!(r.exact, "iface compat {compat} keys {keys}: {r:?}");
                assert_eq!(r.inexact_reason, None);
                assert_eq!(r.verdict, StringizedKind::Deferred);
                assert_eq!(r.holders.len(), 1);
            })
            .unwrap();
            assert_eq!(irep.errors, 0, "iface errors: {:?}", irep.first_error);

            // Precompile BMI image.
            let build_args = vec![
                "-std=c++20".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                "-fkiln-bmi-image".to_owned(),
                "--precompile".to_owned(),
                "-x".to_owned(),
                "c++-module".to_owned(),
                cppm.to_str().unwrap().to_owned(),
                "-o".to_owned(),
                pcm.to_str().unwrap().to_owned(),
            ];
            let code = kiln_driver::run(
                &build_args,
                Io {
                    stdout: Box::new(std::io::sink()),
                    stderr: SharedWriter::new(std::io::sink()),
                    stdin: Box::new(std::io::empty()),
                },
            );
            assert_eq!(code, 0, "compat {compat} BMI build failed");

            // Consumer importing BMI image.
            let use_args = [
                "-std=c++20".to_owned(),
                "-fsyntax-only".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                format!("-fmodule-file=wp5518_mod={}", pcm.display()),
                use_cpp.to_str().unwrap().to_owned(),
            ];
            let crep = run_front_end("kiln++", &use_args, opts, |fe| {
                let opening = ns(fe.ast, &["wp5518_consumer_ns"]);
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening],
                    fe.ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap();

                // Imported literal (Decays + Deferred) -> ImportedUnit, Unknown, holders still listed.
                let lit_dep = find_macro_literal_containing(fe.ast, "hw<T>(lib::S(\"mod_123\"))");
                let r_dep = stringized_literal_holders(&session, lit_dep);
                assert!(!r_dep.exact, "mod consumer compat {compat} keys {keys}: {r_dep:?}");
                assert_eq!(r_dep.inexact_reason, Some(HoldersInexactReason::ImportedUnit));
                assert_eq!(r_dep.verdict, StringizedKind::Unknown);
                assert_eq!(r_dep.holders.len(), 2, "present holders still listed: {r_dep:?}");

                // Imported literal with LengthObserved -> ImportedUnit, LengthObserved still wins.
                let lit_twin = find_macro_literal_containing(fe.ast, "mod_twin_arg");
                let r_twin = stringized_literal_holders(&session, lit_twin);
                assert!(!r_twin.exact);
                assert_eq!(r_twin.inexact_reason, Some(HoldersInexactReason::ImportedUnit));
                assert_eq!(r_twin.verdict, StringizedKind::LengthObserved);
                assert_eq!(r_twin.holders.len(), 2);

                // Consumer's own literal -> unaffected by import (exact, Decays).
                let lit_local = find_macro_literal_containing(fe.ast, "local_arg");
                let r_local = stringized_literal_holders(&session, lit_local);
                assert!(r_local.exact, "consumer own literal must stay exact: {r_local:?}");
                assert_eq!(r_local.inexact_reason, None);
                assert_eq!(r_local.verdict, StringizedKind::Decays);
                assert_eq!(r_local.holders.len(), 1);
            })
            .unwrap();
            assert_eq!(crep.errors, 0, "consumer errors: {:?}", crep.first_error);
        }
    }

    // 3. Header unit BMI: also marked ImportedUnit because non-inline bodies are omitted.
    {
        let scratch = Scratch::new();
        let hu_hdr = scratch.write(
            "wp5518_hu.h",
            r"
namespace wp5518_dummy {}
int rep_hu(const char *, int x);
#define HU_ONE(x) rep_hu(#x, x)
template <class T> int hu_fn(T hu_arg) { return HU_ONE(hu_arg); }
",
        );
        let hu_pcm = scratch.0.join("wp5518_hu.pcm");
        let hu_use = scratch.write(
            "use_hu.cpp",
            r#"
import "wp5518_hu.h";
namespace wp5518_hu_consumer_ns {}
int run_hu() { return hu_fn(1); }
"#,
        );
        let build_args = vec![
            "-std=c++20".to_owned(),
            TARGET.to_owned(),
            "-fclang-compat=22".to_owned(),
            "-fkiln-bmi-image".to_owned(),
            "-fmodule-header".to_owned(),
            hu_hdr.to_str().unwrap().to_owned(),
            "-o".to_owned(),
            hu_pcm.to_str().unwrap().to_owned(),
        ];
        let code = kiln_driver::run(
            &build_args,
            Io {
                stdout: Box::new(std::io::sink()),
                stderr: SharedWriter::new(std::io::sink()),
                stdin: Box::new(std::io::empty()),
            },
        );
        assert_eq!(code, 0, "header unit BMI build failed");

        let use_args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            TARGET.to_owned(),
            "-fclang-compat=22".to_owned(),
            format!("-I{}", scratch.0.display()),
            format!("-fmodule-file={}", hu_pcm.display()),
            hu_use.to_str().unwrap().to_owned(),
        ];
        let rep = run_front_end("kiln++", &use_args, options(), |fe| {
            let opening = ns(fe.ast, &["wp5518_hu_consumer_ns"]);
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[opening],
                fe.ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let lit = find_macro_literal_containing(fe.ast, "hu_arg");
            let r = stringized_literal_holders(&session, lit);
            assert!(!r.exact, "header unit imported literal must be ImportedUnit: {r:?}");
            assert_eq!(r.inexact_reason, Some(HoldersInexactReason::ImportedUnit));
            assert_eq!(r.verdict, StringizedKind::Unknown);
            assert_eq!(r.holders.len(), 2);
        })
        .unwrap();
        assert_eq!(rep.errors, 0, "header unit consumer errors: {:?}", rep.first_error);
    }
}

#[test]
#[ignore = "parses <bits/stdc++.h> and prints first-query time, RSS, and cause table"]
fn measure_libstdcxx_holders_cost_and_counts() {
    use std::collections::BTreeMap;
    use std::time::Instant;

    let src = "\
#include <bits/stdc++.h>
namespace wp5518_measure_dummy {}
int wp5518_rep(const char *, int x) { return x; }
#define WP5518_ONE(x) wp5518_rep(#x, x)
int wp5518_probe(int a) { return WP5518_ONE(a); }
";
    let scratch = Scratch::new();
    let path = scratch.write("stdcxx_probe.cpp", src);
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        TARGET.to_owned(),
        "-fclang-compat=22".to_owned(),
        path.to_str().unwrap().to_owned(),
    ];
    let report = run_front_end("kiln++", &args, options(), |fe| {
        let opening = ns(fe.ast, &["wp5518_measure_dummy"]);
        let session = RequalSession::with_retained_openings(
            fe.ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &[opening],
            fe.ast.symbols().intern("acme"),
            &[],
        )
        .unwrap();

        let read_rss_kb = || -> (u64, u64) {
            let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
            let mut cur = 0u64;
            let mut hwm = 0u64;
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmRSS:") {
                    cur = rest.split_whitespace().next().and_then(|s| s.parse().ok()).unwrap_or(0);
                } else if let Some(rest) = line.strip_prefix("VmHWM:") {
                    hwm = rest.split_whitespace().next().and_then(|s| s.parse().ok()).unwrap_or(0);
                }
            }
            (cur, hwm)
        };

        let reachable = fe.ast.reachable_exprs();
        let mut macro_lits = Vec::new();
        for (idx, &is_reach) in reachable.iter().enumerate().take(fe.ast.exprs.len() + 1).skip(1) {
            if !is_reach {
                continue;
            }
            let lit = ExprId::new(u32::try_from(idx).unwrap());
            if fe.ast.exprs.get(lit).kind() == ExprKind::StringLiteral
                && fe.ast.string_token_locs(lit).any(|l| l.is_valid() && !l.is_file())
            {
                macro_lits.push(lit);
            }
        }
        assert!(!macro_lits.is_empty(), "expected macro-delivered literals in <bits/stdc++.h>");

        let (rss_before, hwm_before) = read_rss_kb();
        let t0 = Instant::now();
        let first = stringized_literal_holders(&session, macro_lits[0]);
        let first_elapsed = t0.elapsed();
        let (rss_after, hwm_after) = read_rss_kb();
        let _ = first;

        let t1 = Instant::now();
        let mut exact_by_verdict: BTreeMap<String, usize> = BTreeMap::new();
        let mut inexact_by_reason: BTreeMap<String, usize> = BTreeMap::new();
        for &lit in &macro_lits {
            let r = stringized_literal_holders(&session, lit);
            if r.exact {
                *exact_by_verdict.entry(format!("{:?}", r.verdict)).or_default() += 1;
            } else {
                *inexact_by_reason.entry(format!("{:?}", r.inexact_reason)).or_default() += 1;
            }
        }
        let rest_elapsed = t1.elapsed();
        eprintln!(
            "WP-5518 <bits/stdc++.h> -std=c++20: decls={} exprs={} macro_lits={} first_query={:.3}ms all_queries={:.3}ms rss_before={}KB rss_after={}KB hwm_before={}KB hwm_after={}KB",
            fe.ast.decls.len(),
            fe.ast.exprs.len(),
            macro_lits.len(),
            first_elapsed.as_secs_f64() * 1000.0,
            rest_elapsed.as_secs_f64() * 1000.0,
            rss_before,
            rss_after,
            hwm_before,
            hwm_after,
        );
        eprintln!("  exact_by_verdict:  {exact_by_verdict:?}");
        eprintln!("  inexact_by_reason: {inexact_by_reason:?}");
    })
    .unwrap();
    assert_eq!(report.errors, 0, "errors: {:?}", report.first_error);
}
