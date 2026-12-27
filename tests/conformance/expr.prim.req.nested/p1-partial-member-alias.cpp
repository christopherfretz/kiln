// [expr.prim.req.nested]/1, [temp.constr.op]/2: a nested requirement in a
// member alias template whose left operand names a member of the enclosing
// class template. clang 22 and GCC 13, 14 and 16.1 accept (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-6580, the operand to skip is instantiated with the arguments of the class
struct X {};
template <int N> struct Bad { static_assert(N == 99, "instantiated"); };
template <bool V> struct B { static constexpr bool v = V; };
template <class T> struct M {
  static constexpr int n = sizeof(T);
  template <class U> using A = B<requires { requires n == 99 && (sizeof(Bad<n>) > sizeof(U)); }>;
};
static_assert(!M<X>::A<int>::v);
