//! WP-5520. Stringized-literal `Decays` proof for:
//! - R1: calls inside non-`constexpr`, non-`constinit`, non-`static`,
//!   non-`thread_local`, non-structured-binding block-scope variable
//!   initializers (`DeclStmt`, `if`/`switch`/`while`/`for` init-statements and
//!   condition declarations, plus `switch` condition);
//! - R2: non-template `operator()` calls on a complete non-dependent class type;
//! - R3: member-template `operator()` calls whose literal parameter is fixed
//!   non-dependent `const char*` in the template's own declaration
//!   ([cpp.stringize], [conv.array], [over.call.object], [stmt.select], [stmt.iter]).
//!
//! Reduced from real code.

use kiln_ast::decl::{DeclKind, TemplLinkKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::names::DeclName;
use kiln_ast::written_refs::RefRole;
use kiln_ast::{Ast, DeclId, ExprId};
use kiln_driver::front_end::{FrontEnd, run_front_end};
use kiln_driver::{
    HoldersInexactReason, LandingReason, RequalReason, StringizedHolder, StringizedHolders,
    StringizedKind, respell_stringized_argument_admissible, stringized_argument_certificate,
    stringized_literal_holders, stringized_literal_holders_at, stringized_literal_kind,
    stringized_literal_kind_in,
};
use kiln_source::Loc;

use super::{RequalSession, Scratch, ns, options};

const TARGET: &str = "--target=aarch64-unknown-linux-gnu";

fn parse_std<T: Send>(
    std_flag: &str,
    src: &str,
    compat: u8,
    allow_errors: bool,
    check: impl FnOnce(&FrontEnd<'_, '_>, &RequalSession<'_, '_>) -> T + Send,
) -> T {
    let full = format!("namespace wp5520_dummy {{}}\n{src}");
    let scratch = Scratch::new();
    let path = scratch.write("probe.cpp", &full);
    let args = [
        std_flag.to_owned(),
        "-fsyntax-only".to_owned(),
        TARGET.to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let report = run_front_end("kiln++", &args, options(), |fe| {
        let opening = ns(fe.ast, &["wp5520_dummy"]);
        let session = RequalSession::with_retained_openings(
            fe.ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &[opening],
            fe.ast.symbols().intern("acme"),
            &[],
        )
        .unwrap();
        super::assert_all_holders_agree_with_kind_in(
            fe.ast,
            &session,
            &format!("wp5520 parse_std {std_flag} compat {compat}"),
        );
        check(fe, &session)
    })
    .unwrap();
    if !allow_errors {
        assert_eq!(
            report.errors, 0,
            "std {std_flag} compat {compat}: {:?}\n{full}",
            report.first_error
        );
    }
    report.value.expect("no translation unit")
}

fn find_single_macro_lit(ast: &Ast) -> ExprId {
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
            found.push(lit);
        }
    }
    assert_eq!(found.len(), 1, "expected 1 reachable macro StringLiteral, got {found:?}");
    found[0]
}

fn first_macro_loc(ast: &Ast, lit: ExprId) -> Loc {
    ast.string_token_locs(lit).find(|l| !l.is_file()).expect("macro token loc")
}

fn find_fn_defs(ast: &Ast, name: &str) -> Vec<DeclId> {
    let sym = ast.symbols().intern(name);
    let want = DeclName::ident(sym);
    ast.decls
        .ids()
        .filter(|&d| {
            ast.decls.function(d).is_some_and(|f| f.body.is_some())
                && ast.decls.get(d).name() == want
        })
        .collect()
}

