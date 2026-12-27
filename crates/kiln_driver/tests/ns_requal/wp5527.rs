//! WP-5527. Total path-coverage proof for stringized-literal holders
//! (`stringized_literal_holders`, `stringized_literal_holders_at`,
//! `stringized_literal_kind_in`, `stringized_literal_kind`, and
//! `stringized_argument_certificate`) ([cpp.stringize], [temp.dep.expr],
//! [conv.array], [over.match]).
//!
//! Reduced from real code.

use kiln_ast::decl::{DeclKind, TemplLinkKind};
use kiln_ast::dump::AstNames;
use kiln_ast::expr::{CastKind, ExprKind};
use kiln_ast::names::OverloadedOperator;
use kiln_ast::templates::SpecKind;
use kiln_ast::written_refs::{QualLink, WrittenRefId};
use kiln_ast::{Ast, DeclId, ExprId};
use kiln_driver::front_end::{FrontEnd, run_front_end};
use kiln_driver::{
    Before, HoldersInexactReason, Landing, LandingReason, PlacementCertificate, RequalReason,
    StringizedHolder, StringizedHolders, StringizedKind, stringized_argument_certificate,
    stringized_literal_holders, stringized_literal_holders_at, stringized_literal_kind,
    stringized_literal_kind_in,
};
use kiln_lex::{Punct, TokKind};
use kiln_pp::{DeliveredBefore, Place};
use kiln_source::{Loc, Span};

use super::{RefRole, RequalSession, Scratch, ns, options};

const TARGET: &str = "--target=aarch64-unknown-linux-gnu";

#[derive(Debug, PartialEq, Eq)]
struct HoldersSnap {
    holders: Vec<(String, StringizedKind)>,
    exact: bool,
    inexact_reason: Option<HoldersInexactReason>,
    verdict: StringizedKind,
}

fn snap(
    holders: &[(&str, StringizedKind)],
    exact: bool,
    inexact_reason: Option<HoldersInexactReason>,
    verdict: StringizedKind,
) -> HoldersSnap {
    HoldersSnap {
        holders: holders.iter().map(|&(name, kind)| (name.to_owned(), kind)).collect(),
        exact,
        inexact_reason,
        verdict,
    }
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

fn holders_snap(ast: &Ast, r: &StringizedHolders) -> HoldersSnap {
    let names = AstNames::new(ast);
    let holders = r
        .holders
        .iter()
        .map(|h| {
            let suffix = if is_pattern_fn(ast, h.holder) { " [pattern]" } else { "" };
            (format!("{}{suffix}", names.decl_key(h.holder)), h.kind)
        })
        .collect();
    HoldersSnap { holders, exact: r.exact, inexact_reason: r.inexact_reason, verdict: r.verdict }
}

fn parse_with_target<T: Send>(
    src: &str,
    compat: u8,
    keys: bool,
    target: Option<&str>,
    check: impl FnOnce(&FrontEnd<'_, '_>, &RequalSession<'_, '_>) -> T + Send,
) -> T {
    let full = format!("namespace wp5527_dummy {{}}\n{src}");
    let scratch = Scratch::new();
    let path = scratch.write("probe.cpp", &full);
    let mut args = vec!["-std=c++20".to_owned(), "-fsyntax-only".to_owned()];
    if let Some(t) = target {
        args.push(t.to_owned());
    }
    args.push(format!("-fclang-compat={compat}"));
    args.push(path.to_str().unwrap().to_owned());
    let mut opts = options();
    opts.written_ref_keys = keys;
    let report = run_front_end("kiln++", &args, opts, |fe| {
        let opening = ns(fe.ast, &["wp5527_dummy"]);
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
            &format!("wp5527 parse_with_target compat {compat} keys {keys}"),
        );
        check(fe, &session)
    })
    .unwrap();
    assert_eq!(report.errors, 0, "compat {compat} keys {keys}: {:?}\n{full}", report.first_error);
    report.value.expect("no translation unit")
}

fn parse_pinned<T: Send>(
    src: &str,
    compat: u8,
    keys: bool,
    check: impl FnOnce(&FrontEnd<'_, '_>, &RequalSession<'_, '_>) -> T + Send,
) -> T {
    parse_with_target(src, compat, keys, Some(TARGET), check)
}

/// Runs a program that includes host system headers (`<iostream>`) without
/// pinning a foreign `--target=` triple; callers assert only target-independent
/// query results (no target-specific debug text).
fn parse_host<T: Send>(
    src: &str,
    compat: u8,
    keys: bool,
    check: impl FnOnce(&FrontEnd<'_, '_>, &RequalSession<'_, '_>) -> T + Send,
) -> T {
    parse_with_target(src, compat, keys, None, check)
}

fn find_macro_literal_eq(ast: &Ast, exact_text: &str) -> ExprId {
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
            if String::from_utf8_lossy(bytes) == exact_text {
                found.push(lit);
            }
        }
    }
    assert_eq!(
        found.len(),
        1,
        "expected 1 reachable macro StringLiteral equal to {exact_text:?}, got {found:?}"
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

#[allow(clippy::too_many_arguments, reason = "test assertion helper over all query outputs")]
fn assert_all_queries_pack(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    lit_text: &str,
    fn_name: &str,
    expected_pat_kind: StringizedKind,
    expected_inst_kind: StringizedKind,
    expected_holders: &HoldersSnap,
    ctx: &str,
) {
    let lit = find_macro_literal_eq(fe.ast, lit_text);
    let loc = first_macro_loc(fe.ast, lit);
    let fns = find_fn_decls(fe.ast, fn_name);
    let pat = *fns.iter().find(|&&d| is_pattern_fn(fe.ast, d)).expect("pattern fn");
    let inst = *fns.iter().find(|&&d| !is_pattern_fn(fe.ast, d)).expect("inst fn");

    assert_eq!(stringized_literal_kind(session, loc), StringizedKind::Unknown, "{ctx}: kind(loc)");
    assert_eq!(
        stringized_literal_kind_in(session, pat, lit),
        expected_pat_kind,
        "{ctx}: kind_in(pat)"
    );
    assert_eq!(
        stringized_literal_kind_in(session, inst, lit),
        expected_inst_kind,
        "{ctx}: kind_in(inst)"
    );
    let by_id = stringized_literal_holders(session, lit);
    let by_loc = stringized_literal_holders_at(session, loc);
    assert_eq!(by_id, by_loc, "{ctx}: holders_at must match holders");
    assert_eq!(holders_snap(fe.ast, &by_id), *expected_holders, "{ctx}: holders");
}

#[allow(clippy::too_many_arguments, reason = "whole-certificate assertion helper")]
fn assert_macro_arg_cert_exact(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    replaced: u8,
    expected_site_text: &str,
    expected_before_kind: TokKind,
    lits_and_outcomes: &[(ExprId, StringizedKind, Result<(), RequalReason>)],
    str_first: bool,
    ctx: &str,
) {
    let pp = fe.pp.record().expect("pp record");
    let refs = &fe.ast.written_refs;
    let lo = match replaced {
        0 => refs.get(row).range.lo,
        1 => match refs.get(row).qualifier.link() {
            QualLink::Entry(q) => refs.get(q).range.lo,
            other => panic!("{ctx}: expected 1 qualifier component, got {other:?}"),
        },
        other => panic!("{ctx}: unsupported replaced={other}"),
    };
    let hi = refs.get(row).range.hi;
    let expected_site = pp
        .written_range(fe.sm, Span::new(lo, hi))
        .unwrap_or_else(|e| panic!("{ctx}: written_range failed: {e:?}"));
    assert!(
        matches!(expected_site.place, Place::Arg { .. }),
        "{ctx}: expected Place::Arg, got {:?}",
        expected_site.place
    );
    let file_text = fe.sm.text(expected_site.file);
    let actual_site_text = &file_text[expected_site.lo as usize..expected_site.hi as usize];
    assert_eq!(actual_site_text, expected_site_text, "{ctx}: written site text");

    let expected_before = match pp.delivered_before(fe.sm, lo) {
        Some(DeliveredBefore::Token(prev)) => {
            Some(Before::Token { at: prev, kind: expected_before_kind })
        }
        other => panic!("{ctx}: expected DeliveredBefore::Token, got {other:?}"),
    };

    let eval_landing = Landing {
        at: lo,
        exp: None,
        row: Some(row),
        before: expected_before,
        stringized_at: None,
        stringized_kind: None,
        verdict: Ok(()),
    };
    let str_landings: Vec<Landing> = lits_and_outcomes
        .iter()
        .map(|&(lit, kind, verdict)| Landing {
            at: Loc::INVALID,
            exp: None,
            row: None,
            before: None,
            stringized_at: Some(first_macro_loc(fe.ast, lit)),
            stringized_kind: Some(kind),
            verdict,
        })
        .collect();
    let mut landings = Vec::with_capacity(str_landings.len() + 1);
    if str_first {
        landings.extend(str_landings);
        landings.push(eval_landing);
    } else {
        landings.push(eval_landing);
        landings.extend(str_landings);
    }
    let expected = PlacementCertificate {
        site: expected_site,
        definition: None,
        landings,
        before_object_lookup: Ok(()),
    };
    let target = session.projected_ref_owner(row).expect("projected_ref_owner");
    let cert = stringized_argument_certificate(session, row, replaced, target, false)
        .unwrap_or_else(|e| panic!("{ctx}: missing certificate: {e:?}"));
    assert_eq!(cert, expected, "{ctx}: whole PlacementCertificate equality");
    let expected_admissible = lits_and_outcomes.iter().try_for_each(|&(_, _, v)| v);
    assert_eq!(cert.admissible(), expected_admissible, "{ctx}: certificate admissible");
}

#[allow(clippy::too_many_arguments, reason = "test assertion helper over whole certificate")]
fn assert_macro_expr_cert_refused(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    var_name: &str,
    lit_text: &str,
    expected_site_text: &str,
    expected_before_kind: TokKind,
    str_first: bool,
    expected_kind: StringizedKind,
    expected_reason: LandingReason,
    ctx: &str,
) {
    let sym = fe.ast.symbols().intern(var_name);
    let row = fe
        .ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            (r.role == RefRole::Expr
                && !r.range.lo.is_file()
                && r.entity.is_some_and(|e| fe.ast.decls.get(e).name().as_ident() == Some(sym)))
            .then_some(id)
        })
        .unwrap_or_else(|| panic!("{ctx}: missing macro written ref for {var_name}"));
    let lit = find_macro_literal_eq(fe.ast, lit_text);
    assert_macro_arg_cert_exact(
        fe,
        session,
        row,
        1,
        expected_site_text,
        expected_before_kind,
        &[(lit, expected_kind, Err(RequalReason::Landing(expected_reason)))],
        str_first,
        &format!("{ctx} ({var_name})"),
    );
}

