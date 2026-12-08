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
use kiln_ast::expr::{ExprDeps, ExprFlags, ExprKind};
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
    // WP-4785: `DepHost::n` is inherited through a class with a dependent base,
    // so it is type-dependent as in clang 19/22 and `dep(DepHost::n)` defers
    // lookup (including ADL) to instantiation unless qualified.
    assert_eq!(call_spelling_is_adl_open(ast, dep_int_call), !qualified);
    assert_eq!(ast.call_lookup_deferred_to_instantiation(dep_int_call), !qualified);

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

const WP4734_REPRO_AND_SHAPES: &str = r#"
namespace n {
struct S;
constexpr bool h(S, unsigned, long long&);
struct S {
  int val = 0;
  template <typename T> constexpr bool g(unsigned radix, T& r) const {
    long long v = 0;
    if (h(*this, radix, v)) return true;
    r = static_cast<T>(v);
    return false;
  }
  template <typename T> int call_this_non_tmpl() const {
    long long v = 0;
    return h(*this, 10u, v) ? 1 : 0;
  }
};
constexpr bool h(S s, unsigned radix, long long& out) {
  out = static_cast<long long>(s.val) + static_cast<long long>(radix);
  return radix == 0;
}

struct Tag {};
struct Box { long v; };
struct NestBox { Box b; int tag; };
constexpr int f_free(int) { return 1; }
constexpr int f_free(Tag) { return 2; }
constexpr int f_box(Box) { return 3; }
constexpr int f_nest_box(NestBox) { return 4; }
constexpr int f_pack(Tag) { return 5; }
constexpr int f_pack(Tag, int) { return 6; }
constexpr int f_pack(Tag, int, int) { return 7; }
constexpr int sink2(int a, int b) { return a + b; }
constexpr int f_def(int x = 0) { return x; }

template <class U> constexpr int ht(Tag) { return 10; }
template <class U> constexpr int ht(int) { return 11; }
template <int K> constexpr int ht_nttp(Tag) { return K; }
template <class T> using AliasInt = int;

struct Functor {
  constexpr int operator()(int x) const { return x; }
  constexpr int operator+(const Functor&) const { return 1; }
  constexpr bool operator!() const { return false; }
};
} // namespace n

constexpr int top_h(int x) { return x; }
constexpr int operator""_k(unsigned long long v) { return static_cast<int>(v); }

namespace probes {
using n::Tag;

template <class T> int p_type_dep(T t) { return f_free(t); }
template <class T> int p_adl_only(T t) { return adl_late(t); }
template <class... Ts> int p_type_pack(Tag tag, Ts... xs) { return f_pack(tag, xs...); }
template <int... Ns> int p_nttp_pack(Tag tag) { return f_pack(tag, Ns...); }
template <int... Ns> int p_unexpanded_nttp(Tag tag) { return n::sink2(f_pack(tag, Ns)...); }
template <int N> int p_val_dep_only() { return n::f_free(N); }
template <int N> int p_val_dep_unqual() { using n::f_free; return f_free(N); }
template <class T> int p_sizeof_arg() { using n::f_free; return f_free(static_cast<int>(sizeof(T))); }
template <class T> int p_braced_dep(T t) { using n::f_box; return f_box({t}); }
template <class T> int p_braced_nested_dep(T t) { using n::f_nest_box; return f_nest_box({{t}, 0}); }
template <class T> int p_braced_concrete() { using n::f_box; return f_box({1L}); }
template <int N> int p_braced_val_only() { using n::f_box; return f_box({N}); }

template <class T> int p_explicit_dep_targ(Tag tag) { using n::ht; return ht<T>(tag); }
template <int N> int p_explicit_nttp_targ(Tag tag) { using n::ht_nttp; return ht_nttp<N>(tag); }
template <class T> int p_explicit_concrete_dep_arg(T t) { using n::ht; return ht<int>(t); }
template <class T> int p_explicit_concrete_no_dep_arg(Tag tag) { using n::ht; return ht<int>(tag); }
template <class T> int p_explicit_alias_targ(Tag tag) { using n::ht; return ht<n::AliasInt<T>>(tag); }
template <class T> int p_explicit_qualified(Tag tag) { return n::ht<T>(tag); }
template <class T> int p_explicit_paren(Tag tag) { using n::ht; return (ht<T>)(tag); }

template <class T> int p_paren_callee(T t) { using n::f_free; return (f_free)(t); }
template <class T> int p_qual_callee(T t) { return n::f_free(t); }
template <class T> int p_global_qual_callee(T t) { return ::top_h(t); }

template <class T> int p_block_decl(T t) {
  int block_fn(int);
  return block_fn(t);
}
template <class T> int p_block_using(T t) {
  using n::f_free;
  return f_free(t);
}
template <class T> int p_fn_ptr(int (*fp)(int), T t) { return fp(t); }
template <class T> int p_dep_functor(T obj) { return obj(1); }
template <class T> int p_free_default_arg() { using n::f_def; return f_def(); }

template <class T> int p_op_binary_dep(T a, T b) { return a + b; }
template <class T> int p_op_binary_concrete() { n::Functor a, b; return a + b; }
template <class T> bool p_op_unary_concrete() { n::Functor a; return !a; }
template <class T> int p_op_call_functor() { n::Functor f; return f(1); }
template <class T> int p_udl() { return 12_k; }

struct NonTmplWithMember {
  int mem(int x) const { return x; }
  static int smem(int x) { return x; }
  template <class T> int p_this_mem(T t) const { return this->mem(t); }
  template <class T> int p_implicit_mem(T t) const { return mem(t); }
  template <class T> int p_this_smem(T t) const { return this->smem(t); }
  template <class T> int p_implicit_smem(T t) const { return smem(t); }
};
template <class T> int p_obj_mem(NonTmplWithMember obj, T t) { return obj.mem(t); }

template <class U> struct CT {
  static constexpr int val = 7;
  static int sdm;
  int mem(int x) const { return x; }
  static int smem(int x) { return x; }
  static int dm(int x = CT::val) { return x; }
  template <class V> static int mem_t(int x) { return x; }

  int p_ct_this() const { return f_ct(*this); }
  template <class T> int p_ct_member_tmpl_this() const { return f_ct(*this); }
  int p_ct_implicit_mem(U u) const { return mem(u); }
  int p_ct_implicit_smem(U u) const { return smem(u); }
  int p_ct_mem_t(U u) const { return mem_t<int>(u); }
  int p_ct_default_arg() const { return dm(); }
  int p_ct_sdm() const { using n::f_free; return f_free(sdm); }
};
template <class U> int CT<U>::sdm = 1;
template <class U> int f_ct(const CT<U>&) { return 42; }

// Trigger instantiations for repro and template-local verification.
constexpr bool test_repro() {
  n::S s{30};
  int ri = 0;
  long rl = 0;
  bool b1 = s.g(12u, ri);
  bool b2 = s.g(0u, rl);
  return !b1 && ri == 42 && b2 && rl == 0;
}
static_assert(test_repro());

// Static local & structured binding in template: not instantiation-dependent,
// still remapped per specialization.
struct GlobalBox { using type = int; int a; int b; };
template <class T> constexpr int p_static_and_binding(int x) {
  static int counter = 0;
  (void)counter;
  GlobalBox gb{x, x + 1};
  auto [ba, bb] = gb;
  decltype(ba)::type_absent_check:;
  return n::f_free(ba) + n::f_free(bb);
}
} // namespace probes

// Late ADL candidate for adl_late(Tag).
namespace n {
constexpr int adl_late(Tag) { return 99; }
} // namespace n

