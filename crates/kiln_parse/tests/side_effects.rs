//! Public conservative side-effect query (`kiln_parse::has_side_effects`,
//! spec/ast.md §28, WP-3708).
//!
//! Every test case maps a C++ expression to its expected answer and the
//! contract clause it exercises, running strictly on a finished `&Ast`
//! without a live `Sema`.

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{DeclId, ExprId, StmtId};
use kiln_ast::stmt::StmtKind;
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, has_side_effects, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn parse(src: &str, allow_errors: bool) -> (Ast, Arc<Interner>) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { std: Std::Cxx23, gnu: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    if !allow_errors {
        let errs: Vec<String> = sink
            .take()
            .iter()
            .filter(|d| d.level >= Level::Error)
            .map(|d| d.message.clone())
            .collect();
        assert!(errs.is_empty(), "unexpected errors: {errs:?}\n{src}");
    }
    drop(engine);
    (tu.ast, interner)
}

/// Finds every `FunctionDecl` named `name` (in AST order: for a function
/// template, the pattern appears before its instantiations).
fn functions_named(ast: &Ast, interner: &Interner, name: &str) -> Vec<DeclId> {
    let sym = interner.get(name);
    let mut out = Vec::new();
    for i in 1..=ast.decls.len() {
        let d = DeclId::new(i as u32);
        let n = ast.decls.get(d);
        if matches!(n.kind(), DeclKind::Function | DeclKind::CXXMethod)
            && sym.is_some_and(|s| n.name().as_ident() == Some(s))
        {
            out.push(d);
        }
    }
    out
}

/// Returns the statements of function `f`'s compound body.
fn body_stmts(ast: &Ast, f: DeclId) -> Vec<StmtId> {
    let body = ast.decls.function(f).and_then(|x| x.body).expect("function body");
    ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)).collect()
}

/// Extracts the expression of a `ReturnStmt`, `ExprStmt`, or single-var
/// `DeclStmt` initializer.
fn stmt_expr(ast: &Ast, s: StmtId) -> ExprId {
    match ast.stmts.get(s).kind() {
        StmtKind::ReturnStmt => ast.stmts.return_value(s).expect("return value"),
        StmtKind::ExprStmt => ast.stmts.expr_stmt_expr(s),
        StmtKind::DeclStmt => {
            let d = ast.lists.iter::<DeclId>(ast.stmts.decl_stmt_decls(s)).next().expect("decl");
            ast.decls.var(d).and_then(|v| v.init).expect("var init")
        }
        other => panic!("unexpected statement kind {other:?}"),
    }
}

/// Every single-expression helper function `auto case_<name>(...) { return ...; }`
/// or `void case_<name>(...) { <expr>; }` checked against `(fn_name, expected, clause)`.
fn assert_table(src: &str, cases: &[(&str, bool, &str)], allow_errors: bool) {
    let (ast, interner) = parse(src, allow_errors);
    for &(name, expected, clause) in cases {
        let fns = functions_named(&ast, &interner, name);
        assert_eq!(fns.len(), 1, "expected 1 function named {name}, found {}", fns.len());
        let stmts = body_stmts(&ast, fns[0]);
        assert!(!stmts.is_empty(), "{name}: empty body");
        let e = stmt_expr(&ast, stmts[0]);
        let got = has_side_effects(&ast, e);
        assert_eq!(got, expected, "case `{name}` ({clause}): got {got}, expected {expected}");
    }
}

const CORE_SRC: &str = r"
#define INC(v) (++(v))

namespace std { class type_info {}; }
struct Base { virtual ~Base(); };
struct Der : Base {};
struct NonPoly { int a; };
struct Trivial { int a; };
struct NonTrivialCtor { NonTrivialCtor(); };
struct NonTrivialDtor { ~NonTrivialDtor(); };

int plain_fn();
__attribute__((const)) int const_fn();
__attribute__((pure)) int pure_fn();
__attribute__((const)) int const_fn_throws() noexcept(false);
__attribute__((const)) int const_with_def(int x = plain_fn());

struct WithDefInit {
  int a = plain_fn();
  int b = 1;
};

struct VirtBase {
  virtual __attribute__((const)) int vf() const;
  virtual __attribute__((const)) int ff() const final;
};
struct FinalCls final : VirtBase {
  __attribute__((const)) int vf() const override;
};

struct ConstMember {
  int m() const;
  __attribute__((const)) int cm() const;
};

volatile int gv;

