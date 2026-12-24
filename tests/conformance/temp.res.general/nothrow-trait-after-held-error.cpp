// What a function's body needs is there for good, also when the body is
// instantiated after a held error (nothrow-trait-put-back-run.cpp): the
// default member initializer of `Fine` is not put back with `k` (WP-5832).
//@ std: c++20
//@ expect: compile-ok
//@ skip(clang): clang diagnoses the error at the template's definition
template <class U> struct Q { Q() noexcept(sizeof(U) == 4) {} };
template <class U> struct Fine { int m = sizeof(U); };
template <class U> constexpr int body() { Fine<U> x{}; return x.m; }
template <class U, class O> struct P {
  int k = noexcept(Q<U>()) + int(sizeof(char[body<O>()]));
};

struct Later;
struct Z { P<Later, int> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
struct Later { int i; };

static_assert(body<int>() == 4);
static_assert(Fine<int>().m == 4);
static_assert(P<Later, int>().k == 5);