int instantiate_probes() {
  probes::CT<int> ct;
  return probes::p_type_dep(n::Tag{})
      + probes::p_adl_only(n::Tag{})
      + probes::p_type_pack(n::Tag{}, 1)
      + probes::p_nttp_pack<1, 2>(n::Tag{})
      + probes::p_unexpanded_nttp<1, 2>(n::Tag{})
      + ct.p_ct_this()
      + ct.p_ct_member_tmpl_this<double>();
}
"#;

fn find_fn_in(ast: &Ast, parent: DeclId, name: &str, instance: bool) -> DeclId {
    let symbol = ast.symbols().get(name).unwrap();
    ast.decls
        .ids()
        .find(|&d| {
            let n = ast.decls.get(d);
            n.ctx() == Some(parent)
                && n.name().as_ident() == Some(symbol)
                && ast.decls.function(d).is_some_and(|f| f.body.is_some())
                && ast.spec_info(d).is_some() == instance
        })
        .unwrap_or_else(|| panic!("missing function {name} in {parent:?} (instance={instance})"))
}

fn find_first_call_in_body(ast: &Ast, func: DeclId) -> ExprId {
    let body = ast.decls.function(func).unwrap().body.unwrap();
    let mut found = Vec::new();
    let mut stmts = vec![body];
    let mut exprs = Vec::new();
    while let Some(s) = stmts.pop() {
        let sn = ast.stmts.get(s);
        match sn.kind() {
            kiln_ast::stmt::StmtKind::CompoundStmt => {
                stmts.extend(ast.lists.iter::<StmtId>(ast.stmts.compound_body(s)));
            }
            kiln_ast::stmt::StmtKind::IfStmt => {
                let d = ast.stmts.if_data(s);
                if let Some(c) = d.cond {
                    exprs.push(c);
                }
                if let Some(t) = d.then {
                    stmts.push(t);
                }
                if let Some(e) = d.els {
                    stmts.push(e);
                }
            }
            kiln_ast::stmt::StmtKind::ReturnStmt => {
                if let Some(v) = ast.stmts.return_value(s) {
                    exprs.push(v);
                }
            }
            kiln_ast::stmt::StmtKind::ExprStmt => {
                exprs.push(ast.stmts.expr_stmt_expr(s));
            }
            _ => {}
        }
    }
    while let Some(e) = exprs.pop() {
        let k = ast.exprs.get(e).kind();
        if matches!(
            k,
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr
        ) {
            found.push(e);
        }
        exprs.extend(ast.exprs.children(e, &ast.lists));
    }
    assert!(
        !found.is_empty(),
        "expected call in {:?} ({:?})",
        func,
        ast.decls.get(func).name().as_ident().map(|s| ast.symbols().as_str(s))
    );
    found[0]
}

