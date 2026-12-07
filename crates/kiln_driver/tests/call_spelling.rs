//! WP-4544 & WP-4703: normalized expression flag evidence, Itanium call
//! spelling, non-signature contexts, and ADL-openness.

mod scratch;

use kiln_abi::mangle::{AnonIds, mangle_decl};
use kiln_abi::{
    CallSpellingContext, call_spelling_is_adl_open, call_spelling_uses_dependent_lookup,
    call_spelling_uses_dependent_lookup_in,
};
use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{ExprFlags, ExprKind};
use kiln_ast::ids::{DeclId, ExprId, StmtId};
use kiln_ast::roles::expr_roles;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

const SOURCE: &str = include_str!("../../../tests/mangle/call_lookup_flags.cpp");

fn function(ast: &Ast, name: &str, instance: bool) -> DeclId {
    let symbol = ast.symbols().get(name).unwrap();
    ast.decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).name().as_ident() == Some(symbol)
                && ast.decls.function(d).is_some_and(|f| f.body.is_some())
                && ast.spec_info(d).is_some() == instance
        })
        .unwrap_or_else(|| panic!("missing function {name} (instance={instance})"))
}

fn returned_call(ast: &Ast, function: DeclId) -> ExprId {
    let body = ast.decls.function(function).unwrap().body.unwrap();
    let ret = ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)).next().unwrap();
    only_call(ast, ast.stmts.return_value(ret).unwrap())
}

fn only_call(ast: &Ast, root: ExprId) -> ExprId {
    let mut pending = vec![root];
    let mut call = None;
    while let Some(e) = pending.pop() {
        if ast.exprs.get(e).kind() == ExprKind::CallExpr {
            assert!(call.replace(e).is_none());
        }
        pending.extend(ast.exprs.children(e, &ast.lists));
    }
    call.expect("expected a call")
}

fn check_dependent_calls(ast: &Ast, qualified: bool, compat: u32) {
    // Clang 19 and 22 emit these exact symbols for both spellings.
    let callee = if qualified { "L_Z3depiE" } else { "3dep" };
    for (name, prefix, argument) in [
        ("constrained", "_ZN1DI5EmptyE11constrainedIiEEiv", "sr1DE1n"),
        ("partial", "_ZN1PIP5EmptyE7partialIiEEiv", "sr1PIPT_EE1n"),
    ] {
        let pattern = function(ast, name, false);
        let instance = function(ast, name, true);
        let constraint = *ast.templates.trailing_requires.get(pattern).unwrap();
        let call = only_call(ast, constraint);
        for owner in [Some(pattern), Some(instance), None] {
            assert_eq!(
                call_spelling_uses_dependent_lookup(ast, call, owner, compat),
                !qualified,
                "{name} constraint with owner {owner:?}"
            );
        }
        assert!(!call_spelling_uses_dependent_lookup(
            ast,
            returned_call(ast, instance),
            Some(instance),
            compat
        ));
        assert_eq!(
            mangle_decl(ast, &mut AnonIds::new().with_clang_compat(compat), instance),
            format!("{prefix}Qgtcl{callee}{argument}ELi0E")
        );
    }
}