fn find_lambda_defs(ast: &Ast) -> Vec<DeclId> {
    ast.decls
        .ids()
        .filter(|&d| {
            ast.call_op_lambda(d).is_some()
                && ast.decls.function(d).is_some_and(|f| f.body.is_some())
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

/// Fold `stringized_literal_kind_in` over `agg.holders` and verify that it
/// matches `agg.verdict` (and that `stringized_literal_holders_at` matches
/// `stringized_literal_holders`).
fn assert_holders_agreement(
    session: &RequalSession<'_, '_>,
    lit: ExprId,
    loc: Loc,
    agg: &StringizedHolders,
    ctx: &str,
) {
    let at = stringized_literal_holders_at(session, loc);
    assert_eq!(agg, &at, "{ctx}: holders vs holders_at mismatch");

    let mut per_holder = Vec::with_capacity(agg.holders.len());
    for h in &agg.holders {
        let k_in = stringized_literal_kind_in(session, h.holder, lit);
        // When the holder is listed with its own direct use, `kind_in` agrees
        // unless `h.holder` contains a nested lambda that folds in, or the
        // occurrence was outside the evaluated walker while no other use exists.
        per_holder.push((h.holder, h.kind, k_in));
    }
    let fold_from_kind_in =
        if per_holder.iter().any(|&(_, _, k)| k == StringizedKind::LengthObserved) {
            StringizedKind::LengthObserved
        } else if !agg.exact
            || per_holder.is_empty()
            || per_holder.iter().any(|&(_, _, k)| k == StringizedKind::Unknown)
        {
            StringizedKind::Unknown
        } else if per_holder.iter().any(|&(_, _, k)| k == StringizedKind::Deferred) {
            StringizedKind::Deferred
        } else {
            StringizedKind::Decays
        };
    assert_eq!(
        agg.verdict, fold_from_kind_in,
        "{ctx}: verdict {:?} != fold of kind_in ({per_holder:?}), agg={agg:?}",
        agg.verdict
    );
}

#[derive(Clone, Copy)]
struct ExpectOrd {
    kind: StringizedKind,
    exact: bool,
    reason: Option<HoldersInexactReason>,
    holder_count: usize,
}

fn check_ordinary(std_flag: &str, src: &str, expect: ExpectOrd, allow_errors: bool, label: &str) {
    for compat in [19, 22] {
        parse_std(std_flag, src, compat, allow_errors, |fe, session| {
            let ast = fe.ast;
            let lit = find_single_macro_lit(ast);
            let loc = first_macro_loc(ast, lit);
            let k_loc = stringized_literal_kind(session, loc);
            let body = find_fn_defs(ast, "body");
            assert_eq!(body.len(), 1, "{label} compat {compat}: expected 1 body");
            let k_in = stringized_literal_kind_in(session, body[0], lit);
            let agg = stringized_literal_holders(session, lit);

            assert_eq!(k_loc, expect.kind, "{label} compat {compat}: kind_loc");
            assert_eq!(k_in, expect.kind, "{label} compat {compat}: kind_in(body)");
            assert_eq!(agg.exact, expect.exact, "{label} compat {compat}: agg.exact");
            assert_eq!(agg.inexact_reason, expect.reason, "{label} compat {compat}: agg.reason");
            assert_eq!(
                agg.holders.len(),
                expect.holder_count,
                "{label} compat {compat}: agg.holders={:?}",
                agg.holders
            );
            assert_eq!(agg.verdict, expect.kind, "{label} compat {compat}: agg.verdict");
            assert_holders_agreement(session, lit, loc, &agg, &format!("{label} c{compat}"));
        });
    }
}

fn check_template(
    std_flag: &str,
    src: &str,
    want_pat: StringizedKind,
    want_inst: StringizedKind,
    want_exact: bool,
    want_verdict: StringizedKind,
    label: &str,
) {
    for compat in [19, 22] {
        parse_std(std_flag, src, compat, false, |fe, session| {
            let ast = fe.ast;
            let lit = find_single_macro_lit(ast);
            let loc = first_macro_loc(ast, lit);
            let k_loc = stringized_literal_kind(session, loc);
            assert_eq!(k_loc, StringizedKind::Unknown, "{label} c{compat}: template loc");

            let defs = find_fn_defs(ast, "body_t");
            let pat = defs.iter().copied().find(|&d| is_pattern_fn(ast, d)).expect("pattern");
            let inst = defs.iter().copied().find(|&d| !is_pattern_fn(ast, d)).expect("inst");
            let k_pat = stringized_literal_kind_in(session, pat, lit);
            let k_inst = stringized_literal_kind_in(session, inst, lit);
            let agg = stringized_literal_holders(session, lit);

            assert_eq!(k_pat, want_pat, "{label} c{compat}: kind_in(pat)");
            assert_eq!(k_inst, want_inst, "{label} c{compat}: kind_in(inst)");
            assert_eq!(agg.exact, want_exact, "{label} c{compat}: agg.exact");
            assert_eq!(agg.verdict, want_verdict, "{label} c{compat}: agg.verdict");
            assert_holders_agreement(session, lit, loc, &agg, &format!("{label} c{compat}"));
        });
    }
}

fn check_lambda(std_flag: &str, src: &str, want_kind: StringizedKind, label: &str) {
    for compat in [19, 22] {
        parse_std(std_flag, src, compat, false, |fe, session| {
            let ast = fe.ast;
            let lit = find_single_macro_lit(ast);
            let loc = first_macro_loc(ast, lit);
            let k_loc = stringized_literal_kind(session, loc);
            assert_eq!(k_loc, StringizedKind::Unknown, "{label} c{compat}: lambda loc");

            let wrap = find_fn_defs(ast, "wrap")[0];
            let lam = find_lambda_defs(ast)[0];
            let k_wrap = stringized_literal_kind_in(session, wrap, lit);
            let k_lam = stringized_literal_kind_in(session, lam, lit);
            let agg = stringized_literal_holders(session, lit);

            assert_eq!(k_wrap, want_kind, "{label} c{compat}: kind_in(wrap)");
            assert_eq!(k_lam, want_kind, "{label} c{compat}: kind_in(lam)");
            assert!(agg.exact, "{label} c{compat}: agg.exact");
            assert_eq!(agg.holders.len(), 1, "{label} c{compat}: direct holder is lambda only");
            assert_eq!(agg.holders[0].holder, lam, "{label} c{compat}: direct holder id");
            assert_eq!(agg.verdict, want_kind, "{label} c{compat}: agg.verdict");
            assert_holders_agreement(session, lit, loc, &agg, &format!("{label} c{compat}"));
        });
    }
}

const COMMON_HEADER: &str = r"
namespace old { int get(int); }
bool check(const char*, int);
struct Matcher { bool operator()(const char*, int) const; };
struct F { template <class T> bool operator()(const char*, const T&) const; };
struct R { explicit operator bool() const; };
void fail(const R&);
template <class M> struct Fmt {
    template <class T> R operator()(const char* value_text, const T& x) const;
};
template <class M> Fmt<M> make_formatter(M);
struct Tag {};
";

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "observed rows, member template, full shape, and certificates"
)]
fn observed_five_rows_member_template_and_full_real_shape() {
    let cases: &[(&str, &str, StringizedKind, StringizedKind, StringizedKind)] = &[
        // (label, replacement, ord_kind, pat_kind, lam_kind)
        (
            "check",
            "check(#v, v)",
            StringizedKind::Decays,
            StringizedKind::Deferred,
            StringizedKind::Unknown,
        ),
        (
            "matcher",
            "Matcher()(#v, v)",
            StringizedKind::Decays,
            StringizedKind::Deferred,
            StringizedKind::Unknown,
        ),
        (
            "if_check",
            "if (check(#v, v)) return",
            StringizedKind::Decays,
            StringizedKind::Deferred,
            StringizedKind::Unknown,
        ),
        (
            "if_condvar_check",
            "if (const bool ok = check(#v, v)) return",
            StringizedKind::Decays,
            StringizedKind::Deferred,
            StringizedKind::Unknown,
        ),
        (
            "sizeof",
            "(void)sizeof(#v)",
            StringizedKind::LengthObserved,
            StringizedKind::LengthObserved,
            StringizedKind::LengthObserved,
        ),
        (
            "mem_tmpl",
            "F()(#v, v)",
            StringizedKind::Decays,
            StringizedKind::Deferred,
            StringizedKind::Unknown,
        ),
        (
            "full_real",
            "if (const R ar = (make_formatter(Tag{})(#v, v))) ; else fail(ar)",
            StringizedKind::Decays,
            StringizedKind::Deferred,
            StringizedKind::Unknown,
        ),
    ];

    for &(label, repl, ord_kind, pat_kind, lam_kind) in cases {
        let src_ord = format!(
            "{COMMON_HEADER}\n#define APPLY(v) {repl}\n#define CALL(x) APPLY(old::get(x))\nvoid body(int x) {{ CALL(x); }}\n"
        );
        check_ordinary(
            "-std=c++17",
            &src_ord,
            ExpectOrd { kind: ord_kind, exact: true, reason: None, holder_count: 1 },
            false,
            &format!("{label}::ord"),
        );

        let src_tmpl = format!(
            "{COMMON_HEADER}\n#define APPLY(v) {repl}\n#define CALL(x) APPLY(old::get(x))\ntemplate <class U> void body_t(U x) {{ CALL(x); }}\nvoid drive() {{ body_t(1); }}\n"
        );
        let tmpl_verdict = if ord_kind == StringizedKind::LengthObserved {
            StringizedKind::LengthObserved
        } else {
            StringizedKind::Deferred
        };
        check_template(
            "-std=c++17",
            &src_tmpl,
            pat_kind,
            ord_kind,
            true,
            tmpl_verdict,
            &format!("{label}::tmpl"),
        );

        let src_lam = format!(
            "{COMMON_HEADER}\n#define APPLY(v) {repl}\n#define CALL(x) APPLY(old::get(x))\nvoid wrap(int x) {{ auto fn = [&]() {{ CALL(x); }}; fn(); }}\n"
        );
        check_lambda("-std=c++17", &src_lam, lam_kind, &format!("{label}::lam"));
    }

    // Dependent-matcher template variant of the full real shape.
    let src_dep_m = format!(
        "{COMMON_HEADER}
#define APPLY(v) if (const R ar = (make_formatter(m)(#v, v))) ; else fail(ar)
#define CALL(x) APPLY(old::get(x))
template <class M, class U> void body_t(M m, U x) {{ CALL(x); }}
void drive() {{ body_t(Tag{{}}, 1); }}
"
    );
    check_template(
        "-std=c++17",
        &src_dep_m,
        StringizedKind::Deferred,
        StringizedKind::Decays,
        true,
        StringizedKind::Deferred,
        "full_real_dep_m::tmpl",
    );

    // Certificate path (`stringized_argument_certificate` & `respell_stringized_argument_admissible`):
    // verify ordinary `APPLY(old::get(x))` certifies `Ok` for `Matcher()`, `if (const bool ok = ...)`,
    // `F()(...)`, and the full real shape, and refuses `sizeof(#v)` as `LengthObserved`.
    let cert_cases: &[(&str, &str, Result<StringizedKind, LandingReason>)] = &[
        ("cert_matcher", "Matcher()(#v, v)", Ok(StringizedKind::Decays)),
        ("cert_condvar", "if (const bool ok = check(#v, v)) return", Ok(StringizedKind::Decays)),
        ("cert_mem_tmpl", "F()(#v, v)", Ok(StringizedKind::Decays)),
        (
            "cert_full_real",
            "if (const R ar = (make_formatter(Tag{})(#v, v))) ; else fail(ar)",
            Ok(StringizedKind::Decays),
        ),
        ("cert_sizeof", "(void)sizeof(#v); (void)v", Err(LandingReason::LengthObserved)),
    ];
    for &(label, repl, want) in cert_cases {
        let src = format!(
            "namespace legacy {{ namespace detail {{ int get(int); }} }}
using namespace legacy;
using namespace legacy::detail;
bool check(const char*, int);
struct Matcher {{ bool operator()(const char*, int) const; }};
struct F {{ template <class T> bool operator()(const char*, const T&) const; }};
struct R {{ explicit operator bool() const; }};
void fail(const R&);
template <class M> struct Fmt {{
    template <class T> R operator()(const char* value_text, const T& x) const;
}};
template <class M> Fmt<M> make_formatter(M);
struct Tag {{}};
#define APPLY(v) {repl}
void body(int x) {{ APPLY(detail::get(x)); }}
"
        );
        for compat in [19, 22] {
            let scratch = Scratch::new();
            let path = scratch.write("cert.cpp", &src);
            let args = [
                "-std=c++17".to_owned(),
                "-fsyntax-only".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                path.to_str().unwrap().to_owned(),
            ];
            let report = run_front_end("kiln++", &args, options(), |fe| {
                let opening = ns(fe.ast, &["legacy"]);
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening],
                    fe.ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap();
                super::assert_all_holders_agree_with_kind_in(
                    fe.ast,
                    &session,
                    &format!("wp5520 cert {label} compat {compat}"),
                );
                let offset = src.find("APPLY(detail::").unwrap() + "APPLY(detail::".len();
                let at = Some((fe.main_file.unwrap(), u32::try_from(offset).unwrap()));
                let row = fe
                    .ast
                    .written_refs
                    .iter()
                    .find_map(|(id, r)| {
                        (r.role == RefRole::Expr
                            && !r.range.lo.is_file()
                            && fe.sm.offset_of(fe.sm.spelling_loc(r.range.lo)) == at)
                            .then_some(id)
                    })
                    .expect("missing macro expr ref");
                let target = session.projected_ref_owner(row).unwrap();
                let cert =
                    stringized_argument_certificate(&session, row, 1, target, false).unwrap();
                let kinds: Vec<_> =
                    cert.landings.iter().filter_map(|l| l.stringized_kind).collect();
                let adm = respell_stringized_argument_admissible(&session, row, 1, target, false);
                match want {
                    Ok(k) => {
                        assert_eq!(kinds, vec![k], "{label} c{compat}");
                        assert!(adm.is_ok(), "{label} c{compat}: {adm:?}");
                    }
                    Err(reason) => {
                        assert_eq!(
                            adm.unwrap_err(),
                            RequalReason::Landing(reason),
                            "{label} c{compat}"
                        );
                    }
                }
            })
            .unwrap();
            assert_eq!(report.errors, 0, "{label} c{compat}: {:?}", report.first_error);
        }
    }
}

