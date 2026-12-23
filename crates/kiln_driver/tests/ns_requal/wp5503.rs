//! WP-5503. Per-owner stringized literal classification (`stringized_literal_kind_in`)
//! and `StringizedKind::Deferred` for template patterns ([cpp.stringize], [temp.dep.expr],
//! [conv.array], [over.match]).

use std::sync::Arc;

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{CastKind, ExprKind};
use kiln_ast::stmt::StmtKind;
use kiln_ast::{Ast, DeclId, ExprId, RawId, StmtId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::front_end::{FrontEnd, run_front_end};
use kiln_driver::{
    Io, SharedWriter, StringizedKind, stringized_literal_kind, stringized_literal_kind_in,
};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::target::Target;
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

use super::{RequalSession, Scratch, ns, options};

const TARGET: &str = "--target=aarch64-unknown-linux-gnu";

fn parse_pinned<T: Send>(
    src: &str,
    compat: u8,
    check: impl FnOnce(&FrontEnd<'_, '_>, &RequalSession<'_, '_>) -> T + Send,
) -> T {
    let full = format!("namespace wp5503_dummy {{}}\n{src}");
    let scratch = Scratch::new();
    let path = scratch.write("probe.cpp", &full);
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        TARGET.to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let report = run_front_end("kiln++", &args, options(), |fe| {
        let opening = ns(fe.ast, &["wp5503_dummy"]);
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
            &format!("wp5503 parse_pinned compat {compat}"),
        );
        check(fe, &session)
    })
    .unwrap();
    assert_eq!(report.errors, 0, "compat {compat}: {:?}\n{full}", report.first_error);
    report.value.expect("no translation unit")
}

fn find_literal_containing(ast: &Ast, needle: &str) -> ExprId {
    let mut found = Vec::new();
    for idx in 1..=ast.exprs.len() {
        let lit = ExprId::new(u32::try_from(idx).unwrap());
        if ast.exprs.get(lit).kind() == ExprKind::StringLiteral {
            let (_, bytes) = ast.strings.get(ast.exprs.string_lit(lit));
            let text = match ast.exprs.string_kind(lit) {
                kiln_ast::expr::StringKind::Wide | kiln_ast::expr::StringKind::Utf32 => bytes
                    .chunks_exact(4)
                    .filter_map(|c| char::from_u32(u32::from_le_bytes([c[0], c[1], c[2], c[3]])))
                    .collect::<String>(),
                _ => String::from_utf8_lossy(bytes).into_owned(),
            };
            if text.contains(needle) {
                found.push(lit);
            }
        }
    }
    assert_eq!(found.len(), 1, "expected 1 StringLiteral containing {needle:?}, got {found:?}");
    found[0]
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
    use kiln_ast::decl::TemplLinkKind;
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

fn split_pattern_and_insts(ast: &Ast, name: &str) -> (DeclId, Vec<DeclId>) {
    let all = find_fn_decls(ast, name);
    let mut pats = Vec::new();
    let mut insts = Vec::new();
    for d in all {
        if is_pattern_fn(ast, d) {
            pats.push(d);
        } else {
            insts.push(d);
        }
    }
    assert_eq!(pats.len(), 1, "expected 1 pattern named {name:?}, got {pats:?}");
    (pats[0], insts)
}

/// Walks every statement and expression inside `body` (including `DeclStmt`,
/// initializers, and nested lambdas) and asserts that NO `ImplicitCastExpr`
/// with `CastKind::ArrayToPointerDecay` wraps `lit` (even through parens).
fn assert_no_decay_of_literal_in_body(ast: &Ast, body: StmtId, lit: ExprId, label: &str) {
    let mut stmt_stack = vec![body];
    let mut expr_stack = Vec::new();
    let mut seen_stmts = std::collections::HashSet::new();
    let mut seen_exprs = std::collections::HashSet::new();

    let push_stmt = |s: StmtId, st: &mut Vec<StmtId>| st.push(s);

    while let Some(s) = stmt_stack.pop() {
        if !seen_stmts.insert(s) {
            continue;
        }
        let stmts = &ast.stmts;
        match stmts.get(s).kind() {
            StmtKind::CompoundStmt => {
                stmt_stack.extend(ast.lists.iter::<StmtId>(stmts.compound_body(s)));
            }
            StmtKind::ExprStmt => expr_stack.push(stmts.expr_stmt_expr(s)),
            StmtKind::ReturnStmt => expr_stack.extend(stmts.return_value(s)),
            StmtKind::IfStmt => {
                let x = stmts.if_data(s);
                stmt_stack.extend(x.init);
                expr_stack.extend(x.cond);
                stmt_stack.extend(x.then);
                stmt_stack.extend(x.els);
            }
            StmtKind::SwitchStmt => {
                let x = stmts.switch_data(s);
                stmt_stack.extend(x.init);
                expr_stack.push(x.cond);
                push_stmt(x.body, &mut stmt_stack);
            }
            StmtKind::CaseStmt => {
                let x = stmts.case_data(s);
                expr_stack.push(x.lhs);
                expr_stack.extend(x.rhs);
                push_stmt(x.sub, &mut stmt_stack);
            }
            StmtKind::DefaultStmt => push_stmt(stmts.default_sub(s), &mut stmt_stack),
            StmtKind::WhileStmt | StmtKind::ForStmt | StmtKind::DoStmt => {
                let x = stmts.loop_data(s);
                stmt_stack.extend(x.init);
                expr_stack.extend(x.cond);
                expr_stack.extend(x.inc);
                stmt_stack.extend(x.body);
            }
            StmtKind::DeclStmt => {
                for d in ast.lists.iter::<DeclId>(stmts.decl_stmt_decls(s)) {
                    if let Some(v) = ast.decls.var(d) {
                        expr_stack.extend(v.init);
                    }
                }
            }
            _ => {}
        }
        while let Some(e) = expr_stack.pop() {
            if !seen_exprs.insert(e) {
                continue;
            }
            let n = ast.exprs.get(e);
            if n.kind() == ExprKind::ImplicitCastExpr
                && ast.exprs.cast_kind(e) == CastKind::ArrayToPointerDecay
            {
                let mut op = ast.exprs.operand(e);
                while ast.exprs.get(op).kind() == ExprKind::ParenExpr {
                    op = ast.exprs.operand(op);
                }
                assert_ne!(
                    op,
                    lit,
                    "{label}: found ArrayToPointerDecay E#{} wrapping bound literal E#{}",
                    e.raw(),
                    lit.raw()
                );
            }
            if n.kind() == ExprKind::LambdaExpr {
                let lam = ast.exprs.lambdas.get(kiln_ast::ids::LambdaId::new(n.a()));
                if let Some(b) = lam.body {
                    stmt_stack.push(b);
                }
            }
            ast.exprs.children_into(e, &ast.lists, &mut expr_stack);
        }
    }
}

#[allow(clippy::too_many_lines)]
#[test]
fn dependent_control_and_twin_per_owner_and_location_unchanged() {
    let dependent = r#"
namespace lib { struct S { const char *p; S(const char *q) : p(q) {} }; }
int rep(const char *, int x) { return x; }
#define ONE(x) rep(#x, x)
template <class HE> int hw(lib::S s) { return s.p[0]; }
template <class T> struct P { int run() { return ONE(hw<T>(lib::S("123"))); } };
int use() { return P<int>().run(); }
"#;
    let control = dependent.replace("hw<T>", "hw<int>");
    let twin_arr = r#"
namespace lib { struct S { const char *p; S(const char *q) : p(q) {} }; }
template<unsigned long N> int rep(const char (&)[N], int x) { return int(N) + x; }
#define ONE(x) rep(#x, x)
template <class HE> int hw(lib::S s) { return s.p[0]; }
template <class T> struct P { int run() { return ONE(hw<T>(lib::S("123"))); } };
int use() { return P<int>().run(); }
"#;
    let twin_const_t_ref = r#"
namespace lib { struct S { const char *p; S(const char *q) : p(q) {} }; }
template<class U> int rep(const U &, int x) { return int(sizeof(U)) + x; }
#define ONE(x) rep(#x, x)
template <class HE> int hw(lib::S s) { return s.p[0]; }
template <class T> struct P { int run() { return ONE(hw<T>(lib::S("123"))); } };
int use() { return P<int>().run(); }
"#;
    let twin_my_size = r#"
namespace lib { struct S { const char *p; S(const char *q) : p(q) {} }; }
template<class C, unsigned long N> int my_size(const C (&)[N], int x) { return int(N) + x; }
#define ONE(x) my_size(#x, x)
template <class HE> int hw(lib::S s) { return s.p[0]; }
template <class T> struct P { int run() { return ONE(hw<T>(lib::S("123"))); } };
int use() { return P<int>().run(); }
"#;

    for compat in [19u8, 22u8] {
        // 1. dependent: location-only stays Unknown; pattern = Deferred, P<int>::run = Decays.
        parse_pinned(dependent, compat, |fe, session| {
            let lit = find_literal_containing(fe.ast, "hw<T>");
            let made: Vec<_> = fe.ast.string_token_locs(lit).filter(|l| !l.is_file()).collect();
            assert!(!made.is_empty());
            for loc in made {
                assert_eq!(stringized_literal_kind(session, loc), StringizedKind::Unknown);
            }
            let (pat, insts) = split_pattern_and_insts(fe.ast, "run");
            assert_eq!(insts.len(), 1);
            assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Deferred);
            assert_eq!(stringized_literal_kind_in(session, insts[0], lit), StringizedKind::Decays);
        });

        // 2. control: location-only stays Unknown; pattern = Decays (resolved call), P<int>::run = Decays.
        parse_pinned(&control, compat, |fe, session| {
            let lit = find_literal_containing(fe.ast, "hw<int>");
            for loc in fe.ast.string_token_locs(lit).filter(|l| !l.is_file()) {
                assert_eq!(stringized_literal_kind(session, loc), StringizedKind::Unknown);
            }
            let (pat, insts) = split_pattern_and_insts(fe.ast, "run");
            assert_eq!(insts.len(), 1);
            assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Decays);
            assert_eq!(stringized_literal_kind_in(session, insts[0], lit), StringizedKind::Decays);
        });

        // 3. twins (array-ref, const U&, size template): location-only Unknown; pattern Deferred;
        //    instantiation LengthObserved AND zero ArrayToPointerDecay around literal.
        for (label, src) in [
            ("twin_arr", twin_arr),
            ("twin_const_t_ref", twin_const_t_ref),
            ("twin_my_size", twin_my_size),
        ] {
            parse_pinned(src, compat, |fe, session| {
                let lit = find_literal_containing(fe.ast, "hw<T>");
                for loc in fe.ast.string_token_locs(lit).filter(|l| !l.is_file()) {
                    assert_eq!(stringized_literal_kind(session, loc), StringizedKind::Unknown);
                }
                let (pat, insts) = split_pattern_and_insts(fe.ast, "run");
                assert_eq!(insts.len(), 1);
                assert_eq!(
                    stringized_literal_kind_in(session, pat, lit),
                    StringizedKind::Deferred,
                    "{label} compat {compat}"
                );
                assert_eq!(
                    stringized_literal_kind_in(session, insts[0], lit),
                    StringizedKind::LengthObserved,
                    "{label} compat {compat}"
                );
                let body = fe.ast.decls.function(insts[0]).unwrap().body.unwrap();
                assert_no_decay_of_literal_in_body(fe.ast, body, lit, label);
            });
        }

        // 4. Two instantiations of one pattern: one decays (Unknown via overload) and one binds (LengthObserved);
        //    both share the literal with the pattern, and neither masks the other.
        let two_insts = r"
struct Good {};
struct Bad {};
int pick(const char *, Good) { return 1; }
template<unsigned long N> int pick(const char (&)[N], Bad) { return int(N); }
#define CALL(x) pick(#x, x)
template<class T> struct P { int run(T v) { return CALL(v); } };
int use() { return P<Good>().run(Good{}) + P<Bad>().run(Bad{}); }
";
        parse_pinned(two_insts, compat, |fe, session| {
            let lit = find_literal_containing(fe.ast, "v");
            let (pat, insts) = split_pattern_and_insts(fe.ast, "run");
            assert_eq!(insts.len(), 2);
            assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Deferred);
            let mut kinds: Vec<_> =
                insts.iter().map(|&d| (d, stringized_literal_kind_in(session, d, lit))).collect();
            kinds.sort_by_key(|&(_, k)| match k {
                StringizedKind::LengthObserved => 0,
                StringizedKind::Unknown => 1,
                _ => 2,
            });
            assert_eq!(kinds[0].1, StringizedKind::LengthObserved);
            assert_eq!(kinds[1].1, StringizedKind::Unknown);
            let bad_body = fe.ast.decls.function(kinds[0].0).unwrap().body.unwrap();
            assert_no_decay_of_literal_in_body(fe.ast, bad_body, lit, "two_insts_bad");
        });
    }
}