fn all_calls_in_fn(ast: &Ast, func: DeclId) -> Vec<ExprId> {
    let body = ast.decls.function(func).unwrap().body.unwrap();
    let mut found = Vec::new();
    let mut stmts = vec![body];
    let mut exprs = Vec::new();
    while let Some(s) = stmts.pop() {
        let sn = ast.stmts.get(s);
        match sn.kind() {
            kiln_ast::stmt::StmtKind::CompoundStmt => {
                stmts.extend(ast.lists.iter::<StmtId>(ast.stmts.compound_body(s)));
            }
            kiln_ast::stmt::StmtKind::IfStmt => {
                let d = ast.stmts.if_data(s);
                if let Some(c) = d.cond {
                    exprs.push(c);
                }
                if let Some(t) = d.then {
                    stmts.push(t);
                }
                if let Some(e) = d.els {
                    stmts.push(e);
                }
            }
            kiln_ast::stmt::StmtKind::ReturnStmt => {
                if let Some(v) = ast.stmts.return_value(s) {
                    exprs.push(v);
                }
            }
            kiln_ast::stmt::StmtKind::ExprStmt => {
                exprs.push(ast.stmts.expr_stmt_expr(s));
            }
            _ => {}
        }
    }
    while let Some(e) = exprs.pop() {
        let k = ast.exprs.get(e).kind();
        if matches!(
            k,
            ExprKind::CallExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::CXXOperatorCallExpr
                | ExprKind::BinaryOperator
                | ExprKind::UnaryOperator
        ) {
            found.push(e);
        }
        exprs.extend(ast.exprs.children(e, &ast.lists));
    }
    found
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers repro and all [temp.dep]/2 and [temp.dep.candidate] call shapes"
)]
fn wp4734_repro_and_call_lookup_deferred_to_instantiation() {
    let dir = scratch::scratch("wp4734-adl-deferred");
    let input = dir.join("test.cpp");
    // Strip the stray label line if not needed; keep clean C++23 source.
    let src = WP4734_REPRO_AND_SHAPES.replace("decltype(ba)::type_absent_check:;\n", "");
    std::fs::write(&input, &src).unwrap();

    for compat in [19, 22] {
        let args = vec![
            "-std=c++23".to_owned(),
            format!("-fclang-compat={compat}"),
            "-fsyntax-only".to_owned(),
            input.to_str().unwrap().to_owned(),
        ];
        let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |unit| {
            let ast = unit.ast;

            // 1. Exact WP-4734 repro: n::S::g pattern and instantiation.
            let ns_n = member_of(ast, ast.tu, DeclKind::Namespace, "n");
            let rec_s = ast
                .members(ns_n)
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && ast.decls.get(d).name().as_ident() == ast.symbols().get("S")
                        && ast.decls.record(d).is_some_and(|r| {
                            r.defn.contains(kiln_ast::decl::DefinitionBits::COMPLETE)
                        })
                })
                .unwrap();
            let g_pat = find_fn_in(ast, rec_s, "g", false);
            let g_inst = find_fn_in(ast, rec_s, "g", true);
            let pat_call = find_first_call_in_body(ast, g_pat);
            let inst_call = find_first_call_in_body(ast, g_inst);

            let pat_deps = ast.exprs.get(pat_call).deps();
            assert!(
                !pat_deps.contains(ExprDeps::INSTANTIATION),
                "compat={compat}: repro call must not be INSTANTIATION-dependent, got {pat_deps:?}"
            );
            assert!(!pat_deps.contains(ExprDeps::TYPE));
            assert!(!pat_deps.contains(ExprDeps::VALUE));
            assert!(pat_deps.contains(ExprDeps::LOCAL));
            assert!(!ast.exprs.get(pat_call).is_instantiation_dependent());
            assert!(!ast.call_lookup_deferred_to_instantiation(pat_call));
            // Contrast: ADL was open at definition time because S is in namespace n.
            assert!(call_spelling_is_adl_open(ast, pat_call));

            // Instantiated call has NONE deps and remapped radix/v declarations.
            assert_eq!(ast.exprs.get(inst_call).deps(), ExprDeps::NONE);
            assert!(!ast.call_lookup_deferred_to_instantiation(inst_call));
            let pat_args: Vec<ExprId> = ast.lists.iter(ast.exprs.call_args(pat_call)).collect();
            let inst_args: Vec<ExprId> = ast.lists.iter(ast.exprs.call_args(inst_call)).collect();
            assert_eq!(pat_args.len(), 3);
            assert_eq!(inst_args.len(), 3);
            // Arg 2 is `v`: must be remapped to the instantiation's local VarDecl.
            let pat_v = ast.exprs.decl(pat_args[2]);
            let inst_v = ast.exprs.decl(inst_args[2]);
            assert_ne!(pat_v, inst_v, "instantiated call must remap local v");
            assert_eq!(ast.decls.get(inst_v).ctx(), Some(g_inst));

            // Non-template class *this with local v: also not INSTANTIATION-dependent.
            let non_tmpl_this = find_fn_in(ast, rec_s, "call_this_non_tmpl", false);
            let non_tmpl_this_call = find_first_call_in_body(ast, non_tmpl_this);
            assert!(!ast.exprs.get(non_tmpl_this_call).is_instantiation_dependent());
            assert!(!ast.call_lookup_deferred_to_instantiation(non_tmpl_this_call));

            // 2. Comprehensive [temp.dep]/2 & [temp.dep.candidate] probes.
            let ns_p = member_of(ast, ast.tu, DeclKind::Namespace, "probes");

            let deferred_true = [
                "p_type_dep",
                "p_adl_only",
                "p_type_pack",
                "p_nttp_pack",
                "p_braced_dep",
                "p_braced_nested_dep",
                "p_explicit_dep_targ",
                "p_explicit_nttp_targ",
                "p_explicit_concrete_dep_arg",
                "p_block_using",
            ];
            for name in deferred_true {
                let f = find_fn_in(ast, ns_p, name, false);
                let call = find_first_call_in_body(ast, f);
                assert!(
                    ast.call_lookup_deferred_to_instantiation(call),
                    "compat={compat}: expected deferred=true for {name}"
                );
            }

            // Instantiated calls of deferred patterns return false.
            for name in ["p_type_dep", "p_adl_only", "p_type_pack", "p_nttp_pack"] {
                let f_inst = find_fn_in(ast, ns_p, name, true);
                let call = find_first_call_in_body(ast, f_inst);
                assert!(
                    !ast.call_lookup_deferred_to_instantiation(call),
                    "compat={compat}: instantiated {name} must return false"
                );
            }

            // Unexpanded NTTP pack: outer sink2(f_pack(tag, Ns)...) has PackExpansionExpr
            // (qualified n::sink2 -> false), inner f_pack(tag, Ns) has concrete int arg -> false!
            let f_unexp = find_fn_in(ast, ns_p, "p_unexpanded_nttp", false);
            for call in all_calls_in_fn(ast, f_unexp) {
                if ast.exprs.get(call).kind() == ExprKind::CallExpr {
                    assert!(
                        !ast.call_lookup_deferred_to_instantiation(call),
                        "compat={compat}: unexpanded int... pack call must return false"
                    );
                }
            }

            let deferred_false = [
                ("p_val_dep_only", true),
                ("p_val_dep_unqual", true),
                ("p_sizeof_arg", true),
                ("p_braced_concrete", false),
                ("p_braced_val_only", true),
                ("p_explicit_concrete_no_dep_arg", false),
                ("p_explicit_alias_targ", false),
                ("p_explicit_qualified", true),
                ("p_explicit_paren", true),
                ("p_paren_callee", true),
                ("p_qual_callee", true),
                ("p_global_qual_callee", true),
                ("p_block_decl", true),
                ("p_fn_ptr", true),
                ("p_dep_functor", true),
                ("p_free_default_arg", false),
                ("p_obj_mem", true),
                ("p_udl", false),
            ];
            for (name, expect_inst_dep) in deferred_false {
                let f = find_fn_in(ast, ns_p, name, false);
                let call = find_first_call_in_body(ast, f);
                assert!(
                    !ast.call_lookup_deferred_to_instantiation(call),
                    "compat={compat}: expected deferred=false for {name}"
                );
                assert_eq!(
                    ast.exprs.get(call).is_instantiation_dependent(),
                    expect_inst_dep,
                    "compat={compat}: unexpected INSTANTIATION dep for {name}: {:?}",
                    ast.exprs.get(call).deps()
                );
            }

            // Operator-syntax calls are explicitly out of scope and return false.
            for name in [
                "p_op_binary_dep",
                "p_op_binary_concrete",
                "p_op_unary_concrete",
                "p_op_call_functor",
            ] {
                let f = find_fn_in(ast, ns_p, name, false);
                let ops = all_calls_in_fn(ast, f);
                assert!(!ops.is_empty(), "expected operator expr in {name}");
                for e in ops {
                    assert!(
                        !ast.call_lookup_deferred_to_instantiation(e),
                        "compat={compat}: operator syntax in {name} must return false"
                    );
                }
            }

            // Member calls inside non-template class.
            let non_tmpl_cls = member_of(ast, ns_p, DeclKind::CXXRecord, "NonTmplWithMember");
            for name in ["p_this_mem", "p_implicit_mem", "p_this_smem", "p_implicit_smem"] {
                let f = find_fn_in(ast, non_tmpl_cls, name, false);
                let call = find_first_call_in_body(ast, f);
                assert!(
                    !ast.call_lookup_deferred_to_instantiation(call),
                    "compat={compat}: member call {name} must return false"
                );
            }

            // Class template CT<U>: *this IS type-dependent -> true; member calls & sdm -> false.
            let ct_pat = ast
                .decls
                .ids()
                .find(|&d| {
                    let n = ast.decls.get(d);
                    n.ctx() == Some(ns_p)
                        && n.kind() == DeclKind::CXXRecord
                        && n.name().as_ident() == ast.symbols().get("CT")
                        && ast.spec_info(d).is_none()
                        && ast.decls.record(d).is_some_and(|r| {
                            r.defn.contains(kiln_ast::decl::DefinitionBits::COMPLETE)
                        })
                })
                .unwrap();
            for name in ["p_ct_this", "p_ct_member_tmpl_this"] {
                let f = find_fn_in(ast, ct_pat, name, false);
                let call = find_first_call_in_body(ast, f);
                assert!(
                    ast.call_lookup_deferred_to_instantiation(call),
                    "compat={compat}: class template *this in {name} must return true"
                );
                assert!(ast.exprs.get(call).is_instantiation_dependent());
            }
            for name in
                ["p_ct_implicit_mem", "p_ct_implicit_smem", "p_ct_mem_t", "p_ct_default_arg"]
            {
                let f = find_fn_in(ast, ct_pat, name, false);
                let call = find_first_call_in_body(ast, f);
                assert!(
                    !ast.call_lookup_deferred_to_instantiation(call),
                    "compat={compat}: class template member {name} must return false"
                );
            }
            // Static data member of CT<U>: concrete type int, so NOT deferred,
            // but STILL instantiation-dependent (matches Clang 19 & 22).
            let f_sdm = find_fn_in(ast, ct_pat, "p_ct_sdm", false);
            let call_sdm = find_first_call_in_body(ast, f_sdm);
            assert!(!ast.call_lookup_deferred_to_instantiation(call_sdm));
            assert!(ast.exprs.get(call_sdm).is_instantiation_dependent());

            // Static local + structured binding inside template: not INSTANTIATION-dependent.
            let f_sb = find_fn_in(ast, ns_p, "p_static_and_binding", false);
            for call in all_calls_in_fn(ast, f_sb) {
                if ast.exprs.get(call).kind() == ExprKind::CallExpr {
                    assert!(!ast.exprs.get(call).is_instantiation_dependent());
                    assert!(!ast.call_lookup_deferred_to_instantiation(call));
                }
            }
        })
        .unwrap();
        assert_eq!(report.errors, 0, "compat={compat}: {:?}", report.first_error);
    }
}