#[test]
fn full_real_shape_at_cpp14_observed() {
    // At -std=c++14 (before C++17 guaranteed copy elision), copy-initializing
    // `const R ar = (...)` invokes an elidable CXXConstructExpr, which `inspect`
    // does not traverse; pin the observed answer as Unknown.
    let src = format!(
        "{COMMON_HEADER}
#define APPLY(v) if (const R ar = (make_formatter(Tag{{}})(#v, v))) ; else fail(ar)
#define CALL(x) APPLY(old::get(x))
void body(int x) {{ CALL(x); }}
"
    );
    check_ordinary(
        "-std=c++14",
        &src,
        ExpectOrd { kind: StringizedKind::Unknown, exact: true, reason: None, holder_count: 1 },
        false,
        "full_real_cpp14",
    );
}

#[test]
#[allow(clippy::too_many_lines, reason = "exhaustive R1 positives and refusals")]
fn r1_initializer_roots_positives_and_refusals() {
    let decays =
        ExpectOrd { kind: StringizedKind::Decays, exact: true, reason: None, holder_count: 1 };
    let unk_exact =
        ExpectOrd { kind: StringizedKind::Unknown, exact: true, reason: None, holder_count: 1 };
    let unk_non_body = ExpectOrd {
        kind: StringizedKind::Unknown,
        exact: false,
        reason: Some(HoldersInexactReason::NonBodyOccurrence),
        holder_count: 0,
    };

    let positives: &[(&str, &str, &str)] = &[
        ("-std=c++17", "decl_stmt", "const bool ok = check(#v, v); (void)ok;"),
        ("-std=c++17", "const_int", "const int n = check(#v, v); (void)n;"),
        ("-std=c++17", "if_condvar", "if (const bool ok = check(#v, v)) return;"),
        ("-std=c++17", "if_init_decl", "if (const bool ok = check(#v, v); ok) return;"),
        ("-std=c++17", "if_init_expr", "if (check(#v, v); x > 0) return;"),
        ("-std=c++17", "switch_cond", "switch (check(#v, v)) { default: break; }"),
        (
            "-std=c++17",
            "switch_condvar",
            "switch (const int k = check(#v, v)) { default: (void)k; break; }",
        ),
        (
            "-std=c++17",
            "switch_init_decl",
            "switch (const bool ok = check(#v, v); ok) { default: break; }",
        ),
        ("-std=c++17", "switch_init_expr", "switch (check(#v, v); x) { default: break; }"),
        (
            "-std=c++17",
            "while_condvar",
            "while (const bool ok = check(#v, v)) { (void)ok; break; }",
        ),
        ("-std=c++17", "for_init_decl", "for (const bool ok = check(#v, v); ok; ) { break; }"),
        ("-std=c++17", "for_init_expr", "for (check(#v, v); x > 0; ) { break; }"),
        (
            "-std=c++17",
            "for_condvar",
            "for (; const bool ok = check(#v, v); ) { (void)ok; break; }",
        ),
    ];
    for &(std_flag, label, stmt) in positives {
        let src = format!(
            "{COMMON_HEADER}\n#define APPLY(v) {stmt}\n#define CALL(x) APPLY(old::get(x))\nvoid body(int x) {{ CALL(x); }}\n"
        );
        check_ordinary(std_flag, &src, decays, false, label);
    }

    // Direct sizeof inside an R1 initializer observes the bound.
    let src_sizeof_init = format!(
        "{COMMON_HEADER}
#define APPLY(v) const bool ok = (sizeof(#v) > 0); (void)ok; (void)v;
#define CALL(x) APPLY(old::get(x))
void body(int x) {{ CALL(x); }}
"
    );
    check_ordinary(
        "-std=c++17",
        &src_sizeof_init,
        ExpectOrd {
            kind: StringizedKind::LengthObserved,
            exact: true,
            reason: None,
            holder_count: 1,
        },
        false,
        "r1_sizeof_in_decl_init",
    );

    let extra_decls = r"
struct T { T(const char*); };
struct W { W(R); explicit operator bool() const; };
struct Pair { bool a; int b; };
Pair make_pair(const char*, int);
struct Range { int* begin(); int* end(); };
Range make_range(const char*, int);
constexpr bool ccheck(const char*) { return true; }
";

    let refusals_exact: &[(&str, &str, &str)] = &[
        ("-std=c++17", "lit_const_char_ptr", "const char* p = #v; (void)p; (void)v;"),
        ("-std=c++17", "lit_auto_ptr", "auto p = #v; (void)p; (void)v;"),
        ("-std=c++17", "lit_auto_ref", "auto& r = #v; (void)r; (void)v;"),
        ("-std=c++17", "lit_char_arr", "char a[] = #v; (void)a; (void)v;"),
        ("-std=c++17", "lit_ctor_paren", "T t(#v); (void)t; (void)v;"),
        ("-std=c++17", "lit_ctor_brace", "T t{#v}; (void)t; (void)v;"),
        ("-std=c++17", "lit_ctor_copy", "T t = #v; (void)t; (void)v;"),
        (
            "-std=c++17",
            "converting_ctor_around_call",
            "if (const W w = make_formatter(Tag{})(#v, v)) return;",
        ),
        ("-std=c++17", "structured_binding", "auto [a, b] = make_pair(#v, v); (void)a; (void)b;"),
        (
            "-std=c++20",
            "range_for_init_decl",
            "int xs[1] = {0}; for (const bool ok = check(#v, v); int c : xs) { (void)ok; (void)c; }",
        ),
        (
            "-std=c++20",
            "range_for_init_expr",
            "int xs[1] = {0}; for (check(#v, v); int c : xs) { (void)c; }",
        ),
        (
            "-std=c++17",
            "if_constexpr_init_decl",
            "if constexpr (const bool ok = check(#v, v); true) { (void)ok; }",
        ),
        (
            "-std=c++17",
            "if_constexpr_discarded",
            "if constexpr (false) { if (const bool ok = check(#v, v)) return; }",
        ),
        (
            "-std=c++23",
            "if_consteval_branch",
            "if consteval { if (const bool ok = check(#v, v)) return; }",
        ),
        (
            "-std=c++17",
            "stmt_expr_in_sizeof",
            "int n = (int)sizeof(({ const bool ok = check(#v, v); ok; })); (void)n;",
        ),
        (
            "-std=c++17",
            "iife_lambda_arg_in_init",
            "const bool ok = ([&](const char* s) { return check(s, 0); })(#v); (void)ok; (void)v;",
        ),
    ];
    for &(std_flag, label, stmt) in refusals_exact {
        let src = format!(
            "{COMMON_HEADER}\n{extra_decls}\n#define APPLY(v) {stmt}\n#define CALL(x) APPLY(old::get(x))\nvoid body(int x) {{ CALL(x); }}\n"
        );
        check_ordinary(std_flag, &src, unk_exact, false, label);
    }

    let refusals_non_body: &[(&str, &str, &str)] = &[
        ("-std=c++17", "range_for_lit", "for (char c : #v) { (void)c; } (void)v;"),
        ("-std=c++17", "range_for_call", "for (int c : make_range(#v, v)) { (void)c; }"),
        ("-std=c++17", "static_local", "static const bool ok = check(#v, v); (void)ok;"),
        ("-std=c++17", "thread_local_var", "thread_local const bool ok = check(#v, v); (void)ok;"),
        ("-std=c++17", "constexpr_local", "constexpr bool ok = ccheck(#v); (void)ok; (void)v;"),
        ("-std=c++20", "constinit_local", "static constinit const char* p = #v; (void)p; (void)v;"),
    ];
    for &(std_flag, label, stmt) in refusals_non_body {
        let src = format!(
            "{COMMON_HEADER}\n{extra_decls}\n#define APPLY(v) {stmt}\n#define CALL(x) APPLY(old::get(x))\nvoid body(int x) {{ CALL(x); }}\n"
        );
        check_ordinary(std_flag, &src, unk_non_body, false, label);
    }

    // Non-body roots outside R1 stay NonBodyOccurrence (never become exact).
    let outside_body_cases: &[(&str, &str)] = &[
        (
            "default_member_init",
            "struct DMI { bool ok = check(STR(x), 0); }; void body() { DMI d; (void)d; }",
        ),
        ("default_arg", "void def_fn(bool ok = check(STR(x), 0)); void body() { def_fn(); }"),
        ("namespace_init", "const bool g_ok = check(STR(x), 0); void body() { (void)g_ok; }"),
        (
            "mem_initializer",
            "struct MemI { bool ok; MemI() : ok(check(STR(x), 0)) {} }; void body() { MemI m; (void)m; }",
        ),
    ];
    for &(label, tail) in outside_body_cases {
        let src = format!("bool check(const char*, int);\n#define STR(a) #a\n{tail}\n");
        for compat in [19, 22] {
            parse_std("-std=c++17", &src, compat, false, |fe, session| {
                let ast = fe.ast;
                let lit = find_single_macro_lit(ast);
                let loc = first_macro_loc(ast, lit);
                let agg = stringized_literal_holders(session, lit);
                assert!(!agg.exact, "{label} c{compat}: must stay inexact");
                assert_eq!(
                    agg.inexact_reason,
                    Some(HoldersInexactReason::NonBodyOccurrence),
                    "{label} c{compat}"
                );
                assert_eq!(agg.verdict, StringizedKind::Unknown, "{label} c{compat}");
                assert_eq!(stringized_literal_kind(session, loc), StringizedKind::Unknown);
                assert_holders_agreement(session, lit, loc, &agg, &format!("{label} c{compat}"));
            });
        }
    }

    // Direct-holder attribution: nested lambda body, lambda inside R1 init, local class member.
    let src_lam_in_init = format!(
        "{COMMON_HEADER}
#define APPLY(v) const bool ok = ([&]() {{ return check(#v, v); }})(); (void)ok;
#define CALL(x) APPLY(old::get(x))
void wrap(int x) {{ CALL(x); }}
"
    );
    check_lambda("-std=c++17", &src_lam_in_init, StringizedKind::Unknown, "lambda_inside_r1_init");

    let src_local_class = format!(
        "{COMMON_HEADER}
#define APPLY(v) struct Local {{ void m(int y) {{ const bool ok = check(#v, y); (void)ok; }} }}; Local{{}}.m(v);
#define CALL(x) APPLY(old::get(x))
void body(int x) {{ CALL(x); }}
"
    );
    check_ordinary(
        "-std=c++17",
        &src_local_class,
        ExpectOrd {
            kind: StringizedKind::Unknown,
            exact: false,
            reason: Some(HoldersInexactReason::DisallowedHolder),
            holder_count: 0,
        },
        false,
        "local_class_r1_decl",
    );
}

