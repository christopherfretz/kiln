// [temp.arg.template]. The inner template parameter U has not been substituted.
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-5771 F22 follow-up, hard<X> is evaluated before U is known
//@ skip(clang): Clang also diagnoses X::nope before U is known
struct X {}; template <bool> struct B {};
template <class T> constexpr bool hard() { return T::nope; }
template <class T, template <class U, B<requires { requires hard<T>() || sizeof(U) == 4; }> *> class TT> struct S {};
template <class U, auto> struct G {};
S<X, G> s;
