//! WP-5527. Total path-coverage proof for stringized-literal holders
//! (`stringized_literal_holders`, `stringized_literal_holders_at`,
//! `stringized_literal_kind_in`, `stringized_literal_kind`, and
//! `stringized_argument_certificate`) ([cpp.stringize], [temp.dep.expr],
//! [conv.array], [over.match]).
//!
//! Reduced from real code.

use kiln_ast::decl::{DeclKind, TemplLinkKind};
use kiln_ast::dump::AstNames;
use kiln_ast::expr::ExprKind;
use kiln_ast::{Ast, DeclId, ExprId};
use kiln_driver::front_end::{FrontEnd, run_front_end};
use kiln_driver::{
    HoldersInexactReason, LandingReason, RequalReason, StringizedHolder, StringizedHolders,
    StringizedKind, stringized_argument_certificate, stringized_literal_holders,
    stringized_literal_holders_at, stringized_literal_kind, stringized_literal_kind_in,
};
use kiln_source::Loc;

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

fn parse_pinned<T: Send>(
    src: &str,
    compat: u8,
    keys: bool,
    check: impl FnOnce(&FrontEnd<'_, '_>, &RequalSession<'_, '_>) -> T + Send,
) -> T {
    let full = format!("namespace wp5527_dummy {{}}\n{src}");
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
        check(fe, &session)
    })
    .unwrap();
    assert_eq!(report.errors, 0, "compat {compat} keys {keys}: {:?}\n{full}", report.first_error);
    report.value.expect("no translation unit")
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

/// Pins the four observed multi-occurrence pack-expansion programs, both orders
/// of `pack_paren` (shared non-dependent `ParenExpr`), and `pack_shared_call`
/// (shared non-dependent `CallExpr` whose only literal edge is `rep`'s argument
/// -> `Decays` in both `_kind_in` and `holders`).
#[allow(
    clippy::too_many_lines,
    reason = "pins six core pack-expansion shapes and certificate across compat 19 & 22"
)]
#[test]
fn four_observed_pack_programs_paren_and_shared_call() {
    let src = r"
namespace detail { int vq = 1; }
int rep(const char *p, int x) { return p[0] + x; }
struct OkCtor { OkCtor(const char *p) { (void)p; } };
struct OkCtorQ { OkCtorQ(const char *p, int x) { (void)p; (void)x; } };
struct BadAggr { const char (&r)[2]; };
struct BadAggrQ { const char (&r)[11]; int x; };
struct BadAggrInt { int x; };
struct InnerArr { InnerArr(const char (&)[2]) {} };
struct OuterBare { OuterBare(InnerArr) {} };
using ArrRef = const char (&)[2];
using Ptr = const char *;
#define S(x) #x
#define SQ(x) #x, x

template <class... Ts> void pack_aggr() { ((void)Ts(S(v)), ...); }
template <class... Ts> void pack_aggr_q() { ((void)Ts(SQ(detail::vq)), ...); }
template <class... Ts> void pack_arr_ref() { ((void)Ts(S(a)), ...); }
template <class... Ts> void pack_bare_ctor() { ((void)Ts(S(f)), ...); }
template <class... Ts> void pack_ptr() { ((void)Ts(S(b)), ...); }
template <class... Ts> void pack_paren_ab() { ((void)Ts((S(p))), ...); }
template <class... Ts> void pack_paren_ba() { ((void)Ts((S(q))), ...); }
template <class... Ts> void pack_shared_call() { ((void)Ts(rep(S(c), 1)), ...); }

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
            ("pack_arr_ref<OkCtor, const char (&)[2]>()", StringizedKind::Unknown),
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
            ("pack_paren_ab<OkCtor, const char (&)[2]>()", StringizedKind::Unknown),
        ],
        true,
        None,
        StringizedKind::Unknown,
    );
    let exp_paren_ba = snap(
        &[
            ("pack_paren_ba() [pattern]", StringizedKind::Unknown),
            ("pack_paren_ba<const char (&)[2], OkCtor>()", StringizedKind::Unknown),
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
                    "v",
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
                    "a",
                    "pack_arr_ref",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &exp_arr_ref,
                    &format!("{ctx} pack_arr_ref"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "f",
                    "pack_bare_ctor",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &exp_bare_ctor,
                    &format!("{ctx} pack_bare_ctor"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "b",
                    "pack_ptr",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &exp_ptr,
                    &format!("{ctx} pack_ptr"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "p",
                    "pack_paren_ab",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &exp_paren_ab,
                    &format!("{ctx} pack_paren_ab"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "q",
                    "pack_paren_ba",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &exp_paren_ba,
                    &format!("{ctx} pack_paren_ba"),
                );
                assert_all_queries_pack(
                    fe,
                    session,
                    "c",
                    "pack_shared_call",
                    StringizedKind::Unknown,
                    StringizedKind::Decays,
                    &exp_shared_call,
                    &format!("{ctx} pack_shared_call"),
                );

                // Verify `stringized_argument_certificate` on `SQ(detail::vq)` refuses.
                let row = fe
                    .ast
                    .written_refs
                    .iter()
                    .find_map(|(id, r)| {
                        (r.role == RefRole::Expr && !r.range.lo.is_file()).then_some(id)
                    })
                    .expect("detail::vq written ref");
                let target = session.projected_ref_owner(row).expect("detail::vq owner");
                let cert = stringized_argument_certificate(session, row, 1, target, false).unwrap();
                assert_eq!(
                    cert.admissible(),
                    Err(RequalReason::Landing(LandingReason::StringizedUnknown)),
                    "{ctx}: certificate must refuse pack_aggr_q"
                );
            });
        }
    }
}

