// [temp.param]/8, [temp.arg.nontype]: pointer and reference template arguments
// to a template parameter object print as `&<template param F{...}>` /
// `<template param F{...}>` in clang-form diagnostics (matching clang 19 and
// clang 22), while a written DeclRefExpr to the parameter object prints
// `F{...}` (WP-3883).
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 24:18 error "no member named 'x' in 'S<&<template param F{2.500000e-01}>>'"
//@ diag: 30:9 note "in instantiation of function template specialization 'bad<F{2.500000e-01}>' requested here"
//@ diag: 25:21 error "no member named 'x' in 'SD<&<template param F{2.500000e-01}>.d>'"
//@ diag: 26:19 error "no member named 'x' in 'Ref<<template param F{2.500000e-01}>>'"
//@ diag: 27:9 error "no viable conversion from 'int' to 'S<&F{2.500000e-01}>'"
//@ diag: 20:30 note "candidate constructor (the implicit copy constructor) not viable: no known conversion from 'int' to 'const S<&<template param F{2.500000e-01}>> &' for 1st argument"
//@ diag: 20:30 note "candidate constructor (the implicit move constructor) not viable: no known conversion from 'int' to 'S<&<template param F{2.500000e-01}>> &&' for 1st argument"

struct F {
  double d;
};
template <const F *P> struct S {};
template <const double *P> struct SD {};
template <const F &R> struct Ref {};
template <F V> int bad() {
  int a = S<&V>::x;
  int b = SD<&V.d>::x;
  int c = Ref<V>::x;
  S<&V> s = 1;
  return a + b + c;
}
int r = bad<F{0.25}>();