#[test]
#[allow(clippy::too_many_lines, reason = "exhaustive R2 positives and refusals")]
fn r2_non_template_call_operator_positives_and_refusals() {
    let decays =
        ExpectOrd { kind: StringizedKind::Decays, exact: true, reason: None, holder_count: 1 };
    let unk =
        ExpectOrd { kind: StringizedKind::Unknown, exact: true, reason: None, holder_count: 1 };
    let lo = ExpectOrd {
        kind: StringizedKind::LengthObserved,
        exact: true,
        reason: None,
        holder_count: 1,
    };

    let positives: &[(&str, &str, &str)] = &[
        ("r2_plain", "struct M { bool operator()(const char*, int) const; };", "M()(#v, v);"),
        (
            "r2_cv_ptr_second_param",
            "struct M { bool operator()(int, const char* const, int) const; };",
            "M()(0, #v, v);",
        ),
        (
            "r2_class_tmpl_param_const_char_ptr",
            "template <class P> struct H { bool operator()(P, int) const; };",
            "H<const char*>()(#v, v);",
        ),
        (
            "r2_inherited_single",
            "struct B { bool operator()(const char*, int) const; }; struct D : B {};",
            "D()(#v, v);",
        ),
        (
            "r2_using_base_op",
            "struct B { bool operator()(const char*, int) const; }; struct D : B { using B::operator(); };",
            "D()(#v, v);",
        ),
        (
            "r2_virtual_base_diamond",
            "struct V { bool operator()(const char*, int) const; }; struct B1 : virtual V {}; struct B2 : virtual V {}; struct D : B1, B2 {};",
            "D()(#v, v);",
        ),
        (
            "r2_non_fn_conversion_ok",
            "struct M { bool operator()(const char*, int) const; explicit operator bool() const; operator int() const; };",
            "M()(#v, v);",
        ),
    ];
    for &(label, decls, call) in positives {
        let src = format!(
            "namespace old {{ int get(int); }}\n{decls}\n#define APPLY(v) {call}\n#define CALL(x) APPLY(old::get(x))\nvoid body(int x) {{ CALL(x); }}\n"
        );
        check_ordinary("-std=c++17", &src, decays, false, label);
    }

    // Class template specialization H<const char (&)[12]> must NOT answer Decays.
    let src_h_arr = r"
namespace old { int get(int); }
template <class P> struct H { bool operator()(P, int) const; };
#define APPLY(v) H<const char (&)[12]>()(#v, v);
#define CALL(x) APPLY(old::get(x))
void body(int x) { CALL(x); }
";
    check_ordinary("-std=c++17", src_h_arr, lo, false, "r2_h_array_ref_not_decays");

    // Pattern holder with dependent object / H<P> answers Deferred.
    let src_h_pat = r"
namespace old { int get(int); }
template <class P> struct H { bool operator()(P, int) const; };
#define APPLY(v) H<P>()(#v, v);
#define CALL(x) APPLY(old::get(x))
template <class P> void body_t(int x) { CALL(x); }
void drive() { body_t<const char*>(1); }
";
    check_template(
        "-std=c++17",
        src_h_pat,
        StringizedKind::Deferred,
        StringizedKind::Decays,
        true,
        StringizedKind::Deferred,
        "r2_h_pat_deferred",
    );

    let refusals: &[(&str, &str, &str, &str, bool)] = &[
        (
            "-std=c++17",
            "r2_two_ops_in_class",
            "struct M { bool operator()(const char*, int) const; bool operator()(double) const; };",
            "M()(#v, v);",
            false,
        ),
        (
            "-std=c++17",
            "r2_second_op_in_base",
            "struct B { bool operator()(double) const; }; struct D : B { bool operator()(const char*, int) const; };",
            "D()(#v, v);",
            false,
        ),
        (
            "-std=c++17",
            "r2_using_base_adds_second",
            "struct B { bool operator()(double) const; }; struct D : B { using B::operator(); bool operator()(const char*, int) const; };",
            "D()(#v, v);",
            false,
        ),
        (
            "-std=c++17",
            "r2_ambiguous_two_bases",
            "struct B1 { bool operator()(const char*, int) const; }; struct B2 { bool operator()(const char*, int) const; }; struct D : B1, B2 {};",
            "D()(#v, v);",
            true,
        ),
        (
            "-std=c++17",
            "r2_non_virtual_diamond",
            "struct V { bool operator()(const char*, int) const; }; struct B1 : V {}; struct B2 : V {}; struct D : B1, B2 {};",
            "D()(#v, v);",
            true,
        ),
        (
            "-std=c++17",
            "r2_template_alongside_non_template",
            "struct M { bool operator()(const char*, int) const; template <unsigned long N> bool operator()(const char (&)[N], double) const; };",
            "M()(#v, v);",
            false,
        ),
        (
            "-std=c++17",
            "r2_variadic_template_alongside",
            "struct M { bool operator()(const char*, int) const; template <class... A> bool operator()(A&&...) const; };",
            "M()(#v, v);",
            false,
        ),
        (
            "-std=c++17",
            "r2_surrogate_fn_ptr",
            "struct M { using Fn = bool(*)(const char*, double); bool operator()(const char*, int) const; operator Fn() const; };",
            "M()(#v, v);",
            false,
        ),
        (
            "-std=c++17",
            "r2_surrogate_fn_ref_in_base",
            "struct B { using Fn = bool(&)(const char*, double); operator Fn() const; }; struct D : B { bool operator()(const char*, int) const; };",
            "D()(#v, v);",
            false,
        ),
        (
            "-std=c++17",
            "r2_conv_fn_template_in_base",
            "struct B { template <class R> operator R() const; }; struct D : B { bool operator()(const char*, int) const; };",
            "D()(#v, v);",
            false,
        ),
        (
            "-std=c++23",
            "r2_explicit_object_param",
            "struct M { bool operator()(this M&, const char*, int); };",
            "M m; m(#v, v);",
            false,
        ),
        (
            "-std=c++23",
            "r2_static_call_op",
            "struct M { static bool operator()(const char*, int); };",
            "M m; m(#v, v);",
            false,
        ),
        (
            "-std=c++17",
            "r2_constexpr_op",
            "struct M { constexpr bool operator()(const char*, int) const { return true; } };",
            "M()(#v, v);",
            false,
        ),
        (
            "-std=c++20",
            "r2_consteval_op",
            "struct M { consteval bool operator()(const char*, int) const { return true; } };",
            "M()(#v, 0); (void)v;",
            false,
        ),
        (
            "-std=c++17",
            "r2_deleted_op",
            "struct M { bool operator()(const char*, int) const = delete; };",
            "M()(#v, v);",
            true,
        ),
        (
            "-std=c++17",
            "r2_variadic_ellipsis_pos",
            "struct M { bool operator()(int, ...) const; };",
            "M()(v, #v);",
            false,
        ),
        (
            "-std=c++17",
            "r2_const_void_ptr",
            "struct M { bool operator()(const void*, int) const; };",
            "M()(#v, v);",
            false,
        ),
        (
            "-std=c++17",
            "r2_attributed_op",
            "struct M { [[gnu::noinline]] bool operator()(const char*, int) const; };",
            "M()(#v, v);",
            false,
        ),
        (
            "-std=c++17",
            "r2_attributed_param",
            "struct M { bool operator()([[maybe_unused]] const char*, int) const; };",
            "M()(#v, v);",
            false,
        ),
        (
            "-std=c++17",
            "r2_lambda_closure_callee",
            "",
            "auto lam = [&](const char*, int) { return true; }; lam(#v, v);",
            false,
        ),
        (
            "-std=c++17",
            "r2_local_class_callee",
            "",
            "struct Loc { bool operator()(const char*, int) const { return true; } }; Loc()(#v, v);",
            false,
        ),
    ];
    for &(std_flag, label, decls, call, allow_errors) in refusals {
        let src = format!(
            "namespace old {{ int get(int); }}\n{decls}\n#define APPLY(v) {call}\n#define CALL(x) APPLY(old::get(x))\nvoid body(int x) {{ CALL(x); }}\n"
        );
        check_ordinary(std_flag, &src, unk, allow_errors, label);
    }
}

