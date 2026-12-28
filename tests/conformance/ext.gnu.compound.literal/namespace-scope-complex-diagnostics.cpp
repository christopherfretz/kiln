// Namespace-scope compound literals of complex type ([GNU]; C99 6.5.2.5p3,
// clang's CheckForConstantInitializer) at clang 22: a clause that is not a
// constant initializer is the culprit, at its own location. A constexpr
// variable, a static data member and an aggregate's complex member are
// checked alike; a literal in a function is not at file scope.
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang>=22
//@ diag: 26:34 error "initializer element is not a compile-time constant"
//@ diag: 27:43 error "initializer element is not a compile-time constant"
//@ diag: 28:40 error "initializer element is not a compile-time constant"
//@ diag: 29:38 error "initializer element is not a compile-time constant"
//@ diag: 30:45 error "initializer element is not a compile-time constant"
//@ diag: 31:42 error "initializer element is not a compile-time constant"
//@ diag: 32:40 error "initializer element is not a compile-time constant"
//@ diag: 33:38 error "initializer element is not a compile-time constant"
//@ diag: 34:43 error "initializer element is not a compile-time constant"
//@ diag: 36:49 error "initializer element is not a compile-time constant"
//@ diag: 39:38 error "initializer element is not a compile-time constant"
//@ diag: 41:13 error "initializer element is not a compile-time constant"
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
