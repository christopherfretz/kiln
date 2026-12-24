// WP-6265 ([temp.param], [expr.prim.lambda.closure]): the type of a template
// parameter is that of a closure written in it. A key that has such a closure
// among its arguments names it by its scope, which is the parameter, by the
// parameter's place and not by its type, for the type is the closure again.
//@ written-refs: closure-in-own-parameter.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
template <class D> constexpr int call(D d) { return d(0); }
template <class A, class B> struct P { A a; B b; };

// Two closures in one parameter's type and one in the next parameter's.
template <class X, P<decltype([](X) { return 1; }), decltype([](X) { return 2; })> V = {},
          decltype([](X) { return 3; }) W = {}>
using al = P<P<decltype(V.a), decltype(V.b)>, decltype(W)>;
static_assert(call(al<int>{}.a.a) == 1 && call(al<int>{}.a.b) == 2 && call(al<int>{}.b) == 3);

// Two function templates that differ in nothing but the closure.
template <class X, const decltype([](X) { return 1; }) *V> constexpr int f(X) { return 1; }
template <class X, const decltype([](X) { return 1; }) *V> constexpr int f(X) { return 2; }

template <class X, decltype([](int) { return 4; }) V = {}> concept cc = sizeof(X) == 4 && sizeof(V) == 1;
static_assert(cc<int>);

template <class X, const decltype([](X) { return 1; }) *V = nullptr> constexpr int ptr(X) { return V == nullptr; }
static_assert(ptr(0));

template <class T> struct S {
  template <class X, const decltype([](T, X) { return 9; }) *V = nullptr> static constexpr int no(X) { return V == nullptr; }
};
static_assert(S<int>::no('a'));