#[test]
fn expression_flags_follow_the_call_spelling_used_by_the_mangler() {
    let dir = scratch::scratch("call-lookup-flags");
    let input = dir.join("test.cpp");
    std::fs::write(&input, SOURCE).unwrap();
    for compat in [19, 22] {
        for qualified in [false, true] {
            let mut args = vec![
                "-std=c++23".to_owned(),
                format!("-fclang-compat={compat}"),
                "-fsyntax-only".to_owned(),
                input.to_str().unwrap().to_owned(),
            ];
            if qualified {
                args.push("-DQUALIFIED".to_owned());
            }
            let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |unit| {
                let ast = unit.ast;
                let ordinary = function(ast, "ordinary", false);
                let ordinary_pattern = function(ast, "ordinary_template", false);
                let ordinary_instance = function(ast, "ordinary_template", true);
                let plain_callee = function(ast, "f", false);
                let roles = expr_roles(ExprKind::CallExpr).flag_roles;
                for owner in [ordinary, ordinary_pattern, ordinary_instance] {
                    let call = returned_call(ast, owner);
                    let node = ast.exprs.get(call);
                    let mut target = ast.exprs.callee(call);
                    while ast.exprs.get(target).kind() == ExprKind::ImplicitCastExpr {
                        target = ast.exprs.operand(target);
                    }
                    assert_eq!(ast.first(ast.exprs.decl(target)), plain_callee);
                    assert_eq!(node.raw_bits() & roles.semantic, 0);
                    assert!(!call_spelling_uses_dependent_lookup(ast, call, Some(owner), compat));
                }
                let ordinary_call = returned_call(ast, ordinary);
                assert_eq!(
                    ast.exprs.get(ordinary_call).has(ExprFlags::DEPENDENT_CALLEE_LOOKUP),
                    !qualified
                );
                assert_eq!(
                    mangle_decl(ast, &mut AnonIds::new().with_clang_compat(compat), ordinary),
                    "_Z8ordinaryv"
                );
                assert_eq!(
                    mangle_decl(
                        ast,
                        &mut AnonIds::new().with_clang_compat(compat),
                        ordinary_instance
                    ),
                    "_Z17ordinary_templateIiEiv"
                );

                let constrained_pattern = function(ast, "ordinary_constraint", false);
                let constrained_instance = function(ast, "ordinary_constraint", true);
                let constraint = *ast.templates.trailing_requires.get(constrained_pattern).unwrap();
                let call = only_call(ast, constraint);
                assert!(!call_spelling_uses_dependent_lookup(
                    ast,
                    call,
                    Some(constrained_instance),
                    compat
                ));
                assert_eq!(
                    call_spelling_uses_dependent_lookup(ast, call, None, compat),
                    !qualified,
                    "unknown owner preserves the flagged ordinary callee spelling"
                );
                assert!(!call_spelling_uses_dependent_lookup(ast, constraint, None, compat));
                assert_eq!(
                    mangle_decl(
                        ast,
                        &mut AnonIds::new().with_clang_compat(compat),
                        constrained_instance
                    ),
                    "_Z19ordinary_constraintIiEivQgtclL_Z1fvEELi0E"
                );

                check_dependent_calls(ast, qualified, compat);
            })
            .unwrap();
            assert_eq!(report.errors, 0, "{:?}", report.first_error);
            assert_eq!(report.value, Some(()));
        }
    }
}

fn var_decl(ast: &Ast, name: &str) -> DeclId {
    let symbol = ast.symbols().get(name).unwrap();
    ast.decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::Var
                && ast.decls.get(d).name().as_ident() == Some(symbol)
        })
        .unwrap_or_else(|| panic!("missing var {name}"))
}

fn record_decl(ast: &Ast, name: &str, instance: bool) -> DeclId {
    let symbol = ast.symbols().get(name).unwrap();
    ast.decls
        .ids()
        .find(|&d| {
            matches!(
                ast.decls.get(d).kind(),
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
            ) && ast.decls.get(d).name().as_ident() == Some(symbol)
                && ast.decls.get(d).misc().is_definition()
                && ast.spec_info(d).is_some() == instance
        })
        .unwrap_or_else(|| panic!("missing record {name} (instance={instance})"))
}

fn static_asserts_in(ast: &Ast, ctx: DeclId) -> Vec<DeclId> {
    ast.members(ctx).filter(|&d| ast.decls.get(d).kind() == DeclKind::StaticAssert).collect()
}

fn calls_in_body(ast: &Ast, fn_decl: DeclId) -> Vec<ExprId> {
    let body = ast.decls.function(fn_decl).unwrap().body.unwrap();
    let mut out = Vec::new();
    for s in ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)) {
        let root = match ast.stmts.get(s).kind() {
            kiln_ast::stmt::StmtKind::ReturnStmt => ast.stmts.return_value(s),
            kiln_ast::stmt::StmtKind::ExprStmt => Some(ast.stmts.expr_stmt_expr(s)),
            _ => None,
        };
        if let Some(root) = root {
            out.push(only_call(ast, root));
        }
    }
    out
}

const NON_SIG_REPRO: &str = r"
#ifdef QUALIFIED
#define CALL ::acme::isPow2
#define DEP ::acme::dep
#else
#define CALL isPow2
#define DEP dep
#endif

namespace acme {
constexpr bool isPow2(int n) { return n > 0 && (n & (n - 1)) == 0; }
constexpr int dep(int n) { return n; }

template <int N>
struct Buf {
  static_assert(CALL(N));
  static constexpr bool static_ok = CALL(N);
  bool field_ok = CALL(N);
  enum { EnumOk = CALL(N) };
};
template struct Buf<8>;

static_assert(CALL(8));
constexpr bool ns_const_ok = CALL(8);
int ns_var_ok = CALL(1);

struct Base {
  static constexpr int n = 8;
  struct Arg {
    constexpr operator int() const { return 8; }
  };
  static constexpr Arg arg{};
};
struct Empty {};

template <class T>
struct DepHost : Base, T {
  static_assert(DEP(DepHost::n) > 0);
  static_assert(CALL(DepHost::arg));
  template <class U>
  static int constrained() requires (CALL(DepHost::arg)) {
    return 1;
  }
};
template struct DepHost<Empty>;
template int DepHost<Empty>::constrained<int>();
}
";

