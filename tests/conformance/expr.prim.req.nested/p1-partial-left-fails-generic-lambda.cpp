// [expr.prim.req.nested]/1, [temp.constr.op]/3: a left operand of `||` that
// does not substitute is not satisfied, so the right one decides; it names the
// parameter of the generic lambda around it. clang 22 and GCC 13, 14 and 16.1
// accept (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 does not accept it
//@ xfail(kiln): WP-6580, an internal error for the operand that still depends on the parameter of the lambda
struct X {};
template <class T> constexpr bool left_fails() {
  return [](auto y) { return requires { requires sizeof(typename T::q) > 0 || sizeof(y) == 4; }; }(1);
}
static_assert(left_fails<X>());
