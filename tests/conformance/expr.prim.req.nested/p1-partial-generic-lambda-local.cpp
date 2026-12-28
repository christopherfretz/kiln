// [expr.prim.req.nested]/1, [temp.constr.op]/3: p1-partial-generic-lambda.cpp
// with a left operand over a constant of the lambda's body (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 does not accept it
//@ xfail(kiln): WP-6580, the operand to skip is instantiated with the arguments of the function
struct X {};
template <class T> struct Bad { static_assert(sizeof(T) == 0, "instantiated"); };
template <class T> constexpr bool local() {
  return [](auto x) {
    constexpr int n = sizeof(x);
    return requires { requires n == 4 || sizeof(Bad<T>) > 0; };
  }(1);
}
static_assert(local<X>());
