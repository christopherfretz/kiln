// Namespace-scope compound literals of complex type ([GNU]; C99 6.5.2.5p3,
// clang's CheckForConstantInitializer) at clang 19: a complex literal is
// itself the culprit, at its `{`; an aggregate's is the element. Clang 22 is
// namespace-scope-complex-diagnostics.cpp.
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang<22
//@ diag: 25:33 error "initializer element is not a compile-time constant"
//@ diag: 26:42 error "initializer element is not a compile-time constant"
//@ diag: 27:39 error "initializer element is not a compile-time constant"
//@ diag: 28:37 error "initializer element is not a compile-time constant"
//@ diag: 29:44 error "initializer element is not a compile-time constant"
//@ diag: 30:41 error "initializer element is not a compile-time constant"
//@ diag: 31:39 error "initializer element is not a compile-time constant"
//@ diag: 32:34 error "initializer element is not a compile-time constant"
//@ diag: 33:42 error "initializer element is not a compile-time constant"
//@ diag: 35:48 error "initializer element is not a compile-time constant"
//@ diag: 38:37 error "initializer element is not a compile-time constant"
//@ diag: 40:13 error "initializer element is not a compile-time constant"
int g();
double gd();
_Complex float gcf();
int n;
_Complex float ncf;
_Complex int ci = (_Complex int){g()};
_Complex int from_double = (_Complex int){(int)gd()};
_Complex double cd = (_Complex double){gd()};
_Complex float cf = (_Complex float){(float)gd()};
_Complex double widened = (_Complex double){gcf()};
_Complex double read = (_Complex double){ncf};
_Complex int variable = (_Complex int){n};
_Complex int two = (_Complex int){1, g()};
constexpr _Complex int k = (_Complex int){g()};
struct S {
  static inline _Complex int m = (_Complex int){g()};
  static _Complex int out;
};
_Complex int S::out = (_Complex int){g()};
struct A { _Complex int c; int z; };
A agg = (A){g()};
void f() {
  static _Complex int dynamic = (_Complex int){g()};
}
