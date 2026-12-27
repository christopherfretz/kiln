// [expr.prim.req.nested], [temp.inst]. With a pack or retained parameters,
// the constant-evaluated context around the constraint expression since
// #1923 reaches hard<X>() before the nested requirement can skip it.
//@ std: c++20
//@ expect: compile-ok
//@ xfail(kiln): WP-6827 follow-up, hard<X>() is instantiated during partial substitution
struct X {};
template <class T> constexpr bool hard() { return T::nope; }

// `U` is a dependent argument of an alias template.
template <class T, class U> using Al = char[requires { requires hard<T>() || sizeof(U) > 0; } ? 1 : 2];
template <class V> struct E { Al<X, V> *p; };