/// Pins every additional stop site from the audit: pair-vs-node classifier
/// discrimination (`BadVol(const char*, const volatile char (&)[2])`), lambda /
/// function pointer / surrogate callees, decayed member calls, list and
/// `std::initializer_list` constructors, C-style and `static_cast` casts, fold
/// expressions over `,` and `+`, and `new Ts(S(x))`.
#[allow(
    clippy::too_many_lines,
    reason = "pins all additional stop-site shapes across compat 19 & 22"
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
struct OkTwo { OkTwo(const char *p, const char *q) { (void)p; (void)q; } };
struct BadVol { BadVol(const char *p, const volatile char (&r)[2]) { (void)p; (void)r; } };
struct OkAdd { int v; OkAdd(const char *p) : v(p[0]) {} };
struct BadAdd { const char (&r)[2]; int v; };
struct OkFunctor { int operator()(const char *p) const { return p[0]; } };
void fn_ptr_obs(const char (&r)[2]) { (void)r; }
struct SurrogateObs {
    using F = void (*)(const char (&)[2]);
    operator F() const { return fn_ptr_obs; }
};
struct MemDec { int m(const char *p) const { return p[0]; } };
struct ListCtor { ListCtor(const char (&r)[2]) { (void)r; } };
struct InitListCtor { InitListCtor(std::initializer_list<const char *> xs) { (void)xs; } };
struct OkCtor { OkCtor(const char *p) { (void)p; } };
using ArrRef = const char (&)[2];
using Ptr = const char *;
#define S(x) #x

// Classifier pair (N, lit) vs node-only: BadVol classifies S(k) (arg 0) but
// NOT S(g) (arg 1 binds const volatile char (&)[2] via NoOp cast).
template <class... Ts> void pack_pair() { ((void)Ts(S(k), S(g)), ...); }
// Fold over `+` (arithmetic fold, not comma fold).
template <class... Ts> int pack_plus_fold() { return (0 + ... + Ts(S(h)).v); }
// Lambda / function pointer / surrogate callees.
template <class... Fs> void pack_callees(Fs... fs) { ((void)fs(S(i)), ...); }
template <class... Fs> void pack_fnptr_surrogate(Fs... fs) { ((void)fs(S(r)), ...); }
// Member call with decayed literal.
template <class... Ms> void pack_member_dec(Ms... ms) { ((void)ms.m(S(j)), ...); }
// List and std::initializer_list constructors.
template <class... Ts> void pack_list_ctors() { ((void)Ts{S(l)}, ...); }
// C-style cast and static_cast.
template <class... Ts> void pack_cstyle() { ((void)(Ts)S(m), ...); }
template <class... Ts> void pack_static_cast() { ((void)static_cast<Ts>(S(n)), ...); }
// `new Ts(S(o))`.
template <class... Ts> void pack_new() { ((void)new Ts(S(o)), ...); }