/// Pins the four observed multi-occurrence pack-expansion programs, both orders
/// of `pack_paren` (shared non-dependent `ParenExpr`), and `pack_shared_call`
/// (shared non-dependent `CallExpr` whose only literal edge is `rep`'s argument
/// -> `Decays` in both `_kind_in` and `holders`), including
/// `stringized_argument_certificate` on every row.
#[allow(
    clippy::too_many_lines,
    reason = "pins eight core pack-expansion shapes and certificates across compat 19 & 22"
)]
#[test]
fn four_observed_pack_programs_paren_and_shared_call() {
    let src = r"
namespace detail { int vq = 1; }
namespace d { int v = 1, a = 1, f = 1, b = 1, p = 1, q = 1, c = 1; }
int rep(const char *p, int x) { return p[0] + x; }
struct OkCtor { OkCtor(const char *p) { (void)p; } };
struct OkCtorQ { OkCtorQ(const char *p, int x) { (void)p; (void)x; } };
struct BadAggr { const char (&r)[5]; };
struct BadAggrQ { const char (&r)[11]; int x; };
struct BadAggrInt { int x; };
struct InnerArr { InnerArr(const char (&)[5]) {} };
struct OuterBare { OuterBare(InnerArr) {} };
using ArrRef = const char (&)[5];
using Ptr = const char *;
#define SQ(x) #x, x
#define EXPAND_TS(x) (((void)Ts(#x), ...), (void)(x))
#define EXPAND_PAREN(x) (((void)Ts((#x)), ...), (void)(x))
#define EXPAND_SHARED(x) (((void)Ts(rep(#x, 1)), ...), (void)(x))

template <class... Ts> void pack_aggr() { EXPAND_TS(d::v); }
template <class... Ts> void pack_aggr_q() { ((void)Ts(SQ(detail::vq)), ...); }
template <class... Ts> void pack_arr_ref() { EXPAND_TS(d::a); }
template <class... Ts> void pack_bare_ctor() { EXPAND_TS(d::f); }
template <class... Ts> void pack_ptr() { EXPAND_TS(d::b); }
template <class... Ts> void pack_paren_ab() { EXPAND_PAREN(d::p); }
template <class... Ts> void pack_paren_ba() { EXPAND_PAREN(d::q); }
template <class... Ts> void pack_shared_call() { EXPAND_SHARED(d::c); }

void run_core() {
    pack_aggr<OkCtor, BadAggr>();
    pack_aggr_q<OkCtorQ, BadAggrQ>();
    pack_arr_ref<OkCtor, ArrRef>();
    pack_bare_ctor<OkCtor, OuterBare>();
    pack_ptr<OkCtor, Ptr>();
    pack_paren_ab<OkCtor, ArrRef>();
    pack_paren_ba<ArrRef, OkCtor>();
    pack_shared_call<int, BadAggrInt>();
}
";
    let exp_aggr = snap(
        &[
            ("pack_aggr() [pattern]", StringizedKind::Unknown),
            ("pack_aggr<OkCtor, BadAggr>()", StringizedKind::Unknown),
        ],
        true,
        None,
        StringizedKind::Unknown,
    );
    let exp_aggr_q = snap(
        &[
            ("pack_aggr_q() [pattern]", StringizedKind::Unknown),
            ("pack_aggr_q<OkCtorQ, BadAggrQ>()", StringizedKind::Unknown),
        ],
        true,
        None,
        StringizedKind::Unknown,
    );
    let exp_arr_ref = snap(
        &[
            ("pack_arr_ref() [pattern]", StringizedKind::Unknown),
            ("pack_arr_ref<OkCtor, const char (&)[5]>()", StringizedKind::Unknown),
        ],
        true,
        None,
        StringizedKind::Unknown,
    );
    let exp_bare_ctor = snap(
        &[
            ("pack_bare_ctor() [pattern]", StringizedKind::Unknown),
            ("pack_bare_ctor<OkCtor, OuterBare>()", StringizedKind::Unknown),
        ],
        true,
        None,
        StringizedKind::Unknown,
    );
    let exp_ptr = snap(
        &[
            ("pack_ptr() [pattern]", StringizedKind::Unknown),
            ("pack_ptr<OkCtor, const char *>()", StringizedKind::Unknown),
        ],
        true,
        None,
        StringizedKind::Unknown,
    );
    let exp_paren_ab = snap(
        &[
            ("pack_paren_ab() [pattern]", StringizedKind::Unknown),
            ("pack_paren_ab<OkCtor, const char (&)[5]>()", StringizedKind::Unknown),
        ],
        true,
        None,
        StringizedKind::Unknown,
    );
    let exp_paren_ba = snap(
        &[
            ("pack_paren_ba() [pattern]", StringizedKind::Unknown),
            ("pack_paren_ba<const char (&)[5], OkCtor>()", StringizedKind::Unknown),
        ],
        true,
        None,
        StringizedKind::Unknown,
    );
    let exp_shared_call = snap(
        &[
            ("pack_shared_call() [pattern]", StringizedKind::Unknown),
            ("pack_shared_call<int, BadAggrInt>()", StringizedKind::Decays),
        ],
        true,
        None,
        StringizedKind::Unknown,
    );

    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            parse_pinned(src, compat, keys, |fe, session| {
                let ctx = format!("compat {compat} keys {keys}");
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::v",
                    "pack_aggr",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &exp_aggr,
                    &format!("{ctx} pack_aggr"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "detail::vq",
                    "pack_aggr_q",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &exp_aggr_q,
                    &format!("{ctx} pack_aggr_q"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::a",
                    "pack_arr_ref",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &exp_arr_ref,
                    &format!("{ctx} pack_arr_ref"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::f",
                    "pack_bare_ctor",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &exp_bare_ctor,
                    &format!("{ctx} pack_bare_ctor"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::b",
                    "pack_ptr",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &exp_ptr,
                    &format!("{ctx} pack_ptr"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::p",
                    "pack_paren_ab",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &exp_paren_ab,
                    &format!("{ctx} pack_paren_ab"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::q",
                    "pack_paren_ba",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &exp_paren_ba,
                    &format!("{ctx} pack_paren_ba"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::c",
                    "pack_shared_call",
                    StringizedKind::Unknown,
                    StringizedKind::Decays,
                    &exp_shared_call,
                    &format!("{ctx} pack_shared_call"),
                );

                for (var_name, lit_text, before_kind) in [
                    ("v", "d::v", TokKind::Punct(Punct::LParen)),
                    ("vq", "detail::vq", TokKind::Punct(Punct::Comma)),
                    ("a", "d::a", TokKind::Punct(Punct::LParen)),
                    ("f", "d::f", TokKind::Punct(Punct::LParen)),
                    ("b", "d::b", TokKind::Punct(Punct::LParen)),
                    ("p", "d::p", TokKind::Punct(Punct::LParen)),
                    ("q", "d::q", TokKind::Punct(Punct::LParen)),
                    ("c", "d::c", TokKind::Punct(Punct::LParen)),
                ] {
                    assert_macro_expr_cert_refused(
                        fe,
                        session,
                        var_name,
                        lit_text,
                        lit_text,
                        before_kind,
                        true,
                        StringizedKind::Unknown,
                        LandingReason::StringizedUnknown,
                        &format!("{ctx} pack cert {var_name}"),
                    );
                }
            });
        }
    }
}

/// Pins every additional stop site from the audit: pair-vs-node classifier
/// discrimination (`BadVol(const char*, const volatile char (&)[5])`), lambda /
/// function pointer / surrogate callees, decayed member calls, list and
/// `std::initializer_list` constructors, C-style and `static_cast` casts, fold
/// expressions over `,` and `+`, and `new Ts(S(x))`, including
/// `stringized_argument_certificate` on every row.
#[allow(
    clippy::too_many_lines,
    reason = "pins all additional stop-site shapes and certificates across compat 19 & 22"
)]
#[test]
fn reachable_stops_and_pair_mutant_pins() {
    let src = r"
namespace std {
template <class T> class initializer_list {
    const T *b;
    unsigned long n;
public:
    constexpr initializer_list() : b(nullptr), n(0) {}
};
}
namespace d { int g = 1, h = 1, i = 1, r = 1, j = 1, l = 1, m = 1, n = 1, o = 1; }
struct OkTwo { OkTwo(const char *p, const char *q) { (void)p; (void)q; } };
struct BadVol { BadVol(const char *p, const volatile char (&r)[5]) { (void)p; (void)r; } };
struct OkAdd { int v; OkAdd(const char *p) : v(p[0]) {} };
struct BadAdd { const char (&r)[5]; int v; };
struct OkFunctor { int operator()(const char *p) const { return p[0]; } };
void fn_ptr_obs(const char (&r)[5]) { (void)r; }
struct SurrogateObs {
    using F = void (*)(const char (&)[5]);
    operator F() const { return fn_ptr_obs; }
};
struct MemDec { int m(const char *p) const { return p[0]; } };
struct ListCtor { ListCtor(const char (&r)[5]) { (void)r; } };
struct InitListCtor { InitListCtor(std::initializer_list<const char *> xs) { (void)xs; } };
struct OkCtor { OkCtor(const char *p) { (void)p; } };
using ArrRef = const char (&)[5];
using Ptr = const char *;
#define S(x) #x
#define EXPAND_PAIR(x) (((void)Ts(S(k), #x), ...), (void)(x))
#define EXPAND_PLUS(x) ((void)(x), (0 + ... + Ts(#x).v))
#define EXPAND_FS(x) (((void)fs(#x), ...), (void)(x))
#define EXPAND_MEM(x) (((void)ms.m(#x), ...), (void)(x))
#define EXPAND_LIST(x) (((void)Ts{#x}, ...), (void)(x))
#define EXPAND_CSTYLE(x) (((void)(Ts)#x, ...), (void)(x))
#define EXPAND_SCAST(x) (((void)static_cast<Ts>(#x), ...), (void)(x))
#define EXPAND_NEW(x) (((void)new Ts(#x), ...), (void)(x))

// Classifier pair (N, lit) vs node-only: BadVol classifies S(k) (arg 0) but
// NOT #x (arg 1 binds const volatile char (&)[5] via NoOp cast).
template <class... Ts> void pack_pair() { EXPAND_PAIR(d::g); }
// Fold over `+` (arithmetic fold, not comma fold).
template <class... Ts> int pack_plus_fold() { return EXPAND_PLUS(d::h); }
// Lambda / function pointer / surrogate callees.
template <class... Fs> void pack_callees(Fs... fs) { EXPAND_FS(d::i); }
template <class... Fs> void pack_fnptr_surrogate(Fs... fs) { EXPAND_FS(d::r); }
// Member call with decayed literal.
template <class... Ms> void pack_member_dec(Ms... ms) { EXPAND_MEM(d::j); }
// List and std::initializer_list constructors.
template <class... Ts> void pack_list_ctors() { EXPAND_LIST(d::l); }
// C-style cast and static_cast.
template <class... Ts> void pack_cstyle() { EXPAND_CSTYLE(d::m); }
template <class... Ts> void pack_static_cast() { EXPAND_SCAST(d::n); }
// `new Ts(#x)`.
template <class... Ts> void pack_new() { EXPAND_NEW(d::o); }

void run_stops() {
    pack_pair<OkTwo, BadVol>();
    (void)pack_plus_fold<OkAdd, BadAdd>();
    auto lam = [](const char (&r)[5]) { (void)r; };
    pack_callees(OkFunctor{}, fn_ptr_obs, lam, SurrogateObs{});
    pack_fnptr_surrogate(OkFunctor{}, fn_ptr_obs, SurrogateObs{});
    pack_member_dec(MemDec{}, MemDec{});
    pack_list_ctors<ListCtor, InitListCtor>();
    pack_cstyle<OkCtor, ArrRef>();
    pack_static_cast<OkCtor, ArrRef>();
    pack_new<OkCtor, Ptr>();
}
";
    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            parse_pinned(src, compat, keys, |fe, session| {
                let ctx = format!("compat {compat} keys {keys}");
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::g",
                    "pack_pair",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &snap(
                        &[
                            ("pack_pair() [pattern]", StringizedKind::Unknown),
                            ("pack_pair<OkTwo, BadVol>()", StringizedKind::Unknown),
                        ],
                        true,
                        None,
                        StringizedKind::Unknown,
                    ),
                    &format!("{ctx} pack_pair"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::h",
                    "pack_plus_fold",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &snap(
                        &[
                            ("pack_plus_fold() [pattern]", StringizedKind::Unknown),
                            ("pack_plus_fold<OkAdd, BadAdd>()", StringizedKind::Unknown),
                        ],
                        true,
                        None,
                        StringizedKind::Unknown,
                    ),
                    &format!("{ctx} pack_plus_fold"),
                );
                // `lam` binds `const char (&)[5]` via `CXXOperatorCallExpr` -> `Bound` (`LengthObserved` wins).
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::i",
                    "pack_callees",
                    StringizedKind::Unknown,
                    StringizedKind::LengthObserved,
                    &snap(
                        &[
                            (
                                "pack_callees(type-parameter-0-0...) [pattern]",
                                StringizedKind::Unknown,
                            ),
                            (
                                "pack_callees<OkFunctor, void (*)(const char (&)[5]), run_stops()::(lambda), SurrogateObs>(OkFunctor, void (*)(const char (&)[5]), run_stops()::(lambda), SurrogateObs)",
                                StringizedKind::LengthObserved,
                            ),
                        ],
                        true,
                        None,
                        StringizedKind::LengthObserved,
                    ),
                    &format!("{ctx} pack_callees"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::r",
                    "pack_fnptr_surrogate",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &snap(
                        &[
                            (
                                "pack_fnptr_surrogate(type-parameter-0-0...) [pattern]",
                                StringizedKind::Unknown,
                            ),
                            (
                                "pack_fnptr_surrogate<OkFunctor, void (*)(const char (&)[5]), SurrogateObs>(OkFunctor, void (*)(const char (&)[5]), SurrogateObs)",
                                StringizedKind::Unknown,
                            ),
                        ],
                        true,
                        None,
                        StringizedKind::Unknown,
                    ),
                    &format!("{ctx} pack_fnptr_surrogate"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::j",
                    "pack_member_dec",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &snap(
                        &[
                            (
                                "pack_member_dec(type-parameter-0-0...) [pattern]",
                                StringizedKind::Unknown,
                            ),
                            (
                                "pack_member_dec<MemDec, MemDec>(MemDec, MemDec)",
                                StringizedKind::Unknown,
                            ),
                        ],
                        true,
                        None,
                        StringizedKind::Unknown,
                    ),
                    &format!("{ctx} pack_member_dec"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::l",
                    "pack_list_ctors",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &snap(
                        &[
                            ("pack_list_ctors() [pattern]", StringizedKind::Unknown),
                            ("pack_list_ctors<ListCtor, InitListCtor>()", StringizedKind::Unknown),
                        ],
                        true,
                        None,
                        StringizedKind::Unknown,
                    ),
                    &format!("{ctx} pack_list_ctors"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::m",
                    "pack_cstyle",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &snap(
                        &[
                            ("pack_cstyle() [pattern]", StringizedKind::Unknown),
                            ("pack_cstyle<OkCtor, const char (&)[5]>()", StringizedKind::Unknown),
                        ],
                        true,
                        None,
                        StringizedKind::Unknown,
                    ),
                    &format!("{ctx} pack_cstyle"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::n",
                    "pack_static_cast",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &snap(
                        &[
                            ("pack_static_cast() [pattern]", StringizedKind::Unknown),
                            (
                                "pack_static_cast<OkCtor, const char (&)[5]>()",
                                StringizedKind::Unknown,
                            ),
                        ],
                        true,
                        None,
                        StringizedKind::Unknown,
                    ),
                    &format!("{ctx} pack_static_cast"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "d::o",
                    "pack_new",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &snap(
                        &[
                            ("pack_new() [pattern]", StringizedKind::Unknown),
                            ("pack_new<OkCtor, const char *>()", StringizedKind::Unknown),
                        ],
                        true,
                        None,
                        StringizedKind::Unknown,
                    ),
                    &format!("{ctx} pack_new"),
                );

                for (var_name, lit_text, str_first) in [
                    ("g", "d::g", true),
                    ("h", "d::h", false),
                    ("i", "d::i", true),
                    ("r", "d::r", true),
                    ("j", "d::j", true),
                    ("l", "d::l", true),
                    ("m", "d::m", true),
                    ("n", "d::n", true),
                    ("o", "d::o", true),
                ] {
                    assert_macro_expr_cert_refused(
                        fe,
                        session,
                        var_name,
                        lit_text,
                        lit_text,
                        TokKind::Punct(Punct::LParen),
                        str_first,
                        StringizedKind::Unknown,
                        LandingReason::StringizedUnknown,
                        &format!("{ctx} stop cert {var_name}"),
                    );
                }
            });
        }
    }
}

/// Pins single-occurrence controls and every clause of the §18.13 proof
/// statement: ordinary `exact == true && verdict == Decays`, `constexpr`
/// refusal, template `Deferred` vs `Decays`, and a macro expanding `#x` twice
/// where the first delivered literal answers `exact == true, Decays` while the
/// second binds `const char (&)[N]` (showing why rewriting a macro argument
/// requires checking all landings via `stringized_argument_certificate`).
#[allow(
    clippy::too_many_lines,
    reason = "pins single-occurrence controls and all proof-statement clauses"
)]
#[test]
fn single_occurrence_controls_and_proof_statement() {
    let src = r"
namespace detail { int x_ord = 1; int x_twice = 2; }
int rep(const char *p, int x) { return p[0] + x; }
constexpr int ce_rep(const char *p, int x) { return p[0] + x; }
template <unsigned long N> int rep_arr(const char (&)[N], int x) { return int(N) + x; }
struct OkCtor { OkCtor(const char *p) { (void)p; } };
struct BadAggr { const char (&r)[16]; };
struct InnerArr { InnerArr(const char (&)[10]) {} };
struct OuterBare { OuterBare(InnerArr) {} };
struct MemDec { int m(const char *p) const { return p[0]; } };
using ArrRef = const char (&)[10];
#define S(x) #x
#define ONE(x) rep(#x, x)
#define CE_ONE(x) ce_rep(#x, x)
#define ARR(x) rep_arr(#x, x)
#define TWICE_STR(x) ((void)OkCtor(#x), (void)BadAggr(#x), (x))

int ord_decays() { return ONE(detail::x_ord); }
int ord_ce_callee(int ce_arg) { return CE_ONE(ce_arg); }
constexpr int ce_holder(int ce_h_arg) { return ONE(ce_h_arg); }
void ord_arr_ref() { (void)ArrRef(S(single_ar)); }
void ord_bare_ctor() { (void)OuterBare(S(single_bc)); }
int ord_mem_dec() { MemDec m; return m.m(S(single_md)); }
int ord_sizeof() { return int(sizeof(S(single_sz))); }
template <class T> int tmpl_dep(T dep_v) { return ONE(dep_v); }
template <class T> int tmpl_nondep(T) { return ONE(detail::x_ord); }
template <class T> int tmpl_obs(T obs_v) { return ARR(obs_v); }
int ord_twice_macro() { return TWICE_STR(detail::x_twice); }

int run_controls() {
    ord_arr_ref();
    ord_bare_ctor();
    return ord_decays() + ord_ce_callee(1) + ord_mem_dec() + ord_sizeof()
        + tmpl_dep(1) + tmpl_nondep(1) + tmpl_obs(1) + ord_twice_macro();
}
";
    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            parse_pinned(src, compat, keys, |fe, session| {
                let ctx = format!("compat {compat} keys {keys}");

                // 1. Ordinary non-template function: exact == true, Decays everywhere.
                let reachable = fe.ast.reachable_exprs();
                let ord_lits: Vec<ExprId> = (1..=fe.ast.exprs.len())
                    .filter(|&i| reachable[i])
                    .map(|i| ExprId::new(u32::try_from(i).unwrap()))
                    .filter(|&e| {
                        fe.ast.exprs.get(e).kind() == ExprKind::StringLiteral
                            && fe.ast.string_token_locs(e).any(|l| !l.is_file())
                            && String::from_utf8_lossy(
                                fe.ast.strings.get(fe.ast.exprs.string_lit(e)).1,
                            ) == "detail::x_ord"
                    })
                    .collect();
                assert_eq!(ord_lits.len(), 2, "{ctx}: ord_decays + tmpl_nondep literals");
                let lit_ord = ord_lits[0];
                let lit_nondep = ord_lits[1];
                let ord_fn = find_fn_decls(fe.ast, "ord_decays")[0];
                assert_eq!(
                    stringized_literal_kind(session, first_macro_loc(fe.ast, lit_ord)),
                    StringizedKind::Decays,
                    "{ctx} ord kind(loc)"
                );
                assert_eq!(
                    stringized_literal_kind_in(session, ord_fn, lit_ord),
                    StringizedKind::Decays,
                    "{ctx} ord kind_in"
                );
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, lit_ord)),
                    snap(
                        &[("ord_decays()", StringizedKind::Decays)],
                        true,
                        None,
                        StringizedKind::Decays
                    ),
                    "{ctx} ord holders"
                );

                // Template with non-dependent proven call: both pattern and inst answer Decays.
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, lit_nondep)),
                    snap(
                        &[
                            ("tmpl_nondep(type-parameter-0-0) [pattern]", StringizedKind::Decays),
                            ("tmpl_nondep<int>(int)", StringizedKind::Decays),
                        ],
                        true,
                        None,
                        StringizedKind::Decays,
                    ),
                    "{ctx} tmpl_nondep holders"
                );

                // 2. constexpr callee -> Unknown; constexpr holder -> DisallowedHolder.
                let lit_ce_callee = find_macro_literal_eq(fe.ast, "ce_arg");
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, lit_ce_callee)),
                    snap(
                        &[("ord_ce_callee(int)", StringizedKind::Unknown)],
                        true,
                        None,
                        StringizedKind::Unknown,
                    ),
                    "{ctx} ce_callee"
                );
                let lit_ce_holder = find_macro_literal_eq(fe.ast, "ce_h_arg");
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, lit_ce_holder)),
                    snap(
                        &[],
                        false,
                        Some(HoldersInexactReason::DisallowedHolder),
                        StringizedKind::Unknown
                    ),
                    "{ctx} ce_holder"
                );

                // 3. Single-occurrence unclassified controls -> Unknown; sizeof -> LengthObserved.
                for (needle, fname) in [
                    ("single_ar", "ord_arr_ref()"),
                    ("single_bc", "ord_bare_ctor()"),
                    ("single_md", "ord_mem_dec()"),
                ] {
                    let lit = find_macro_literal_eq(fe.ast, needle);
                    assert_eq!(
                        stringized_literal_kind(session, first_macro_loc(fe.ast, lit)),
                        StringizedKind::Unknown,
                        "{ctx} {needle} kind(loc)"
                    );
                    assert_eq!(
                        holders_snap(fe.ast, &stringized_literal_holders(session, lit)),
                        snap(
                            &[(fname, StringizedKind::Unknown)],
                            true,
                            None,
                            StringizedKind::Unknown
                        ),
                        "{ctx} {needle} holders"
                    );
                }
                let lit_sz = find_macro_literal_eq(fe.ast, "single_sz");
                assert_eq!(
                    stringized_literal_kind(session, first_macro_loc(fe.ast, lit_sz)),
                    StringizedKind::LengthObserved,
                    "{ctx} sizeof kind(loc)"
                );
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, lit_sz)),
                    snap(
                        &[("ord_sizeof()", StringizedKind::LengthObserved)],
                        true,
                        None,
                        StringizedKind::LengthObserved,
                    ),
                    "{ctx} sizeof holders"
                );

                // 4. Template Deferred + Decays / LengthObserved.
                let lit_dep = find_macro_literal_eq(fe.ast, "dep_v");
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, lit_dep)),
                    snap(
                        &[
                            ("tmpl_dep(type-parameter-0-0) [pattern]", StringizedKind::Deferred),
                            ("tmpl_dep<int>(int)", StringizedKind::Decays),
                        ],
                        true,
                        None,
                        StringizedKind::Deferred,
                    ),
                    "{ctx} tmpl_dep"
                );
                let lit_obs = find_macro_literal_eq(fe.ast, "obs_v");
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, lit_obs)),
                    snap(
                        &[
                            ("tmpl_obs(type-parameter-0-0) [pattern]", StringizedKind::Deferred),
                            ("tmpl_obs<int>(int)", StringizedKind::LengthObserved),
                        ],
                        true,
                        None,
                        StringizedKind::LengthObserved,
                    ),
                    "{ctx} tmpl_obs"
                );

                // 5. Proof-statement counterexample for rewriting on one `holders` call alone:
                // TWICE_STR(detail::x_twice) expands `#x` twice into two distinct literals:
                // literal #1 (OkCtor) answers `exact == true, Decays`, while literal #2
                // (BadAggr) answers `Unknown`, and `stringized_argument_certificate` refuses.
                let twice_lits: Vec<ExprId> = (1..=fe.ast.exprs.len())
                    .filter(|&i| reachable[i])
                    .map(|i| ExprId::new(u32::try_from(i).unwrap()))
                    .filter(|&e| {
                        fe.ast.exprs.get(e).kind() == ExprKind::StringLiteral
                            && fe.ast.string_token_locs(e).any(|l| !l.is_file())
                            && String::from_utf8_lossy(
                                fe.ast.strings.get(fe.ast.exprs.string_lit(e)).1,
                            ) == "detail::x_twice"
                    })
                    .collect();
                assert_eq!(twice_lits.len(), 2, "{ctx}: TWICE_STR produces 2 distinct literals");
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, twice_lits[0])),
                    snap(
                        &[("ord_twice_macro()", StringizedKind::Decays)],
                        true,
                        None,
                        StringizedKind::Decays
                    ),
                    "{ctx} TWICE_STR lit #1"
                );
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, twice_lits[1])),
                    snap(
                        &[("ord_twice_macro()", StringizedKind::Unknown)],
                        true,
                        None,
                        StringizedKind::Unknown
                    ),
                    "{ctx} TWICE_STR lit #2"
                );

                // Check certificates: `ord_decays` row is admissible; `ord_twice_macro` row refuses.
                let x_ord_sym = fe.ast.symbols().intern("x_ord");
                let ord_ref = fe
                    .ast
                    .written_refs
                    .iter()
                    .find_map(|(id, r)| {
                        (r.role == RefRole::Expr
                            && !r.range.lo.is_file()
                            && r.enclosing == Some(ord_fn)
                            && r.entity.is_some_and(|e| {
                                fe.ast.decls.get(e).name().as_ident() == Some(x_ord_sym)
                            }))
                        .then_some(id)
                    })
                    .expect("ord_decays detail::x_ord ref");
                assert_macro_arg_cert_exact(
                    fe,
                    session,
                    ord_ref,
                    1,
                    "detail::x_ord",
                    TokKind::Punct(Punct::Comma),
                    &[(lit_ord, StringizedKind::Decays, Ok(()))],
                    true,
                    &format!("{ctx}: ord_decays certificate"),
                );

                let x_twice_sym = fe.ast.symbols().intern("x_twice");
                let twice_fn = find_fn_decls(fe.ast, "ord_twice_macro")[0];
                let twice_ref = fe
                    .ast
                    .written_refs
                    .iter()
                    .find_map(|(id, r)| {
                        (r.role == RefRole::Expr
                            && !r.range.lo.is_file()
                            && r.enclosing == Some(twice_fn)
                            && r.entity.is_some_and(|e| {
                                fe.ast.decls.get(e).name().as_ident() == Some(x_twice_sym)
                            }))
                        .then_some(id)
                    })
                    .expect("ord_twice_macro detail::x_twice ref");
                assert_macro_arg_cert_exact(
                    fe,
                    session,
                    twice_ref,
                    1,
                    "detail::x_twice",
                    TokKind::Punct(Punct::LParen),
                    &[
                        (twice_lits[0], StringizedKind::Decays, Ok(())),
                        (
                            twice_lits[1],
                            StringizedKind::Unknown,
                            Err(RequalReason::Landing(LandingReason::StringizedUnknown)),
                        ),
                    ],
                    true,
                    &format!("{ctx}: TWICE_STR certificate"),
                );
            });
        }
    }
}

