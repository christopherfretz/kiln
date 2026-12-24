// nothrow-trait-held-error.cpp: what the template's definition held is
// diagnosed by the instantiation that needs it, also where the computation
// went no further than the error, and what comes after the error in the
// same specification or initializer is diagnosed too (WP-5832).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang diagnoses the error at the template's definition
struct Later;
struct Own {};
template <class U> struct Q { Q() noexcept(sizeof(U) == 4) {} };
template <class U> struct V { static constexpr int v = U::none; };

namespace first_error {
template <class U> struct P { int k = noexcept(Q<U>()) ? 7 : 8; };
struct Z { P<Later> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
int n = f<int>();
}
struct Later2;
namespace same_initializer {
template <class U, class O> struct P { int k = noexcept(Q<U>()) + V<O>::v; };
struct Z { P<Later2, Own> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
int n = f<int>();
}
struct Later3;
namespace next_initializer {
template <class U, class O> struct P { int j = noexcept(Q<U>()); int k = O::nope; };
struct Z { P<Later3, Own> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
int n = f<int>();
}
namespace specification {
template <class O> struct P { P() noexcept(O::nope + O::other) {} };
struct Z { P<Own> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
int n = f<int>();
}
// Held twice, by two templates, and instantiated once.
namespace two_templates {
template <class O> struct P { P() noexcept(O::nope) {} };
struct Z { P<Own> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
template <class T> int g() { return __is_nothrow_constructible(Z); }
int n = g<int>();
}
