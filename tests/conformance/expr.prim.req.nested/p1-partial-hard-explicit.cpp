// [expr.prim.req.nested], [temp.inst]. With a pack or retained parameters,
// the constant-evaluated context around the constraint expression since
// #1923 reaches hard<X>() before the nested requirement can skip it.
//@ std: c++20
//@ expect: compile-ok
//@ xfail(kiln): WP-6827 follow-up, hard<X>() is instantiated during partial substitution
//@ skip(clang): Clang 19 and 22 also instantiate hard<X>() here
struct X {};
template <class T> constexpr bool hard() { return T::nope; }
template <bool> struct B {};

// `U` is not deduced yet when the explicit argument is substituted.
template <class T, class U>
constexpr int f(B<requires { requires hard<T>() || sizeof(U) == 4; }> *, U *) { return 1; }
template <class T> constexpr int f(decltype(nullptr), int) { return 2; }
static_assert(f<X>(nullptr, 1) == 2);