/// Pins the fail-closed coverage pass on a holder whose only recorded own uses
/// are `Deferred`: a generic lambda inside an instantiated template where one
/// pack element is a dependent `CXXUnresolvedConstructExpr` (`Deferred`) and a
/// second pack element reaches the same literal through an array-reference
/// aggregate (`CXXParenListInitExpr`, uncovered) in both element orders
/// (`<Id, Fix>` and `<Fix, Id>`).
#[test]
fn deferred_only_pack_coverage_in_both_orders() {
    let src = r"
struct Agg { const char (&r)[3]; };
struct Id { template <class T> using R = T; };
struct Fix { template <class T> using R = Agg; };
#define S(x) #x
template <class... Ts> void m2_if() {
    auto l = [](auto a) { ((void)(typename Ts::template R<decltype(a)>(S(d1))), ...); };
    (void)l;
}
template <class... Ts> void m2_fi() {
    auto l = [](auto a) { ((void)(typename Ts::template R<decltype(a)>(S(d2))), ...); };
    (void)l;
}
template void m2_if<Id, Fix>();
template void m2_fi<Fix, Id>();
";
    let exp_if = snap(
        &[
            (
                "m2_if()::(lambda)::operator()(type-parameter-1-0) const [pattern]",
                StringizedKind::Unknown,
            ),
            (
                "m2_if<Id, Fix>()::(lambda)::operator()(type-parameter-0-0) const [pattern]",
                StringizedKind::Unknown,
            ),
        ],
        true,
        None,
        StringizedKind::Unknown,
    );
    let exp_fi = snap(
        &[
            (
                "m2_fi()::(lambda)::operator()(type-parameter-1-0) const [pattern]",
                StringizedKind::Unknown,
            ),
            (
                "m2_fi<Fix, Id>()::(lambda)::operator()(type-parameter-0-0) const [pattern]",
                StringizedKind::Unknown,
            ),
        ],
        true,
        None,
        StringizedKind::Unknown,
    );
    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            parse_pinned(src, compat, keys, |fe, session| {
                let ctx = format!("compat {compat} keys {keys}");
                for (lit_text, exp) in [("d1", &exp_if), ("d2", &exp_fi)] {
                    let lit = find_macro_literal_eq(fe.ast, lit_text);
                    let loc = first_macro_loc(fe.ast, lit);
                    assert_eq!(
                        stringized_literal_kind(session, loc),
                        StringizedKind::Unknown,
                        "{ctx} {lit_text}: kind(loc)"
                    );
                    let by_id = stringized_literal_holders(session, lit);
                    let by_loc = stringized_literal_holders_at(session, loc);
                    assert_eq!(by_id, by_loc, "{ctx} {lit_text}: holders_at");
                    assert_eq!(holders_snap(fe.ast, &by_id), *exp, "{ctx} {lit_text}: holders");
                    for h in &by_id.holders {
                        assert_eq!(
                            stringized_literal_kind_in(session, h.holder, lit),
                            StringizedKind::Unknown,
                            "{ctx} {lit_text}: kind_in({:?})",
                            h.holder
                        );
                    }
                }
            });
        }
    }
}

