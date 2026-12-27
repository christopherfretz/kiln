// [expr.prim.req.nested], [temp.inst]. With a pack or retained parameters,
// the constant-evaluated context around the constraint expression since
// #1923 reaches hard<X>() before the nested requirement can skip it.
//@ std: c++20
//@ expect: compile-ok
//@ xfail(kiln): WP-6827 follow-up, hard<X>() is instantiated during partial substitution
struct X {};
template <class T> struct Bad {
  static_assert(sizeof(T) == 0, "instantiated");
  static constexpr bool v = true;
  using type = int;
};

// A member template that is only declared with the class's argument: the left
// operand, an error if evaluated, is not needed yet.
template <class T> constexpr bool hard() { typename Bad<T>::q z; return true; }
template <bool> struct B {};
template <class T> struct M {
  template <class U> B<requires { requires hard<T>() && (sizeof(U) > 0); }> g(U);
};
template struct M<X>;