#[test]
#[allow(clippy::too_many_lines, reason = "exhaustive R3 positives and refusals")]
fn r3_member_template_call_operator_positives_and_refusals() {
    let decays =
        ExpectOrd { kind: StringizedKind::Decays, exact: true, reason: None, holder_count: 1 };
    let unk =
        ExpectOrd { kind: StringizedKind::Unknown, exact: true, reason: None, holder_count: 1 };
    let lo = ExpectOrd {
        kind: StringizedKind::LengthObserved,
        exact: true,
        reason: None,
        holder_count: 1,
    };

    let positives: &[(&str, &str, &str)] = &[
        (
            "r3_plain_member_tmpl",
            "struct F { template <class T> bool operator()(const char*, const T&) const; };",
            "F()(#v, v);",
        ),
        (
            "r3_class_tmpl_param_const_char_ptr",
            "template <class P> struct G { template <class T> bool operator()(P, const T&) const; };",
            "G<const char*>()(#v, v);",
        ),
        (
            "r3_fixed_param_before_pack",
            "struct F { template <class... T> bool operator()(const char*, const T&...) const; };",
            "F()(#v, v, 1);",
        ),
        (
            "r3_using_base_member_tmpl",
            "struct B { template <class T> bool operator()(const char*, const T&) const; }; struct D : B { using B::operator(); };",
            "D()(#v, v);",
        ),
        (
            "r3_virtual_base_member_tmpl",
            "struct V { template <class T> bool operator()(const char*, const T&) const; }; struct B1 : virtual V {}; struct B2 : virtual V {}; struct D : B1, B2 {};",
            "D()(#v, v);",
        ),
        (
            "r3_non_fn_conversion_ok",
            "struct F { template <class T> bool operator()(const char*, const T&) const; explicit operator bool() const; };",
            "F()(#v, v);",
        ),
    ];
    for &(label, decls, call) in positives {
        let src = format!(
            "namespace old {{ int get(int); }}\n{decls}\n#define APPLY(v) {call}\n#define CALL(x) APPLY(old::get(x))\nvoid body(int x) {{ CALL(x); }}\n"
        );
        check_ordinary("-std=c++17", &src, decays, false, label);
    }

    // G<const char (&)[12]> must NOT answer Decays.
    let src_g_arr = r"
namespace old { int get(int); }
template <class P> struct G { template <class T> bool operator()(P, const T&) const; };
#define APPLY(v) G<const char (&)[12]>()(#v, v);
#define CALL(x) APPLY(old::get(x))
void body(int x) { CALL(x); }
";
    check_ordinary("-std=c++17", src_g_arr, lo, false, "r3_g_array_ref_not_decays");

    // Pattern holder with G<P> answers Deferred, instantiation G<const char*> answers Decays.
    let src_g_pat = r"
namespace old { int get(int); }
template <class P> struct G { template <class T> bool operator()(P, const T&) const; };
#define APPLY(v) G<P>()(#v, v);
#define CALL(x) APPLY(old::get(x))
template <class P> void body_t(int x) { CALL(x); }
void drive() { body_t<const char*>(1); }
";
    check_template(
        "-std=c++17",
        src_g_pat,
        StringizedKind::Deferred,
        StringizedKind::Decays,
        true,
        StringizedKind::Deferred,
        "r3_g_pat_deferred",
    );

    let refusals_unk: &[(&str, &str, &str, &str)] = &[
        (
            "-std=c++17",
            "r3_dep_const_t_ptr",
            "struct F { template <class T> bool operator()(const T*, int) const; };",
            "F()(#v, v);",
        ),
        (
            "-std=c++17",
            "r3_dep_t_by_val",
            "struct F { template <class T> bool operator()(T, int) const; };",
            "F()(#v, v);",
        ),
        (
            "-std=c++17",
            "r3_literal_in_pack_pos",
            "struct F { template <class... T> bool operator()(int, T...) const; };",
            "F()(v, #v);",
        ),
        (
            "-std=c++17",
            "r3_two_member_templates",
            "struct F { template <class T> bool operator()(const char*, const T&) const; template <class T, class U> bool operator()(const char*, T, U) const; };",
            "F()(#v, v);",
        ),
        (
            "-std=c++17",
            "r3_template_plus_non_template",
            "struct F { template <class T> bool operator()(const char*, const T&) const; bool operator()(double) const; };",
            "F()(#v, v);",
        ),
        (
            "-std=c++20",
            "r3_constrained_requires_head",
            "struct F { template <class T> requires true bool operator()(const char*, const T&) const; };",
            "F()(#v, v);",
        ),
        (
            "-std=c++20",
            "r3_constrained_trailing_requires",
            "struct F { template <class T> bool operator()(const char*, const T&) const requires true; };",
            "F()(#v, v);",
        ),
        (
            "-std=c++20",
            "r3_constrained_concept_param",
            "template <class T> concept Any = true; struct F { template <Any T> bool operator()(const char*, const T&) const; };",
            "F()(#v, v);",
        ),
        (
            "-std=c++20",
            "r3_abbreviated_constrained_auto",
            "template <class T> concept Any = true; struct F { bool operator()(const char*, Any auto) const; };",
            "F()(#v, v);",
        ),
        (
            "-std=c++17",
            "r3_surrogate_fn_ptr",
            "struct F { using Fn = bool(*)(const char*, double); template <class T> bool operator()(const char*, const T&) const; operator Fn() const; };",
            "F()(#v, v);",
        ),
        (
            "-std=c++17",
            "r3_conv_template_in_base",
            "struct B { template <class R> operator R() const; }; struct F : B { template <class T> bool operator()(const char*, const T&) const; };",
            "F()(#v, v);",
        ),
        (
            "-std=c++17",
            "r3_explicit_spec",
            "struct F { template <class T> bool operator()(const char*, const T&) const; }; template <> bool F::operator()<int>(const char*, const int&) const;",
            "F()(#v, v);",
        ),
        (
            "-std=c++17",
            "r3_constexpr_tmpl",
            "struct F { template <class T> constexpr bool operator()(const char*, const T&) const { return true; } };",
            "F()(#v, v);",
        ),
        (
            "-std=c++20",
            "r3_consteval_tmpl",
            "struct F { template <class T> consteval bool operator()(const char*, const T&) const { return true; } };",
            "F()(#v, 0); (void)v;",
        ),
        (
            "-std=c++17",
            "r3_second_tmpl_in_base",
            "struct B { template <class T> bool operator()(const T&) const; }; struct F : B { template <class T> bool operator()(const char*, const T&) const; };",
            "F()(#v, v);",
        ),
        (
            "-std=c++23",
            "r3_static_tmpl",
            "struct F { template <class T> static bool operator()(const char*, const T&); };",
            "F f; f(#v, v);",
        ),
        (
            "-std=c++23",
            "r3_explicit_obj_tmpl",
            "struct F { template <class T> bool operator()(this F&, const char*, const T&); };",
            "F f; f(#v, v);",
        ),
        (
            "-std=c++17",
            "r3_const_void_ptr",
            "struct F { template <class T> bool operator()(const void*, const T&) const; };",
            "F()(#v, v);",
        ),
        (
            "-std=c++17",
            "r3_ellipsis_pos",
            "struct F { template <class T> bool operator()(const T&, ...) const; };",
            "F()(v, #v);",
        ),
        (
            "-std=c++17",
            "r3_attributed_tmpl",
            "struct F { template <class T> [[gnu::noinline]] bool operator()(const char*, const T&) const; };",
            "F()(#v, v);",
        ),
        (
            "-std=c++17",
            "r3_explicit_template_args_member_call",
            "struct F { template <class T> bool operator()(const char*, const T&) const; };",
            "F().operator()<int>(#v, v);",
        ),
    ];
    for &(std_flag, label, decls, call) in refusals_unk {
        let src = format!(
            "namespace old {{ int get(int); }}\n{decls}\n#define APPLY(v) {call}\n#define CALL(x) APPLY(old::get(x))\nvoid body(int x) {{ CALL(x); }}\n"
        );
        check_ordinary(std_flag, &src, unk, false, label);
    }

    // Dependent array-reference parameter (`const char (&)[N]`): observes bound (`LengthObserved`).
    let src_arr_ref = r"
namespace old { int get(int); }
struct F { template <unsigned long N, class T> bool operator()(const char (&)[N], const T&) const; };
#define APPLY(v) F()(#v, v);
#define CALL(x) APPLY(old::get(x))
void body(int x) { CALL(x); }
";
    check_ordinary("-std=c++17", src_arr_ref, lo, false, "r3_dep_array_ref");
}