/// Soundness & Clang 19/22 parity probes for WP-4734:
/// - Definition-time vs instantiation-time ADL binding with late overloads;
/// - Mangling of `sizeof(h(radix))` inside dependent return types matches
///   Clang 19 and 22 (`Lm1E`, not `szcl...`);
/// - Instantiation-time diagnostics on expressions using template locals still fire.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers soundness, mangling parity, and diagnostic probes"
)]
fn wp4734_soundness_and_mangling_parity() {
    let dir = scratch::scratch("wp4734-soundness");
    let ok_src = r"
namespace n {
struct Tag {};
struct Box { long v; };
constexpr int pick(Tag, long) { return 1; }
constexpr int pick_box(Tag, Box) { return 10; }
template <class U> constexpr int pick_t(Tag) { return 100; }
template <class U> using Alias = int;
bool h2(unsigned);
template <int K> struct Sized {};

struct S {
  template <typename T>
  auto mangle_probe(unsigned radix) const -> Sized<sizeof(h2(radix)) + 0 * sizeof(T)> {
    return {};
  }
};

// Bound at definition time (no type-dependent arg):
template <typename T> constexpr int bound_local(Tag t) {
  int x = 1;
  return pick(t, x);
}
template <int N> constexpr int bound_nttp(Tag t) { return pick(t, N); }
template <typename T> constexpr int bound_paren(T x) { return (pick)(Tag{}, x); }
template <typename T> constexpr int bound_qual(T x) { return n::pick(Tag{}, x); }
template <int N> constexpr int bound_braced_nttp(Tag t) { return pick_box(t, {N}); }
template <typename T> constexpr int bound_alias_targ(Tag t) { return pick_t<Alias<T>>(t); }

// Deferred to instantiation (type-dependent arg / pack expansion / dependent template-id):
template <typename T> constexpr int deferred_dep_arg(Tag t, T x) { return pick(t, x); }
template <int... Ns> constexpr int deferred_pack(Tag t) { return pick(t, Ns...); }
} // namespace n

// Better overloads declared AFTER the template definitions:
namespace n {
constexpr int pick(Tag, int) { return 2; }
constexpr int pick(Tag) { return 3; }
struct BetterBox { int v; };
constexpr int pick_box(Tag, BetterBox) { return 20; }
} // namespace n

static_assert(n::bound_local<double>(n::Tag{}) == 1);
static_assert(n::bound_nttp<5>(n::Tag{}) == 1);
static_assert(n::bound_paren(1) == 1);
static_assert(n::bound_qual(1) == 1);
static_assert(n::bound_braced_nttp<5>(n::Tag{}) == 10);
static_assert(n::bound_alias_targ<double>(n::Tag{}) == 100);
static_assert(n::deferred_dep_arg(n::Tag{}, 1) == 2);
static_assert(n::deferred_pack<>(n::Tag{}) == 3);

void instantiate_mangle(n::S s) { (void)s.mangle_probe<int>(10); }
";
    let input = dir.join("ok.cpp");
    std::fs::write(&input, ok_src).unwrap();

    for compat in [19, 22] {
        let args = vec![
            "-std=c++23".to_owned(),
            format!("-fclang-compat={compat}"),
            "-fsyntax-only".to_owned(),
            input.to_str().unwrap().to_owned(),
        ];
        let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |unit| {
            let ast = unit.ast;
            let ns_n = member_of(ast, ast.tu, DeclKind::Namespace, "n");
            let rec_s = ast
                .members(ns_n)
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && ast.decls.get(d).name().as_ident() == ast.symbols().get("S")
                        && ast.decls.record(d).is_some_and(|r| {
                            r.defn.contains(kiln_ast::decl::DefinitionBits::COMPLETE)
                        })
                })
                .unwrap();
            let inst = find_fn_in(ast, rec_s, "mangle_probe", true);
            let mangled = mangle_decl(ast, &mut AnonIds::new().with_clang_compat(compat), inst);
            assert_eq!(
                mangled, "_ZNK1n1S12mangle_probeIiEENS_5SizedIXplLm1EmlLi0EstT_EEEj",
                "compat={compat}: mangling must match clang 19 & 22"
            );
        })
        .unwrap();
        assert_eq!(report.errors, 0, "compat={compat}: {:?}", report.first_error);
    }

    // Diagnostic probe: non-dependent call using template local/param still
    // participates in instantiation-time diagnostics (e.g., consteval check /
    // runtime arg to consteval) and matches clang 19 & 22.
    let diag_src = r"
consteval int must_be_const(int x) { return x + 1; }
struct S {
  template <class T> int bad(int radix) const {
    return must_be_const(radix);
  }
};
int use(S s) { return s.bad<int>(3); }
";
    let diag_input = dir.join("diag.cpp");
    std::fs::write(&diag_input, diag_src).unwrap();
    for compat in [19, 22] {
        let args = vec![
            "-std=c++23".to_owned(),
            format!("-fclang-compat={compat}"),
            "-fsyntax-only".to_owned(),
            diag_input.to_str().unwrap().to_owned(),
        ];
        let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |_| {}).unwrap();
        assert!(
            report.errors > 0,
            "compat={compat}: consteval call with template param must be diagnosed"
        );
    }
}