#[allow(clippy::too_many_lines)]
#[test]
fn deferred_node_kinds_accepted_and_bound_twins_have_no_decay() {
    let dir = Scratch::new();
    let sys = dir.write(
        "stream.hpp",
        "#pragma GCC system_header\n\
         namespace std {\n\
           template<class T> struct char_traits {};\n\
           template<class T, class U> struct basic_ostream {};\n\
           using ostream = basic_ostream<char, char_traits<char>>;\n\
           template<class = void> ostream& operator<<(ostream&, const char*);\n\
         }\n",
    );
    let src = format!(
        r#"#include "{sys}"
#define S(x) #x
int rep_free(const char *, int x) {{ return x; }}
struct Msg {{ explicit Msg(const char *) {{}} }};
struct Msg2 {{ Msg2(const char *, int) {{}} }};
struct ArrMsg {{ template<unsigned long N> explicit ArrMsg(const char (&)[N]) {{}} }};
struct ArrMsg2 {{ template<unsigned long N> ArrMsg2(const char (&)[N], int) {{}} }};
struct MultiMsg {{ MultiMsg(const char *) {{}} MultiMsg(int) {{}} }};
struct HDec {{ template<class A> static int C(const char *, A a) {{ return a; }} }};
struct HArr {{ template<class A, unsigned long N> static int C(const char (&)[N], A a) {{ return int(N) + a; }} }};
struct ObjDec {{ int m(const char *, int x) {{ return x; }} }};
struct ObjArr {{ template<unsigned long N> int m(const char (&)[N], int x) {{ return int(N) + x; }} }};
struct ArrStream {{}};
template<unsigned long N> int operator<<(ArrStream&, const char (&)[N]) {{ return int(N); }}
struct UserStream {{}};
int operator<<(UserStream&, const char *) {{ return 1; }}
struct WithStatic {{ static int f(const char *) {{ return 1; }} }};
struct WithStaticArr {{ template<unsigned long N> static int f(const char (&)[N]) {{ return int(N); }} }};
struct FunDec {{ int operator()(const char *) const {{ return 1; }} }};
struct FunArr {{ template<unsigned long N> int operator()(const char (&)[N]) const {{ return int(N); }} }};

// Rule 1: deferred CallExpr (qualified, parens, concat, dependent scope, functor)
template<class T> int f_qual(T x) {{ return ::rep_free(S(r1_qual), x); }}
template<class T> int f_paren(T x) {{ return rep_free((S(r1_paren)), x); }}
template<class T> int f_concat(T x) {{ return rep_free("pre " S(r1_concat) " post", x); }}
template<class T> int f_depscope() {{ return T::f(S(r1_depscope)); }}
template<class T> int f_functor(T fn) {{ return fn(S(r1_functor)); }}

// Rule 2: CXXUnresolvedConstructExpr T(#x) (1-arg and 2-arg) vs T{{#x}}
template<class T> int f_ctor1(T) {{ return (T(S(r2_ctor1)), 1); }}
template<class T> int f_ctor2(T, int x) {{ return (T(S(r2_ctor2), x), 1); }}
template<class T> int f_brace(T) {{ return (T{{S(r2_brace)}}, 1); }}

// Rule 3: static member template & dependent member calls
template<class T> struct PStatic {{
    int run_dec(T a) {{ return HDec::C(S(r3_sdec), a); }}
    int run_arr(T a) {{ return HArr::C(S(r3_sarr), a); }}
}};
template<class T> int f_mem_dep(T t) {{ return t.m(S(r3_memdep), 1); }}
template<class T> int f_mem_arg_dec(T x) {{ ObjDec o; return o.m(S(r3_memarg_dec), x); }}
template<class T> int f_mem_arg_arr(T x) {{ ObjArr o; return o.m(S(r3_memarg_arr), x); }}
template<class T> struct PThis {{
    int m_dec(const char *, int x) {{ return x; }}
    int m_nodep(const char *) {{ return 1; }}
    template<unsigned long N> int m_arr(const char (&)[N], int x) {{ return int(N) + x; }}
    template<unsigned long N> int m_nodep_arr(const char (&)[N]) {{ return int(N); }}
    int run_this_dec(T x) {{ return this->m_dec(S(r3_this_dec), x); }}
    int run_this_arr(T x) {{ return this->m_arr(S(r3_this_arr), x); }}
    int run_this_nodep() {{ return this->m_nodep(S(r3_this_nd_dec)); }}
    int run_this_nodep_arr() {{ return this->m_nodep_arr(S(r3_this_nd_arr)); }}
    int run_imp_dec(T x) {{ return m_dec(S(r3_imp_dec), x); }}
    int run_imp_arr(T x) {{ return m_arr(S(r3_imp_arr), x); }}
}};

// Rule 4: dependent operator << (non-std & array-ref; std::ostream tested in own TU without user operator<<)
template<class T> int f_shl_arr(T& os) {{ return os << S(r4_shl_arr); }}
template<class T> int f_shl_usr(T& os) {{ return os << S(r4_shl_usr); }}
template<class T> int f_shl_paren(T& os) {{ return os << (S(r4_shl_paren)); }}

// Rule 5: parenthesized direct-init T t(#x); stays Unknown
template<class T> int f_var_paren(T) {{ T v(S(r5_var_paren)); (void)v; return 1; }}

int use_all() {{
    ArrStream as;
    UserStream us;
    return f_qual(1) + f_paren(1) + f_concat(1)
        + f_depscope<WithStatic>() + f_depscope<WithStaticArr>()
        + f_functor(FunDec{{}}) + f_functor(FunArr{{}})
        + f_ctor1(Msg("")) + f_ctor1(ArrMsg("")) + f_ctor1(MultiMsg(""))
        + f_ctor2(Msg2("", 0), 1) + f_ctor2(ArrMsg2("", 0), 1)
        + f_brace(Msg(""))
        + PStatic<int>().run_dec(1) + PStatic<int>().run_arr(1)
        + f_mem_dep(ObjDec{{}}) + f_mem_dep(ObjArr{{}})
        + f_mem_arg_dec(1) + f_mem_arg_arr(1)
        + PThis<int>().run_this_dec(1) + PThis<int>().run_this_arr(1)
        + PThis<int>().run_this_nodep() + PThis<int>().run_this_nodep_arr()
        + PThis<int>().run_imp_dec(1) + PThis<int>().run_imp_arr(1)
        + f_shl_arr(as) + f_shl_usr(us) + f_shl_paren(us)
        + f_var_paren(Msg(""));
}}
"#,
        sys = sys.display()
    );

    // Separate TU for D2 std::ostream << #x (no user operator<< in TU so D2 certifies).
    let std_shl_src = format!(
        r#"#include "{sys}"
#define S(x) #x
template<class T> int f_shl_std(T& os) {{ return (os << S(r4_shl_std), 1); }}
extern std::ostream os_g;
int use_std() {{ return f_shl_std(os_g); }}
"#,
        sys = sys.display()
    );

    for compat in [19u8, 22u8] {
        parse_pinned(&src, compat, |fe, session| {
            let check_single = |fn_name: &str,
                                needle: &str,
                                pat_want: StringizedKind,
                                inst_want: StringizedKind| {
                let lit = find_literal_containing(fe.ast, needle);
                let (pat, insts) = split_pattern_and_insts(fe.ast, fn_name);
                assert_eq!(insts.len(), 1, "{fn_name}");
                assert_eq!(
                    stringized_literal_kind_in(session, pat, lit),
                    pat_want,
                    "{fn_name} pattern compat {compat}"
                );
                assert_eq!(
                    stringized_literal_kind_in(session, insts[0], lit),
                    inst_want,
                    "{fn_name} inst compat {compat}"
                );
                if inst_want == StringizedKind::LengthObserved {
                    let body = fe.ast.decls.function(insts[0]).unwrap().body.unwrap();
                    assert_no_decay_of_literal_in_body(fe.ast, body, lit, fn_name);
                }
            };

            check_single("f_qual", "r1_qual", StringizedKind::Deferred, StringizedKind::Decays);
            check_single("f_paren", "r1_paren", StringizedKind::Deferred, StringizedKind::Decays);
            check_single("f_concat", "r1_concat", StringizedKind::Deferred, StringizedKind::Decays);

            // f_depscope: 2 insts (Decays via WP-5543 for WithStatic + LengthObserved for WithStaticArr)
            {
                let lit = find_literal_containing(fe.ast, "r1_depscope");
                let (pat, insts) = split_pattern_and_insts(fe.ast, "f_depscope");
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Deferred);
                let kinds: Vec<_> = insts
                    .iter()
                    .map(|&d| (d, stringized_literal_kind_in(session, d, lit)))
                    .collect();
                assert_eq!(kinds.iter().filter(|x| x.1 == StringizedKind::Decays).count(), 1);
                let bound = kinds.iter().find(|x| x.1 == StringizedKind::LengthObserved).unwrap().0;
                assert_no_decay_of_literal_in_body(
                    fe.ast,
                    fe.ast.decls.function(bound).unwrap().body.unwrap(),
                    lit,
                    "f_depscope",
                );
            }

            // f_functor: 2 insts (Decays via WP-5520 R2 for FunDec + LengthObserved for FunArr)
            {
                let lit = find_literal_containing(fe.ast, "r1_functor");
                let (pat, insts) = split_pattern_and_insts(fe.ast, "f_functor");
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Deferred);
                let kinds: Vec<_> = insts
                    .iter()
                    .map(|&d| (d, stringized_literal_kind_in(session, d, lit)))
                    .collect();
                assert_eq!(kinds.iter().filter(|x| x.1 == StringizedKind::Decays).count(), 1);
                let bound = kinds.iter().find(|x| x.1 == StringizedKind::LengthObserved).unwrap().0;
                assert_no_decay_of_literal_in_body(
                    fe.ast,
                    fe.ast.decls.function(bound).unwrap().body.unwrap(),
                    lit,
                    "f_functor",
                );
            }

            // f_ctor1: 3 insts (Decays, LengthObserved, Unknown)
            {
                let lit = find_literal_containing(fe.ast, "r2_ctor1");
                let (pat, insts) = split_pattern_and_insts(fe.ast, "f_ctor1");
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Deferred);
                let kinds: Vec<_> = insts
                    .iter()
                    .map(|&d| (d, stringized_literal_kind_in(session, d, lit)))
                    .collect();
                assert_eq!(kinds.iter().filter(|x| x.1 == StringizedKind::Decays).count(), 1);
                assert_eq!(kinds.iter().filter(|x| x.1 == StringizedKind::Unknown).count(), 1);
                let bound = kinds.iter().find(|x| x.1 == StringizedKind::LengthObserved).unwrap().0;
                assert_no_decay_of_literal_in_body(
                    fe.ast,
                    fe.ast.decls.function(bound).unwrap().body.unwrap(),
                    lit,
                    "f_ctor1",
                );
            }

            // f_ctor2: 2 insts (Decays, LengthObserved)
            {
                let lit = find_literal_containing(fe.ast, "r2_ctor2");
                let (pat, insts) = split_pattern_and_insts(fe.ast, "f_ctor2");
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Deferred);
                let kinds: Vec<_> = insts
                    .iter()
                    .map(|&d| (d, stringized_literal_kind_in(session, d, lit)))
                    .collect();
                assert_eq!(kinds.iter().filter(|x| x.1 == StringizedKind::Decays).count(), 1);
                let bound = kinds.iter().find(|x| x.1 == StringizedKind::LengthObserved).unwrap().0;
                assert_no_decay_of_literal_in_body(
                    fe.ast,
                    fe.ast.decls.function(bound).unwrap().body.unwrap(),
                    lit,
                    "f_ctor2",
                );
            }

            check_single("f_brace", "r2_brace", StringizedKind::Unknown, StringizedKind::Unknown);

            // Rule 3: static member templates & dependent member calls (run_dec
            // decays via WP-5543)
            check_single("run_dec", "r3_sdec", StringizedKind::Deferred, StringizedKind::Decays);
            check_single(
                "run_arr",
                "r3_sarr",
                StringizedKind::Deferred,
                StringizedKind::LengthObserved,
            );
            {
                let lit = find_literal_containing(fe.ast, "r3_memdep");
                let (pat, insts) = split_pattern_and_insts(fe.ast, "f_mem_dep");
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Deferred);
                let kinds: Vec<_> = insts
                    .iter()
                    .map(|&d| (d, stringized_literal_kind_in(session, d, lit)))
                    .collect();
                assert_eq!(kinds.iter().filter(|x| x.1 == StringizedKind::Unknown).count(), 1);
                let bound = kinds.iter().find(|x| x.1 == StringizedKind::LengthObserved).unwrap().0;
                assert_no_decay_of_literal_in_body(
                    fe.ast,
                    fe.ast.decls.function(bound).unwrap().body.unwrap(),
                    lit,
                    "f_mem_dep",
                );
            }
            check_single(
                "f_mem_arg_dec",
                "r3_memarg_dec",
                StringizedKind::Deferred,
                StringizedKind::Unknown,
            );
            check_single(
                "f_mem_arg_arr",
                "r3_memarg_arr",
                StringizedKind::Deferred,
                StringizedKind::LengthObserved,
            );
            check_single(
                "run_this_dec",
                "r3_this_dec",
                StringizedKind::Deferred,
                StringizedKind::Unknown,
            );
            check_single(
                "run_this_arr",
                "r3_this_arr",
                StringizedKind::Deferred,
                StringizedKind::LengthObserved,
            );
            check_single(
                "run_this_nodep",
                "r3_this_nd_dec",
                StringizedKind::Deferred,
                StringizedKind::Unknown,
            );
            check_single(
                "run_this_nodep_arr",
                "r3_this_nd_arr",
                StringizedKind::Deferred,
                StringizedKind::LengthObserved,
            );
            check_single(
                "run_imp_dec",
                "r3_imp_dec",
                StringizedKind::Deferred,
                StringizedKind::Unknown,
            );
            check_single(
                "run_imp_arr",
                "r3_imp_arr",
                StringizedKind::Deferred,
                StringizedKind::LengthObserved,
            );

            // Rule 4: dependent <<
            check_single(
                "f_shl_arr",
                "r4_shl_arr",
                StringizedKind::Deferred,
                StringizedKind::LengthObserved,
            );
            check_single(
                "f_shl_usr",
                "r4_shl_usr",
                StringizedKind::Deferred,
                StringizedKind::Unknown,
            );
            check_single(
                "f_shl_paren",
                "r4_shl_paren",
                StringizedKind::Unknown,
                StringizedKind::Unknown,
            );

            // Rule 5: T v(#x);
            check_single(
                "f_var_paren",
                "r5_var_paren",
                StringizedKind::Unknown,
                StringizedKind::Unknown,
            );
        });

        parse_pinned(&std_shl_src, compat, |fe, session| {
            let lit = find_literal_containing(fe.ast, "r4_shl_std");
            let (pat, insts) = split_pattern_and_insts(fe.ast, "f_shl_std");
            assert_eq!(insts.len(), 1);
            assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Deferred);
            assert_eq!(stringized_literal_kind_in(session, insts[0], lit), StringizedKind::Decays);
        });
    }
}