/// Pins `Index::new`'s `!matches!(*u, Use::Bound)` guard in its coverage
/// callback: when an ordinary function has both a proven call argument (`pt`,
/// triggering `check_body_coverage`) and a `sizeof` bound observer (`sz`,
/// visited under `outside_eval`), `stringized_literal_kind` preserves
/// `LengthObserved` for `sz` and `Decays` for `pt`.
#[test]
fn ordinary_index_preserves_bound_when_coverage_runs() {
    let src = r"
#define S(x) #x
int rep(const char *p, int x) { return p[0] + x; }
int ord_bound() { rep(S(pt), 1); return int(sizeof(S(sz))); }
";
    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            parse_pinned(src, compat, keys, |fe, session| {
                let ctx = format!("compat {compat} keys {keys}");
                let lit_pt = find_macro_literal_eq(fe.ast, "pt");
                let lit_sz = find_macro_literal_eq(fe.ast, "sz");
                let ord_fn = find_fn_decls(fe.ast, "ord_bound")[0];

                assert_eq!(
                    stringized_literal_kind(session, first_macro_loc(fe.ast, lit_pt)),
                    StringizedKind::Decays,
                    "{ctx}: pt kind(loc)"
                );
                assert_eq!(
                    stringized_literal_kind(session, first_macro_loc(fe.ast, lit_sz)),
                    StringizedKind::LengthObserved,
                    "{ctx}: sz kind(loc)"
                );
                assert_eq!(
                    stringized_literal_kind_in(session, ord_fn, lit_pt),
                    StringizedKind::Decays,
                    "{ctx}: pt kind_in"
                );
                assert_eq!(
                    stringized_literal_kind_in(session, ord_fn, lit_sz),
                    StringizedKind::LengthObserved,
                    "{ctx}: sz kind_in"
                );
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, lit_sz)),
                    snap(
                        &[("ord_bound()", StringizedKind::LengthObserved)],
                        true,
                        None,
                        StringizedKind::LengthObserved,
                    ),
                    "{ctx}: sz holders"
                );
            });
        }
    }
}