/// WP-4734: `ExprDeps::LOCAL`, `ExprNode::is_instantiation_dependent`, and
/// `Ast::call_lookup_deferred_to_instantiation` round-trip faithfully across
/// both a native BMI declaration image (`-fkiln-bmi-image`) and a PCH snapshot
/// (`-include-pch`), keeping `ExprDeps::INSTANTIATION` clear on non-dependent
/// local/parameter references while still remapping locals on instantiation.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "checks both BMI declaration image and PCH snapshot round trips at compat 19 and 22"
)]
fn wp4734_expr_deps_local_round_trips_bmi_and_pch() {
    use std::path::Path;
    use std::process::{Command, Stdio};

    let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let run_cli = |dir: &Path, args: &[&str]| -> (i32, String) {
        let out = Command::new(&kilnpp)
            .args(args)
            .current_dir(dir)
            .env("KILN_SNAP_TIMING", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
        (out.status.code().unwrap_or(-1), stderr)
    };

    let body_decls = r"
namespace wp4734_carry {
struct S;
inline int h(const S &, int a, int b) { return a + b; }
template <class T> inline int dep_h(T t, int b) { return static_cast<int>(t) + b; }
struct S {
  template <class T> int g(int radix) const {
    int v = radix + 1;
    return h(*this, radix, v);
  }
  template <class T> int g_dep(T t, int radix) const {
    int v = radix + 1;
    return dep_h(t, v);
  }
};
} // namespace wp4734_carry
";

    let verify_ast = |ast: &Ast, tag: &str| {
        let ns_sym = ast.symbols().get("wp4734_carry").unwrap();
        let ns = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::Namespace
                    && ast.decls.get(d).name().as_ident() == Some(ns_sym)
            })
            .unwrap_or_else(|| panic!("{tag}: missing Namespace wp4734_carry"));
        let rec_s =
            ast.members(ns)
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && ast.decls.get(d).name().as_ident() == ast.symbols().get("S")
                        && ast.decls.record(d).is_some_and(|r| {
                            r.defn.contains(kiln_ast::decl::DefinitionBits::COMPLETE)
                        })
                })
                .unwrap();

        let g_pat = find_fn_in(ast, rec_s, "g", false);
        let g_inst = find_fn_in(ast, rec_s, "g", true);
        let pat_call = find_first_call_in_body(ast, g_pat);
        let inst_call = find_first_call_in_body(ast, g_inst);

        let pat_deps = ast.exprs.get(pat_call).deps();
        assert!(
            pat_deps.contains(ExprDeps::LOCAL),
            "{tag}: pattern call must preserve ExprDeps::LOCAL, got {pat_deps:?}"
        );
        assert!(
            !pat_deps.contains(ExprDeps::INSTANTIATION),
            "{tag}: pattern call must not set ExprDeps::INSTANTIATION, got {pat_deps:?}"
        );
        assert!(!ast.exprs.get(pat_call).is_instantiation_dependent(), "{tag}");
        assert!(!ast.call_lookup_deferred_to_instantiation(pat_call), "{tag}");

        // Instantiated call remaps the local variable `v` to `g_inst`.
        assert_eq!(ast.exprs.get(inst_call).deps(), ExprDeps::NONE, "{tag}");
        let pat_args: Vec<ExprId> = ast.lists.iter(ast.exprs.call_args(pat_call)).collect();
        let inst_args: Vec<ExprId> = ast.lists.iter(ast.exprs.call_args(inst_call)).collect();
        assert_eq!(pat_args.len(), 3, "{tag}");
        assert_eq!(inst_args.len(), 3, "{tag}");
        let unwrap_casts = |mut e: ExprId| {
            while ast.exprs.get(e).kind() == ExprKind::ImplicitCastExpr {
                e = ast.exprs.operand(e);
            }
            e
        };
        let pat_v_ref = unwrap_casts(pat_args[2]);
        let inst_v_ref = unwrap_casts(inst_args[2]);
        assert!(
            ast.exprs.get(pat_v_ref).deps().contains(ExprDeps::LOCAL)
                && !ast.exprs.get(pat_v_ref).deps().contains(ExprDeps::INSTANTIATION),
            "{tag}: local DeclRefExpr deps = {:?}",
            ast.exprs.get(pat_v_ref).deps()
        );
        let pat_v = ast.exprs.decl(pat_v_ref);
        let inst_v = ast.exprs.decl(inst_v_ref);
        assert_ne!(pat_v, inst_v, "{tag}: local v must remap across instantiation");
        assert_eq!(ast.decls.get(inst_v).ctx(), Some(g_inst), "{tag}");

        // Dependent call in `g_dep` remains instantiation-dependent & deferred.
        let g_dep_pat = find_fn_in(ast, rec_s, "g_dep", false);
        let dep_call = find_first_call_in_body(ast, g_dep_pat);
        let dep_deps = ast.exprs.get(dep_call).deps();
        assert!(dep_deps.contains(ExprDeps::INSTANTIATION), "{tag}: {dep_deps:?}");
        assert!(dep_deps.contains(ExprDeps::LOCAL), "{tag}: {dep_deps:?}");
        assert!(ast.exprs.get(dep_call).is_instantiation_dependent(), "{tag}");
        assert!(ast.call_lookup_deferred_to_instantiation(dep_call), "{tag}");
    };

    for compat in [19, 22] {
        let compat_flag = format!("-fclang-compat={compat}");

        // 1. BMI declaration image round-trip.
        let bmi_dir = scratch::scratch(&format!("wp4734-bmi-c{compat}"));
        let mod_src = format!("export module m_wp4734;\nexport {{\n{body_decls}\n}}\n");
        let use_mod_src = "import m_wp4734;\n\
int use_mod(wp4734_carry::S s) { return s.g<int>(5) + s.g_dep(3, 5); }\n";
        std::fs::write(bmi_dir.join("m.cppm"), &mod_src).unwrap();
        std::fs::write(bmi_dir.join("use.cpp"), use_mod_src).unwrap();
        let pcm = bmi_dir.join("m_wp4734.pcm");
        let pcm_s = pcm.to_str().unwrap();

        let (code, err) = run_cli(
            &bmi_dir,
            &[
                "-v",
                "-std=c++23",
                &compat_flag,
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                "m.cppm",
                "-o",
                pcm_s,
            ],
        );
        assert_eq!(code, 0, "compat={compat} bmi precompile:\n{err}");
        assert!(
            err.contains("with a declaration image of "),
            "compat={compat} expected declaration image:\n{err}"
        );

        let mfile = format!("-fmodule-file=m_wp4734={pcm_s}");
        let (code, err) = run_cli(
            &bmi_dir,
            &[
                "-v",
                "-std=c++23",
                &compat_flag,
                "-fsyntax-only",
                "-fkiln-bmi-image",
                &mfile,
                "use.cpp",
            ],
        );
        assert_eq!(code, 0, "compat={compat} bmi import:\n{err}");
        assert!(
            err.contains("imported 'm_wp4734' from its declaration image"),
            "compat={compat} expected declaration image import:\n{err}"
        );

        let mut opts = FrontEndOptions::default();
        opts.working_directory = Some(bmi_dir.clone());
        let args = vec![
            "-std=c++23".to_owned(),
            compat_flag.clone(),
            "-fsyntax-only".to_owned(),
            "-fkiln-bmi-image".to_owned(),
            mfile,
            "use.cpp".to_owned(),
        ];
        let report = run_front_end("kiln++", &args, opts, |unit| {
            verify_ast(unit.ast, &format!("bmi c{compat}"));
        })
        .unwrap();
        assert_eq!(report.errors, 0, "compat={compat} bmi front_end: {:?}", report.first_error);

        // 2. PCH snapshot round-trip.
        let pch_dir = scratch::scratch(&format!("wp4734-pch-c{compat}"));
        let use_pch_src =
            "int use_pch(wp4734_carry::S s) { return s.g<int>(5) + s.g_dep(3, 5); }\n";
        std::fs::write(pch_dir.join("h.hpp"), body_decls).unwrap();
        std::fs::write(pch_dir.join("use.cpp"), use_pch_src).unwrap();

        let (code, err) = run_cli(
            &pch_dir,
            &["-std=c++23", &compat_flag, "-x", "c++-header", "h.hpp", "-o", "h.pch"],
        );
        assert_eq!(code, 0, "compat={compat} pch build:\n{err}");

        let (code, err) = run_cli(
            &pch_dir,
            &[
                "-std=c++23",
                &compat_flag,
                "-fsyntax-only",
                "-fkiln-pch-snapshot=check",
                "-include-pch",
                "h.pch",
                "use.cpp",
            ],
        );
        assert_eq!(code, 0, "compat={compat} pch check:\n{err}");
        assert!(
            err.contains("snapshot-timing: restore"),
            "compat={compat} expected PCH snapshot restore:\n{err}"
        );

        // Verify full `Ast` snapshot round-trip (the exact wire encoding
        // carried inside the `.pch` snapshot section) preserves `ExprDeps::LOCAL`,
        // `!is_instantiation_dependent()`, and `call_lookup_deferred_to_instantiation`.
        let mut opts = FrontEndOptions::default();
        opts.working_directory = Some(pch_dir.clone());
        let args = vec![
            "-std=c++23".to_owned(),
            compat_flag,
            "-fsyntax-only".to_owned(),
            "-include".to_owned(),
            "h.hpp".to_owned(),
            "use.cpp".to_owned(),
        ];
        let report = run_front_end("kiln++", &args, opts, |unit| {
            verify_ast(unit.ast, &format!("pch-direct c{compat}"));
            let ast_bytes = kiln_snap::to_bytes(unit.ast);
            let restored: Ast = kiln_snap::from_bytes(&ast_bytes).expect("Ast snapshot decode");
            verify_ast(&restored, &format!("pch-snap c{compat}"));
        })
        .unwrap();
        assert_eq!(report.errors, 0, "compat={compat} pch front_end: {:?}", report.first_error);
    }
}