#[allow(clippy::too_many_lines)]
#[test]
fn pattern_observers_and_excluded_forms_refuse() {
    let src = r#"
#define S(x) #x
#define STR(x) #x
#define FWD_BOTH(s, x) (rep(s, x) + int(sizeof(s)))
int rep(const char *, int x) { return x; }
template<unsigned long N> int take_arr(const char (&)[N]) { return int(N); }
template<unsigned long N> struct Tag { static constexpr int v = int(N); };
struct Any { Any(const char *) {} };
int take_any(Any, int x) { return x; }

// Pattern LengthObserved cases
template<class T> int p_sizeof(T x) { return int(sizeof(S(lo_sizeof))) + x; }
template<class T> int p_resolved_arr(T x) { return take_arr(S(lo_resarr)) + x; }
template<class T> int p_nested_sizeof(T x) { return rep(S(lo_nest_ok), int(sizeof(S(lo_nest_sz))) + x); }
template<class T> int p_fwd_both(T x) { return FWD_BOTH(STR(lo_fwd_dup), x); }

// Pattern Unknown cases (every observer & non-call form)
template<class T> int p_auto_ref(T x) { const auto& r = S(u_autoref); return int(sizeof(r)) + x; }
template<class T> int p_auto_rref(T x) { auto&& r = S(u_autorref); return int(sizeof(r)) + x; }
template<class T> int p_decltype_auto(T x) { decltype(auto) r = S(u_declauto); return int(sizeof(r)) + x; }
template<class T> int p_range_for(T x) { int n = x; for (char c : S(u_rangefor)) n += c; return n; }
template<class T> int p_struct_bind(T x) { auto [a, b] = S(Q); return a + b + x; }
template<class T> int p_alignof(T x) { return int(alignof(decltype(S(u_alignof)))) + x; }
template<class T> int p_sizeof_decltype(T x) { return int(sizeof(decltype(S(u_szdecl)))) + x; }
template<class T> int p_noexcept(T x) { return int(noexcept(S(u_noexc))) + x; }
template<class T> int p_targ(T x) { return Tag<sizeof(S(u_targ))>::v + x; }
template<class T> int p_arr_init(T x) { char a[] = S(u_arrinit); return a[0] + x; }
template<class T> int p_braced_arg(T x) { return take_any({S(u_bracearg)}, x); }
template<class T> int p_wide(T x) { return rep((const char *)0, int(sizeof(L"" S(u_wide))) + x); }
template<class T> int p_wide_direct(T x) { (void)x; return int(sizeof(L"p" S(u_widedir))); }
template<class T> int p_cond(T x) { return rep(x ? S(u_cond) : "y", x); }
template<class T> int p_comma(T x) { return rep((x, S(u_comma)), x); }
template<class T> int p_cast(T x) { return rep(static_cast<const char *>(S(u_cast)), x); }
template<class T> int p_sub(T x) { return S(u_sub)[0] + x; }
template<class T> int p_addr(T x) { return (void)(&S(u_addr)), x; }
template<class T> int p_binop_add(T x) { return (void)(x + S(u_binadd)), 1; }
template<class T> int p_shl_lhs(T x) { return (void)(S(u_shllhs) << x), 1; }
template<class T> int p_builtin(T x) { return int(__builtin_object_size(S(u_builtin), 0)) + x; }
template<class T> int p_const_p(T x) { return __builtin_constant_p(rep(S(u_constp), x)); }
template<class T> int p_defarg(T x, int k = rep(S(u_defarg), T{})) { return k + x; }
template<class T> struct PDmi { int k = rep(S(u_dmi), T{}); int run() { return k; } };
template<class T> int p_if_cexpr(T x) { if constexpr (sizeof(T) > 0) return rep(S(u_ifcexpr), x); return 0; }
template<class T> bool p_req(T x) { return requires { rep(S(u_req), x); }; }
template<class T> constexpr int p_cexpr(T x) { return rep(S(u_cexpr), x); }
template<class T> consteval int p_ceval(T x) { return rep(S(u_ceval), x); }
template<class T> struct PLocal {
    int run(T x) {
        struct Local { int go(T v) { return rep(S(u_local), v); } };
        return Local{}.go(x);
    }
};
// Direct non-ordinary literal passed to deferred call
template<class T> int p_wide_call(T x) { return rep(L"" S(u_widecall), x); }
"#;

    for compat in [19u8, 22u8] {
        parse_pinned(src, compat, |fe, session| {
            let check_pat = |fn_name: &str, needle: &str, want: StringizedKind| {
                let lit = find_literal_containing(fe.ast, needle);
                let (pat, _) = split_pattern_and_insts(fe.ast, fn_name);
                assert_eq!(
                    stringized_literal_kind_in(session, pat, lit),
                    want,
                    "{fn_name} ({needle}) compat {compat}"
                );
            };

            check_pat("p_sizeof", "lo_sizeof", StringizedKind::LengthObserved);
            check_pat("p_resolved_arr", "lo_resarr", StringizedKind::LengthObserved);
            check_pat("p_nested_sizeof", "lo_nest_ok", StringizedKind::Deferred);
            check_pat("p_nested_sizeof", "lo_nest_sz", StringizedKind::LengthObserved);

            // Forwarded stringization used twice: two distinct StringLiteral ExprIds,
            // one Deferred (in rep) and one LengthObserved (in sizeof).
            {
                let (pat, _) = split_pattern_and_insts(fe.ast, "p_fwd_both");
                let mut lits = Vec::new();
                for idx in 1..=fe.ast.exprs.len() {
                    let e = ExprId::new(u32::try_from(idx).unwrap());
                    if fe.ast.exprs.get(e).kind() == ExprKind::StringLiteral
                        && std::str::from_utf8(fe.ast.strings.get(fe.ast.exprs.string_lit(e)).1)
                            == Ok("lo_fwd_dup")
                    {
                        lits.push(e);
                    }
                }
                assert_eq!(lits.len(), 2);
                let mut ks: Vec<_> =
                    lits.iter().map(|&l| stringized_literal_kind_in(session, pat, l)).collect();
                ks.sort_by_key(|k| match k {
                    StringizedKind::Deferred => 0,
                    StringizedKind::LengthObserved => 1,
                    _ => 2,
                });
                assert_eq!(ks, vec![StringizedKind::Deferred, StringizedKind::LengthObserved]);
            }

            for (fn_name, needle) in [
                ("p_auto_ref", "u_autoref"),
                ("p_auto_rref", "u_autorref"),
                ("p_decltype_auto", "u_declauto"),
                ("p_range_for", "u_rangefor"),
                ("p_struct_bind", "Q"),
                ("p_alignof", "u_alignof"),
                ("p_sizeof_decltype", "u_szdecl"),
                ("p_noexcept", "u_noexc"),
                ("p_targ", "u_targ"),
                ("p_arr_init", "u_arrinit"),
                ("p_braced_arg", "u_bracearg"),
                ("p_cond", "u_cond"),
                ("p_comma", "u_comma"),
                ("p_cast", "u_cast"),
                ("p_sub", "u_sub"),
                ("p_addr", "u_addr"),
                ("p_binop_add", "u_binadd"),
                ("p_shl_lhs", "u_shllhs"),
                ("p_builtin", "u_builtin"),
                ("p_const_p", "u_constp"),
                ("p_defarg", "u_defarg"),
                ("p_if_cexpr", "u_ifcexpr"),
                ("p_req", "u_req"),
                ("p_cexpr", "u_cexpr"),
                ("p_ceval", "u_ceval"),
                ("p_wide_call", "u_widecall"),
            ] {
                check_pat(fn_name, needle, StringizedKind::Unknown);
            }

            // DMI and local class inside pattern
            {
                let lit_dmi = find_literal_containing(fe.ast, "u_dmi");
                let dmi_runs = find_fn_decls(fe.ast, "run");
                for d in dmi_runs {
                    assert_eq!(
                        stringized_literal_kind_in(session, d, lit_dmi),
                        StringizedKind::Unknown
                    );
                }
                let lit_loc = find_literal_containing(fe.ast, "u_local");
                let (go_pat, _) = split_pattern_and_insts(fe.ast, "go");
                assert_eq!(
                    stringized_literal_kind_in(session, go_pat, lit_loc),
                    StringizedKind::Unknown
                );
            }
        });
    }
}

