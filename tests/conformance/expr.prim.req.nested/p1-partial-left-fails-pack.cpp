// [expr.prim.req.nested]/1, [temp.constr.op]/3, [temp.variadic]/8:
// p1-partial-left-fails-generic-lambda.cpp with the pack of the fold around the
// requires-expression. clang 22 accepts (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-6580, an internal error for the operand that still depends on the pack of the lambda
//@ skip(clang): clang 19 does not accept it
struct X {};
template <class T> constexpr bool f() {
  return [](auto... u) { return (... || requires { requires sizeof(typename T::q) > 0 || sizeof(u) > 0; }); }(1, 2);
}
static_assert(f<X>());
