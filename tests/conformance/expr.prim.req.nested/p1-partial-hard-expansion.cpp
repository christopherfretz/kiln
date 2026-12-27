// [expr.prim.req.nested], [temp.inst]. With a pack or retained parameters,
// the constant-evaluated context around the constraint expression since
// #1923 reaches hard<X>() before the nested requirement can skip it.
//@ std: c++20
//@ expect: compile-ok
//@ xfail(kiln): WP-6827 follow-up, hard<X>() is instantiated during partial substitution
//@ skip(clang): Clang 19 and 22 also instantiate hard<X>() here
struct X {};
template <class T> constexpr bool hard() { return T::nope; }

// A lambda in an expansion: no element of it is called.
template <class T, class... Ts> void g(Ts...) {
  ((void)[](auto x, Ts *) { return requires { requires hard<T>() && sizeof(x) > 0; }; }, ...);
}
template void g<X>(int, long);