int c_literal() { return 42; }
int c_name(int x) { return x; }
int c_arith(int x, int y) { return (x + y) * 3 - (x & 7); }
int c_assign(int &x) { return x = 1; }
int c_compound_assign(int &x) { return x += 2; }
int c_pre_inc(int &x) { return ++x; }
int c_post_dec(int &x) { return x--; }
int c_plain_call() { return plain_fn(); }
void c_throw() { throw 1; }
int *c_new() { return new int; }
void c_delete(int *p) { delete p; }
Der &c_dyn_cast_ref(Base &b) { return dynamic_cast<Der &>(b); }
Der *c_dyn_cast_ptr(Base *b) { return dynamic_cast<Der *>(b); }
int c_volatile_read() { return gv; }
int c_volatile_bit_cast() { return __builtin_bit_cast(int, gv); }
int *c_volatile_addr() { return (int *)(volatile int *)&gv; }
NonTrivialCtor c_nontrivial_ctor() { return NonTrivialCtor{}; }
void c_nontrivial_dtor() { NonTrivialDtor(); }
int c_const_attr() { return const_fn(); }
int c_pure_attr() { return pure_fn(); }
int c_const_attr_arg_effect(int &x) { return const_fn() + (x = 1); }
int c_const_attr_throws() { return const_fn_throws(); }
int c_const_default_arg() { return const_with_def(); }
WithDefInit c_default_member_init() { return WithDefInit{}; }
Trivial c_trivial_copy(Trivial t) { return t; }
void c_trivial_assign(Trivial &a, Trivial b) { a = b; }
unsigned long c_sizeof_effect(int &x) { return sizeof(x = 1); }
bool c_noexcept_effect(int &x) { return noexcept(x = 1); }
bool c_requires_effect(int &x) { return requires { x = 1; }; }
void c_typeid_nonpoly(NonPoly &np) { (void)typeid(np); }
void c_typeid_poly(Base &b) { (void)typeid(b); }
auto c_lambda_body_effect(int &x) { return [&] { x = 1; }; }
auto c_lambda_init_capture_effect(int &x) { return [y = x++] { return y; }; }
auto c_lambda_init_capture_pure(int x) { return [y = x + 1] { return y; }; }
int c_macro_inc(int &x) { return INC(x); }
int c_const_member_method(const ConstMember &s) { return s.m(); }
int c_attr_const_member_method(const ConstMember &s) { return s.cm(); }
int c_virtual_attr_const(const VirtBase &b) { return b.vf(); }
int c_qualified_virtual_attr_const(const VirtBase &b) { return b.VirtBase::vf(); }
int c_final_virtual_attr_const(const VirtBase &b) { return b.ff(); }
int c_final_class_attr_const(const FinalCls &f) { return f.vf(); }
int c_builtin_clz(unsigned u) { return __builtin_clz(u); }
bool c_builtin_is_ce() { return __builtin_is_constant_evaluated(); }
int c_va_arg(__builtin_va_list ap) { return __builtin_va_arg(ap, int); }
int c_stmt_expr(int &x) { return ({ x = 1; x; }); }
int c_choose_pure(int &x) { return __builtin_choose_expr(1, 7, x = 1); }
int c_choose_effect(int &x) { return __builtin_choose_expr(0, 7, x = 1); }
int c_generic_pure(int &x) { return _Generic(x = 1, int: 7, default: (x = 2)); }
int c_generic_effect(int &x) { return _Generic(0, int: (x = 2), default: 7); }
";

