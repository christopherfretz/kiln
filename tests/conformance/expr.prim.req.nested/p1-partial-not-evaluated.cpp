// [expr.prim.req.nested]/1, [temp.inst]/11: no operand of a nested requirement
// is evaluated while one of its template arguments is not known: `hard<X>()`
// would be an error. GCC 14 accepts too (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 and 22 evaluate `hard<X>()`
struct X {};
template <class T> constexpr bool hard() { return T::nope; }
template <bool> struct B {};

// `U` is a dependent argument of an alias template.
template <class T, class U> using Al = char[requires { requires hard<T>() || sizeof(U) > 0; } ? 1 : 2];
template <class V> struct E { Al<X, V> *p; };

// `U` is not deduced yet when the explicit argument is substituted.
template <class T, class U>
constexpr int f(B<requires { requires hard<T>() || sizeof(U) == 4; }> *, U *) { return 1; }
template <class T> constexpr int f(decltype(nullptr), int) { return 2; }
static_assert(f<X>(nullptr, 1) == 2);

// A lambda in an expansion: no element of it is called.
template <class T, class... Ts> void g(Ts...) {
  ((void)[](auto x, Ts *) { return requires { requires hard<T>() && sizeof(x) > 0; }; }, ...);
}
template void g<X>(int, long);
