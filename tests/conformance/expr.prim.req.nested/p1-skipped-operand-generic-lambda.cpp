// [expr.prim.req.nested]/1, [temp.constr.op]/2: the skipped operand names the
// parameter of the generic lambda and of the enclosing template. clang 22 and
// GCC 13, 14 and 16.1 accept; clang 19 instantiates it (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 instantiates the skipped operand
struct X {};
template <class T> struct Bad { static_assert(sizeof(T) == 0, "instantiated"); };
template <class T> concept A = requires { typename T::a; };
template <class T> constexpr bool f() {
  return [](auto x) {
    return requires { requires A<decltype(x)> && (sizeof(Bad<decltype(x)>) > sizeof(T)); };
  }(1);
}
static_assert(!f<X>());