/// Pins the two corrected proof-statement clauses (WP-5534):
/// (1) D2 overloaded standard narrow stream inserter (`std::cout << S(out)`
/// answers exact `Decays` with `SpecKind != ExplicitSpecialization`, while
/// `std::ostringstream() << S(rval)` hits `[ostream.rvalue]` and answers
/// `LengthObserved`, and a user-defined `operator<<` anywhere in the TU
/// downgrades `std::cout << S(neg)` to `Unknown`);
/// (2) `exact == true && verdict == Deferred` when every listed holder is
/// `Deferred` with no holder decaying (an uncalled generic lambda inside an
/// instantiated template), plus a control where calling that generic lambda
/// with an array-reference observer turns the verdict to `LengthObserved`.
#[allow(
    clippy::too_many_lines,
    reason = "pins D2 positive/rvalue/negative controls and Deferred-only generic lambda clauses"
)]
#[test]
fn proof_statement_d2_stream_and_deferred_only_generic_lambda() {
    let d2_pos_src = r"
#include <iostream>
namespace detail { int out_v = 1; }
#define S(x) #x
#define PRINT_USE(x) (std::cout << #x, (void)(x))
void o1() { std::cout << S(out); }
void o1_cert() { PRINT_USE(detail::out_v); }
";
    let d2_rval_src = r"
#include <sstream>
#define S(x) #x
void o3() { std::ostringstream() << S(rval); }
";
    let d2_neg_src = r"
#include <iostream>
struct UserTag {};
int operator<<(UserTag, const char (&)[4]) { return 0; }
#define S(x) #x
void o1_neg() { std::cout << S(neg); }
";
    let def_only_src = r"
int rep2(int, const char *p) { return p[0]; }
template <unsigned long N> int rep2(long, const char (&)[N]) { return int(N); }
#define S(x) #x
template <class T> void g() {
    auto l = [](auto a) { return rep2(a, S(gl)); };
    (void)l;
}
template void g<int>();
template <class T> void g_obs() {
    auto l = [](auto a) { return rep2(a, S(gl_obs)); };
    (void)l(1L);
}
template void g_obs<int>();
";

    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            let ctx = format!("compat {compat} keys {keys}");
            parse_host(d2_pos_src, compat, keys, |fe, session| {
                let lit = find_macro_literal_eq(fe.ast, "out");
                let loc = first_macro_loc(fe.ast, lit);
                let o1_fn = find_fn_decls(fe.ast, "o1")[0];
                // Verify the selected `operator<<` specialization is accepted via
                // `SpecKind != ExplicitSpecialization` (on libstdc++, `extern template`
                // makes it `ExplicitInstantiationDeclaration`).
                let op_callees: Vec<DeclId> = (1..=fe.ast.exprs.len())
                    .map(|i| ExprId::new(u32::try_from(i).unwrap()))
                    .filter_map(|e| {
                        if fe.ast.exprs.get(e).kind() != ExprKind::CXXOperatorCallExpr
                            || fe.ast.exprs.operator_call_op(e) != OverloadedOperator::LessLess
                        {
                            return None;
                        }
                        let mut args = fe.ast.lists.iter::<ExprId>(fe.ast.exprs.call_args(e));
                        let (_, Some(rhs), None) = (args.next(), args.next(), args.next()) else {
                            return None;
                        };
                        if fe.ast.exprs.get(rhs).kind() != ExprKind::ImplicitCastExpr
                            || fe.ast.exprs.cast_kind(rhs) != CastKind::ArrayToPointerDecay
                            || fe.ast.exprs.operand(rhs) != lit
                        {
                            return None;
                        }
                        let callee = fe.ast.exprs.callee(e);
                        let target = fe.ast.exprs.operand(callee);
                        Some(fe.ast.exprs.decl(target))
                    })
                    .collect();
                assert_eq!(op_callees.len(), 1, "{ctx} D2 pos: operator<< call for S(out)");
                let (_, spec) = fe.ast.spec_info(op_callees[0]).expect("operator<< spec_info");
                assert_ne!(
                    spec.kind,
                    SpecKind::ExplicitSpecialization,
                    "{ctx} D2 pos: operator<< specialization must not be ExplicitSpecialization"
                );
                assert!(
                    matches!(
                        spec.kind,
                        SpecKind::ExplicitInstantiationDeclaration
                            | SpecKind::ImplicitInstantiation
                    ),
                    "{ctx} D2 pos: unexpected operator<< SpecKind {:?}",
                    spec.kind
                );

                assert_eq!(
                    stringized_literal_kind(session, loc),
                    StringizedKind::Decays,
                    "{ctx} D2 pos: kind(loc)"
                );
                assert_eq!(
                    stringized_literal_kind_in(session, o1_fn, lit),
                    StringizedKind::Decays,
                    "{ctx} D2 pos: kind_in"
                );
                let by_id = stringized_literal_holders(session, lit);
                let by_loc = stringized_literal_holders_at(session, loc);
                assert_eq!(by_id, by_loc, "{ctx} D2 pos: holders_at");
                assert_eq!(
                    holders_snap(fe.ast, &by_id),
                    snap(&[("o1()", StringizedKind::Decays)], true, None, StringizedKind::Decays),
                    "{ctx} D2 pos: holders"
                );

                let out_v_sym = fe.ast.symbols().intern("out_v");
                let row = fe
                    .ast
                    .written_refs
                    .iter()
                    .find_map(|(id, r)| {
                        (r.role == RefRole::Expr
                            && !r.range.lo.is_file()
                            && r.entity.is_some_and(|e| {
                                fe.ast.decls.get(e).name().as_ident() == Some(out_v_sym)
                            }))
                        .then_some(id)
                    })
                    .expect("detail::out_v written ref");
                let lit_cert = find_macro_literal_eq(fe.ast, "detail::out_v");
                assert_macro_arg_cert_exact(
                    fe,
                    session,
                    row,
                    1,
                    "detail::out_v",
                    TokKind::Punct(Punct::LParen),
                    &[(lit_cert, StringizedKind::Decays, Ok(()))],
                    true,
                    &format!("{ctx} D2 pos: cert"),
                );
            });

            parse_host(d2_rval_src, compat, keys, |fe, session| {
                let lit = find_macro_literal_eq(fe.ast, "rval");
                let loc = first_macro_loc(fe.ast, lit);
                let o3_fn = find_fn_decls(fe.ast, "o3")[0];
                assert_eq!(
                    stringized_literal_kind(session, loc),
                    StringizedKind::LengthObserved,
                    "{ctx} D2 rval: kind(loc)"
                );
                assert_eq!(
                    stringized_literal_kind_in(session, o3_fn, lit),
                    StringizedKind::LengthObserved,
                    "{ctx} D2 rval: kind_in"
                );
                let by_id = stringized_literal_holders(session, lit);
                let by_loc = stringized_literal_holders_at(session, loc);
                assert_eq!(by_id, by_loc, "{ctx} D2 rval: holders_at");
                assert_eq!(
                    holders_snap(fe.ast, &by_id),
                    snap(
                        &[("o3()", StringizedKind::LengthObserved)],
                        true,
                        None,
                        StringizedKind::LengthObserved,
                    ),
                    "{ctx} D2 rval: holders"
                );
            });

            parse_host(d2_neg_src, compat, keys, |fe, session| {
                let lit = find_macro_literal_eq(fe.ast, "neg");
                let loc = first_macro_loc(fe.ast, lit);
                let o1_fn = find_fn_decls(fe.ast, "o1_neg")[0];
                assert_eq!(
                    stringized_literal_kind(session, loc),
                    StringizedKind::Unknown,
                    "{ctx} D2 neg: kind(loc)"
                );
                assert_eq!(
                    stringized_literal_kind_in(session, o1_fn, lit),
                    StringizedKind::Unknown,
                    "{ctx} D2 neg: kind_in"
                );
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, lit)),
                    snap(
                        &[("o1_neg()", StringizedKind::Unknown)],
                        true,
                        None,
                        StringizedKind::Unknown,
                    ),
                    "{ctx} D2 neg: holders"
                );
            });

            parse_pinned(def_only_src, compat, keys, |fe, session| {
                let lit_gl = find_macro_literal_eq(fe.ast, "gl");
                let loc_gl = first_macro_loc(fe.ast, lit_gl);
                assert_eq!(
                    stringized_literal_kind(session, loc_gl),
                    StringizedKind::Unknown,
                    "{ctx} Deferred-only: kind(loc)"
                );
                let by_id = stringized_literal_holders(session, lit_gl);
                let by_loc = stringized_literal_holders_at(session, loc_gl);
                assert_eq!(by_id, by_loc, "{ctx} Deferred-only: holders_at");
                assert_eq!(
                    holders_snap(fe.ast, &by_id),
                    snap(
                        &[
                            (
                                "g()::(lambda)::operator()(type-parameter-1-0) const [pattern]",
                                StringizedKind::Deferred,
                            ),
                            (
                                "g<int>()::(lambda)::operator()(type-parameter-0-0) const [pattern]",
                                StringizedKind::Deferred,
                            ),
                        ],
                        true,
                        None,
                        StringizedKind::Deferred,
                    ),
                    "{ctx} Deferred-only: holders (both Deferred, nothing decays)"
                );

                let lit_obs = find_macro_literal_eq(fe.ast, "gl_obs");
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, lit_obs)),
                    snap(
                        &[
                            (
                                "g_obs()::(lambda)::operator()(type-parameter-1-0) const [pattern]",
                                StringizedKind::Deferred,
                            ),
                            (
                                "g_obs<int>()::(lambda)::operator()(type-parameter-0-0) const [pattern]",
                                StringizedKind::Deferred,
                            ),
                            (
                                "g_obs<int>()::(lambda)::operator()<long>(long) const",
                                StringizedKind::LengthObserved,
                            ),
                        ],
                        true,
                        None,
                        StringizedKind::LengthObserved,
                    ),
                    "{ctx} Deferred-only negative control: called lambda observes length"
                );
            });
        }
    }
}

/// Pins the four ordinary-function test-assertion macro shapes (a header
/// included by each unit: nested do/if/switch/cond-var, lambda before, lambda
/// after, and plain call) at both `-fclang-compat=19` and `22` (keys off and
/// on), asserting whole-answer equality for `stringized_literal_holders`,
/// `stringized_literal_holders_at`, `stringized_literal_kind`,
/// `stringized_literal_kind_in`, and the macro-argument certificate.
#[allow(
    clippy::too_many_lines,
    reason = "pins all four test-assertion macro shapes across compat and keys"
)]
#[test]
fn test_assertion_macro_four_shapes_ordinary_proof() {
    let header = r"namespace std { struct string {}; }
namespace legacy {
template<class T> struct Expected { T value; Expected(T x) : value(x) {} };
namespace detail {
template<class T> inline int TakeExpected(Expected<T>& x) {return 4;}
template<class T> inline int TakeExpected(Expected<T>&& x) {return 8;}
inline int TakeError(int x) {return x;}
} }
using namespace legacy;
void observe(const char *);
struct AssertionResult { operator bool() const; const char *failure_message() const; };
struct Message {};
struct AssertHelper { AssertHelper(int, const char*, int, const char*); void operator=(const Message&) const; };
struct Matcher {};
Matcher Succeeded();
template<class M> struct PredicateFormatterFromMatcher {
  template<class T> AssertionResult operator()(const char* value_text, const T& x) const;
};
template<class M> PredicateFormatterFromMatcher<M> MakePredicateFormatterFromMatcher(M matcher);
#define FAIL_HELPER AssertHelper(1, __FILE__, __LINE__, gtest_ar.failure_message()) = Message()
#define EVAL(expression, fail) switch(0) case 0: default: if (const AssertionResult gtest_ar = (expression)) ; else fail
#define GTEST_IMPL(pred, v, fail) EVAL(pred(#v, v), fail)
#define PRED(pred, v) GTEST_IMPL(pred, v, FAIL_HELPER)
#define EXPECT_THAT(v, m) PRED(MakePredicateFormatterFromMatcher(m), v)
#define ASSERT_THAT(v, m) GTEST_IMPL(MakePredicateFormatterFromMatcher(m), v, return FAIL_HELPER)
#define EXPECT_THAT_EXPECTED(x, m) EXPECT_THAT(legacy::detail::TakeExpected(x), m)
#define ASSERT_THAT_EXPECTED(x, m) ASSERT_THAT(legacy::detail::TakeExpected(x), m)
#define EXPECT_NONFATAL_FAILURE(stmt, msg) do { if (true) { stmt; } observe(msg); } while (false)
";
    let cases: &[(&str, &str, &str, &str, bool, &str)] = &[
        (
            "nested",
            "body",
            "Test::body()",
            "legacy::detail::TakeExpected(Expected<int>(42))",
            true,
            r#"#include "def.h"
struct Test { void body(); };
void Test::body() { EXPECT_NONFATAL_FAILURE(EXPECT_THAT_EXPECTED(Expected<int>(42), Succeeded()), "failed"); }
"#,
        ),
        (
            "before",
            "before",
            "before()",
            "legacy::detail::TakeExpected(parse())",
            false,
            r#"#include "def.h"
void before() { auto parse = [] { return Expected<int>(1); }; EXPECT_THAT_EXPECTED(parse(), Succeeded()); }
"#,
        ),
        (
            "after",
            "after",
            "after()",
            "legacy::detail::TakeExpected(Expected<int>(0))",
            true,
            r#"#include "def.h"
void after() { ASSERT_THAT_EXPECTED(Expected<int>(0), Succeeded()); auto afterwards = [] { return 0; }; }
"#,
        ),
        (
            "plain",
            "plain",
            "plain()",
            "legacy::detail::TakeExpected(x)",
            false,
            r#"#include "def.h"
void plain() { Expected<int> x(0); EXPECT_THAT_EXPECTED(x, Succeeded()); }
"#,
        ),
    ];

    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            for &(label, fn_name, holder_key, lit_text, has_arg_expected, unit) in cases {
                let scratch = Scratch::new();
                let _hdr = scratch.write("def.h", header);
                let path = scratch.write("unit.cpp", unit);
                let mut args = vec![
                    "-std=c++20".to_owned(),
                    "-fsyntax-only".to_owned(),
                    TARGET.to_owned(),
                    format!("-fclang-compat={compat}"),
                ];
                if keys {
                    args.push("-fkiln-written-ref-keys".to_owned());
                }
                args.push(path.to_str().unwrap().to_owned());
                let ctx = format!("{label} compat {compat} keys {keys}");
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
                    super::assert_all_holders_agree_with_kind_in(fe.ast, &session, &ctx);
                    let lit = find_macro_literal_eq(fe.ast, lit_text);
                    let loc = first_macro_loc(fe.ast, lit);
                    let holder = find_fn_decls(fe.ast, fn_name)[0];

                    let got = stringized_literal_holders(&session, lit);
                    let got_at = stringized_literal_holders_at(&session, loc);
                    assert_eq!(got, got_at, "{ctx}: holders vs holders_at");
                    assert_eq!(
                        got,
                        StringizedHolders {
                            holders: vec![StringizedHolder {
                                holder,
                                kind: StringizedKind::Decays,
                            }],
                            exact: true,
                            inexact_reason: None,
                            verdict: StringizedKind::Decays,
                        },
                        "{ctx}: whole StringizedHolders equality"
                    );
                    assert_eq!(
                        holders_snap(fe.ast, &got),
                        snap(
                            &[(holder_key, StringizedKind::Decays)],
                            true,
                            None,
                            StringizedKind::Decays
                        ),
                        "{ctx}: holder name snapshot"
                    );
                    assert_eq!(
                        stringized_literal_kind(&session, loc),
                        StringizedKind::Decays,
                        "{ctx}: stringized_literal_kind"
                    );
                    assert_eq!(
                        stringized_literal_kind_in(&session, holder, lit),
                        StringizedKind::Decays,
                        "{ctx}: stringized_literal_kind_in"
                    );

                    if has_arg_expected {
                        let exp_sym = fe.ast.symbols().intern("Expected");
                        let row = fe
                            .ast
                            .written_refs
                            .iter()
                            .find_map(|(id, r)| {
                                (!r.range.lo.is_file()
                                    && r.role == RefRole::Template
                                    && r.entity.is_some_and(|e| {
                                        fe.ast.decls.get(e).name().as_ident() == Some(exp_sym)
                                    }))
                                .then_some(id)
                            })
                            .expect("macro-arg Expected written ref");
                        assert_macro_arg_cert_exact(
                            fe,
                            &session,
                            row,
                            0,
                            "Expected",
                            TokKind::Punct(Punct::LParen),
                            &[(lit, StringizedKind::Decays, Ok(()))],
                            true,
                            &format!("{ctx}: Expected certificate"),
                        );
                    }
                })
                .unwrap();
                assert_eq!(report.errors, 0, "{ctx}: parse errors: {:?}", report.first_error);
            }
        }
    }
}

