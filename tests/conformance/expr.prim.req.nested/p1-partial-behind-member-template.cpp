// [expr.prim.req.nested]/1, [temp.constr.op]/2: a nested requirement in a class
// template behind a member template, whose parameters it does not name. clang
// 19 and 22 and GCC 13, 14 and 16.1 accept (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-6580, kiln takes it for a requirement inside the member template and instantiates the operand to skip
struct X {};
template <class T> struct Bad { static_assert(sizeof(T) == 0, "instantiated"); };
template <class T> constexpr bool no() { return false; }
template <class T> struct After {
  template <class U> void g(U);
  static_assert(!requires { requires no<T>() && sizeof(Bad<T>) > 0; });
};
template struct After<X>;
