// [expr.const]/18-20, [expr.const.imm]:
// Calls of the form `(&f)(x)` to an immediate function (consteval or escalated
// template specialization) are immediate invocations both outside templates and
// in shared template expressions, so a non-constant call diagnoses
// "call to ... function ... is not a constant expression" rather than
// "cannot take address of ...". Dereferenced forms `(*&f)(x)` outside a
// constant initializer, and address-taking expressions without a call, remain
// ill-formed address-taking of an immediate function.
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ diag: 37:47 error "call to immediate function 'a<int>' is not a constant expression"
//@ diag: 54:14 note "in instantiation of function template specialization 'tpl_addr_bad<int>' requested here"
//@ diag: 33:49 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 38:53 error "cannot take address of immediate function 'a_param<int>' outside of an immediate invocation"
//@ diag: 55:14 note "in instantiation of function template specialization 'tpl_deref_param<int>' requested here"
//@ diag: 42:29 error "call to immediate function 'a<int>' is not a constant expression"
//@ diag: 43:53 error "call to immediate function 'a<int>' is not a constant expression"
//@ diag: 56:14 note "in instantiation of function template specialization 'tpl_addr_bad_after<int>' requested here"
//@ diag: 45:32 error "call to consteval function 'ce' is not a constant expression"
//@ diag: 46:33 error "call to consteval function 'S::m' is not a constant expression"
//@ diag: 47:35 error "cannot take address of consteval function 'ce' outside of an immediate invocation"
//@ diag: 48:38 error "cannot take address of consteval function 'ce' outside of an immediate invocation"
//@ diag: 50:12 error "cannot take address of consteval function 'ce' outside of an immediate invocation"
//@ diag: 51:12 error "cannot take address of immediate function 'a_param<int>' outside of an immediate invocation"
//@ diag: 52:16 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 57:24 error "call to immediate function 'esc_addr_call<int>' is not a constant expression"
consteval int sq(int x) { return x * x; }
consteval int ce(int x) { return x; }
struct S {
  static consteval int m(int x) { return x; }
};
int gv = 1;
template<class T> constexpr int a(T x) { return sq(gv) + x; }
template<class T> constexpr int a_param(T x) { return sq(x); }

// Shared expressions evaluated before `a<int>` / `a_param<int>` are instantiated.
template<class P> int tpl_addr_bad() { return (&a<int>)(1); }
template<class P> int tpl_deref_param() { return (*&a_param<int>)(3); }
template<class P> constexpr int esc_addr_call(int x) { return (&a<int>)(x); }

// Non-template calls and a template parsed after `a<int>` is already escalated.
int top_addr_bad() { return (&a<int>)(1); }
template<class P> int tpl_addr_bad_after() { return (&a<int>)(1); }

int bad_ce_var(int v) { return (&ce)(v); }
int bad_mem_var(int v) { return (&S::m)(v); }
int bad_deref_const() { return (*&ce)(1); }
int bad_deref_var(int v) { return (*&ce)(v); }

auto p1 = &ce;
auto p2 = &a_param<int>;
auto p3 = (0, &a<int>);

template int tpl_addr_bad<int>();
template int tpl_deref_param<int>();
template int tpl_addr_bad_after<int>();
int run_esc() { return esc_addr_call<int>(gv); }