/// Pins child-lambda discovery for `switch`/`while`/`for` condition
/// declarations, C++26 structured-binding condition declarations (`if`,
/// `switch`, `while`, `for`, matching their `DeclStmt` twins), C++20 range-for
/// init-statements (declaration and expression init-statements, child-lambda
/// discovery only, with no R1 `Decays` root added for range-for), and
/// `constexpr` condition-variable / range-for-init refusals (`DisallowedHolder`)
/// at both `-fclang-compat=19` and `22` across all stringized-literal queries
/// including `stringized_argument_certificate`.
#[allow(
    clippy::too_many_lines,
    reason = "pins all condition-declaration, range-for init, constexpr refusal, and certificate rows"
)]
#[test]
fn condition_declaration_and_range_for_lambda_discovery() {
    let header = r"
namespace detail { int get(int); }
bool check(const char*, int);
struct Fn { template <class L> Fn(L) {} explicit operator bool() const { return true; } };
struct FnI { template <class L> FnI(L) {} operator int() const { return 0; } };
struct P { Fn a; int b; explicit operator bool() const { return true; } };
struct PI { Fn a; int b; operator int() const { return 1; } };
struct CFn { template <class L> constexpr CFn(L) {} constexpr explicit operator bool() const { return true; } };
struct CFnI { template <class L> constexpr CFnI(L) {} constexpr operator int() const { return 0; } };
";
    // (label, std_flag, replacement, want_kind, has_lambda, disallowed_constexpr)
    let cases: &[(&str, &str, &str, StringizedKind, bool, bool)] = &[
        (
            "switch_cond_var_sizeof",
            "-std=c++17",
            "switch (FnI g = [&]{ (void)sizeof(#v); }) { default: break; }",
            StringizedKind::LengthObserved,
            true,
            false,
        ),
        (
            "switch_cond_var_call",
            "-std=c++17",
            "switch (FnI g = [&]{ (void)check(#v, 1); }) { default: break; }",
            StringizedKind::Unknown,
            true,
            false,
        ),
        (
            "while_cond_var_sizeof",
            "-std=c++17",
            "while (Fn g = [&]{ (void)sizeof(#v); }) { (void)g; break; }",
            StringizedKind::LengthObserved,
            true,
            false,
        ),
        (
            "while_cond_var_call",
            "-std=c++17",
            "while (Fn g = [&]{ (void)check(#v, 1); }) { (void)g; break; }",
            StringizedKind::Unknown,
            true,
            false,
        ),
        (
            "for_cond_var_sizeof",
            "-std=c++17",
            "for (; Fn g = [&]{ (void)sizeof(#v); };) { (void)g; break; }",
            StringizedKind::LengthObserved,
            true,
            false,
        ),
        (
            "for_cond_var_call",
            "-std=c++17",
            "for (; Fn g = [&]{ (void)check(#v, 1); };) { (void)g; break; }",
            StringizedKind::Unknown,
            true,
            false,
        ),
        (
            "cxx26_struct_bind_cond_sizeof",
            "-std=c++26",
            "if (auto [a, b] = P{[&]{ (void)sizeof(#v); }, 1}) { (void)a; (void)b; }",
            StringizedKind::LengthObserved,
            true,
            false,
        ),
        (
            "cxx26_struct_bind_decl_twin_sizeof",
            "-std=c++26",
            "auto [a, b] = P{[&]{ (void)sizeof(#v); }, 1}; (void)a; (void)b;",
            StringizedKind::LengthObserved,
            true,
            false,
        ),
        (
            "cxx26_struct_bind_cond_call",
            "-std=c++26",
            "if (auto [a, b] = P{[&]{ (void)check(#v, 1); }, 1}) { (void)a; (void)b; }",
            StringizedKind::Unknown,
            true,
            false,
        ),
        (
            "cxx26_struct_bind_decl_twin_call",
            "-std=c++26",
            "auto [a, b] = P{[&]{ (void)check(#v, 1); }, 1}; (void)a; (void)b;",
            StringizedKind::Unknown,
            true,
            false,
        ),
        (
            "switch_cxx26_struct_bind_sizeof",
            "-std=c++26",
            "switch (auto [a, b] = PI{[&]{ (void)sizeof(#v); }, 1}) { default: (void)a; (void)b; break; }",
            StringizedKind::LengthObserved,
            true,
            false,
        ),
        (
            "while_cxx26_struct_bind_sizeof",
            "-std=c++26",
            "while (auto [a, b] = P{[&]{ (void)sizeof(#v); }, 1}) { (void)a; (void)b; break; }",
            StringizedKind::LengthObserved,
            true,
            false,
        ),
        (
            "for_cxx26_struct_bind_sizeof",
            "-std=c++26",
            "for (; auto [a, b] = P{[&]{ (void)sizeof(#v); }, 1};) { (void)a; (void)b; break; }",
            StringizedKind::LengthObserved,
            true,
            false,
        ),
        (
            "range_for_init_lambda_sizeof",
            "-std=c++20",
            "int arr[1]{}; for (Fn g = [&]{ (void)sizeof(#v); }; int e : arr) { (void)g; (void)e; }",
            StringizedKind::LengthObserved,
            true,
            false,
        ),
        (
            "range_for_init_lambda_call",
            "-std=c++20",
            "int arr[1]{}; for (Fn g = [&]{ (void)check(#v, 1); }; int e : arr) { (void)g; (void)e; }",
            StringizedKind::Unknown,
            true,
            false,
        ),
        (
            "range_for_expr_init_sizeof",
            "-std=c++26",
            "int r[1]{}; for (Fn([&]{ (void)sizeof(#v); }); int e : r) { (void)e; }",
            StringizedKind::LengthObserved,
            true,
            false,
        ),
        (
            "range_for_static_init_sizeof",
            "-std=c++26",
            "int r[1]{}; for (static Fn g = []{ (void)sizeof(#v); }; int e : r) { (void)g; (void)e; }",
            StringizedKind::LengthObserved,
            true,
            false,
        ),
        (
            "range_for_struct_bind_init_sizeof",
            "-std=c++26",
            "int r[1]{}; for (auto [a, b] = P{[]{ (void)sizeof(#v); }, 1}; int e : r) { (void)a; (void)b; (void)e; }",
            StringizedKind::LengthObserved,
            true,
            false,
        ),
        (
            "range_for_body_lambda_refused",
            "-std=c++26",
            "int r[1]{}; for (int e : r) { Fn g = []{ (void)sizeof(#v); }; (void)g; (void)e; }",
            StringizedKind::Unknown,
            true,
            true,
        ),
        (
            "range_for_init_non_lambda_call_stays_unknown",
            "-std=c++20",
            "int arr[1]{}; for (const bool ok = check(#v, 1); int e : arr) { (void)ok; (void)e; }",
            StringizedKind::Unknown,
            false,
            false,
        ),
        (
            "if_constexpr_cond_var_refused",
            "-std=c++26",
            "if (constexpr CFn g = []{ (void)sizeof(#v); }) { (void)g; }",
            StringizedKind::Unknown,
            true,
            true,
        ),
        (
            "switch_constexpr_cond_var_refused",
            "-std=c++26",
            "switch (constexpr CFnI g = []{ (void)sizeof(#v); }) { default: (void)g; break; }",
            StringizedKind::Unknown,
            true,
            true,
        ),
        (
            "while_constexpr_cond_var_refused",
            "-std=c++26",
            "while (constexpr CFn g = []{ (void)sizeof(#v); }) { (void)g; break; }",
            StringizedKind::Unknown,
            true,
            true,
        ),
        (
            "range_for_constexpr_init_refused",
            "-std=c++26",
            "int r[1]{}; for (constexpr CFn g = []{ (void)sizeof(#v); }; int e : r) { (void)g; (void)e; }",
            StringizedKind::Unknown,
            true,
            true,
        ),
    ];

    for compat in [19u8, 22u8] {
        for &(label, std_flag, repl, want_kind, has_lambda, disallowed_constexpr) in cases {
            let src = format!(
                "namespace wp5527_dummy {{}}\n{header}\n#define APPLY(v) {repl} (void)(v)\nvoid body(int x) {{ APPLY(detail::get(x)); }}\n"
            );
            let scratch = Scratch::new();
            let path = scratch.write("probe.cpp", &src);
            let args = [
                std_flag.to_owned(),
                "-fsyntax-only".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                path.to_str().unwrap().to_owned(),
            ];
            let ctx = format!("{label} {std_flag} compat {compat}");
            let report = run_front_end("kiln++", &args, options(), |fe| {
                let opening = ns(fe.ast, &["wp5527_dummy"]);
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening],
                    fe.ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap();
                super::assert_all_holders_agree_with_kind_in(fe.ast, &session, &ctx);
                let lit = find_macro_literal_eq(fe.ast, "detail::get(x)");
                let loc = first_macro_loc(fe.ast, lit);
                let body_fn = find_fn_decls(fe.ast, "body")[0];
                let lams: Vec<DeclId> = fe
                    .ast
                    .decls
                    .ids()
                    .filter(|&d| {
                        fe.ast.call_op_lambda(d).is_some()
                            && fe.ast.decls.function(d).is_some_and(|f| f.body.is_some())
                    })
                    .collect();
                assert_eq!(lams.len(), usize::from(has_lambda), "{ctx}: expected lambda count");

                assert_eq!(
                    stringized_literal_kind(&session, loc),
                    StringizedKind::Unknown,
                    "{ctx}: ordinary stringized_literal_kind"
                );
                assert_eq!(
                    stringized_literal_kind_in(&session, body_fn, lit),
                    want_kind,
                    "{ctx}: kind_in(body)"
                );
                if has_lambda {
                    assert_eq!(
                        stringized_literal_kind_in(&session, lams[0], lit),
                        want_kind,
                        "{ctx}: kind_in(lam)"
                    );
                }
                let got = stringized_literal_holders(&session, lit);
                let got_at = stringized_literal_holders_at(&session, loc);
                assert_eq!(got, got_at, "{ctx}: holders vs holders_at");
                let expected_holders = if disallowed_constexpr {
                    StringizedHolders {
                        holders: Vec::new(),
                        exact: false,
                        inexact_reason: Some(HoldersInexactReason::DisallowedHolder),
                        verdict: StringizedKind::Unknown,
                    }
                } else {
                    let expected_holder = if has_lambda { lams[0] } else { body_fn };
                    StringizedHolders {
                        holders: vec![StringizedHolder {
                            holder: expected_holder,
                            kind: want_kind,
                        }],
                        exact: true,
                        inexact_reason: None,
                        verdict: want_kind,
                    }
                };
                assert_eq!(got, expected_holders, "{ctx}: whole StringizedHolders equality");

                // Pin whole `stringized_argument_certificate` on every row.
                assert_macro_expr_cert_refused(
                    fe,
                    &session,
                    "get",
                    "detail::get(x)",
                    "detail::get",
                    TokKind::Punct(Punct::LParen),
                    true,
                    StringizedKind::Unknown,
                    LandingReason::StringizedUnknown,
                    &format!("{ctx}: certificate"),
                );
            })
            .unwrap();
            assert_eq!(report.errors, 0, "{ctx}: {:?}", report.first_error);
        }
    }
}