fn check_buf_members(ast: &Ast, instance: bool, qualified: bool, compat: u32) {
    let buf = record_decl(ast, "Buf", instance);
    let sas = static_asserts_in(ast, buf);
    assert_eq!(sas.len(), 1);
    let sa = sas[0];
    let call = only_call(ast, ast.decls.static_assert(sa).unwrap().cond);

    assert!(!call_spelling_uses_dependent_lookup(ast, call, Some(sa), compat));
    assert!(!call_spelling_uses_dependent_lookup_in(
        ast,
        call,
        CallSpellingContext::Owner(sa),
        compat
    ));
    assert!(!call_spelling_uses_dependent_lookup_in(
        ast,
        call,
        CallSpellingContext::NonSignature,
        compat
    ));
    let unknown_expected = !instance && !qualified;
    assert_eq!(
        call_spelling_uses_dependent_lookup(ast, call, None, compat),
        unknown_expected,
        "unknown owner keeps conservative fallback on flagged call (instance={instance})"
    );
    assert_eq!(
        call_spelling_uses_dependent_lookup_in(ast, call, CallSpellingContext::Unknown, compat),
        unknown_expected
    );
    assert!(
        !call_spelling_is_adl_open(ast, call),
        "isPow2(N) with int argument cannot use ADL (instance={instance})"
    );

    let static_ok = ast
        .members(buf)
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::Var
                && ast.decls.get(d).name().as_ident() == ast.symbols().get("static_ok")
        })
        .unwrap();
    let static_call = only_call(ast, ast.decls.var(static_ok).unwrap().init.unwrap());
    assert!(!call_spelling_uses_dependent_lookup(ast, static_call, Some(static_ok), compat));
    assert!(!call_spelling_is_adl_open(ast, static_call));

    let field_ok = ast
        .members(buf)
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::Field
                && ast.decls.get(d).name().as_ident() == ast.symbols().get("field_ok")
        })
        .unwrap();
    if let Some(init) = ast.decls.field(field_ok).unwrap().init {
        let field_call = only_call(ast, init);
        assert!(!call_spelling_uses_dependent_lookup(ast, field_call, Some(field_ok), compat));
        assert!(!call_spelling_is_adl_open(ast, field_call));
    }

    let enum_decl = ast.members(buf).find(|&d| ast.decls.get(d).kind() == DeclKind::Enum).unwrap();
    let enumerator = ast
        .members(enum_decl)
        .find(|&d| ast.decls.get(d).kind() == DeclKind::EnumConstant)
        .unwrap();
    if let Some(init) = ast.decls.enumerator(enumerator).unwrap().init {
        let enum_call = only_call(ast, init);
        assert!(!call_spelling_uses_dependent_lookup(ast, enum_call, Some(enumerator), compat));
        assert!(!call_spelling_is_adl_open(ast, enum_call));
    }
}

