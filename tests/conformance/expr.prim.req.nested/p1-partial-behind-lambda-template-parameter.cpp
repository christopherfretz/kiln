// [expr.prim.req.nested]/1, [temp.constr.op]/2: a nested requirement behind a
// generic lambda that has a template template parameter. clang 19 and 22 and
// GCC 14 accept (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-6580, kiln takes it for a requirement inside the lambda (the unnamed parameter of `TT`) and instantiates the operand to skip
struct X {};
template <class T> struct Bad { static_assert(sizeof(T) == 0, "instantiated"); };
template <class T> constexpr bool no() { return false; }
template <class T> constexpr bool f() {
  auto l = []<template <class> class TT>(TT<int> *) {};
  (void)l;
  return requires { requires no<T>() && sizeof(Bad<T>) > 0; };
}
static_assert(!f<X>());