void run_stops() {
    pack_pair<OkTwo, BadVol>();
    (void)pack_plus_fold<OkAdd, BadAdd>();
    auto lam = [](const char (&r)[2]) { (void)r; };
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
                    "g",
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
                    "h",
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
                // `lam` binds `const char (&)[2]` via `CXXOperatorCallExpr` -> `Bound` (`LengthObserved` wins).
                assert_all_queries_pack(
                    fe,
                    session,
                    "i",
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
                                "pack_callees<OkFunctor, void (*)(const char (&)[2]), run_stops()::(lambda), SurrogateObs>(OkFunctor, void (*)(const char (&)[2]), run_stops()::(lambda), SurrogateObs)",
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
                    "r",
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
                                "pack_fnptr_surrogate<OkFunctor, void (*)(const char (&)[2]), SurrogateObs>(OkFunctor, void (*)(const char (&)[2]), SurrogateObs)",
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
                    "j",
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
                    "l",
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
                    "m",
                    "pack_cstyle",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &snap(
                        &[
                            ("pack_cstyle() [pattern]", StringizedKind::Unknown),
                            ("pack_cstyle<OkCtor, const char (&)[2]>()", StringizedKind::Unknown),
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
                    "n",
                    "pack_static_cast",
                    StringizedKind::Unknown,
                    StringizedKind::Unknown,
                    &snap(
                        &[
                            ("pack_static_cast() [pattern]", StringizedKind::Unknown),
                            (
                                "pack_static_cast<OkCtor, const char (&)[2]>()",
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
                    "o",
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
                let ord_target = session.projected_ref_owner(ord_ref).unwrap();
                let ord_cert =
                    stringized_argument_certificate(session, ord_ref, 1, ord_target, false)
                        .unwrap();
                assert_eq!(
                    ord_cert.admissible(),
                    Ok(()),
                    "{ctx}: ord_decays certificate must accept"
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
                let twice_target = session.projected_ref_owner(twice_ref).unwrap();
                let twice_cert =
                    stringized_argument_certificate(session, twice_ref, 1, twice_target, false)
                        .unwrap();
                assert_eq!(
                    twice_cert.admissible(),
                    Err(RequalReason::Landing(LandingReason::StringizedUnknown)),
                    "{ctx}: TWICE_STR certificate must refuse across all landings"
                );
            });
        }
    }
}

/// Agreement invariant: on every reachable macro `StringLiteral` across
/// representative WP-5518, WP-5520-style, and WP-5527 programs, every holder
/// `h` listed by `stringized_literal_holders` agrees identically with
/// `stringized_literal_kind_in(session, h.holder, lit)`.
#[allow(
    clippy::too_many_lines,
    reason = "checks agreement across all wp5518, wp5520-style, and wp5527 shapes"
)]
#[test]
fn holders_kind_agrees_with_kind_in_across_all_programs() {
    let programs: &[(&str, &str)] = &[
        (
            "wp5518_ordinary_and_templates",
            r#"
namespace lib { struct S { const char *p; S(const char *q) : p(q) {} }; }
int rep(const char *, int x) { return x; }
int rep_ovl(const char *, int x) { return x; }
template <unsigned long N> int rep_ovl(const char (&)[N], long x) { return int(N) + int(x); }
template <unsigned long N> int rep_arr(const char (&)[N], int x) { return int(N) + x; }
#define ONE(x) rep(#x, x)
#define OVL(x) rep_ovl(#x, x)
#define ARR(x) rep_arr(#x, x)
template <class HE> int hw(lib::S s) { return s.p[0]; }
template <class T> struct P { int run() { return ONE(hw<T>(lib::S("123"))); } };
template <class T> struct PTwin { int run_twin() { return ARR(hw<T>(lib::S("456"))); } };
int ord_fn(int v) { return ONE(v); }
template <class T> int uninst_fn(T v) { return ONE(v); }
template <class T> int two_obs(T v) { return OVL(v); }
template <class T> struct Box {
    int mem(T v) { return ONE(v); }
    template <class U> int mfn(T a, U b) { return ONE(a + b); }
};
int ord_with_glam() {
    auto g = [](auto x) { return ONE(x); };
    auto g2 = [](auto y) { return ARR(y); };
    return g(1) + g2(1);
}
template <class T> int tmpl_with_glam(T a) {
    auto g = [a](auto x) { return ONE(a + x); };
    return g(1);
}
int f_cap() { auto l = [p = ONE(1)] { return p; }; return l(); }
int driver() {
    Box<int> bi; Box<long> bl;
    return P<int>().run() + PTwin<int>().run_twin() + ord_fn(1)
        + two_obs(1) + two_obs(1L) + bi.mem(1) + bl.mem(2L)
        + bi.mfn(1, 2) + bi.mfn(1, 2L) + ord_with_glam() + tmpl_with_glam(1) + f_cap();
}
"#,
        ),
        (
            "wp5520_local_and_functor_shapes",
            r"
int rep(const char *, int x) { return x; }
struct Fun { bool operator()(const char *p, int x) const { return p[0] == x; } };
struct TFun { template <class T> bool operator()(const char *p, const T &x) const { return p[0] == int(x); } };
#define ONE(x) rep(#x, x)
#define CALL_F(f, x) f(#x, x)
int r1_locals(int v) {
    const int a = ONE(v);
    if (const bool ok = CALL_F(Fun{}, v)) { return a + int(ok); }
    if (const bool ok2 = CALL_F(TFun{}, v); ok2) { return a; }
    return a;
}
",
        ),
        (
            "wp5527_pack_and_stops",
            r"
int rep(const char *p, int x) { return p[0] + x; }
struct OkCtor { OkCtor(const char *p) { (void)p; } };
struct BadAggr { const char (&r)[2]; };
struct BadAggrInt { int x; };
struct InnerArr { InnerArr(const char (&)[2]) {} };
struct OuterBare { OuterBare(InnerArr) {} };
struct OkTwo { OkTwo(const char *p, const char *q) { (void)p; (void)q; } };
struct BadVol { BadVol(const char *p, const volatile char (&r)[2]) { (void)p; (void)r; } };
using ArrRef = const char (&)[2];
using Ptr = const char *;
#define S(x) #x
template <class... Ts> void p1() { ((void)Ts(S(v)), ...); }
template <class... Ts> void p2() { ((void)Ts(S(a)), ...); }
template <class... Ts> void p3() { ((void)Ts(S(f)), ...); }
template <class... Ts> void p4() { ((void)Ts(S(b)), ...); }
template <class... Ts> void p5() { ((void)Ts((S(p))), ...); }
template <class... Ts> void p6() { ((void)Ts(rep(S(c), 1)), ...); }
template <class... Ts> void p7() { ((void)Ts(S(k), S(g)), ...); }
void run_all() {
    p1<OkCtor, BadAggr>();
    p2<OkCtor, ArrRef>();
    p3<OkCtor, OuterBare>();
    p4<OkCtor, Ptr>();
    p5<OkCtor, ArrRef>();
    p6<int, BadAggrInt>();
    p7<OkTwo, BadVol>();
}
",
        ),
    ];

    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            for &(label, src) in programs {
                parse_pinned(src, compat, keys, |fe, session| {
                    let names = AstNames::new(fe.ast);
                    let reachable = fe.ast.reachable_exprs();
                    let mut checked = 0usize;
                    for (idx, &is_reach) in
                        reachable.iter().enumerate().take(fe.ast.exprs.len() + 1).skip(1)
                    {
                        if !is_reach {
                            continue;
                        }
                        let lit = ExprId::new(u32::try_from(idx).unwrap());
                        if fe.ast.exprs.get(lit).kind() != ExprKind::StringLiteral
                            || !fe.ast.string_token_locs(lit).any(|l| !l.is_file())
                        {
                            continue;
                        }
                        let res = stringized_literal_holders(session, lit);
                        for h in &res.holders {
                            let kind_in = stringized_literal_kind_in(session, h.holder, lit);
                            assert_eq!(
                                h.kind,
                                kind_in,
                                "{label} compat {compat} keys {keys}: holder {} ({:?}) disagrees on {lit:?}",
                                names.decl_key(h.holder),
                                h.holder,
                            );
                            checked += 1;
                        }
                    }
                    assert!(checked > 0, "{label}: expected at least one checked holder");
                });
            }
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
                        let target = session.projected_ref_owner(row).unwrap();
                        let cert = stringized_argument_certificate(&session, row, 0, target, false)
                            .unwrap();
                        assert_eq!(cert.admissible(), Ok(()), "{ctx}: certificate admissible");
                        assert_eq!(cert.landings.len(), 2, "{ctx}: 2 landings");
                        assert_eq!(
                            cert.landings[0].stringized_kind,
                            Some(StringizedKind::Decays),
                            "{ctx}: stringized landing kind"
                        );
                        assert_eq!(cert.landings[0].verdict, Ok(()), "{ctx}: landing 0 verdict");
                        assert_eq!(cert.landings[1].row, Some(row), "{ctx}: landing 1 row");
                        assert_eq!(cert.landings[1].verdict, Ok(()), "{ctx}: landing 1 verdict");
                    }
                })
                .unwrap();
                assert_eq!(report.errors, 0, "{ctx}: parse errors: {:?}", report.first_error);
            }
        }
    }
}