fn check_namespace_and_dep_host(
    ast: &Ast,
    qualified: bool,
    compat: u32,
    mangled_constrained: &mut Vec<String>,
) {
    let acme_ns = ast
        .members(ast.tu)
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::Namespace
                && ast.decls.get(d).name().as_ident() == ast.symbols().get("acme")
        })
        .unwrap();
    let ns_sas = static_asserts_in(ast, acme_ns);
    assert_eq!(ns_sas.len(), 1);
    let ns_sa = ns_sas[0];
    let ns_sa_call = only_call(ast, ast.decls.static_assert(ns_sa).unwrap().cond);
    assert!(!call_spelling_uses_dependent_lookup(ast, ns_sa_call, Some(ns_sa), compat));
    assert_eq!(call_spelling_uses_dependent_lookup(ast, ns_sa_call, None, compat), !qualified);
    assert!(!call_spelling_is_adl_open(ast, ns_sa_call));

    for vname in ["ns_const_ok", "ns_var_ok"] {
        let v = var_decl(ast, vname);
        let call = only_call(ast, ast.decls.var(v).unwrap().init.unwrap());
        assert!(!call_spelling_uses_dependent_lookup(ast, call, Some(v), compat));
        assert!(!call_spelling_uses_dependent_lookup_in(
            ast,
            call,
            CallSpellingContext::NonSignature,
            compat
        ));
        assert_eq!(call_spelling_uses_dependent_lookup(ast, call, None, compat), !qualified);
        assert!(!call_spelling_is_adl_open(ast, call));
    }

    let dep_host = record_decl(ast, "DepHost", false);
    let dep_sas = static_asserts_in(ast, dep_host);
    assert_eq!(dep_sas.len(), 2);

    let dep_int_call = only_call(ast, ast.decls.static_assert(dep_sas[0]).unwrap().cond);
    assert!(!call_spelling_uses_dependent_lookup(ast, dep_int_call, Some(dep_sas[0]), compat));
    assert_eq!(call_spelling_uses_dependent_lookup(ast, dep_int_call, None, compat), !qualified);
    assert!(!call_spelling_is_adl_open(ast, dep_int_call));

    let dep_arg_call = only_call(ast, ast.decls.static_assert(dep_sas[1]).unwrap().cond);
    assert!(!call_spelling_uses_dependent_lookup(ast, dep_arg_call, Some(dep_sas[1]), compat));
    assert_eq!(call_spelling_uses_dependent_lookup(ast, dep_arg_call, None, compat), !qualified);
    assert_eq!(
        call_spelling_is_adl_open(ast, dep_arg_call),
        !qualified,
        "class-type argument from dependent base must stay ADL-open"
    );

    let pattern = function(ast, "constrained", false);
    let instance = function(ast, "constrained", true);
    let req = *ast.templates.trailing_requires.get(pattern).unwrap();
    let req_call = only_call(ast, req);
    assert_eq!(
        call_spelling_uses_dependent_lookup(ast, req_call, Some(pattern), compat),
        !qualified
    );
    assert_eq!(call_spelling_uses_dependent_lookup(ast, req_call, None, compat), !qualified);
    assert_eq!(call_spelling_is_adl_open(ast, req_call), !qualified);
    mangled_constrained.push(mangle_decl(
        ast,
        &mut AnonIds::new().with_clang_compat(compat),
        instance,
    ));
}

#[test]
fn non_signature_contexts_and_buf_repro() {
    let dir = scratch::scratch("call-spelling-non-sig");
    let input = dir.join("test.cpp");
    std::fs::write(&input, NON_SIG_REPRO).unwrap();
    for compat in [19, 22] {
        let mut mangled_constrained = Vec::new();
        for qualified in [false, true] {
            let mut args = vec![
                "-std=c++23".to_owned(),
                format!("-fclang-compat={compat}"),
                "-fsyntax-only".to_owned(),
                input.to_str().unwrap().to_owned(),
            ];
            if qualified {
                args.push("-DQUALIFIED".to_owned());
            }
            let mut opts = FrontEndOptions::default();
            opts.written_refs = true;
            let report = run_front_end("kiln++", &args, opts, |unit| {
                let ast = unit.ast;
                for instance in [false, true] {
                    check_buf_members(ast, instance, qualified, compat);
                }
                let buf_pat = record_decl(ast, "Buf", false);
                let buf_sa = static_asserts_in(ast, buf_pat)[0];
                assert!(
                    ast.written_refs.iter().any(|(_, r)| r.enclosing == Some(buf_sa)),
                    "written_refs should record StaticAssert as enclosing"
                );
                check_namespace_and_dep_host(ast, qualified, compat, &mut mangled_constrained);
            })
            .unwrap();
            assert_eq!(report.errors, 0, "{:?}", report.first_error);
        }
        assert_ne!(mangled_constrained[0], mangled_constrained[1]);
    }
}

