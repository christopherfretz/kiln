// WP-6265: closure-in-own-parameter.cpp's case with the closure's call
// operator constrained by another parameter of the same head. GCC 16 and
// clang 19 accept it.
//@ written-refs: closure-in-own-parameter-requires.refs
//@ skip(clang): clang 22 cannot deduce the call operator's own parameter here
//@ args: -fkiln-written-ref-keys
//@ std: c++20
template <class D> int call(D d) { return d(0); }
template <class T> struct S {
  template <class X, decltype([](auto) requires (sizeof(X) == 4) { return 1; }) V = {}> static int no(X) { return call(V); }
};
int a = S<int>::no(1);
