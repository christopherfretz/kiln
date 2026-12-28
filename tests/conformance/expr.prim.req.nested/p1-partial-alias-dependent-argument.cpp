// [expr.prim.req.nested]/1, [temp.constr.op]/2: an alias template named with a
// known and a dependent argument: the skipped operand names the known one.
// clang 22 and GCC 13, 14 and 16.1 accept (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-6580, the operand to skip is instantiated with the known argument
struct X {};
template <class T> struct Bad { static_assert(sizeof(T) == 0, "instantiated"); };
template <class T> constexpr bool no() { return false; }
template <class T, class U> using Al = char[requires { requires no<T>() && (sizeof(Bad<T>) > sizeof(U)); } ? 1 : 2];
template <class V> struct E { Al<X, V> *p; };
static_assert(sizeof(*E<int>().p) == 2);
