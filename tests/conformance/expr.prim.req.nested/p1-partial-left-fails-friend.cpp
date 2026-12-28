// [expr.prim.req.nested]/1, [temp.constr.op]/3, [temp.friend]/1:
// p1-partial-left-fails-generic-lambda.cpp in the signature of a friend function
// template of a class template (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 does not accept it
//@ xfail(kiln): WP-6580, an internal error for the operand that still depends on the parameter of the friend
struct X {};
template <bool> struct B {};
struct Any { template <class Q> Any(Q &&) {} };
template <class T> struct M {
  template <class U> friend int g(Any, U, B<requires { requires (sizeof(typename T::q) > 0) || (sizeof(T) == 1 && sizeof(U) == 4); }>) { return 1; }
};
int a = g(M<X>{}, 1, B<true>{});