#[test]
fn r1_initializer_lambda_discovery_and_controls() {
    let lo = StringizedKind::LengthObserved;
    let unk = StringizedKind::Unknown;
    let fn_header = "\
namespace old { int get(int); }
bool check(const char*, int);
struct Fn {
    template <class L> Fn(L) {}
    explicit operator bool() const { return true; }
};
";
    let cases: &[(&str, &str, StringizedKind)] = &[
        // Three DeclStmt constructor/list-init shapes wrapping a sizeof lambda.
        ("decl_copy_init_sizeof", "Fn g = [&]{ (void)sizeof(#v); }; (void)g;", lo),
        ("decl_direct_init_sizeof", "Fn g([&]{ (void)sizeof(#v); }); (void)g;", lo),
        ("decl_list_init_sizeof", "Fn g{[&]{ (void)sizeof(#v); }}; (void)g;", lo),
        // Call-argument lambda under constructor stays exact Unknown (never Decays).
        ("decl_copy_init_call_arg", "Fn g = [&]{ (void)check(#v, 1); }; (void)g;", unk),
        // Controls: plain auto lambda and static local constructor-wrapped lambda.
        ("ctrl_auto_sizeof", "auto g = [&]{ (void)sizeof(#v); }; (void)g;", lo),
        ("ctrl_static_fn_sizeof", "static Fn g = [&]{ (void)sizeof(#v); }; (void)g;", lo),
        // New R1 positions: if-init and condition declaration match DeclStmt (never Decays).
        ("if_init_fn_sizeof", "if (Fn g = [&]{ (void)sizeof(#v); }; true) { (void)g; }", lo),
        ("if_init_fn_call_arg", "if (Fn g = [&]{ (void)check(#v, 1); }; true) { (void)g; }", unk),
        ("if_cond_var_fn_sizeof", "if (Fn g = [&]{ (void)sizeof(#v); }) { (void)g; }", lo),
        ("if_cond_var_fn_call_arg", "if (Fn g = [&]{ (void)check(#v, 1); }) { (void)g; }", unk),
    ];

    for &(label, replacement, want_kind) in cases {
        let src = format!(
            "{fn_header}\n#define APPLY(v) {replacement}\n#define CALL(x) APPLY(old::get(x))\nvoid body(int x) {{ CALL(x); }}\n"
        );
        for compat in [19u8, 22u8] {
            parse_std("-std=c++17", &src, compat, false, |fe, session| {
                let lit = find_single_macro_lit(fe.ast);
                let loc = first_macro_loc(fe.ast, lit);
                let body_fn = find_fn_defs(fe.ast, "body")[0];
                let lambdas = find_lambda_defs(fe.ast);
                assert_eq!(lambdas.len(), 1, "{label} compat {compat}: expected 1 lambda");
                let lam = lambdas[0];

                // The location query excludes lambda bodies by design (`ordinary_context`),
                // so it answers `Unknown` for every lambda-body shape.
                assert_eq!(
                    stringized_literal_kind(session, loc),
                    StringizedKind::Unknown,
                    "{label} compat {compat}: kind(loc)"
                );
                assert_eq!(
                    stringized_literal_kind_in(session, body_fn, lit),
                    want_kind,
                    "{label} compat {compat}: kind_in(body)"
                );
                assert_eq!(
                    stringized_literal_kind_in(session, lam, lit),
                    want_kind,
                    "{label} compat {compat}: kind_in(lambda)"
                );

                let h = stringized_literal_holders(session, lit);
                assert_eq!(
                    h,
                    stringized_literal_holders_at(session, loc),
                    "{label} compat {compat}: holders_at"
                );
                assert!(h.exact, "{label} compat {compat}: expected exact, got {h:?}");
                assert_eq!(h.inexact_reason, None, "{label} compat {compat}");
                assert_eq!(h.verdict, want_kind, "{label} compat {compat}");
                assert_eq!(
                    h.holders,
                    vec![StringizedHolder { holder: lam, kind: want_kind }],
                    "{label} compat {compat}: exact lambda holder"
                );
            });
        }
    }
}

