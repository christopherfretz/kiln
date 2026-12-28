// [expr.prim.req.nested]/1, [temp.constr.op]/3: a nested requirement in the
// parameter type of a member function template: its right operand is skipped
// for `M<X>`. clang 19 and 22 and GCC 14 accept (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-6580, the operand to skip is instantiated with the arguments of the class
struct X {};
template <class T> struct Bad { static_assert(sizeof(T) == 0, "instantiated"); };
template <bool V> struct B { static constexpr bool v = V; };
template <class T> struct M {
  template <class U> static void h(B<requires { requires (sizeof(T) == 1) || (sizeof(Bad<T>) <= sizeof(U)); }> *, U);
};
void t(B<true> *p) { M<X>::h(p, 1); }