const ADL_SOURCE: &str = r"
namespace acme {
struct Tag {
  constexpr operator int() const { return 8; }
};
enum Color { Red = 1 };
struct Wrapper {
  constexpr Wrapper(int) {}
};

constexpr bool isPow2(int n) { return n > 0 && (n & (n - 1)) == 0; }
void take_zero() {}
void take_int(int) {}
void take_ptr(const int*) {}
void take_ref(const int&) {}
void take_fn_prim(int (*)(double, bool)) {}
void take_null(decltype(nullptr)) {}
void take_tag(Tag) {}
void take_tag_ptr(const Tag*) {}
void take_tag_ref(const Tag&) {}
void take_fn_tag(void (*)(Tag)) {}
void take_fn_ret_tag(Tag (*)()) {}
void take_fn_enum(void (*)(Color)) {}
void take_mptr(int Tag::*) {}
void take_wrap(Wrapper) {}
void take_with_default(int, Tag = {}) {}

void ovl(int) {}
void ovl(Tag) {}
void take_ovl(void (*)(int)) {}

int helper_prim(double, bool) { return 0; }
void helper_tag(Tag) {}
Tag helper_ret_tag() { return {}; }
void helper_enum(Color) {}

struct MemberHost {
  void mem(Tag) {}
  void call_member() {
    mem(Tag{});
  }
};

void non_dependent_cases() {
  int x = 8;
  int arr[4] = {1, 2, 3, 4};
  Tag t{};
  Tag tarr[2] = {};
  void (*fp)(Tag) = &take_tag;

  take_zero();
  take_int(x);
  take_ptr(&x);
  take_ptr(arr);
  take_ref(x);
  take_fn_prim(&helper_prim);
  take_null(nullptr);
  take_wrap(1);
  take_with_default(8);

  ::acme::take_tag(t);
  (take_tag)(t);
  fp(t);

  take_tag(t);
  take_int(t);
  take_int(Red);
  take_tag_ptr(&t);
  take_tag_ptr(tarr);
  take_tag_ref(t);
  take_fn_tag(&helper_tag);
  take_fn_ret_tag(&helper_ret_tag);
  take_fn_enum(&helper_enum);
  take_mptr(static_cast<int Tag::*>(nullptr));
  take_ovl(&ovl);
  take_ovl(ovl);
  take_int({8});
  take_int(static_cast<int>(t));
}

template <class T>
struct DepBase {
  struct Arg {};
};

template <class T>
struct DepDerived : DepBase<T> {
  static_assert(isPow2(typename DepBase<T>::Arg{}));
  static_assert(::acme::isPow2(typename DepBase<T>::Arg{}));
};

template <class T, class... Ts>
void dependent_cases(T t, Ts... ts) {
  take_int(t);
  ::acme::take_int(t);
  (take_int)(t);
  take_int(ts...);
}
}
";

#[test]
fn adl_open_semantic_cases_and_controls() {
    let dir = scratch::scratch("call-spelling-adl-open");
    let input = dir.join("test.cpp");
    std::fs::write(&input, ADL_SOURCE).unwrap();
    let args = vec![
        "-std=c++23".to_owned(),
        "-fsyntax-only".to_owned(),
        input.to_str().unwrap().to_owned(),
    ];
    let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |unit| {
        let ast = unit.ast;

        let f = function(ast, "non_dependent_cases", false);
        let calls = calls_in_body(ast, f);
        let expected = [
            ("take_zero()", false),
            ("take_int(x)", false),
            ("take_ptr(&x)", false),
            ("take_ptr(arr)", false),
            ("take_ref(x)", false),
            ("take_fn_prim(&helper_prim)", false),
            ("take_null(nullptr)", false),
            ("take_wrap(1)", false),
            ("take_with_default(8)", false),
            ("::acme::take_tag(t)", false),
            ("(take_tag)(t)", false),
            ("fp(t)", false),
            ("take_tag(t)", true),
            ("take_int(t)", true),
            ("take_int(Red)", true),
            ("take_tag_ptr(&t)", true),
            ("take_tag_ptr(tarr)", true),
            ("take_tag_ref(t)", true),
            ("take_fn_tag(&helper_tag)", true),
            ("take_fn_ret_tag(&helper_ret_tag)", true),
            ("take_fn_enum(&helper_enum)", true),
            ("take_mptr(nullptr)", true),
            ("take_ovl(&ovl)", true),
            ("take_ovl(ovl)", true),
            ("take_int({8})", true),
            ("take_int(static_cast<int>(t))", false),
        ];
        assert_eq!(calls.len(), expected.len());
        for (&call, &(label, want)) in calls.iter().zip(&expected) {
            assert_eq!(call_spelling_is_adl_open(ast, call), want, "case: {label}");
        }
        let first_arg = ast.lists.iter::<ExprId>(ast.exprs.call_args(calls[1])).next().unwrap();
        assert!(!call_spelling_is_adl_open(ast, first_arg));

        let call_member = function(ast, "call_member", false);
        let body = ast.decls.function(call_member).unwrap().body.unwrap();
        let stmt = ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)).next().unwrap();
        assert!(!call_spelling_is_adl_open(ast, ast.stmts.expr_stmt_expr(stmt)));

        let dep_derived = record_decl(ast, "DepDerived", false);
        let dep_sas = static_asserts_in(ast, dep_derived);
        assert_eq!(dep_sas.len(), 2);
        let unqual_dep = only_call(ast, ast.decls.static_assert(dep_sas[0]).unwrap().cond);
        let qual_dep = only_call(ast, ast.decls.static_assert(dep_sas[1]).unwrap().cond);
        assert!(call_spelling_is_adl_open(ast, unqual_dep));
        assert!(!call_spelling_is_adl_open(ast, qual_dep));

        let dep_fn = function(ast, "dependent_cases", false);
        let dep_calls = calls_in_body(ast, dep_fn);
        let dep_expected = [
            ("take_int(t)", true),
            ("::acme::take_int(t)", false),
            ("(take_int)(t)", false),
            ("take_int(ts...)", true),
        ];
        assert_eq!(dep_calls.len(), dep_expected.len());
        for (&call, &(label, want)) in dep_calls.iter().zip(&dep_expected) {
            assert_eq!(call_spelling_is_adl_open(ast, call), want, "dependent case: {label}");
        }
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
}

