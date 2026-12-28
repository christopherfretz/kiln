// [expr.prim.req.nested]/1, [temp.constr.op]/2, /3: a nested requirement in a
// generic lambda of a function template: its right operand is skipped, although
// the lambda's own parameter is not known yet. clang 22 and GCC 13, 14 and 16.1
// accept (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-6580, the operand to skip is instantiated with the arguments of the function
struct X {};
template <class T> struct Bad { static_assert(sizeof(T) == 0, "instantiated"); };
template <class T> constexpr bool no() { return false; }
template <class T> constexpr bool call() {
  return [](auto x) { return requires { requires no<T>() && sizeof(Bad<T>) > sizeof(x); }; }(1);
}
static_assert(!call<X>());