#[allow(clippy::too_many_lines)]
#[test]
fn holder_kinds_never_instantiated_out_of_line_and_invalid_inputs() {
    let src = r"
#define S(x) #x
int rep(const char *, int x) { return x; }
template<class T> int never_fn(T x) { return rep(S(never_fn_lit), x); }
template<class T> struct NeverCls { int run_never(T x) { return rep(S(never_cls_lit), x); } };
template<class T> struct OutLine { int ool(T x); };
template<class T> int OutLine<T>::ool(T x) { return rep(S(ool_lit), x); }
template<class T> struct Outer {
    struct Inner { int in_run(T x) { return rep(S(nested_lit), x); } };
    template<class U> int mt(T a, U b) { return rep(S(mt_lit), a + b); }
};
template<class T> struct Part { int part_run(T x) { return rep(S(part_prim), x); } };
template<class T> struct Part<T*> { int part_run(T* p) { return rep(S(part_spec), *p); } };
template<> struct Part<char> { int expl_cls() { return rep(S(expl_cls_lit), 1); } };
template<class T> int expl_fn(T x) { return rep(S(expl_fn_pat), x); }
template<> int expl_fn<char>(char c) { return rep(S(expl_fn_spec), c); }
template<class T> struct Guide { Guide(T); };
Guide(const char*) -> Guide<int>;
int bodyless(int);
int global_var = 0;

int use_holders() {
    int v = 1;
    return OutLine<int>().ool(1)
        + Outer<int>::Inner{}.in_run(1)
        + Outer<int>{}.mt(1, 2L)
        + Part<int*>().part_run(&v)
        + Part<char>().expl_cls()
        + expl_fn('a');
}
";

    for compat in [19u8, 22u8] {
        parse_pinned(src, compat, |fe, session| {
            let ast = fe.ast;
            assert_no_non_pattern_holder_deferred(
                ast,
                session,
                &format!("lambdas compat={compat}"),
            );
            // Never-instantiated patterns answer Deferred with zero instantiations.
            for (fn_name, needle) in [("never_fn", "never_fn_lit"), ("run_never", "never_cls_lit")]
            {
                let lit = find_literal_containing(ast, needle);
                let (pat, insts) = split_pattern_and_insts(ast, fn_name);
                assert!(insts.is_empty());
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Deferred);
            }

            // Out-of-line member definition: BOTH in-class decl and out-of-line def answer identically.
            {
                let lit = find_literal_containing(ast, "ool_lit");
                let (pat_def, insts) = split_pattern_and_insts(ast, "ool");
                assert_eq!(insts.len(), 1);
                let pat_first = ast.first(pat_def);
                assert_ne!(pat_first, pat_def);
                assert_eq!(
                    stringized_literal_kind_in(session, pat_def, lit),
                    StringizedKind::Deferred
                );
                assert_eq!(
                    stringized_literal_kind_in(session, pat_first, lit),
                    StringizedKind::Deferred
                );
                assert_eq!(
                    stringized_literal_kind_in(session, insts[0], lit),
                    StringizedKind::Decays
                );
                assert_eq!(
                    stringized_literal_kind_in(session, ast.first(insts[0]), lit),
                    StringizedKind::Decays
                );
            }

            // Nested class in class template
            {
                let lit = find_literal_containing(ast, "nested_lit");
                let (pat, insts) = split_pattern_and_insts(ast, "in_run");
                assert_eq!(insts.len(), 1);
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Deferred);
                assert_eq!(
                    stringized_literal_kind_in(session, insts[0], lit),
                    StringizedKind::Decays
                );
            }

            // Member function template: Outer<T>::mt<U> (pat), Outer<int>::mt<U> (pat), Outer<int>::mt<long> (inst)
            {
                let lit = find_literal_containing(ast, "mt_lit");
                let all = find_fn_decls(ast, "mt");
                let pats: Vec<_> = all.iter().copied().filter(|&d| is_pattern_fn(ast, d)).collect();
                let insts: Vec<_> =
                    all.iter().copied().filter(|&d| !is_pattern_fn(ast, d)).collect();
                assert!(!pats.is_empty());
                assert_eq!(insts.len(), 1);
                for p in pats {
                    assert_eq!(
                        stringized_literal_kind_in(session, p, lit),
                        StringizedKind::Deferred
                    );
                }
                assert_eq!(
                    stringized_literal_kind_in(session, insts[0], lit),
                    StringizedKind::Decays
                );
            }

            // Partial specialization
            {
                let lit = find_literal_containing(ast, "part_spec");
                let all = find_fn_decls(ast, "part_run");
                let pats: Vec<_> = all.iter().copied().filter(|&d| is_pattern_fn(ast, d)).collect();
                let insts: Vec<_> =
                    all.iter().copied().filter(|&d| !is_pattern_fn(ast, d)).collect();
                assert_eq!(insts.len(), 1);
                assert_eq!(
                    pats.iter()
                        .filter(|&&p| stringized_literal_kind_in(session, p, lit)
                            == StringizedKind::Deferred)
                        .count(),
                    1
                );
                assert_eq!(
                    stringized_literal_kind_in(session, insts[0], lit),
                    StringizedKind::Decays
                );
            }

            // Explicit specializations are concrete (never Deferred)
            {
                let lit_cls = find_literal_containing(ast, "expl_cls_lit");
                let cls_fns = find_fn_decls(ast, "expl_cls");
                assert_eq!(cls_fns.len(), 1);
                assert_eq!(
                    stringized_literal_kind_in(session, cls_fns[0], lit_cls),
                    StringizedKind::Decays
                );

                let lit_fn = find_literal_containing(ast, "expl_fn_spec");
                let (_, insts) = split_pattern_and_insts(ast, "expl_fn");
                assert_eq!(insts.len(), 1);
                assert_eq!(
                    stringized_literal_kind_in(session, insts[0], lit_fn),
                    StringizedKind::Decays
                );
            }

            // Invalid / non-function / mismatched holders & expressions -> Unknown
            let lit = find_literal_containing(ast, "ool_lit");
            let other_lit = find_literal_containing(ast, "nested_lit");
            let (ool_pat, _) = split_pattern_and_insts(ast, "ool");
            assert_eq!(
                stringized_literal_kind_in(session, ool_pat, other_lit),
                StringizedKind::Unknown
            );
            assert_eq!(stringized_literal_kind_in(session, ast.tu, lit), StringizedKind::Unknown);
            assert_eq!(
                stringized_literal_kind_in(
                    session,
                    DeclId::new(u32::try_from(ast.decls.len() + 10).unwrap()),
                    lit
                ),
                StringizedKind::Unknown
            );
            assert_eq!(
                stringized_literal_kind_in(
                    session,
                    ool_pat,
                    ExprId::new(u32::try_from(ast.exprs.len() + 10).unwrap())
                ),
                StringizedKind::Unknown
            );
            // Non-StringLiteral expr
            let non_str = (1..=ast.exprs.len())
                .map(|i| ExprId::new(u32::try_from(i).unwrap()))
                .find(|&e| ast.exprs.get(e).kind() != ExprKind::StringLiteral)
                .unwrap();
            assert_eq!(
                stringized_literal_kind_in(session, ool_pat, non_str),
                StringizedKind::Unknown
            );
            // FunctionTemplate wrapper, CXXRecord, Var, bodyless Function, CXXDeductionGuide
            for d in ast.decls.ids() {
                if matches!(
                    ast.decls.get(d).kind(),
                    DeclKind::FunctionTemplate
                        | DeclKind::CXXRecord
                        | DeclKind::Var
                        | DeclKind::CXXDeductionGuide
                ) {
                    assert_eq!(
                        stringized_literal_kind_in(session, d, lit),
                        StringizedKind::Unknown
                    );
                }
            }
            let sym_bl = ast.symbols().intern("bodyless");
            let bl = ast
                .decls
                .ids()
                .find(|&d| ast.decls.get(d).name() == kiln_ast::names::DeclName::ident(sym_bl))
                .unwrap();
            assert_eq!(stringized_literal_kind_in(session, bl, lit), StringizedKind::Unknown);
        });
    }
}