#[test]
fn contract_table_core_expressions() {
    assert_table(
        CORE_SRC,
        &[
            ("c_literal", false, "literal -> false"),
            ("c_name", false, "name -> false"),
            ("c_arith", false, "arithmetic -> false"),
            ("c_assign", true, "writes object: assignment"),
            ("c_compound_assign", true, "writes object: compound assignment"),
            ("c_pre_inc", true, "writes object: prefix ++"),
            ("c_post_dec", true, "writes object: postfix --"),
            ("c_plain_call", true, "calls plain function"),
            ("c_throw", true, "cannot throw: throw expr"),
            ("c_new", true, "allocation + may throw: new"),
            ("c_delete", true, "deallocation / dtor: delete"),
            ("c_dyn_cast_ref", true, "cannot throw: dynamic_cast to reference"),
            ("c_dyn_cast_ptr", false, "dynamic_cast to pointer cannot throw"),
            ("c_volatile_read", true, "reads volatile object"),
            ("c_volatile_bit_cast", true, "reads volatile object via __builtin_bit_cast"),
            ("c_volatile_addr", false, "taking address of volatile does not read it"),
            ("c_nontrivial_ctor", true, "non-trivial constructor"),
            ("c_nontrivial_dtor", true, "temporary with non-trivial destructor"),
            ("c_const_attr", false, "call to __attribute__((const))"),
            ("c_pure_attr", false, "call to __attribute__((pure))"),
            ("c_const_attr_arg_effect", true, "pure call combined with side-effecting operand"),
            ("c_const_attr_throws", true, "const attr explicitly marked noexcept(false)"),
            ("c_const_default_arg", true, "default argument has side effect"),
            ("c_default_member_init", true, "default member initializer has side effect"),
            ("c_trivial_copy", false, "trivial copy constructor"),
            ("c_trivial_assign", true, "assignment writes object even when trivial"),
            ("c_sizeof_effect", false, "unevaluated sizeof operand"),
            ("c_noexcept_effect", false, "unevaluated noexcept operand"),
            ("c_requires_effect", false, "unevaluated requires body"),
            ("c_typeid_nonpoly", false, "unevaluated typeid on non-polymorphic glvalue"),
            ("c_typeid_poly", true, "potentially-evaluated typeid on polymorphic glvalue"),
            ("c_lambda_body_effect", false, "lambda body is not evaluated"),
            (
                "c_lambda_init_capture_effect",
                true,
                "lambda init-capture initializer has side effect",
            ),
            ("c_lambda_init_capture_pure", false, "lambda init-capture initializer is pure"),
            ("c_macro_inc", true, "macro expansions are not exempt"),
            ("c_const_member_method", true, "const-qualified member is NOT effect-free"),
            ("c_attr_const_member_method", false, "__attribute__((const)) non-virtual member"),
            ("c_virtual_attr_const", true, "unqualified virtual call may override without const"),
            ("c_qualified_virtual_attr_const", false, "qualified call suppresses virtual dispatch"),
            ("c_final_virtual_attr_const", false, "final virtual method cannot be overridden"),
            ("c_final_class_attr_const", false, "virtual method on final class"),
            ("c_builtin_clz", false, "pure builtin (__builtin_clz)"),
            ("c_builtin_is_ce", false, "pure builtin (__builtin_is_constant_evaluated)"),
            ("c_va_arg", true, "va_arg mutates va_list"),
            ("c_stmt_expr", true, "GNU statement expression conservatively true"),
            ("c_choose_pure", false, "__builtin_choose_expr unchosen arm is unevaluated"),
            ("c_choose_effect", true, "__builtin_choose_expr chosen arm has side effect"),
            ("c_generic_pure", false, "_Generic controlling expr and unchosen assocs unevaluated"),
            ("c_generic_effect", true, "_Generic selected association has side effect"),
        ],
        false,
    );
}

#[test]
fn template_pattern_and_instantiations() {
    let src = r"
struct AttrConst {
  __attribute__((const)) int f() const;
};
struct OnlyConstQual {
  int f() const;
};

template <class T>
int call_member(const T &t) {
  return t.f();
}

template <class T>
T copy_val(T x) {
  return x;
}

int instantiate(const AttrConst &a, const OnlyConstQual &b) {
  return call_member(a) + call_member(b) + copy_val(1);
}
";
    let (ast, interner) = parse(src, false);

    // call_member: [0] = template pattern, [1] = AttrConst, [2] = OnlyConstQual
    let calls = functions_named(&ast, &interner, "call_member");
    assert_eq!(calls.len(), 3, "pattern + 2 instantiations");
    let pat_e = stmt_expr(&ast, body_stmts(&ast, calls[0])[0]);
    let inst_attr_const = stmt_expr(&ast, body_stmts(&ast, calls[1])[0]);
    let inst_const_qual = stmt_expr(&ast, body_stmts(&ast, calls[2])[0]);

    assert!(has_side_effects(&ast, pat_e), "dependent t.f() in template pattern -> true");
    assert!(
        !has_side_effects(&ast, inst_attr_const),
        "instantiation calling __attribute__((const)) member -> false"
    );
    assert!(
        has_side_effects(&ast, inst_const_qual),
        "instantiation calling only const-qualified member -> true"
    );

    // copy_val: [0] = template pattern (dependent), [1] = int (trivial copy -> false)
    let copies = functions_named(&ast, &interner, "copy_val");
    assert_eq!(copies.len(), 2, "pattern + int instantiation");
    let copy_pat = stmt_expr(&ast, body_stmts(&ast, copies[0])[0]);
    let copy_int = stmt_expr(&ast, body_stmts(&ast, copies[1])[0]);
    assert!(has_side_effects(&ast, copy_pat), "dependent copy in template pattern -> true");
    assert!(!has_side_effects(&ast, copy_int), "instantiated trivial copy of int -> false");
}

#[test]
fn erroneous_expression_is_true() {
    let src = r"
int bad() {
  return undeclared_identifier + 1;
}
";
    let (ast, interner) = parse(src, true);
    let fns = functions_named(&ast, &interner, "bad");
    assert_eq!(fns.len(), 1);
    let e = stmt_expr(&ast, body_stmts(&ast, fns[0])[0]);
    assert!(has_side_effects(&ast, e), "erroneous expression must conservatively answer true");
    // Also check any RecoveryExpr node directly if present.
    let mut found_recovery = false;
    for i in 1..=ast.exprs.len() {
        let id = ExprId::new(i as u32);
        if ast.exprs.get(id).kind() == ExprKind::RecoveryExpr {
            found_recovery = true;
            assert!(has_side_effects(&ast, id));
        }
    }
    assert!(found_recovery, "expected at least one RecoveryExpr");
}
