// [expr.const]/16-20: an immediate invocation in the increment of a `for`
// that is not a constant expression is an error whatever the body is, in
// a function and an instantiation; so is the address of an immediate
// function. A lambda's call operator and a constexpr function template's
// specialization become immediate instead, and their call is the error.
// kiln accepted those whose body holds an expression, and called the
// function at run time (WP-6206).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 46:53 error "call to consteval function 'same' is not a constant expression"
//@ diag: 46:58 note "function parameter 'n' with unknown value cannot be used in a constant expression"
//@ diag: 46:20 note "declared here"
//@ diag: 47:59 error "call to consteval function 'same' is not a constant expression"
//@ diag: 47:64 note "function parameter 'n' with unknown value cannot be used in a constant expression"
//@ diag: 47:26 note "declared here"
//@ diag: 48:57 error "call to consteval function 'same' is not a constant expression"
//@ diag: 48:62 note "function parameter 'n' with unknown value cannot be used in a constant expression"
//@ diag: 48:24 note "declared here"
//@ diag: 49:52 error "call to consteval function 'same' is not a constant expression"
//@ diag: 49:57 note "function parameter 'n' with unknown value cannot be used in a constant expression"
//@ diag: 49:19 note "declared here"
//@ diag: 49:66 error "call to consteval function 'same' is not a constant expression"
//@ diag: 49:71 note "read of non-const variable 'i' is not allowed in a constant expression"
//@ diag: 49:33 note "declared here"
//@ diag: 50:57 error "cannot take address of consteval function 'one' outside of an immediate invocation"
//@ diag: 43:15 note "declared here"
//@ diag: 52:83 error "call to consteval function 'same' is not a constant expression"
//@ diag: 52:88 note "read of non-const variable 'z' is not allowed in a constant expression"
//@ diag: 52:50 note "declared here"
//@ diag: 53:68 error "call to consteval function 'same' is not a constant expression"
//@ diag: 54:15 note "in instantiation of function template specialization 'dependent<int>' requested here"
//@ diag: 53:73 note "function parameter 'n' with unknown value cannot be used in a constant expression"
//@ diag: 53:37 note "declared here"
//@ diag: 58:3 error "::operator()' is not a constant expression"
//@ diag: 58:5 note "function parameter 'k' with unknown value cannot be used in a constant expression"
//@ diag: 56:17 note "declared here"
//@ diag: 67:25 error "call to immediate function 'escalates<int>' is not a constant expression"
//@ diag: 63:29 note "'escalates<int>' is an immediate function because its body contains a call to a consteval function 'same' and that call is not a constant expression"
//@ diag: 67:35 note "function parameter 'n' with unknown value cannot be used in a constant expression"
//@ diag: 67:13 note "declared here"
consteval int same(int x) { return x; }
consteval int one() { return 1; }
int call(int (*p)()) { return p(); }

void body_none(int n) { for (int i = 0; i < 2; i += same(n)) ; }
void body_expression(int n) { for (int i = 0; i < 2; i += same(n)) ++n; }
void body_compound(int n) { for (int i = 0; i < 2; i += same(n)) { ++n; } }
void body_own(int n) { for (int i = 0; i < 2; i += same(n)) n += same(i); }
void address(int n) { for (int i = 0; i < 2; i += call(&one)) ++n; }

template <class T> void non_dependent(T n) { int z = 0; for (T i = 0; i < 2; i += same(z)) ++n; }
template <class T> void dependent(T n) { for (T i = 0; i < 2; i += same(n)) ++n; }
template void dependent(int);

void lambda(int k) {
  auto l = [](int n) { for (int i = 0; i < 2; i += one() + same(n)) ++n; };
  l(k);
}

template <class T> constexpr int escalates(T n) {
  int r = 0;
  for (T i = 0; i < 2; i += same(n)) ++r;
  return r;
}
constexpr int ok = escalates(1);
int bad(int n) { return escalates(n); }