/// WP-4785: inherited members of the current instantiation in a class with a
/// dependent base are type-dependent (matching clang 19 and 22), so enclosing
/// unqualified calls defer lookup and ADL to instantiation and report
/// `call_lookup_deferred_to_instantiation == true` (both directly and after
/// BMI declaration-image and PCH snapshot round-trips), while controls stay
/// bound at definition time.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "checks deferred variants, non-deferred controls, and BMI/PCH round-trips at compat 19 and 22"
)]
fn wp4785_dependent_base_member_call_lookup_deferred_and_carry() {
    use std::path::Path;
    use std::process::{Command, Stdio};

    let dir = scratch::scratch("wp4785-call-deferred");
    let src = r"
namespace assoc {
struct Arg {
  constexpr operator int() const { return 4; }
};
struct OpArg {
  constexpr operator int() const { return 3; }
};
} // namespace assoc

constexpr bool check(int) { return false; }
constexpr bool check_op(int) { return false; }
constexpr bool checkmp(bool) { return false; }

struct Base {
  static constexpr assoc::Arg arg{};
  static constexpr assoc::OpArg oparg{};
  assoc::Arg field{};
  struct Nested {
    constexpr operator int() const { return 4; }
  };
  struct Sub {
    static constexpr assoc::Arg sub_arg{};
    struct Sub2 {
      static constexpr assoc::Arg deep{};
    };
  };
  static constexpr assoc::Arg smf() { return {}; }
  static constexpr assoc::Arg ov(int) { return {}; }
  static constexpr assoc::Arg ov(double) { return {}; }
  template <class> static constexpr assoc::Arg vt{};
  template <class> static constexpr assoc::Arg tsmf() { return {}; }
  constexpr assoc::Arg mf() const { return {}; }
};

struct Mid : Base {};
template <class T> struct WrapBase : Base, T {};

template <class T> struct Small : Base, T {
  static_assert(check(Small::arg));
  static_assert(check(Small<T>::arg));
  static_assert(check(Small::smf()));
  static_assert(check(Small::ov(1)));
  static_assert(check(Small::template vt<int>));
  static_assert(check(Small::template tsmf<int>()));
  static_assert(check(Small::Sub::sub_arg));
  static_assert(check(Small::Sub::Sub2::deep));
  static_assert(check(typename Small::Nested{}));
  static_assert(check(*(&Small::arg)));
  static_assert(check(true ? Small::arg : Base::arg));
  static_assert(check_op(Small::oparg + 1));
  static_assert(check_op(Small::oparg == 1));
  static_assert(check_op(~Small::oparg));

  constexpr bool m_this_arg() const { return check(this->arg); }
  constexpr bool m_deref_arg() const { return check((*this).arg); }
  constexpr bool m_this_field() const { return check(this->field); }
  constexpr bool m_deref_field() const { return check((*this).field); }
  constexpr bool m_unqual_field() const { return check(field); }
  constexpr bool m_this_qual_field() const { return check(this->Small::field); }
  constexpr bool m_this_base_field() const { return check(this->Base::field); }
  constexpr bool m_qual_field() const { return check(Small::field); }
  constexpr bool m_base_field() const { return check(Base::field); }
  constexpr bool m_decltype_field() const { return check(decltype(Small::field){}); }
  constexpr bool m_this_mf() const { return check(this->mf()); }
  constexpr bool m_unqual_mf() const { return check(mf()); }
  constexpr bool m_qual_mf() const { return check(Small::mf()); }
  constexpr bool m_base_mf() const { return check(Base::mf()); }
  constexpr bool m_this_smf() const { return check(this->smf()); }
  constexpr bool m_mp_field() const { return checkmp(&Small::field); }
  constexpr bool m_mp_tmpl_field() const { return checkmp(&Small<T>::field); }
  constexpr bool m_mp_mf() const { return checkmp(&Small::mf); }
  constexpr bool m_mp_tmpl_mf() const { return checkmp(&Small<T>::mf); }
  static constexpr bool m_obj_field(const Small &x) { return check(x.field); }
  static constexpr bool m_out_of_line();
};

template <class T> constexpr bool Small<T>::m_out_of_line() {
  return check(Small::arg);
}

template <class T> struct IndirectBase : Mid, T {
  static_assert(check(IndirectBase::arg));
};

template <class T> struct TransitiveDep : WrapBase<T> {
  static_assert(check(TransitiveDep::arg));
};

template <class T> struct VirtualDep : Base, virtual T {
  static_assert(check(VirtualDep::arg));
};

template <class T> struct DirectMember : Base, T {
  static constexpr assoc::Arg arg{};
  static constexpr assoc::Arg smf() { return {}; }
  assoc::Arg direct_field{};
  static_assert(!check(DirectMember::arg));
  static_assert(!check(DirectMember::smf()));
  constexpr bool c_this_direct() const { return !check(this->direct_field); }
  constexpr bool c_unqual_direct() const { return !check(direct_field); }
};

template <class T> struct DirectUsing : Base, T {
  using Base::arg;
  using Base::smf;
  static_assert(!check(DirectUsing::arg));
  static_assert(!check(DirectUsing::smf()));
};

template <class T> struct Controls : Base, T {
  static_assert(!check(arg));
  static_assert(!check(smf()));
  static_assert(!check(Base::arg));
  static_assert(!check(Base::smf()));
  static_assert(!check_op(Base::oparg + 1));
  static_assert(!check_op(oparg + 1));
  static_assert(!::check(Controls::arg));
  static_assert(!checkmp(&Base::field));
  static_assert(!checkmp(&Base::mf));
};

template <class T> struct NoDepBase : Base {
  static_assert(!check(NoDepBase::arg));
  static_assert(!check(NoDepBase<T>::arg));
  static_assert(!check(NoDepBase::smf()));
  static_assert(!check(NoDepBase::ov(1)));
  static_assert(!check(NoDepBase::template vt<int>));
  static_assert(!check(NoDepBase::template tsmf<int>()));
  static_assert(!check(NoDepBase::Sub::sub_arg));
  static_assert(!check(NoDepBase::Sub::Sub2::deep));
  static_assert(!check(*(&NoDepBase::arg)));
  static_assert(!check_op(NoDepBase::oparg + 1));
  static_assert(!check_op(NoDepBase::oparg == 1));
  static_assert(!check_op(~NoDepBase::oparg));
  static_assert(!check(arg));
  static_assert(!check(smf()));
  constexpr bool c_nodep_mp_field() const { return !checkmp(&NoDepBase::field); }
  constexpr bool c_nodep_mp_mf() const { return !checkmp(&NoDepBase::mf); }
};

namespace assoc {
constexpr bool check(Arg) { return true; }
struct OpTag {
  constexpr operator int() const { return 0; }
};
constexpr OpTag operator+(OpArg, int) { return {}; }
constexpr OpTag operator==(OpArg, int) { return {}; }
constexpr OpTag operator~(OpArg) { return {}; }
constexpr bool check_op(OpTag) { return true; }
} // namespace assoc

constexpr bool check(Base::Nested) { return true; }
constexpr bool checkmp(assoc::Arg Base::*) { return true; }
constexpr bool checkmp(assoc::Arg (Base::*)() const) { return true; }

struct Empty {};
Small<Empty> s_inst{};
IndirectBase<Empty> ib_inst{};
TransitiveDep<Empty> td_inst{};
VirtualDep<Empty> vd_inst{};
DirectMember<Empty> dm_inst{};
DirectUsing<Empty> du_inst{};
Controls<Empty> ct_inst{};
NoDepBase<Empty> nd_inst{};
bool force_members() {
  return s_inst.m_this_arg() && s_inst.m_deref_arg() && s_inst.m_this_field()
      && s_inst.m_deref_field() && s_inst.m_unqual_field() && s_inst.m_this_qual_field()
      && s_inst.m_this_base_field() && s_inst.m_qual_field() && s_inst.m_base_field()
      && s_inst.m_decltype_field() && s_inst.m_this_mf() && s_inst.m_unqual_mf()
      && s_inst.m_qual_mf() && s_inst.m_base_mf() && s_inst.m_this_smf()
      && s_inst.m_mp_field() && s_inst.m_mp_tmpl_field() && s_inst.m_mp_mf()
      && s_inst.m_mp_tmpl_mf()
      && Small<Empty>::m_obj_field(s_inst) && Small<Empty>::m_out_of_line()
      && dm_inst.c_this_direct() && dm_inst.c_unqual_direct()
      && nd_inst.c_nodep_mp_field() && nd_inst.c_nodep_mp_mf();
}
";
    let input = dir.join("test.cpp");
    std::fs::write(&input, src).unwrap();

    // Find the outermost `CallExpr` in an expression tree (`check(...)` / `check_op(...)`).
    let outermost_call = |ast: &Ast, root: ExprId| -> ExprId {
        let mut queue = std::collections::VecDeque::from([root]);
        while let Some(e) = queue.pop_front() {
            if ast.exprs.get(e).kind() == ExprKind::CallExpr {
                return e;
            }
            for child in ast.exprs.children(e, &ast.lists) {
                queue.push_back(child);
            }
        }
        panic!("no CallExpr found under {root:?}");
    };

    for compat in [19, 22] {
        let args = vec![
            "-std=c++20".to_owned(),
            format!("-fclang-compat={compat}"),
            "-fsyntax-only".to_owned(),
            input.to_str().unwrap().to_owned(),
        ];
        let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |unit| {
            let ast = unit.ast;

            // Every pattern `static_assert` in Small / IndirectBase / TransitiveDep / VirtualDep
            // must report `call_lookup_deferred_to_instantiation == true` and `adl_open == true`.
            for (rec_name, expected_sas) in
                [("Small", 14), ("IndirectBase", 1), ("TransitiveDep", 1), ("VirtualDep", 1)]
            {
                let pat = record_decl(ast, rec_name, false);
                let sas = static_asserts_in(ast, pat);
                assert_eq!(sas.len(), expected_sas, "compat={compat} {rec_name}");
                for (idx, sa) in sas.into_iter().enumerate() {
                    let call = outermost_call(ast, ast.decls.static_assert(sa).unwrap().cond);
                    assert!(
                        ast.call_lookup_deferred_to_instantiation(call),
                        "compat={compat} {rec_name} static_assert[{idx}] must be deferred"
                    );
                    assert!(
                        call_spelling_is_adl_open(ast, call),
                        "compat={compat} {rec_name} static_assert[{idx}] must be ADL-open"
                    );
                }
                // Instantiated specialization calls are bound (no longer deferred).
                let inst = record_decl(ast, rec_name, true);
                for sa in static_asserts_in(ast, inst) {
                    let call = outermost_call(ast, ast.decls.static_assert(sa).unwrap().cond);
                    assert!(
                        !ast.call_lookup_deferred_to_instantiation(call),
                        "compat={compat} instantiated {rec_name} call must not be deferred"
                    );
                }
            }

            // Every member-function deferred form in `Small` pattern must be deferred.
            let small_pat = record_decl(ast, "Small", false);
            for fn_name in [
                "m_this_arg",
                "m_deref_arg",
                "m_this_field",
                "m_deref_field",
                "m_unqual_field",
                "m_this_qual_field",
                "m_this_base_field",
                "m_qual_field",
                "m_base_field",
                "m_decltype_field",
                "m_this_mf",
                "m_unqual_mf",
                "m_qual_mf",
                "m_base_mf",
                "m_this_smf",
                "m_mp_field",
                "m_mp_tmpl_field",
                "m_mp_mf",
                "m_mp_tmpl_mf",
                "m_obj_field",
                "m_out_of_line",
            ] {
                let f = find_fn_in(ast, small_pat, fn_name, false);
                let body = ast.decls.function(f).unwrap().body.unwrap();
                let ret = ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)).next().unwrap();
                let call = outermost_call(ast, ast.stmts.return_value(ret).unwrap());
                assert!(
                    ast.call_lookup_deferred_to_instantiation(call),
                    "compat={compat} Small::{fn_name} must be deferred"
                );
                assert!(
                    call_spelling_is_adl_open(ast, call),
                    "compat={compat} Small::{fn_name} must be ADL-open"
                );
                assert!(
                    call_spelling_uses_dependent_lookup(ast, call, Some(f), compat),
                    "compat={compat} Small::{fn_name} must use dependent lookup spelling (Owner)"
                );
                assert!(
                    call_spelling_uses_dependent_lookup(ast, call, None, compat),
                    "compat={compat} Small::{fn_name} must use dependent lookup spelling (Unknown)"
                );
                assert!(
                    !call_spelling_uses_dependent_lookup_in(
                        ast,
                        call,
                        CallSpellingContext::NonSignature,
                        compat,
                    ),
                    "compat={compat} Small::{fn_name} NonSignature must return false"
                );
            }

            // Every control `static_assert` and member function must NOT be deferred.
            for (rec_name, expected_sas) in
                [("DirectMember", 2), ("DirectUsing", 2), ("Controls", 9), ("NoDepBase", 14)]
            {
                let pat = record_decl(ast, rec_name, false);
                let sas = static_asserts_in(ast, pat);
                assert_eq!(sas.len(), expected_sas, "compat={compat} {rec_name}");
                for (idx, sa) in sas.into_iter().enumerate() {
                    let call = outermost_call(ast, ast.decls.static_assert(sa).unwrap().cond);
                    assert!(
                        !ast.call_lookup_deferred_to_instantiation(call),
                        "compat={compat} control {rec_name} static_assert[{idx}] must NOT be deferred"
                    );
                }
            }
            let dm_pat = record_decl(ast, "DirectMember", false);
            for fn_name in ["c_this_direct", "c_unqual_direct"] {
                let f = find_fn_in(ast, dm_pat, fn_name, false);
                let body = ast.decls.function(f).unwrap().body.unwrap();
                let ret = ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)).next().unwrap();
                let call = outermost_call(ast, ast.stmts.return_value(ret).unwrap());
                assert!(
                    !ast.call_lookup_deferred_to_instantiation(call),
                    "compat={compat} control DirectMember::{fn_name} must NOT be deferred"
                );
            }
            let nd_pat = record_decl(ast, "NoDepBase", false);
            for fn_name in ["c_nodep_mp_field", "c_nodep_mp_mf"] {
                let f = find_fn_in(ast, nd_pat, fn_name, false);
                let body = ast.decls.function(f).unwrap().body.unwrap();
                let ret = ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)).next().unwrap();
                let call = outermost_call(ast, ast.stmts.return_value(ret).unwrap());
                assert!(
                    !ast.call_lookup_deferred_to_instantiation(call),
                    "compat={compat} control NoDepBase::{fn_name} must NOT be deferred"
                );
                assert!(
                    !call_spelling_uses_dependent_lookup(ast, call, Some(f), compat),
                    "compat={compat} control NoDepBase::{fn_name} must NOT use dependent lookup spelling"
                );
            }
        })
        .unwrap();
        assert_eq!(report.errors, 0, "compat={compat}: {:?}", report.first_error);
    }

    // Round-trip `Small` across both BMI declaration image and PCH snapshot at
    // compat 19 and 22, declaring `assoc::check(Arg)` only in the consumer TU.
    let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let run_cli = |wd: &Path, args: &[&str]| -> (i32, String) {
        let out = Command::new(&kilnpp)
            .args(args)
            .current_dir(wd)
            .env("KILN_SNAP_TIMING", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
        (out.status.code().unwrap_or(-1), stderr)
    };

    let carry_decls = r"
namespace assoc {
struct Arg {
  constexpr operator int() const { return 4; }
};
} // namespace assoc
constexpr bool check(int) { return false; }
struct Base {
  static constexpr assoc::Arg arg{};
  assoc::Arg field{};
};
template <class T> struct Small : Base, T {
  static_assert(check(Small::arg));
  constexpr bool via_field() const { return check(this->field); }
};
";
    let carry_use = r"
namespace assoc {
constexpr bool check(Arg) { return true; }
} // namespace assoc
struct Empty {};
Small<Empty> s{};
static_assert(s.via_field());
";

    let verify_carry = |ast: &Ast, tag: &str| {
        let pat = record_decl(ast, "Small", false);
        let sa = static_asserts_in(ast, pat)[0];
        let sa_call = outermost_call(ast, ast.decls.static_assert(sa).unwrap().cond);
        assert!(
            ast.call_lookup_deferred_to_instantiation(sa_call),
            "{tag}: Small::arg static_assert call must stay deferred"
        );
        assert!(call_spelling_is_adl_open(ast, sa_call), "{tag}");

        let f_pat = find_fn_in(ast, pat, "via_field", false);
        let body = ast.decls.function(f_pat).unwrap().body.unwrap();
        let ret = ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)).next().unwrap();
        let f_call = outermost_call(ast, ast.stmts.return_value(ret).unwrap());
        assert!(
            ast.call_lookup_deferred_to_instantiation(f_call),
            "{tag}: via_field call must stay deferred"
        );
        assert!(call_spelling_is_adl_open(ast, f_call), "{tag}");

        let inst = record_decl(ast, "Small", true);
        let inst_sa = static_asserts_in(ast, inst)[0];
        let inst_call = outermost_call(ast, ast.decls.static_assert(inst_sa).unwrap().cond);
        assert!(
            !ast.call_lookup_deferred_to_instantiation(inst_call),
            "{tag}: instantiated Small<Empty> call must not be deferred"
        );
    };

    for compat in [19, 22] {
        let compat_flag = format!("-fclang-compat={compat}");

        // 1. BMI declaration image round-trip.
        let bmi_dir = scratch::scratch(&format!("wp4785-bmi-c{compat}"));
        let mod_src = format!("export module m_wp4785;\nexport {{\n{carry_decls}\n}}\n");
        let use_mod_src = format!("import m_wp4785;\n{carry_use}");
        std::fs::write(bmi_dir.join("m.cppm"), &mod_src).unwrap();
        std::fs::write(bmi_dir.join("use.cpp"), &use_mod_src).unwrap();
        let pcm = bmi_dir.join("m_wp4785.pcm");
        let pcm_s = pcm.to_str().unwrap();

        let (code, err) = run_cli(
            &bmi_dir,
            &[
                "-v",
                "-std=c++20",
                &compat_flag,
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                "m.cppm",
                "-o",
                pcm_s,
            ],
        );
        assert_eq!(code, 0, "compat={compat} bmi precompile:\n{err}");
        assert!(
            err.contains("with a declaration image of "),
            "compat={compat} expected declaration image:\n{err}"
        );

        let mfile = format!("-fmodule-file=m_wp4785={pcm_s}");
        let (code, err) = run_cli(
            &bmi_dir,
            &[
                "-v",
                "-std=c++20",
                &compat_flag,
                "-fsyntax-only",
                "-fkiln-bmi-image",
                &mfile,
                "use.cpp",
            ],
        );
        assert_eq!(code, 0, "compat={compat} bmi import:\n{err}");
        assert!(
            err.contains("imported 'm_wp4785' from its declaration image"),
            "compat={compat} expected declaration image import:\n{err}"
        );

        let mut opts = FrontEndOptions::default();
        opts.working_directory = Some(bmi_dir.clone());
        let args = vec![
            "-std=c++20".to_owned(),
            compat_flag.clone(),
            "-fsyntax-only".to_owned(),
            "-fkiln-bmi-image".to_owned(),
            mfile,
            "use.cpp".to_owned(),
        ];
        let report = run_front_end("kiln++", &args, opts, |unit| {
            verify_carry(unit.ast, &format!("bmi c{compat}"));
        })
        .unwrap();
        assert_eq!(report.errors, 0, "compat={compat} bmi front_end: {:?}", report.first_error);

        // 2. PCH snapshot round-trip.
        let pch_dir = scratch::scratch(&format!("wp4785-pch-c{compat}"));
        std::fs::write(pch_dir.join("h.hpp"), carry_decls).unwrap();
        std::fs::write(pch_dir.join("use.cpp"), carry_use).unwrap();

        let (code, err) = run_cli(
            &pch_dir,
            &["-std=c++20", &compat_flag, "-x", "c++-header", "h.hpp", "-o", "h.pch"],
        );
        assert_eq!(code, 0, "compat={compat} pch build:\n{err}");

        let (code, err) = run_cli(
            &pch_dir,
            &[
                "-std=c++20",
                &compat_flag,
                "-fsyntax-only",
                "-fkiln-pch-snapshot=check",
                "-include-pch",
                "h.pch",
                "use.cpp",
            ],
        );
        assert_eq!(code, 0, "compat={compat} pch check:\n{err}");
        assert!(
            err.contains("snapshot-timing: restore"),
            "compat={compat} expected PCH snapshot restore:\n{err}"
        );

        let mut opts = FrontEndOptions::default();
        opts.working_directory = Some(pch_dir.clone());
        let args = vec![
            "-std=c++20".to_owned(),
            compat_flag,
            "-fsyntax-only".to_owned(),
            "-include".to_owned(),
            "h.hpp".to_owned(),
            "use.cpp".to_owned(),
        ];
        let report = run_front_end("kiln++", &args, opts, |unit| {
            verify_carry(unit.ast, &format!("pch-direct c{compat}"));
            let ast_bytes = kiln_snap::to_bytes(unit.ast);
            let restored: Ast = kiln_snap::from_bytes(&ast_bytes).expect("Ast snapshot decode");
            verify_carry(&restored, &format!("pch-snap c{compat}"));
        })
        .unwrap();
        assert_eq!(report.errors, 0, "compat={compat} pch front_end: {:?}", report.first_error);
    }
}

