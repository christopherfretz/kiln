// [expr.prim.req.nested], [temp.inst]. With a pack or retained parameters,
// the constant-evaluated context around the constraint expression since
// #1923 reaches hard<X>() before the nested requirement can skip it.
//@ std: c++20
//@ expect: compile-ok
//@ xfail(kiln): WP-6827 follow-up, hard<X>() is instantiated during partial substitution
//@ skip(clang): Clang 19 and 22 also instantiate hard<X>() here
struct X {};
template <class T> struct Bad { static_assert(sizeof(T) == 0, "instantiated"); };

// Never called, so its nested requirement needs no value: GCC 13, 14 and 16.1
// accept, clang 19 and 22 evaluate `hard<X>()` and reject.
template <class T> constexpr bool hard() { typename Bad<T>::q z; return true; }
template <class T> void uncalled() {
  (void)[](auto x) { return requires { requires hard<T>() && sizeof(x) > 0; }; };
}
template void uncalled<X>();