/// WP-5543: a friend declaration naming a specialization of a member-template
/// `operator()` marks the specialization with `other_written_attrs` (since
/// sema does not retain the friend declaration's attributes or parameters), so
/// R3 refuses when that specialization is selected — both with `diagnose_if`
/// and without any written attribute.
#[test]
fn r3_befriended_operator_call_specialization_refuses() {
    let cases = [
        (
            "with_diagnose_if",
            r#"
struct F { template<class T> int operator()(const char* s, T); };
struct X {
  friend int F::operator()<int>(const char* s, int)
      __attribute__((diagnose_if(__builtin_strlen(s) > 5, "too long", "error")));
};
#define M(x) F{}(#x, 1)
void run() { M(abc); }
"#,
        ),
        (
            "without_attr",
            r"
struct F { template<class T> int operator()(const char* s, T); };
struct X {
  friend int F::operator()<int>(const char* s, int);
};
#define M(x) F{}(#x, 1)
void run() { M(abc); }
",
        ),
    ];
    for (label, src) in cases {
        for compat in [19u8, 22u8] {
            parse_std("-std=c++20", src, compat, false, |fe, session| {
                let lit = find_single_macro_lit(fe.ast);
                let loc = first_macro_loc(fe.ast, lit);
                assert_eq!(
                    stringized_literal_kind(session, loc),
                    StringizedKind::Unknown,
                    "{label} compat {compat}: kind(loc)"
                );
                let h = stringized_literal_holders(session, lit);
                assert!(h.exact, "{label} compat {compat}: {h:?}");
                assert_eq!(
                    h.verdict,
                    StringizedKind::Unknown,
                    "{label} compat {compat}: holders verdict"
                );
            });
        }
    }
}