const TEMPLATE_ID_AND_METHOD_ADL_SOURCE: &str = r"
namespace other {
struct Tag {};
template <class>
struct TT {};
template <class T>
int f(void (*)(int)) {
  return 2;
}
}

namespace acme {
template <class T>
void helper(int) {}

template <template <class> class C>
void thelper(int) {}

struct S {
  template <class T>
  static void tsf(int) {}
  static void sm(int) {}
  static void sm(other::Tag) {}
  static void sm_plain(int) {}
  static void sm_tag(other::Tag) {}
  void nsm(int) {}
  int field = 0;
};

template <class T>
int f(...) {
  return 1;
}

void take_fn(void (*)(int)) {}
void take_fn_tag(void (*)(other::Tag)) {}
void take_mfn(void (S::*)(int)) {}
void take_mfield(int S::*) {}
void take_int(int) {}

template <class T>
int g_dep_addr() {
  return f<T>(&helper<other::Tag>);
}

template <class T>
int g_dep_decay() {
  return f<T>(helper<other::Tag>);
}

template <class T>
int g_dep_qual() {
  return ::acme::f<T>(&helper<other::Tag>);
}

template <class T>
int g_dep_tsf() {
  return f<T>(&S::tsf<other::Tag>);
}

template <class T>
int g_dep_ttp() {
  return f<T>(&thelper<other::TT>);
}

template int g_dep_addr<int>();
template int g_dep_decay<int>();
template int g_dep_qual<int>();
template int g_dep_tsf<int>();
template int g_dep_ttp<int>();

void template_id_and_method_cases() {
  S s{};

  f<int>(&helper<other::Tag>);
  f<int>(helper<other::Tag>);
  take_fn(&helper<other::Tag>);
  take_fn(helper<other::Tag>);
  ::acme::f<int>(&helper<other::Tag>);

  f<int>(&S::tsf<other::Tag>);
  f<int>(S::tsf<other::Tag>);
  take_fn(&S::tsf<other::Tag>);
  take_fn(S::tsf<other::Tag>);
  ::acme::f<int>(&S::tsf<other::Tag>);

  f<int>(&thelper<other::TT>);
  f<int>(thelper<other::TT>);
  take_fn(&thelper<other::TT>);
  take_fn(thelper<other::TT>);
  ::acme::f<int>(&thelper<other::TT>);

  take_fn(&S::sm);
  take_fn(S::sm);
  take_fn(&S::sm_plain);
  take_fn(S::sm_plain);
  take_fn(s.sm_plain);
  take_fn_tag(s.sm_tag);
  take_mfn(&S::nsm);
  take_mfield(&S::field);
  take_int(s.field);
}

constexpr bool isPow2(int n) { return n > 0 && (n & (n - 1)) == 0; }

template <auto N>
bool auto_nttp_unqual() {
  return isPow2(N);
}

template <auto N>
bool auto_nttp_qual() {
  return ::acme::isPow2(N);
}

template bool auto_nttp_unqual<8>();
template bool auto_nttp_qual<8>();
}
";