/// WP-4785: `call_spelling_uses_dependent_lookup` / `_in` returns `true` for
/// every call deferred to instantiation (`call_lookup_deferred_to_instantiation`),
/// including ordinary deferred template calls such as `f(t)` (matching Clang's
/// unresolved `cl1ffp_E` vs `clL_Z1fS1_Efp_E` mangling), in signature-capable
/// `Owner` and `Unknown` contexts, and `false` in `NonSignature`.
#[test]
fn wp4785_ordinary_deferred_call_spelling_uses_dependent_lookup() {
    let dir = scratch::scratch("wp4785-ordinary-deferred-spelling");
    let src = r"
struct Z {};
int f(Z) { return 0; }
template <class T> int g1(T t) { return f(t); }
template <class T> int g2(T t) { return ::f(t); }
int use() { return g1(Z{}) + g2(Z{}); }
";
    let input = dir.join("test.cpp");
    std::fs::write(&input, src).unwrap();

    for compat in [19, 22] {
        let args = vec![
            "-std=c++20".to_owned(),
            format!("-fclang-compat={compat}"),
            "-fsyntax-only".to_owned(),
            input.to_str().unwrap().to_owned(),
        ];
        let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |unit| {
            let ast = unit.ast;
            let g1 = find_fn_in(ast, ast.tu, "g1", false);
            let call1 = find_first_call_in_body(ast, g1);
            assert!(
                ast.call_lookup_deferred_to_instantiation(call1),
                "compat={compat} g1 deferred"
            );
            assert!(
                call_spelling_uses_dependent_lookup(ast, call1, Some(g1), compat),
                "compat={compat} g1 Owner must return true"
            );
            assert!(
                call_spelling_uses_dependent_lookup(ast, call1, None, compat),
                "compat={compat} g1 Unknown must return true"
            );
            assert!(
                !call_spelling_uses_dependent_lookup_in(
                    ast,
                    call1,
                    CallSpellingContext::NonSignature,
                    compat,
                ),
                "compat={compat} g1 NonSignature must return false"
            );

            // Control: qualified `::f(t)` is not deferred to ADL.
            let g2 = find_fn_in(ast, ast.tu, "g2", false);
            let call2 = find_first_call_in_body(ast, g2);
            assert!(
                !ast.call_lookup_deferred_to_instantiation(call2),
                "compat={compat} qualified ::f(t) must not be deferred"
            );
            assert!(
                !call_spelling_uses_dependent_lookup(ast, call2, Some(g2), compat),
                "compat={compat} qualified ::f(t) Owner must return false"
            );
        })
        .unwrap();
        assert_eq!(report.errors, 0, "compat={compat}: {:?}", report.first_error);
    }
}