/// Finds all lambda call operators whose closure has `closure_owner == owner`,
/// including generic specializations on those closures.
fn call_ops_under(ast: &Ast, owner: DeclId) -> Vec<DeclId> {
    let mut ops = Vec::new();
    for d in ast.decls.ids() {
        if ast.call_op_lambda(d).is_some()
            && ast.decls.function(d).is_some_and(|f| f.body.is_some())
            && let Some(rec) = ast.decls.get(d).ctx()
            && ast.closure_owner(rec).is_some_and(|o| ast.first(o) == ast.first(owner))
        {
            ops.push(d);
        }
    }
    ops
}

#[allow(clippy::too_many_lines)]
#[test]
fn lambdas_in_patterns_generic_lambdas_and_nested_lambdas() {
    let src = r"
#define S(x) #x
int rep_dec(const char *, int x) { return x; }
template<unsigned long N> int rep_arr(const char (&)[N], int x) { return int(N) + x; }

// 1. Lambda inside a member of a class template (decayed + array-ref twin)
template<class T> struct PLam {
    int run_lam_dec(T x) { return [&]{ return rep_dec(S(lam_cls_dec), x); }(); }
    int run_lam_arr(T x) { return [&]{ return rep_arr(S(lam_cls_arr), x); }(); }
};

// 2. Generic lambda in an ordinary function (decayed, array-ref, and uninstantiated twins)
int ord_gen_dec() {
    auto g = [](auto x) { return rep_dec(S(gen_ord_dec), x); };
    return g(1);
}
int ord_gen_arr() {
    auto g = [](auto x) { return rep_arr(S(gen_ord_arr), x); };
    return g(1);
}
int ord_gen_none() {
    auto g = [](auto x) { return rep_arr(S(gen_ord_none), x); };
    (void)g;
    return 0;
}

// 3. Generic lambda in a template pattern (decayed + array-ref twin)
template<class T> int pat_gen_dec(T a) {
    auto g = [&](auto b) { return rep_dec(S(gen_pat_dec), a + b); };
    return g(1);
}
template<class T> int pat_gen_arr(T a) {
    auto g = [&](auto b) { return rep_arr(S(gen_pat_arr), a + b); };
    return g(1);
}

// 4. Nested lambdas inside a pattern (decayed + array-ref twin)
template<class T> int nest_lam_dec(T x) {
    return [&]{ return [&]{ return rep_dec(S(nest_dec), x); }(); }();
}
template<class T> int nest_lam_arr(T x) {
    return [&]{ return [&]{ return rep_arr(S(nest_arr), x); }(); }();
}

// 5. Controls that must stay Unknown
int ord_plain_lam() { return []{ return rep_dec(S(ctrl_ord_lam), 1); }(); }
template<class T> int pat_resolved_lam(T) { return []{ return rep_dec(S(ctrl_res_lam), 1); }(); }
template<class T> constexpr int cexpr_fn_lam(T x) { return [&]{ return rep_dec(S(ctrl_cexpr_fn), x); }(); }
template<class T> int consteval_lam(T x) { return [&](auto y) consteval { return rep_dec(S(ctrl_ceval_lam), y); }(x); }
template<class T> int defarg_lam(T x, int k = [](auto y){ return rep_dec(S(ctrl_defarg_lam), y); }(1)) { return k + x; }
template<class T> int ifcexpr_lam(T x) {
    if constexpr (sizeof(T) > 0) {
        return [&]{ return rep_dec(S(ctrl_ifcexpr_lam), x); }();
    }
    return 0;
}
template<class T> int lam_arg_callee(T x) { return [&](auto s){ return int(sizeof(s)) + x; }(S(ctrl_lam_arg)); }

int use_lambdas() {
    return PLam<int>().run_lam_dec(1) + PLam<int>().run_lam_arr(1)
        + ord_gen_dec() + ord_gen_arr()
        + pat_gen_dec(1) + pat_gen_arr(1)
        + nest_lam_dec(1) + nest_lam_arr(1)
        + ord_plain_lam() + pat_resolved_lam(1);
}
";

    for compat in [19u8, 22u8] {
        parse_pinned(src, compat, |fe, session| {
            let ast = fe.ast;
            assert_no_non_pattern_holder_deferred(
                ast,
                session,
                &format!("lambdas compat={compat}"),
            );

            // 1. Lambda in class template member
            for (fn_name, needle, inst_want) in [
                ("run_lam_dec", "lam_cls_dec", StringizedKind::Unknown),
                ("run_lam_arr", "lam_cls_arr", StringizedKind::LengthObserved),
            ] {
                let lit = find_literal_containing(ast, needle);
                let (pat, insts) = split_pattern_and_insts(ast, fn_name);
                assert_eq!(insts.len(), 1);
                let pat_ops = call_ops_under(ast, pat);
                let inst_ops = call_ops_under(ast, insts[0]);
                assert_eq!(pat_ops.len(), 1);
                assert_eq!(inst_ops.len(), 1);
                // Pattern queried via BOTH enclosing method AND closure call_op
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Deferred);
                assert_eq!(
                    stringized_literal_kind_in(session, pat_ops[0], lit),
                    StringizedKind::Deferred
                );
                // Instantiation queried via BOTH enclosing method AND closure call_op
                assert_eq!(stringized_literal_kind_in(session, insts[0], lit), inst_want);
                assert_eq!(stringized_literal_kind_in(session, inst_ops[0], lit), inst_want);
                if inst_want == StringizedKind::LengthObserved {
                    assert_no_decay_of_literal_in_body(
                        ast,
                        ast.decls.function(inst_ops[0]).unwrap().body.unwrap(),
                        lit,
                        fn_name,
                    );
                }
            }

            // 2. Generic lambda in ordinary function: non-pattern enclosing fn
            // never answers Deferred; the generic lambda pattern and its
            // specialization remain askable as holders of their own.
            for (fn_name, needle, spec_want) in [
                ("ord_gen_dec", "gen_ord_dec", StringizedKind::Unknown),
                ("ord_gen_arr", "gen_ord_arr", StringizedKind::LengthObserved),
            ] {
                let lit = find_literal_containing(ast, needle);
                let fns = find_fn_decls(ast, fn_name);
                assert_eq!(fns.len(), 1);
                let ops = call_ops_under(ast, fns[0]);
                let pat_op = *ops.iter().find(|&&d| is_pattern_fn(ast, d)).unwrap();
                let spec_op = *ops.iter().find(|&&d| !is_pattern_fn(ast, d)).unwrap();
                // Non-pattern enclosing fn answers Unknown (never Deferred)
                assert_eq!(
                    stringized_literal_kind_in(session, fns[0], lit),
                    StringizedKind::Unknown
                );
                // Generic lambda pattern answers Deferred
                assert_eq!(
                    stringized_literal_kind_in(session, pat_op, lit),
                    StringizedKind::Deferred
                );
                // Instantiated specialization answers Unknown (decayed) or LengthObserved (array-ref)
                assert_eq!(stringized_literal_kind_in(session, spec_op, lit), spec_want);
                if spec_want == StringizedKind::LengthObserved {
                    assert_no_decay_of_literal_in_body(
                        ast,
                        ast.decls.function(spec_op).unwrap().body.unwrap(),
                        lit,
                        fn_name,
                    );
                }
            }
            {
                let lit = find_literal_containing(ast, "gen_ord_none");
                let fns = find_fn_decls(ast, "ord_gen_none");
                assert_eq!(fns.len(), 1);
                let ops = call_ops_under(ast, fns[0]);
                assert_eq!(ops.len(), 1);
                assert_eq!(
                    stringized_literal_kind_in(session, fns[0], lit),
                    StringizedKind::Unknown
                );
                assert_eq!(
                    stringized_literal_kind_in(session, ops[0], lit),
                    StringizedKind::Deferred
                );
            }

            // 3. Generic lambda in template pattern
            for (fn_name, needle, spec_want) in [
                ("pat_gen_dec", "gen_pat_dec", StringizedKind::Unknown),
                ("pat_gen_arr", "gen_pat_arr", StringizedKind::LengthObserved),
            ] {
                let lit = find_literal_containing(ast, needle);
                let (pat, insts) = split_pattern_and_insts(ast, fn_name);
                assert_eq!(insts.len(), 1);
                let pat_ops = call_ops_under(ast, pat);
                assert_eq!(pat_ops.len(), 1);
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Deferred);
                assert_eq!(
                    stringized_literal_kind_in(session, pat_ops[0], lit),
                    StringizedKind::Deferred
                );

                let inst_ops = call_ops_under(ast, insts[0]);
                let inst_pat_op = *inst_ops.iter().find(|&&d| is_pattern_fn(ast, d)).unwrap();
                let inst_spec_op = *inst_ops.iter().find(|&&d| !is_pattern_fn(ast, d)).unwrap();
                // Concrete outer specialization is not a pattern -> Unknown (never Deferred)
                assert_eq!(
                    stringized_literal_kind_in(session, insts[0], lit),
                    StringizedKind::Unknown
                );
                // Generic lambda call-operator pattern -> Deferred
                assert_eq!(
                    stringized_literal_kind_in(session, inst_pat_op, lit),
                    StringizedKind::Deferred
                );
                // Concrete specialization of generic lambda -> Unknown / LengthObserved
                assert_eq!(stringized_literal_kind_in(session, inst_spec_op, lit), spec_want);
                if spec_want == StringizedKind::LengthObserved {
                    assert_no_decay_of_literal_in_body(
                        ast,
                        ast.decls.function(inst_spec_op).unwrap().body.unwrap(),
                        lit,
                        fn_name,
                    );
                }
            }

            // 4. Nested lambdas inside a pattern: all 3 holders up the chain match
            for (fn_name, needle, inst_want) in [
                ("nest_lam_dec", "nest_dec", StringizedKind::Unknown),
                ("nest_lam_arr", "nest_arr", StringizedKind::LengthObserved),
            ] {
                let lit = find_literal_containing(ast, needle);
                let (pat, insts) = split_pattern_and_insts(ast, fn_name);
                assert_eq!(insts.len(), 1);
                let pat_l1 = call_ops_under(ast, pat);
                assert_eq!(pat_l1.len(), 1);
                let pat_l2 = call_ops_under(ast, pat_l1[0]);
                assert_eq!(pat_l2.len(), 1);
                for h in [pat, pat_l1[0], pat_l2[0]] {
                    assert_eq!(
                        stringized_literal_kind_in(session, h, lit),
                        StringizedKind::Deferred
                    );
                }

                let inst_l1 = call_ops_under(ast, insts[0]);
                assert_eq!(inst_l1.len(), 1);
                let inst_l2 = call_ops_under(ast, inst_l1[0]);
                assert_eq!(inst_l2.len(), 1);
                for h in [insts[0], inst_l1[0], inst_l2[0]] {
                    assert_eq!(stringized_literal_kind_in(session, h, lit), inst_want);
                }
                if inst_want == StringizedKind::LengthObserved {
                    assert_no_decay_of_literal_in_body(
                        ast,
                        ast.decls.function(inst_l2[0]).unwrap().body.unwrap(),
                        lit,
                        fn_name,
                    );
                }
            }

            // 5. Controls: concrete lambda in ordinary fn, resolved call in pattern lambda,
            //    constexpr fn with lambda, default-arg lambda, if-constexpr lambda -> ALL Unknown
            {
                let lit = find_literal_containing(ast, "ctrl_ord_lam");
                let f = find_fn_decls(ast, "ord_plain_lam")[0];
                let op = call_ops_under(ast, f)[0];
                assert_eq!(stringized_literal_kind_in(session, f, lit), StringizedKind::Unknown);
                assert_eq!(stringized_literal_kind_in(session, op, lit), StringizedKind::Unknown);
            }
            {
                let lit = find_literal_containing(ast, "ctrl_res_lam");
                let (pat, insts) = split_pattern_and_insts(ast, "pat_resolved_lam");
                let pat_op = call_ops_under(ast, pat)[0];
                let inst_op = call_ops_under(ast, insts[0])[0];
                for h in [pat, pat_op, insts[0], inst_op] {
                    assert_eq!(
                        stringized_literal_kind_in(session, h, lit),
                        StringizedKind::Unknown
                    );
                }
            }
            {
                let lit = find_literal_containing(ast, "ctrl_cexpr_fn");
                let (pat, _) = split_pattern_and_insts(ast, "cexpr_fn_lam");
                let pat_op = call_ops_under(ast, pat)[0];
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Unknown);
                assert_eq!(
                    stringized_literal_kind_in(session, pat_op, lit),
                    StringizedKind::Unknown
                );
            }
            {
                let lit = find_literal_containing(ast, "ctrl_ceval_lam");
                let (pat, _) = split_pattern_and_insts(ast, "consteval_lam");
                let pat_op = call_ops_under(ast, pat)[0];
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Unknown);
                assert_eq!(
                    stringized_literal_kind_in(session, pat_op, lit),
                    StringizedKind::Unknown
                );
            }
            {
                let lit = find_literal_containing(ast, "ctrl_defarg_lam");
                let (pat, _) = split_pattern_and_insts(ast, "defarg_lam");
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Unknown);
                for d in ast.decls.ids() {
                    if ast.call_op_lambda(d).is_some() {
                        assert_eq!(
                            stringized_literal_kind_in(session, d, lit),
                            StringizedKind::Unknown
                        );
                    }
                }
            }
            {
                let lit = find_literal_containing(ast, "ctrl_ifcexpr_lam");
                let (pat, _) = split_pattern_and_insts(ast, "ifcexpr_lam");
                let pat_op = call_ops_under(ast, pat)[0];
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Unknown);
                assert_eq!(
                    stringized_literal_kind_in(session, pat_op, lit),
                    StringizedKind::Unknown
                );
            }
            {
                let lit = find_literal_containing(ast, "ctrl_lam_arg");
                let (pat, _) = split_pattern_and_insts(ast, "lam_arg_callee");
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Unknown);
            }
        });
    }
}

