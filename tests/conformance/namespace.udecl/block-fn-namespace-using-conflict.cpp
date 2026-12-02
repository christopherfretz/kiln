// [namespace.udecl]/11: the block function's target scope contains the
// using-shadow (WP-3978). GCC 14 diagnoses the conflict as well.
//@ xfail(clang): clang 19 and 22 accept the non-template block redeclaration
//@ expect: compile-fail
//@ strict-diags
//@ diag: 12:20 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 9:19 note "target of using declaration"
//@ diag: 11:12 note "using declaration"
namespace A { int u(int); }
namespace B {
  using A::u;
  int f(int) { int u(int); return 0; }
  int g(int) { int u(double); return 0; }
  namespace C { int f(int) { int u(int); return 0; } }
}
