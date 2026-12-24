// [dcl.constexpr]/6 (C++20), [expr.const]: a function that reads a variable
// whose initializer is not constant is never constant, also when the entity
// the initializer lacks is defined after it: the variable's declaration
// decides (WP-5804). The variables are no error. spec/sema.md "Never
// constant", spec/ast.md 25.1.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 23:15 error "constexpr function never produces a constant expression"
//@ diag: 23:28 note "initializer of 'm' is not a constant expression"
//@ diag: 21:18 note "declared here"
//@ diag: 24:15 error "constexpr function never produces a constant expression"
//@ diag: 24:28 note "initializer of 'n' is not a constant expression"
//@ diag: 22:18 note "declared here"
//@ diag: 28:24 error "constexpr function never produces a constant expression"
//@ diag: 28:42 note "initializer of 's' is not a constant expression"
//@ diag: 27:27 note "declared here"

extern const int v;
constexpr int f();
static const int m = v + 1;
static const int n = f();
constexpr int h() { return m; }
constexpr int i() { return n; }
template <class T> constexpr int silent() { return m; }
struct S {
  static inline const int s = v ? 1 : 2;
  static constexpr int member() { return s; }
  int parameter(int);
};
constexpr int unknown(int x) { return x ? m : 0; }
extern const int v = 4;
constexpr int f() { return 3; }
constexpr int after() { return v + f(); }