fn check_restored_unit(ast: &Ast, sm: &SourceManager, pp: &kiln_pp::PpRecord, label: &str) {
    let cf = kiln_ast::ns_lookup::NsCounterfactual::default();
    let session = RequalSession::new(ast, sm, pp, &cf);
    super::assert_all_holders_agree_with_kind_in(ast, &session, &format!("wp5503 {label}"));

    // dependent
    let lit_dep = find_literal_containing(ast, "hw<T>");
    let (pat_dep, insts_dep) = split_pattern_and_insts(ast, "run_dep");
    assert_eq!(insts_dep.len(), 1, "{label}");
    assert_eq!(
        stringized_literal_kind_in(&session, pat_dep, lit_dep),
        StringizedKind::Deferred,
        "{label}"
    );
    assert_eq!(
        stringized_literal_kind_in(&session, insts_dep[0], lit_dep),
        StringizedKind::Decays,
        "{label}"
    );

    // twin (array-ref)
    let lit_twin = find_literal_containing(ast, "twin_arg");
    let (pat_twin, insts_twin) = split_pattern_and_insts(ast, "run_twin");
    assert_eq!(insts_twin.len(), 1, "{label}");
    assert_eq!(
        stringized_literal_kind_in(&session, pat_twin, lit_twin),
        StringizedKind::Deferred,
        "{label}"
    );
    assert_eq!(
        stringized_literal_kind_in(&session, insts_twin[0], lit_twin),
        StringizedKind::LengthObserved,
        "{label}"
    );
    assert_no_decay_of_literal_in_body(
        ast,
        ast.decls.function(insts_twin[0]).unwrap().body.unwrap(),
        lit_twin,
        label,
    );

    // lambda in pattern
    let lit_lam = find_literal_containing(ast, "lam_arg");
    let (pat_lam, insts_lam) = split_pattern_and_insts(ast, "run_lam");
    assert_eq!(insts_lam.len(), 1, "{label}");
    assert_eq!(
        stringized_literal_kind_in(&session, pat_lam, lit_lam),
        StringizedKind::Deferred,
        "{label}"
    );
    assert_eq!(
        stringized_literal_kind_in(&session, insts_lam[0], lit_lam),
        StringizedKind::Unknown,
        "{label}"
    );
}

#[allow(clippy::too_many_lines)]
#[test]
fn pch_and_module_image_restore_preserve_answers() {
    let header_body = r#"
namespace wp5503_dummy {}
namespace lib { struct S { const char *p; S(const char *q) : p(q) {} }; }
int rep_dep(const char *, int x) { return x; }
template<unsigned long N> int rep_twin(const char (&)[N], int x) { return int(N) + x; }
#define ONE(x) rep_dep(#x, x)
#define TWIN(x) rep_twin(#x, x)
template<class HE> int hw(lib::S s) { return s.p[0]; }
template<class T> struct PDep { int run_dep() { return ONE(hw<T>(lib::S("123"))); } };
template<class T> struct PTwin { int run_twin(T twin_arg) { return TWIN(twin_arg); } };
template<class T> struct PLamR { int run_lam(T lam_arg) { return [&]{ return ONE(lam_arg); }(); } };
"#;
    let pch_consumer = r"
namespace wp5503_consumer_ns {}
int use_pch() {
    return PDep<int>().run_dep() + PTwin<int>().run_twin(1) + PLamR<int>().run_lam(1);
}
";
    let mod_src = "export module wp5503_mod;\n\
         export namespace wp5503_dummy {}\n\
         export namespace lib { struct S { const char *p; S(const char *q) : p(q) {} }; }\n\
         export int rep_dep(const char *, int x) { return x; }\n\
         export template<unsigned long N> int rep_twin(const char (&)[N], int x) { return int(N) + x; }\n\
         #define ONE(x) rep_dep(#x, x)\n\
         #define TWIN(x) rep_twin(#x, x)\n\
         export template<class HE> int hw(lib::S s) { return s.p[0]; }\n\
         export template<class T> struct PDep { int run_dep() { return ONE(hw<T>(lib::S(\"123\"))); } };\n\
         export template<class T> struct PTwin { int run_twin(T twin_arg) { return TWIN(twin_arg); } };\n\
         export template<class T> struct PLamR { int run_lam(T lam_arg) { return [&]{ return ONE(lam_arg); }(); } };\n";
    let mod_consumer = r"
import wp5503_mod;
namespace wp5503_consumer_ns {}
int use_mod() {
    return PDep<int>().run_dep() + PTwin<int>().run_twin(1) + PLamR<int>().run_lam(1);
}
";

    for compat in [19u8, 22u8] {
        // 1. PCH snapshot restore
        {
            let scratch = Scratch::new();
            let hdr_path = scratch.write("wp5503.h", header_body);
            let pch_path = scratch.0.join("wp5503.pch");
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
            check_restored_unit(
                &tu.ast,
                &sm,
                pp.record().expect("pp record"),
                &format!("pch compat {compat}"),
            );
        }

        // 2. C++20 module image restore
        {
            let scratch = Scratch::new();
            let cppm = scratch.write("wp5503_mod.cppm", mod_src);
            let pcm = scratch.0.join("wp5503_mod.pcm");
            let use_cpp = scratch.write("use_mod.cpp", mod_consumer);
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
            assert_eq!(code, 0, "compat {compat} PCM build failed");

            let mod_flag = format!("-fmodule-file=wp5503_mod={}", pcm.display());
            let use_args = [
                "-std=c++20".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                "-fkiln-bmi-image".to_owned(),
                mod_flag,
                "-fsyntax-only".to_owned(),
                use_cpp.to_str().unwrap().to_owned(),
            ];
            let report = run_front_end("kiln++", &use_args, options(), |fe| {
                check_restored_unit(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().expect("pp record"),
                    &format!("bmi compat {compat}"),
                );
            })
            .unwrap();
            assert_eq!(report.errors, 0, "compat {compat} BMI consumer: {:?}", report.first_error);
        }
    }
}