/// Pins the exact conditions for:
/// (1) literals inside parenthesized aggregate initialization: lone forms
/// (`Agg(rep(S(x), 1))`, `Agg v(rep(S(x), 1))`, `tone<Agg>()`, `tdep<int>()`)
/// answer exact `Unknown` because the evaluated walkers do not enter
/// `CXXParenListInitExpr`, while a shared pack-expansion call node also reached
/// on another evaluated path (`tboth<int, Agg>()`) answers `Decays`;
/// (2) C++26 child-lambda discovery in `constexpr` range-for init declarations
/// (`DisallowedHolder`) and generic lambdas in non-`constexpr` range-for init
/// declarations and structured-binding condition declarations (exact `Deferred`).
#[allow(
    clippy::too_many_lines,
    reason = "pins lone vs shared parenthesized aggregate forms and generic-lambda Deferred forms"
)]
#[test]
fn paren_aggr_lone_vs_shared_and_range_for_generic_lambda_deferred() {
    let paren_src = r"
#define S(x) #x
int rep(const char *p, int x) { return p[0] + x; }
struct Agg { int x; };
void f1() { (void)Agg(rep(S(lone), 1)); }
void f2() { Agg v(rep(S(var), 1)); (void)v; }
template <class... Ts> void tone() { ((void)Ts(rep(S(tone), 1)), ...); }
template <class... Ts> void tboth() { ((void)Ts(rep(S(tboth), 1)), ...); }
template <class T> void tdep() { (void)Agg(rep(S(tdep), 1)); }
void run() { tone<Agg>(); tboth<int, Agg>(); tdep<int>(); }
";
    let gen_src = r"
namespace wp5527_dummy {}
#define S(x) #x
int rep2(int, const char *p) { return p[0]; }
struct Fn { template <class L> Fn(L) {} explicit operator bool() const { return true; } };
struct CFn { template <class L> constexpr CFn(L) {} constexpr explicit operator bool() const { return true; } };
struct P { Fn a; int b; explicit operator bool() const { return true; } };
int r[1]{};
void rf_ce() { for (constexpr CFn g = []{ (void)sizeof(S(x_ce)); }; int e : r) { (void)g; (void)e; } }
void rf_gen() { for (Fn g = [](auto a){ (void)rep2(a, S(x_rf_gen)); }; int e : r) { (void)g; (void)e; } }
void wh_sb_gen() { while (auto [a, b] = P{[](auto z){ (void)rep2(z, S(x_wh_gen)); }, 1}) { (void)a; (void)b; break; } }
";

    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            let ctx = format!("compat {compat} keys {keys}");
            parse_pinned(paren_src, compat, keys, |fe, session| {
                for (needle, fn_name, expected_holders) in [
                    (
                        "lone",
                        "f1",
                        snap(
                            &[("f1()", StringizedKind::Unknown)],
                            true,
                            None,
                            StringizedKind::Unknown,
                        ),
                    ),
                    (
                        "var",
                        "f2",
                        snap(
                            &[("f2()", StringizedKind::Unknown)],
                            true,
                            None,
                            StringizedKind::Unknown,
                        ),
                    ),
                ] {
                    let lit = find_macro_literal_eq(fe.ast, needle);
                    let loc = first_macro_loc(fe.ast, lit);
                    let f = find_fn_decls(fe.ast, fn_name)[0];
                    assert_eq!(
                        stringized_literal_kind(session, loc),
                        StringizedKind::Unknown,
                        "{ctx} {needle}: kind(loc)"
                    );
                    assert_eq!(
                        stringized_literal_kind_in(session, f, lit),
                        StringizedKind::Unknown,
                        "{ctx} {needle}: kind_in"
                    );
                    let by_id = stringized_literal_holders(session, lit);
                    let by_loc = stringized_literal_holders_at(session, loc);
                    assert_eq!(by_id, by_loc, "{ctx} {needle}: holders_at");
                    assert_eq!(
                        holders_snap(fe.ast, &by_id),
                        expected_holders,
                        "{ctx} {needle}: holders"
                    );
                }

                assert_all_queries_pack(
                    fe,
                    session,
                    "tone",
                    "tone",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &snap(
                        &[
                            ("tone() [pattern]", StringizedKind::Unknown),
                            ("tone<Agg>()", StringizedKind::Unknown),
                        ],
                        true,
                        None,
                        StringizedKind::Unknown,
                    ),
                    &format!("{ctx} tone"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "tdep",
                    "tdep",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &snap(
                        &[
                            ("tdep() [pattern]", StringizedKind::Unknown),
                            ("tdep<int>()", StringizedKind::Unknown),
                        ],
                        true,
                        None,
                        StringizedKind::Unknown,
                    ),
                    &format!("{ctx} tdep"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "tboth",
                    "tboth",
                    StringizedKind::Unknown,
                    StringizedKind::Decays,
                    &snap(
                        &[
                            ("tboth() [pattern]", StringizedKind::Unknown),
                            ("tboth<int, Agg>()", StringizedKind::Decays),
                        ],
                        true,
                        None,
                        StringizedKind::Unknown,
                    ),
                    &format!("{ctx} tboth"),
                );
            });

            let scratch = Scratch::new();
            let path = scratch.write("gen.cpp", gen_src);
            let args = [
                "-std=c++26".to_owned(),
                "-fsyntax-only".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                path.to_str().unwrap().to_owned(),
            ];
            let mut opts = options();
            opts.written_ref_keys = keys;
            let report = run_front_end("kiln++", &args, opts, |fe| {
                let opening = ns(fe.ast, &["wp5527_dummy"]);
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening],
                    fe.ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap();
                super::assert_all_holders_agree_with_kind_in(fe.ast, &session, &ctx);

                let lit_ce = find_macro_literal_eq(fe.ast, "x_ce");
                let loc_ce = first_macro_loc(fe.ast, lit_ce);
                assert_eq!(
                    stringized_literal_kind(&session, loc_ce),
                    StringizedKind::Unknown,
                    "{ctx} x_ce: kind(loc)"
                );
                let by_id_ce = stringized_literal_holders(&session, lit_ce);
                assert_eq!(
                    by_id_ce,
                    stringized_literal_holders_at(&session, loc_ce),
                    "{ctx} x_ce: holders_at"
                );
                assert_eq!(
                    holders_snap(fe.ast, &by_id_ce),
                    snap(
                        &[],
                        false,
                        Some(HoldersInexactReason::DisallowedHolder),
                        StringizedKind::Unknown,
                    ),
                    "{ctx} x_ce: holders"
                );

                for (needle, holder_key) in [
                    (
                        "x_rf_gen",
                        "rf_gen()::(lambda)::operator()(type-parameter-0-0) const [pattern]",
                    ),
                    (
                        "x_wh_gen",
                        "wh_sb_gen()::(lambda)::operator()(type-parameter-0-0) const [pattern]",
                    ),
                ] {
                    let lit = find_macro_literal_eq(fe.ast, needle);
                    let loc = first_macro_loc(fe.ast, lit);
                    assert_eq!(
                        stringized_literal_kind(&session, loc),
                        StringizedKind::Unknown,
                        "{ctx} {needle}: kind(loc)"
                    );
                    let by_id = stringized_literal_holders(&session, lit);
                    assert_eq!(
                        by_id,
                        stringized_literal_holders_at(&session, loc),
                        "{ctx} {needle}: holders_at"
                    );
                    assert_eq!(
                        holders_snap(fe.ast, &by_id),
                        snap(
                            &[(holder_key, StringizedKind::Deferred)],
                            true,
                            None,
                            StringizedKind::Deferred,
                        ),
                        "{ctx} {needle}: holders"
                    );
                    assert_eq!(
                        stringized_literal_kind_in(&session, by_id.holders[0].holder, lit),
                        StringizedKind::Deferred,
                        "{ctx} {needle}: kind_in"
                    );
                }
            })
            .unwrap();
            assert_eq!(report.errors, 0, "{ctx}: {:?}", report.first_error);
        }
    }
}