/// Pins child-lambda discovery for `switch`/`while`/`for` condition
/// declarations, C++26 structured-binding condition declarations (matching
/// their `DeclStmt` twins), and C++20 range-for init-statements (child-lambda
/// discovery only, with no R1 `Decays` root added for range-for) at both
/// `-fclang-compat=19` and `22` across all stringized-literal queries.
#[allow(
    clippy::too_many_lines,
    reason = "pins switch/while/for cond-vars, C++26 structured-binding cond-var, and range-for init"
)]
#[test]
fn condition_declaration_and_range_for_lambda_discovery() {
    let header = r"
namespace detail { int get(int); }
bool check(const char*, int);
struct Fn { template <class L> Fn(L) {} explicit operator bool() const { return true; } };
struct FnI { template <class L> FnI(L) {} operator int() const { return 0; } };
struct P { Fn a; int b; explicit operator bool() const { return true; } };
";
    let cases: &[(&str, &str, &str, StringizedKind, bool)] = &[
        (
            "switch_cond_var_sizeof",
            "-std=c++17",
            "switch (FnI g = [&]{ (void)sizeof(#v); }) { default: break; }",
            StringizedKind::LengthObserved,
            true,
        ),
        (
            "switch_cond_var_call",
            "-std=c++17",
            "switch (FnI g = [&]{ (void)check(#v, 1); }) { default: break; }",
            StringizedKind::Unknown,
            true,
        ),
        (
            "while_cond_var_sizeof",
            "-std=c++17",
            "while (Fn g = [&]{ (void)sizeof(#v); }) { (void)g; break; }",
            StringizedKind::LengthObserved,
            true,
        ),
        (
            "while_cond_var_call",
            "-std=c++17",
            "while (Fn g = [&]{ (void)check(#v, 1); }) { (void)g; break; }",
            StringizedKind::Unknown,
            true,
        ),
        (
            "for_cond_var_sizeof",
            "-std=c++17",
            "for (; Fn g = [&]{ (void)sizeof(#v); };) { (void)g; break; }",
            StringizedKind::LengthObserved,
            true,
        ),
        (
            "for_cond_var_call",
            "-std=c++17",
            "for (; Fn g = [&]{ (void)check(#v, 1); };) { (void)g; break; }",
            StringizedKind::Unknown,
            true,
        ),
        (
            "cxx26_struct_bind_cond_sizeof",
            "-std=c++26",
            "if (auto [a, b] = P{[&]{ (void)sizeof(#v); }, 1}) { (void)a; (void)b; }",
            StringizedKind::LengthObserved,
            true,
        ),
        (
            "cxx26_struct_bind_decl_twin_sizeof",
            "-std=c++26",
            "auto [a, b] = P{[&]{ (void)sizeof(#v); }, 1}; (void)a; (void)b;",
            StringizedKind::LengthObserved,
            true,
        ),
        (
            "cxx26_struct_bind_cond_call",
            "-std=c++26",
            "if (auto [a, b] = P{[&]{ (void)check(#v, 1); }, 1}) { (void)a; (void)b; }",
            StringizedKind::Unknown,
            true,
        ),
        (
            "cxx26_struct_bind_decl_twin_call",
            "-std=c++26",
            "auto [a, b] = P{[&]{ (void)check(#v, 1); }, 1}; (void)a; (void)b;",
            StringizedKind::Unknown,
            true,
        ),
        (
            "range_for_init_lambda_sizeof",
            "-std=c++20",
            "int arr[1]{}; for (Fn g = [&]{ (void)sizeof(#v); }; int e : arr) { (void)g; (void)e; }",
            StringizedKind::LengthObserved,
            true,
        ),
        (
            "range_for_init_lambda_call",
            "-std=c++20",
            "int arr[1]{}; for (Fn g = [&]{ (void)check(#v, 1); }; int e : arr) { (void)g; (void)e; }",
            StringizedKind::Unknown,
            true,
        ),
        (
            "range_for_init_non_lambda_call_stays_unknown",
            "-std=c++20",
            "int arr[1]{}; for (const bool ok = check(#v, 1); int e : arr) { (void)ok; (void)e; }",
            StringizedKind::Unknown,
            false,
        ),
    ];

    for compat in [19u8, 22u8] {
        for &(label, std_flag, repl, want_kind, has_lambda) in cases {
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
                let expected_holder = if has_lambda { lams[0] } else { body_fn };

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
                assert_eq!(
                    got,
                    StringizedHolders {
                        holders: vec![StringizedHolder {
                            holder: expected_holder,
                            kind: want_kind,
                        }],
                        exact: true,
                        inexact_reason: None,
                        verdict: want_kind,
                    },
                    "{ctx}: whole StringizedHolders equality"
                );
            })
            .unwrap();
            assert_eq!(report.errors, 0, "{ctx}: {:?}", report.first_error);
        }
    }
}