#[test]
fn nested_macro_stringized_call_holders() {
    let header_dec = r"
namespace old::detail { template <class T> int take(T &) { return 1; } }
int check(const char*, int, int);
#define INNER(v, m) check(#v, v, m)
#define OUTER(e, m) INNER(old::detail::take(e), m)
";
    let header_arr = r"
namespace old::detail { template <class T> int take(T &) { return 1; } }
template<unsigned long N> int check(const char (&)[N], int, int);
#define INNER(v, m) check(#v, v, m)
#define OUTER(e, m) INNER(old::detail::take(e), m)
";
    let run_src = format!("{header_dec}\nint run(int x) {{ return OUTER(x, 1); }}\n");
    let use_dec_src = format!(
        "{header_dec}\ntemplate<class T> int use(T x) {{ return OUTER(x, 1); }}\ntemplate int use<int>(int);\n"
    );
    let use_arr_src = format!(
        "{header_arr}\ntemplate<class T> int use(T x) {{ return OUTER(x, 1); }}\ntemplate int use<int>(int);\n"
    );

    for compat in [19u8, 22u8] {
        parse_pinned(&run_src, compat, |fe, session| {
            let ast = fe.ast;
            let lit = find_literal_containing(ast, "old::detail::take");
            let fns = find_fn_decls(ast, "run");
            assert_eq!(fns.len(), 1);
            let k_in = stringized_literal_kind_in(session, fns[0], lit);
            let loc = ast.string_token_locs(lit).next().unwrap();
            let k_loc = stringized_literal_kind(session, loc);
            assert_eq!(k_in, StringizedKind::Decays);
            assert_eq!(k_loc, StringizedKind::Decays);
        });
        parse_pinned(&use_dec_src, compat, |fe, session| {
            let ast = fe.ast;
            let lit = find_literal_containing(ast, "old::detail::take");
            let (pat, insts) = split_pattern_and_insts(ast, "use");
            assert_eq!(insts.len(), 1);
            let k_pat = stringized_literal_kind_in(session, pat, lit);
            let k_inst = stringized_literal_kind_in(session, insts[0], lit);
            let loc = ast.string_token_locs(lit).next().unwrap();
            let k_loc = stringized_literal_kind(session, loc);
            assert_eq!(k_pat, StringizedKind::Deferred);
            assert_eq!(k_inst, StringizedKind::Decays);
            assert_eq!(k_loc, StringizedKind::Unknown);
        });
        parse_pinned(&use_arr_src, compat, |fe, session| {
            let ast = fe.ast;
            let lit = find_literal_containing(ast, "old::detail::take");
            let (pat, insts) = split_pattern_and_insts(ast, "use");
            assert_eq!(insts.len(), 1);
            let k_pat = stringized_literal_kind_in(session, pat, lit);
            let k_inst = stringized_literal_kind_in(session, insts[0], lit);
            let loc = ast.string_token_locs(lit).next().unwrap();
            let k_loc = stringized_literal_kind(session, loc);
            assert_eq!(k_pat, StringizedKind::Deferred);
            assert_eq!(k_inst, StringizedKind::LengthObserved);
            assert_eq!(k_loc, StringizedKind::Unknown);
            assert_no_decay_of_literal_in_body(
                ast,
                ast.decls.function(insts[0]).unwrap().body.unwrap(),
                lit,
                "use<int> arr",
            );
        });
    }
}

/// Checks the invariant that no non-pattern holder in `ast` ever answers
/// `StringizedKind::Deferred` for any string literal in the unit.
fn assert_no_non_pattern_holder_deferred(ast: &Ast, session: &RequalSession<'_, '_>, label: &str) {
    let mut lits = Vec::new();
    for i in 1..=ast.exprs.len() {
        let e = ExprId::new(u32::try_from(i).unwrap());
        if ast.exprs.get(e).kind() == ExprKind::StringLiteral {
            lits.push(e);
        }
    }
    for d in ast.decls.ids() {
        let Some(f) = ast.decls.function(d) else { continue };
        if f.body.is_none() {
            continue;
        }
        // Check whether `d` is itself a template pattern (own pattern, member
        // of a template pattern record, or a lambda whose enclosing owner is a
        // pattern).
        let is_pat = is_holder_pattern(ast, d);
        if is_pat {
            continue;
        }
        for &lit in &lits {
            let got = stringized_literal_kind_in(session, d, lit);
            assert_ne!(
                got,
                StringizedKind::Deferred,
                "{label}: non-pattern holder {d:?} ({:?}) answered Deferred for {lit:?}",
                ast.decls.get(d).name()
            );
        }
    }
}

fn is_holder_pattern(ast: &Ast, d: DeclId) -> bool {
    if is_pattern_fn(ast, d) {
        return true;
    }
    if ast.call_op_lambda(d).is_some()
        && let Some(closure) = ast.decls.get(d).ctx()
        && let Some(owner) = ast.closure_owner(closure)
    {
        return is_holder_pattern(ast, owner);
    }
    false
}

#[allow(clippy::too_many_lines)]
#[test]
fn non_pattern_holders_never_answer_deferred_and_bounds_and_exclusions() {
    // 1. Last declaration in the unit is a valid holder (1-based id == decls.len()).
    let last_decl_src = r"
#define S(x) #x
int rep(const char *, int x) { return x; }
int last() { return rep(S(zz_last), 1); }
";
    // 2. Last expression in the unit is a valid StringLiteral (1-based id == exprs.len()):
    //    no-panic boundary check (the append-only arena pushes every parent use after its
    //    literal child, so the final expression has no use and always answers Unknown).
    let last_expr_src = r"
#define S(x) #x
void last_expr_fn() { S(zz_last_expr); }
";
    // 3. Spec-listed exclusions + non-pattern-never-Deferred sweep.
    let excl_src = r#"
#define S(x) #x
int rep(const char *, int x) { return x; }
template<unsigned long N> int rep_arr(const char (&)[N], int x) { return int(N) + x; }

// Constexpr local generic lambda in a pattern
template<class T> int cexpr_local_gen(T x) {
    constexpr auto g = [](auto v) { return rep(S(cexpr_local_lit), v); };
    return g(x);
}
// Constexpr namespace-scope generic lambda
constexpr auto cexpr_ns_gen = [](auto v) { return rep(S(cexpr_ns_lit), v); };
// Non-namespace static inline class-member generic lambda
struct StaticMemberHost {
    static inline auto l = [](auto v) { return rep(S(static_member_lit), v); };
};
// Wide string literal on rhs of dependent <<
template<class T> int wide_shl(T &os) {
    return (void)(os << L"" S(wide_shl_lit)), 1;
}
// Generic lambdas in concrete holders (decayed + array-ref + uninstantiated)
int concrete_gen_arr() {
    auto g = [](auto v) { return rep_arr(S(cgen_arr_lit), v); };
    return g(1);
}
int concrete_gen_dec() {
    auto g = [](auto v) { return rep(S(cgen_dec_lit), v); };
    return g(1);
}
int concrete_gen_none() {
    auto g = [](auto v) { return rep_arr(S(cgen_none_lit), v); };
    (void)g;
    return 0;
}
// Escalated immediate lambda check: non-dependent consteval call on a parameter
// escalates the generic lambda's call-operator pattern itself (P2564), while the
// stringized literal sits in a deferred call.
consteval int ce_id(int x) { return x; }
auto esc_ns_gen = [](int a, auto v) { (void)ce_id(a); return rep(S(esc_lam_lit), v); };
int use_excl() {
    return cexpr_local_gen(1) + cexpr_ns_gen(1) + StaticMemberHost::l(1)
        + concrete_gen_arr() + concrete_gen_dec();
}
"#;

    for compat in [19u8, 22u8] {
        parse_pinned(last_decl_src, compat, |fe, session| {
            let ast = fe.ast;
            let fns = find_fn_decls(ast, "last");
            assert_eq!(fns.len(), 1);
            assert_eq!(
                fns[0].index() as usize,
                ast.decls.len(),
                "last() must be the final declaration (id == decls.len())"
            );
            let lit = find_literal_containing(ast, "zz_last");
            let loc = ast.string_token_locs(lit).next().unwrap();
            assert_eq!(stringized_literal_kind_in(session, fns[0], lit), StringizedKind::Decays);
            assert_eq!(stringized_literal_kind(session, loc), StringizedKind::Decays);
            assert_no_non_pattern_holder_deferred(ast, session, "last_decl");
        });

        parse_pinned(last_expr_src, compat, |fe, session| {
            let ast = fe.ast;
            let fns = find_fn_decls(ast, "last_expr_fn");
            assert_eq!(fns.len(), 1);
            let lit = find_literal_containing(ast, "zz_last_expr");
            assert_eq!(
                lit.index() as usize,
                ast.exprs.len(),
                "last literal must be the final expression (id == exprs.len())"
            );
            assert_eq!(stringized_literal_kind_in(session, fns[0], lit), StringizedKind::Unknown);
        });

        parse_pinned(excl_src, compat, |fe, session| {
            let ast = fe.ast;
            assert_no_non_pattern_holder_deferred(ast, session, &format!("excl compat={compat}"));

            // Constexpr local generic lambda in a pattern: pattern, specialization, and lambda ops all Unknown
            {
                let lit = find_literal_containing(ast, "cexpr_local_lit");
                let (pat, insts) = split_pattern_and_insts(ast, "cexpr_local_gen");
                assert_eq!(insts.len(), 1);
                for h in [pat, insts[0]] {
                    assert_eq!(
                        stringized_literal_kind_in(session, h, lit),
                        StringizedKind::Unknown
                    );
                    for op in call_ops_under(ast, h) {
                        assert_eq!(
                            stringized_literal_kind_in(session, op, lit),
                            StringizedKind::Unknown
                        );
                    }
                }
            }
            // Constexpr namespace-scope generic lambda: every call op Unknown
            {
                let lit = find_literal_containing(ast, "cexpr_ns_lit");
                let sym = ast.symbols().intern("cexpr_ns_gen");
                let var = ast
                    .decls
                    .ids()
                    .find(|&d| ast.decls.get(d).name() == kiln_ast::names::DeclName::ident(sym))
                    .unwrap();
                let ops = call_ops_under(ast, var);
                assert!(!ops.is_empty());
                for op in ops {
                    assert_eq!(
                        stringized_literal_kind_in(session, op, lit),
                        StringizedKind::Unknown
                    );
                }
            }
            // Static inline class-member generic lambda: every call op Unknown
            {
                let lit = find_literal_containing(ast, "static_member_lit");
                let sym = ast.symbols().intern("l");
                let var = ast
                    .decls
                    .ids()
                    .find(|&d| {
                        ast.decls.get(d).kind() == DeclKind::Var
                            && ast.decls.get(d).name() == kiln_ast::names::DeclName::ident(sym)
                    })
                    .unwrap();
                let ops = call_ops_under(ast, var);
                assert!(!ops.is_empty());
                for op in ops {
                    assert_eq!(
                        stringized_literal_kind_in(session, op, lit),
                        StringizedKind::Unknown
                    );
                }
            }
            // Wide string literal on rhs of dependent << -> Unknown
            {
                let lit = find_literal_containing(ast, "wide_shl_lit");
                let (pat, _) = split_pattern_and_insts(ast, "wide_shl");
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Unknown);
            }
            // Escalated immediate generic lambda (P2564): `is_immediate()` is true while
            // `constexpr_kind()` is `Constexpr` -> must stay Unknown.
            {
                let lit = find_literal_containing(ast, "esc_lam_lit");
                let sym = ast.symbols().intern("esc_ns_gen");
                let var = ast
                    .decls
                    .ids()
                    .find(|&d| ast.decls.get(d).name() == kiln_ast::names::DeclName::ident(sym))
                    .unwrap();
                let ops = call_ops_under(ast, var);
                assert!(!ops.is_empty());
                for &op in &ops {
                    let f = ast.decls.function(op).unwrap();
                    assert!(f.spec.is_immediate(), "expected P2564 escalated immediate lambda");
                    assert_eq!(
                        stringized_literal_kind_in(session, op, lit),
                        StringizedKind::Unknown
                    );
                }
            }
        });
    }
}

