// nothrow-trait-held-error.cpp: what the template's definition held is
// diagnosed by the instantiation that needs it, also where the computation
// went no further than the error, and what comes after the error in the
// same specification or initializer is diagnosed too (WP-5832).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang diagnoses the error at the template's definition
//@ diag: 47:44 error "invalid application of 'sizeof' to an incomplete type 'Later'"
//@ diag: 51:48 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 51:27 note "in instantiation of default member initializer 'first_error::P<Later>::k' requested here"
//@ diag: 52:21 note "in evaluation of exception specification for 'first_error::P<Later>::P' needed here"
//@ diag: 53:37 note "in evaluation of exception specification for 'first_error::Z::Z' needed here"
//@ diag: 54:9 note "in instantiation of function template specialization 'first_error::f<int>' requested here"
//@ diag: 45:8 note "forward declaration of 'Later'"
//@ diag: 47:44 error "invalid application of 'sizeof' to an incomplete type 'Later2'"
//@ diag: 58:57 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 58:36 note "in instantiation of default member initializer 'same_initializer::P<Later2, Own>::k' requested here"
//@ diag: 59:27 note "in evaluation of exception specification for 'same_initializer::P<Later2, Own>::P' needed here"
//@ diag: 60:37 note "in evaluation of exception specification for 'same_initializer::Z::Z' needed here"
//@ diag: 61:9 note "in instantiation of function template specialization 'same_initializer::f<int>' requested here"
//@ diag: 56:8 note "forward declaration of 'Later2'"
//@ diag: 48:59 error "no member named 'none' in 'Own'"
//@ diag: 58:73 note "in instantiation of static data member 'V<Own>::v' requested here"
//@ diag: 58:36 note "in instantiation of default member initializer 'same_initializer::P<Later2, Own>::k' requested here"
//@ diag: 61:9 note "in instantiation of function template specialization 'same_initializer::f<int>' requested here"
//@ diag: 47:44 error "invalid application of 'sizeof' to an incomplete type 'Later3'"
//@ diag: 65:57 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 65:36 note "in instantiation of default member initializer 'next_initializer::P<Later3, Own>::j' requested here"
//@ diag: 66:27 note "in evaluation of exception specification for 'next_initializer::P<Later3, Own>::P' needed here"
//@ diag: 67:37 note "in evaluation of exception specification for 'next_initializer::Z::Z' needed here"
//@ diag: 68:9 note "in instantiation of function template specialization 'next_initializer::f<int>' requested here"
//@ diag: 63:8 note "forward declaration of 'Later3'"
//@ diag: 65:77 error "no member named 'nope' in 'Own'"
//@ diag: 65:36 note "in instantiation of default member initializer 'next_initializer::P<Later3, Own>::k' requested here"
//@ diag: 68:9 note "in instantiation of function template specialization 'next_initializer::f<int>' requested here"
//@ diag: 71:47 error "no member named 'nope' in 'Own'"
//@ diag: 72:19 note "in instantiation of exception specification for 'P' requested here"
//@ diag: 73:37 note "in evaluation of exception specification for 'specification::Z::Z' needed here"
//@ diag: 74:9 note "in instantiation of function template specialization 'specification::f<int>' requested here"
//@ diag: 78:47 error "no member named 'nope' in 'Own'"
//@ diag: 79:19 note "in instantiation of exception specification for 'P' requested here"
//@ diag: 81:37 note "in evaluation of exception specification for 'two_templates::Z::Z' needed here"
//@ diag: 82:9 note "in instantiation of function template specialization 'two_templates::g<int>' requested here"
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