#[test]
fn adl_open_template_id_method_and_auto_nttp_cases() {
    let dir = scratch::scratch("call-spelling-template-id-adl");
    let input = dir.join("test.cpp");
    std::fs::write(&input, TEMPLATE_ID_AND_METHOD_ADL_SOURCE).unwrap();
    let args = vec![
        "-std=c++23".to_owned(),
        "-fsyntax-only".to_owned(),
        input.to_str().unwrap().to_owned(),
    ];
    let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |unit| {
        let ast = unit.ast;

        for (name, want) in [
            ("g_dep_addr", true),
            ("g_dep_decay", true),
            ("g_dep_qual", false),
            ("g_dep_tsf", true),
            ("g_dep_ttp", true),
        ] {
            for instance in [false, true] {
                let fn_decl = function(ast, name, instance);
                let call = returned_call(ast, fn_decl);
                assert_eq!(
                    call_spelling_is_adl_open(ast, call),
                    want,
                    "{name} (instance={instance})"
                );
            }
        }

        let cases = function(ast, "template_id_and_method_cases", false);
        let calls = calls_in_body(ast, cases);
        let expected = [
            ("f<int>(&helper<other::Tag>)", true),
            ("f<int>(helper<other::Tag>)", true),
            ("take_fn(&helper<other::Tag>)", true),
            ("take_fn(helper<other::Tag>)", true),
            ("::acme::f<int>(&helper<other::Tag>)", false),
            ("f<int>(&S::tsf<other::Tag>)", true),
            ("f<int>(S::tsf<other::Tag>)", true),
            ("take_fn(&S::tsf<other::Tag>)", true),
            ("take_fn(S::tsf<other::Tag>)", true),
            ("::acme::f<int>(&S::tsf<other::Tag>)", false),
            ("f<int>(&thelper<other::TT>)", true),
            ("f<int>(thelper<other::TT>)", true),
            ("take_fn(&thelper<other::TT>)", true),
            ("take_fn(thelper<other::TT>)", true),
            ("::acme::f<int>(&thelper<other::TT>)", false),
            ("take_fn(&S::sm)", true),
            ("take_fn(S::sm)", true),
            ("take_fn(&S::sm_plain)", false),
            ("take_fn(S::sm_plain)", false),
            ("take_fn(s.sm_plain)", false),
            ("take_fn_tag(s.sm_tag)", true),
            ("take_mfn(&S::nsm)", true),
            ("take_mfield(&S::field)", true),
            ("take_int(s.field)", false),
        ];
        assert_eq!(calls.len(), expected.len());
        for (&call, &(label, want)) in calls.iter().zip(&expected) {
            assert_eq!(call_spelling_is_adl_open(ast, call), want, "case: {label}");
        }

        // Pattern vs instantiated CallExpr for `template<auto N> bool f() { return isPow2(N); }`.
        let pat_unqual = returned_call(ast, function(ast, "auto_nttp_unqual", false));
        let inst_unqual = returned_call(ast, function(ast, "auto_nttp_unqual", true));
        assert!(
            call_spelling_is_adl_open(ast, pat_unqual),
            "pattern call isPow2(N) with auto NTTP is ADL-open"
        );
        assert!(
            !call_spelling_is_adl_open(ast, inst_unqual),
            "instantiated call isPow2(8) has non-dependent int argument"
        );

        let pat_qual = returned_call(ast, function(ast, "auto_nttp_qual", false));
        let inst_qual = returned_call(ast, function(ast, "auto_nttp_qual", true));
        assert!(!call_spelling_is_adl_open(ast, pat_qual));
        assert!(!call_spelling_is_adl_open(ast, inst_qual));
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
}

const CONSTEVAL_AND_LAMBDA_SOURCE: &str = r"
#ifdef QUALIFIED
#define CALL ::acme::isPow2
#define DEP ::acme::dep
#else
#define CALL isPow2
#define DEP dep
#endif

namespace acme {
constexpr bool isPow2(int n) { return n > 0 && (n & (n - 1)) == 0; }
constexpr int dep(int n) { return n; }

consteval {
  (void)CALL(8);
}

struct Base {
  static constexpr int n = 8;
  struct Arg {
    constexpr operator int() const { return 8; }
  };
  static constexpr Arg arg{};
};
struct Empty {};

template <int N>
struct BufLam {
  consteval {
    (void)CALL(N);
  }
  bool lam_field = [] { return CALL(N); }();
  static constexpr bool lam_static = [] { return CALL(N); }();
};
template struct BufLam<8>;

template <class T>
struct DepLam : Base, T {
  consteval {
    (void)DEP(DepLam::n);
  }
  bool dep_lam_field = [] { return CALL(DepLam::arg); }();
  static constexpr bool dep_lam_static = [] { return CALL(DepLam::arg); }();
};
template struct DepLam<Empty>;
}
";

fn closure_call_op_in_expr(ast: &Ast, root: ExprId) -> DeclId {
    let mut pending = vec![root];
    let mut found = None;
    while let Some(e) = pending.pop() {
        if ast.exprs.get(e).kind() == ExprKind::LambdaExpr {
            let op = ast.exprs.lambda(e).call_op.expect("lambda should have call operator");
            assert!(found.replace(op).is_none(), "expected single lambda in expression");
        }
        pending.extend(ast.exprs.children(e, &ast.lists));
    }
    found.expect("expected a LambdaExpr")
}

fn member_of(ast: &Ast, owner: DeclId, kind: DeclKind, name: &str) -> DeclId {
    let sym = ast.symbols().get(name);
    ast.members(owner)
        .find(|&d| ast.decls.get(d).kind() == kind && ast.decls.get(d).name().as_ident() == sym)
        .unwrap_or_else(|| panic!("missing {kind:?} {name}"))
}

fn check_consteval_and_lambdas(
    ast: &Ast,
    record_name: &str,
    field_name: &str,
    static_name: &str,
    expect_closure_dep: bool,
    compat: u32,
) {
    let rec = record_decl(ast, record_name, false);
    let cb =
        ast.members(rec).find(|&d| ast.decls.get(d).kind() == DeclKind::ConstevalBlock).unwrap();
    let cb_op = closure_call_op_in_expr(ast, ast.decls.static_assert(cb).unwrap().cond);
    let cb_call = calls_in_body(ast, cb_op)[0];
    assert!(!call_spelling_uses_dependent_lookup(ast, cb_call, Some(cb), compat));
    assert_eq!(
        call_spelling_uses_dependent_lookup(ast, cb_call, Some(cb_op), compat),
        expect_closure_dep,
        "{record_name} consteval closure operator receives the mangler answer"
    );
    assert!(!call_spelling_uses_dependent_lookup_in(
        ast,
        cb_call,
        CallSpellingContext::NonSignature,
        compat
    ));

    let field = member_of(ast, rec, DeclKind::Field, field_name);
    let field_op = closure_call_op_in_expr(ast, ast.decls.field(field).unwrap().init.unwrap());
    let field_call = returned_call(ast, field_op);
    assert!(!call_spelling_uses_dependent_lookup(ast, field_call, Some(field), compat));
    assert_eq!(
        call_spelling_uses_dependent_lookup(ast, field_call, Some(field_op), compat),
        expect_closure_dep,
        "{record_name} field-initializer lambda closure operator receives the mangler answer"
    );

    let svar = member_of(ast, rec, DeclKind::Var, static_name);
    let svar_op = closure_call_op_in_expr(ast, ast.decls.var(svar).unwrap().init.unwrap());
    let svar_call = returned_call(ast, svar_op);
    assert!(!call_spelling_uses_dependent_lookup(ast, svar_call, Some(svar), compat));
    assert_eq!(
        call_spelling_uses_dependent_lookup(ast, svar_call, Some(svar_op), compat),
        expect_closure_dep,
        "{record_name} static-member-initializer lambda closure operator receives the mangler answer"
    );
}

#[test]
fn consteval_blocks_and_lambda_initializer_owners() {
    let dir = scratch::scratch("call-spelling-consteval-lambda");
    let input = dir.join("test.cpp");
    std::fs::write(&input, CONSTEVAL_AND_LAMBDA_SOURCE).unwrap();
    for compat in [19, 22] {
        for qualified in [false, true] {
            let mut args = vec![
                "-std=c++26".to_owned(),
                format!("-fclang-compat={compat}"),
                "-fsyntax-only".to_owned(),
                input.to_str().unwrap().to_owned(),
            ];
            if qualified {
                args.push("-DQUALIFIED".to_owned());
            }
            let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |unit| {
                let ast = unit.ast;

                let acme_ns = member_of(ast, ast.tu, DeclKind::Namespace, "acme");
                let ns_cb = ast
                    .members(acme_ns)
                    .find(|&d| ast.decls.get(d).kind() == DeclKind::ConstevalBlock)
                    .unwrap();
                let ns_cb_op =
                    closure_call_op_in_expr(ast, ast.decls.static_assert(ns_cb).unwrap().cond);
                let ns_cb_call = calls_in_body(ast, ns_cb_op)[0];
                assert!(!call_spelling_uses_dependent_lookup(ast, ns_cb_call, Some(ns_cb), compat));
                assert!(!call_spelling_uses_dependent_lookup(
                    ast,
                    ns_cb_call,
                    Some(ns_cb_op),
                    compat
                ));
                assert_eq!(
                    call_spelling_uses_dependent_lookup(ast, ns_cb_call, None, compat),
                    !qualified
                );
                assert!(!call_spelling_is_adl_open(ast, ns_cb_call));

                check_consteval_and_lambdas(
                    ast,
                    "BufLam",
                    "lam_field",
                    "lam_static",
                    false,
                    compat,
                );
                check_consteval_and_lambdas(
                    ast,
                    "DepLam",
                    "dep_lam_field",
                    "dep_lam_static",
                    !qualified,
                    compat,
                );
            })
            .unwrap();
            assert_eq!(report.errors, 0, "{:?}", report.first_error);
        }
    }
}