/// Pins that a concrete lambda call-operator specialization (or non-generic
/// lambda call operator instantiated inside a function template specialization)
/// holding a nested generic lambda never answers `Deferred` (must answer
/// `Unknown` at both compat 19 and 22), while the template pattern holders of
/// the same literals answer `Deferred` and the instantiated inner generic
/// lambda specializations answer `LengthObserved` (WP-5517).
#[allow(clippy::too_many_lines)]
#[test]
fn lambda_call_op_specializations_holding_nested_generic_lambda_answer_unknown() {
    let src = r"
#define S(x) #x
template<unsigned long N> int rep_arr(const char (&)[N], int x) { return int(N) + x; }
int a7() { auto o = [](auto a) { auto i = [](auto b) { return rep_arr(S(a7_lit), b); }; return i(a); }; return o(1); }
template<class T> int a7t(T t) { auto o = [](auto a) { auto i = [](auto b) { return rep_arr(S(a7t_lit), b); }; return i(a); }; return o(t); }
template<class T> int a12(T t) { auto n = [t]() { auto g = [](auto v) { return rep_arr(S(a12_lit), v); }; return g(t); }; return n(); }
int use() { return a7() + a7t(1) + a12(1); }
";

    for compat in [19u8, 22u8] {
        parse_pinned(src, compat, |fe, session| {
            let ast = fe.ast;
            assert_no_non_pattern_holder_deferred(
                ast,
                session,
                &format!("nested_gen_lambda_spec compat={compat}"),
            );

            // 1. a7(): ordinary function holding generic lambda `o`, whose
            //    instantiation `o::operator()<int>` holds nested generic lambda `i`.
            {
                let lit = find_literal_containing(ast, "a7_lit");
                let a7_fns = find_fn_decls(ast, "a7");
                assert_eq!(a7_fns.len(), 1);
                let a7_fn = a7_fns[0];
                let o_ops = call_ops_under(ast, a7_fn);
                let o_pat = *o_ops.iter().find(|&&d| is_pattern_fn(ast, d)).expect("o pattern");
                let o_spec =
                    *o_ops.iter().find(|&&d| !is_pattern_fn(ast, d)).expect("o::operator()<int>");
                let i_in_o_pat = call_ops_under(ast, o_pat);
                assert_eq!(i_in_o_pat.len(), 1);
                let i_in_o_spec = call_ops_under(ast, o_spec);
                let i_spec_pat =
                    *i_in_o_spec.iter().find(|&&d| is_pattern_fn(ast, d)).expect("i pattern");
                let i_spec_inst = *i_in_o_spec
                    .iter()
                    .find(|&&d| !is_pattern_fn(ast, d))
                    .expect("i::operator()<int>");

                // Non-pattern holders (`a7` and `o::operator()<int>`) must answer Unknown.
                assert_eq!(
                    stringized_literal_kind_in(session, a7_fn, lit),
                    StringizedKind::Unknown,
                    "compat={compat}: ordinary a7() must answer Unknown"
                );
                assert_eq!(
                    stringized_literal_kind_in(session, o_spec, lit),
                    StringizedKind::Unknown,
                    "compat={compat}: o::operator()<int> in a7 must answer Unknown"
                );
                // Pattern holders (`o` pattern and `i` patterns) answer Deferred because
                // `rep_arr(S(a7_lit), b)` is a deferred call in the pattern with no observer.
                for pat_h in [o_pat, i_in_o_pat[0], i_spec_pat] {
                    assert_eq!(
                        stringized_literal_kind_in(session, pat_h, lit),
                        StringizedKind::Deferred,
                        "compat={compat}: pattern holder in a7 must answer Deferred"
                    );
                }
                // Instantiated inner specialization binds `const char (&)[N]` -> LengthObserved.
                assert_eq!(
                    stringized_literal_kind_in(session, i_spec_inst, lit),
                    StringizedKind::LengthObserved,
                    "compat={compat}: i::operator()<int> in a7 observes array length"
                );
                assert_no_decay_of_literal_in_body(
                    ast,
                    ast.decls.function(i_spec_inst).unwrap().body.unwrap(),
                    lit,
                    "a7 i::operator()<int>",
                );
            }

            // 2. a7t<T>(): function template holding generic lambda `o`, whose
            //    instantiation `o::operator()<int>` inside `a7t<int>` holds generic lambda `i`.
            {
                let lit = find_literal_containing(ast, "a7t_lit");
                let (a7t_pat, a7t_insts) = split_pattern_and_insts(ast, "a7t");
                assert_eq!(a7t_insts.len(), 1);
                let a7t_inst = a7t_insts[0];
                let o_in_inst = call_ops_under(ast, a7t_inst);
                let o_inst_pat = *o_in_inst
                    .iter()
                    .find(|&&d| is_pattern_fn(ast, d))
                    .expect("o pattern in a7t<int>");
                let o_inst_spec = *o_in_inst
                    .iter()
                    .find(|&&d| !is_pattern_fn(ast, d))
                    .expect("o::operator()<int> in a7t<int>");
                let i_in_o_spec = call_ops_under(ast, o_inst_spec);
                let i_spec_pat = *i_in_o_spec
                    .iter()
                    .find(|&&d| is_pattern_fn(ast, d))
                    .expect("i pattern in a7t<int>");
                let i_spec_inst = *i_in_o_spec
                    .iter()
                    .find(|&&d| !is_pattern_fn(ast, d))
                    .expect("i::operator()<int> in a7t<int>");

                // Non-pattern holders (`a7t<int>` and `o::operator()<int>`) must answer Unknown.
                assert_eq!(
                    stringized_literal_kind_in(session, a7t_inst, lit),
                    StringizedKind::Unknown,
                    "compat={compat}: a7t<int> must answer Unknown"
                );
                assert_eq!(
                    stringized_literal_kind_in(session, o_inst_spec, lit),
                    StringizedKind::Unknown,
                    "compat={compat}: o::operator()<int> in a7t<int> must answer Unknown"
                );
                // Pattern holders (`a7t` pattern, `o` pattern in `a7t<int>`, and `i` pattern)
                // answer Deferred because the inner `rep_arr(S(a7t_lit), b)` call is deferred.
                for pat_h in [a7t_pat, o_inst_pat, i_spec_pat] {
                    assert_eq!(
                        stringized_literal_kind_in(session, pat_h, lit),
                        StringizedKind::Deferred,
                        "compat={compat}: pattern holder in a7t must answer Deferred"
                    );
                }
                assert_eq!(
                    stringized_literal_kind_in(session, i_spec_inst, lit),
                    StringizedKind::LengthObserved,
                    "compat={compat}: i::operator()<int> in a7t<int> observes array length"
                );
                assert_no_decay_of_literal_in_body(
                    ast,
                    ast.decls.function(i_spec_inst).unwrap().body.unwrap(),
                    lit,
                    "a7t<int> i::operator()<int>",
                );
            }

            // 3. a12<T>(): function template holding non-generic lambda `n`, whose
            //    concrete `operator()` inside `a12<int>` holds generic lambda `g`.
            {
                let lit = find_literal_containing(ast, "a12_lit");
                let (a12_pat, a12_insts) = split_pattern_and_insts(ast, "a12");
                assert_eq!(a12_insts.len(), 1);
                let a12_inst = a12_insts[0];
                let n_in_pat = call_ops_under(ast, a12_pat);
                assert_eq!(n_in_pat.len(), 1);
                let n_in_inst = call_ops_under(ast, a12_inst);
                assert_eq!(n_in_inst.len(), 1);
                let n_inst_op = n_in_inst[0];
                let g_in_n_inst = call_ops_under(ast, n_inst_op);
                let g_inst_pat = *g_in_n_inst
                    .iter()
                    .find(|&&d| is_pattern_fn(ast, d))
                    .expect("g pattern in a12<int>");
                let g_inst_spec = *g_in_n_inst
                    .iter()
                    .find(|&&d| !is_pattern_fn(ast, d))
                    .expect("g::operator()<int> in a12<int>");

                // Non-pattern holders (`a12<int>` and `n::operator()` in `a12<int>`) answer Unknown.
                assert_eq!(
                    stringized_literal_kind_in(session, a12_inst, lit),
                    StringizedKind::Unknown,
                    "compat={compat}: a12<int> must answer Unknown"
                );
                assert_eq!(
                    stringized_literal_kind_in(session, n_inst_op, lit),
                    StringizedKind::Unknown,
                    "compat={compat}: n::operator() in a12<int> must answer Unknown"
                );
                // Pattern holders (`a12` pattern, `n` pattern, and `g` pattern) answer Deferred
                // because `rep_arr(S(a12_lit), v)` is deferred with no observer in the pattern.
                for pat_h in [a12_pat, n_in_pat[0], g_inst_pat] {
                    assert_eq!(
                        stringized_literal_kind_in(session, pat_h, lit),
                        StringizedKind::Deferred,
                        "compat={compat}: pattern holder in a12 must answer Deferred"
                    );
                }
                assert_eq!(
                    stringized_literal_kind_in(session, g_inst_spec, lit),
                    StringizedKind::LengthObserved,
                    "compat={compat}: g::operator()<int> in a12<int> observes array length"
                );
                assert_no_decay_of_literal_in_body(
                    ast,
                    ast.decls.function(g_inst_spec).unwrap().body.unwrap(),
                    lit,
                    "a12<int> g::operator()<int>",
                );
            }
        });
    }
}
