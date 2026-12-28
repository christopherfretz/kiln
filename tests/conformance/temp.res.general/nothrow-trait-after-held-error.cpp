// After a held error (nothrow-trait-put-back-run.cpp) kiln computes no more
// implicit members, but a constant expression that the same initializer needs
// can still instantiate a function's body, here the constructor of `C<int>`
// for the member `c`. What that body needs is no part of the computation that
// failed and stays: the default member initializer of `Fine<int>` is not put
// back (WP-5832).
//@ std: c++20
//@ expect: compile-ok
//@ skip(clang): clang diagnoses the error at the template's definition
//@ skip(gcc): g++ 16.1 finds C<int>().m not constant after the trait; g++ 14 accepts the file
template <class U> struct Q { Q() noexcept(sizeof(U) == 4) {} };
template <class U> struct Fine { int m = sizeof(U); };
template <class U> struct C {
  int m = 1;
  constexpr C() noexcept { Fine<U> x{}; m = x.m; }
};
template <class U, class O> struct A { Q<U> q; C<O> c; };
template <class U, class O> struct P { int k = A<U, O>{}.c.m; };

struct Later;
struct Z { P<Later, int> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
struct Later { int i; };

static_assert(C<int>().m == 4);
static_assert(Fine<int>().m == 4);
int k = P<Later, int>().k;

// Here the held error ends the substitution of the initializer, so `body` is
// not instantiated until `R<Later, int>` is used.
template <class U> constexpr int body() { Fine<U> x{}; return x.m; }
template <class U, class O> struct R {
  int k = noexcept(Q<U>()) + int(sizeof(char[body<O>()]));
};
struct Late;
struct Y { R<Late, long> r; };
template <class T> int g() { return __is_nothrow_constructible(Y); }
struct Late { int i; };
static_assert(body<long>() == sizeof(long));
static_assert(R<Late, long>().k == 1 + sizeof(long));
