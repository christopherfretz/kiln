// [expr.cond]/2.1, [expr.const]/10 (C++26, P3068R6): a conditional whose
// one arm is a throw-expression and whose other arm is a class (or array)
// prvalue initializes the result from the other arm or throws; an
// exception that leaves the evaluation makes it non-constant, one caught
// inside it does not. Reduced from GCC's g++.dg/cpp26/constexpr-eh16.C
// (PR c++/121601); kiln crashed compiling the throw arm (WP-3845).
// throw-arm-class-constexpr-cxx23.cpp pins clang's pre-P3068 rejection.
//@ skip(clang): neither clang 19 nor clang 22 implements P3068
//@ std: c++26
//@ expect: compile-fail
//@ strict-diags
//@ diag: 25:15 error "static assertion expression is not an integral constant expression"
//@ diag: 22:44 note "unhandled exception of type 'int' with content 42 thrown from here"
//@ diag: 26:15 error "static assertion expression is not an integral constant expression"
//@ diag: 23:52 note "unhandled exception of type 'int' with content 7 thrown from here"
struct A {
  int x;
};
struct Arr {
  int a[2];
};
constexpr A foo(bool b) { return b ? throw 42 : A{1}; }
constexpr A bar(bool b) { return b ? A{2} : (throw 7); }
static_assert(foo(false).x == 1);
static_assert(foo(true).x == 1);
static_assert(bar(false).x == 2);
static_assert(bar(true).x == 2);
constexpr int arr(bool b) {
  Arr s = b ? throw 1 : Arr{{1, 2}};
  return s.a[1];
}
static_assert(arr(false) == 2);
constexpr int caught(bool b) {
  try {
    A a = b ? throw 9 : A{1};
    return a.x;
  } catch (int i) {
    return i;
  }
}
static_assert(caught(true) == 9);
static_assert(caught(false) == 1);