/// Pins the closed child-lambda discovery set and range-for range-initializer
/// `NonBodyOccurrence` behavior across `-fclang-compat=19` and `22` (keys off
/// and on):
/// - `d1`..`d9` + `ok` (parenthesized aggregates, `std::initializer_list`,
///   `if constexpr`, `try` block, generic lambda with non-dependent call,
///   braced aggregate control, and range-for range initializer `for (char c : S(range))`);
/// - every statement position entered by `statements_for_holder` vs its
///   non-entered neighbours (`if consteval`, `catch`, label, attributed stmt,
///   range-for body, `constexpr` local);
/// - every expression form entered by `find_lambdas_in_expr` vs non-entered
///   neighbours (`CXXNewExpr`, `CXXFoldExpr`, `StmtExpr`, unevaluated operand,
///   default argument, and `InitListExpr` / indirect call in bare `ExprStmt`).
#[allow(
    clippy::too_many_lines,
    reason = "pins closed child-lambda discovery forms, neighbours, and range-init NonBodyOccurrence"
)]
#[test]
fn child_lambda_discovery_closed_list_and_range_init_non_body() {
    enum Want {
        ExactLam(StringizedKind),
        Inexact(HoldersInexactReason),
    }
    let src = r"
namespace wp5527_dummy {}
namespace std {
template <class T> class initializer_list {
    const T *b;
    unsigned long n;
public:
    constexpr initializer_list() : b(nullptr), n(0) {}
};
}
#define S(x) #x
struct Fn {
    int v = 0;
    Fn() = default;
    Fn(int) {}
    template <class L> Fn(L) {}
    explicit operator bool() const { return true; }
};
struct CFn { template <class L> constexpr CFn(L) {} constexpr explicit operator bool() const { return true; } };
struct P { Fn a; int b; explicit operator bool() const { return true; } };
struct IL { IL(std::initializer_list<Fn>) {} };
struct Box {
    template <class L> Fn operator+(L l) const { return Fn(l); }
    template <class L> Fn take(L l) const { return Fn(l); }
};
template <class L> Fn id_fn(L l) { return Fn(l); }
int r[1]{};
int rep(const char *p, int x) { return p[0] + x; }
int sink_fp(void (*fp)()) { return fp != nullptr; }

// Reviewer d1..d9 + ok
void d1() { for (P p([]{ (void)sizeof(S(d1)); }, 1); int e : r) { (void)p; (void)e; } }
void d2() { for (auto [a, b] = P([]{ (void)sizeof(S(d2)); }, 1); int e : r) { (void)a; (void)b; (void)e; } }
void d3() { for (IL v{[]{ (void)sizeof(S(d3)); }}; int e : r) { (void)v; (void)e; } }
void d4() { for ((void)P([]{ (void)sizeof(S(d4)); }, 1); int e : r) { (void)e; } }
void d5() { if (auto [a, b] = P([]{ (void)sizeof(S(d5)); }, 1)) { (void)a; (void)b; } }
void d6() { if constexpr (CFn g = []{ (void)sizeof(S(d6)); }) { (void)g; } }
void d7() { try { if (auto [a, b] = P{[]{ (void)sizeof(S(d7)); }, 1}) { (void)a; (void)b; } } catch (...) {} }
void d8() { for (Fn g = [](auto a){ (void)a; (void)rep(S(d8), 1); }; int e : r) { (void)g; (void)e; } }
void d9() { for (char c : S(range)) { (void)c; } }
void ok() { for (P p{[]{ (void)sizeof(S(ok)); }, 1}; int e : r) { (void)p; (void)e; } }

// Entered statement positions
Fn st_ret() { return Fn([]{ (void)sizeof(S(st_ret)); }); }
void st_expr() { (void)[]{ (void)sizeof(S(st_expr)); }; }
void st_if_parts(bool c) {
    if (Fn a = []{ (void)sizeof(S(st_if_init)); }; c) {
        (void)a;
        Fn b = []{ (void)sizeof(S(st_if_then)); }; (void)b;
    } else {
        Fn d = []{ (void)sizeof(S(st_if_else)); }; (void)d;
    }
    if (Fn([]{ (void)sizeof(S(st_if_cond)); })) {}
}
void st_switch_case_default(int x) {
    switch (Fn a = []{ (void)sizeof(S(st_sw_init)); }; x) {
    case 0: { Fn b = []{ (void)sizeof(S(st_case)); }; (void)b; break; }
    default: { Fn c = []{ (void)sizeof(S(st_default)); }; (void)c; break; }
    }
}
void st_loops() {
    while (Fn([]{ (void)sizeof(S(st_wh_cond)); })) { Fn b = []{ (void)sizeof(S(st_wh_body)); }; (void)b; break; }
    for (Fn a = []{ (void)sizeof(S(st_for_init)); };
         Fn([]{ (void)sizeof(S(st_for_cond)); });
         (void)Fn([]{ (void)sizeof(S(st_for_inc)); })) {
        (void)a;
        Fn b = []{ (void)sizeof(S(st_for_body)); }; (void)b;
        break;
    }
    do { Fn b = []{ (void)sizeof(S(st_do_body)); }; (void)b; } while (false);
}

// Non-entered statement neighbours (DisallowedHolder)
void st_if_consteval() { if consteval { Fn g = []{ (void)sizeof(S(nb_consteval)); }; (void)g; } }
void st_catch() { try {} catch (...) { Fn g = []{ (void)sizeof(S(nb_catch)); }; (void)g; } }
void st_label() { lbl: Fn g = []{ (void)sizeof(S(nb_label)); }; (void)g; }
void st_attr() { [[likely]] { Fn g = []{ (void)sizeof(S(nb_attr)); }; (void)g; } }
void st_ce_local() { constexpr CFn g = []{ (void)sizeof(S(nb_ce_local)); }; (void)g; }

// Entered expression forms in lambda_roots (`find_lambdas_in_expr`)
void ex_forms(bool c) {
    auto cap = [x = []{ (void)sizeof(S(ex_cap)); }]{ (void)x; }; (void)cap;
    Fn par = ([]{ (void)sizeof(S(ex_paren)); }); (void)par;
    int un = sink_fp(+[]{ (void)sizeof(S(ex_unary)); }); (void)un;
    Fn bin = (0, []{ (void)sizeof(S(ex_binary)); }); (void)bin;
    Fn cond = (c ? Fn([]{ (void)sizeof(S(ex_cond)); }) : Fn(0)); (void)cond;
    Fn ccast = (Fn)[]{ (void)sizeof(S(ex_ccast)); }; (void)ccast;
    Fn scast = static_cast<Fn>([]{ (void)sizeof(S(ex_scast)); }); (void)scast;
    Fn fcast = Fn([]{ (void)sizeof(S(ex_fcast)); }); (void)fcast;
    Fn call = id_fn([]{ (void)sizeof(S(ex_call)); }); (void)call;
    Fn op = Box{} + []{ (void)sizeof(S(ex_op)); }; (void)op;
    Fn mem = Box{}.take([]{ (void)sizeof(S(ex_mem)); }); (void)mem;
}
template <class T> void ex_dep(T t) {
    Fn u = T([]{ (void)sizeof(S(ex_unres)); }); (void)u;
    Fn dm = t.take([]{ (void)sizeof(S(ex_depmem)); }); (void)dm;
}

// Non-entered expression neighbours (DisallowedHolder)
void nb_new() { Fn *g = new Fn([]{ (void)sizeof(S(nb_new)); }); (void)g; }
template <class... Ts> void nb_fold(Ts... ts) { int x = (0 + ... + (ts + Fn([]{ (void)sizeof(S(nb_fold)); }).v)); (void)x; }
void nb_stmtexpr() { Fn g = ({ []{ (void)sizeof(S(nb_stmtexpr)); }; }); (void)g; }
void nb_uneval() { (void)sizeof([]{ (void)sizeof(S(nb_uneval)); }); }
void nb_defarg(Fn g = []{ (void)sizeof(S(nb_defarg)); }) { (void)g; }
void nb_expr_initlist() { (void)P{[]{ (void)sizeof(S(nb_expr_il)); }, 1}; }
void nb_expr_indcall(int (*fp)(void (*)())) { (void)fp(+[]{ (void)sizeof(S(nb_expr_ind)); }); }
";

    let checks: &[(&str, Want)] = &[
        // Reviewer d1..d9 + ok
        ("d1", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("d2", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("d3", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("d4", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("d5", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("d6", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("d7", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("d8", Want::ExactLam(StringizedKind::Unknown)),
        ("range", Want::Inexact(HoldersInexactReason::NonBodyOccurrence)),
        ("ok", Want::ExactLam(StringizedKind::LengthObserved)),
        // Entered statement positions
        ("st_ret", Want::ExactLam(StringizedKind::LengthObserved)),
        ("st_expr", Want::ExactLam(StringizedKind::LengthObserved)),
        ("st_if_init", Want::ExactLam(StringizedKind::LengthObserved)),
        ("st_if_then", Want::ExactLam(StringizedKind::LengthObserved)),
        ("st_if_else", Want::ExactLam(StringizedKind::LengthObserved)),
        ("st_if_cond", Want::ExactLam(StringizedKind::LengthObserved)),
        ("st_sw_init", Want::ExactLam(StringizedKind::LengthObserved)),
        ("st_case", Want::ExactLam(StringizedKind::LengthObserved)),
        ("st_default", Want::ExactLam(StringizedKind::LengthObserved)),
        ("st_wh_cond", Want::ExactLam(StringizedKind::LengthObserved)),
        ("st_wh_body", Want::ExactLam(StringizedKind::LengthObserved)),
        ("st_for_init", Want::ExactLam(StringizedKind::LengthObserved)),
        ("st_for_cond", Want::ExactLam(StringizedKind::LengthObserved)),
        ("st_for_inc", Want::ExactLam(StringizedKind::LengthObserved)),
        ("st_for_body", Want::ExactLam(StringizedKind::LengthObserved)),
        ("st_do_body", Want::ExactLam(StringizedKind::LengthObserved)),
        // Non-entered statement neighbours
        ("nb_consteval", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("nb_catch", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("nb_label", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("nb_attr", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("nb_ce_local", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        // Entered expression forms
        ("ex_cap", Want::ExactLam(StringizedKind::LengthObserved)),
        ("ex_paren", Want::ExactLam(StringizedKind::LengthObserved)),
        ("ex_unary", Want::ExactLam(StringizedKind::LengthObserved)),
        ("ex_binary", Want::ExactLam(StringizedKind::LengthObserved)),
        ("ex_cond", Want::ExactLam(StringizedKind::LengthObserved)),
        ("ex_ccast", Want::ExactLam(StringizedKind::LengthObserved)),
        ("ex_scast", Want::ExactLam(StringizedKind::LengthObserved)),
        ("ex_fcast", Want::ExactLam(StringizedKind::LengthObserved)),
        ("ex_call", Want::ExactLam(StringizedKind::LengthObserved)),
        ("ex_op", Want::ExactLam(StringizedKind::LengthObserved)),
        ("ex_mem", Want::ExactLam(StringizedKind::LengthObserved)),
        ("ex_unres", Want::ExactLam(StringizedKind::LengthObserved)),
        ("ex_depmem", Want::ExactLam(StringizedKind::LengthObserved)),
        // Non-entered expression neighbours
        ("nb_new", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("nb_fold", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("nb_stmtexpr", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("nb_uneval", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("nb_defarg", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("nb_expr_il", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
        ("nb_expr_ind", Want::Inexact(HoldersInexactReason::DisallowedHolder)),
    ];

    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            let ctx = format!("compat {compat} keys {keys}");
            let scratch = Scratch::new();
            let path = scratch.write("closed_list.cpp", src);
            let args = [
                "-std=c++26".to_owned(),
                "-fsyntax-only".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                path.to_str().unwrap().to_owned(),
            ];
            let mut opts = options();
            opts.written_ref_keys = keys;
            let report = run_front_end("kiln++", &args, opts, |fe| {
                let opening = ns(fe.ast, &["wp5527_dummy"]);
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening],
                    fe.ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap();
                super::assert_all_holders_agree_with_kind_in(fe.ast, &session, &ctx);

                for &(needle, ref want) in checks {
                    let lit = find_macro_literal_eq(fe.ast, needle);
                    let loc = first_macro_loc(fe.ast, lit);
                    let by_id = stringized_literal_holders(&session, lit);
                    let by_loc = stringized_literal_holders_at(&session, loc);
                    assert_eq!(by_id, by_loc, "{ctx} {needle}: holders vs holders_at");
                    assert_eq!(
                        stringized_literal_kind(&session, loc),
                        StringizedKind::Unknown,
                        "{ctx} {needle}: kind(loc)"
                    );
                    match *want {
                        Want::ExactLam(kind) => {
                            assert!(by_id.exact, "{ctx} {needle}: expected exact, got {by_id:?}");
                            assert_eq!(
                                by_id.inexact_reason, None,
                                "{ctx} {needle}: inexact_reason"
                            );
                            assert_eq!(by_id.verdict, kind, "{ctx} {needle}: verdict");
                            assert_eq!(by_id.holders.len(), 1, "{ctx} {needle}: 1 lambda holder");
                            assert_eq!(by_id.holders[0].kind, kind, "{ctx} {needle}: holder kind");
                            assert!(
                                fe.ast.call_op_lambda(by_id.holders[0].holder).is_some(),
                                "{ctx} {needle}: holder must be lambda call_op"
                            );
                            assert_eq!(
                                stringized_literal_kind_in(&session, by_id.holders[0].holder, lit),
                                kind,
                                "{ctx} {needle}: kind_in"
                            );
                        }
                        Want::Inexact(reason) => {
                            assert_eq!(
                                by_id,
                                StringizedHolders {
                                    holders: Vec::new(),
                                    exact: false,
                                    inexact_reason: Some(reason),
                                    verdict: StringizedKind::Unknown,
                                },
                                "{ctx} {needle}: whole StringizedHolders equality"
                            );
                        }
                    }
                }
            })
            .unwrap();
            assert_eq!(report.errors, 0, "{ctx}: {:?}", report.first_error);
        }
    }
}
