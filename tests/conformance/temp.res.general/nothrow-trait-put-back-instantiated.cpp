// nothrow-trait-held-error.cpp: what the template's definition held is
// diagnosed by the instantiation that needs it, also where the computation
// went no further than the error, and what comes after the error in the
// same specification or initializer is diagnosed too (WP-5832).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang diagnoses the error at the template's definition
//@ diag: 52:44 error "invalid application of 'sizeof' to an incomplete type 'Later'"
//@ diag: 56:48 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 56:27 note "in instantiation of default member initializer 'first_error::P<Later>::k' requested here"
//@ diag: 57:21 note "in evaluation of exception specification for 'first_error::P<Later>::P' needed here"
//@ diag: 58:37 note "in evaluation of exception specification for 'first_error::Z::Z' needed here"
//@ diag: 59:9 note "in instantiation of function template specialization 'first_error::f<int>' requested here"
//@ diag: 50:8 note "forward declaration of 'Later'"
//@ diag: 52:44 error "invalid application of 'sizeof' to an incomplete type 'Later2'"
//@ diag: 63:57 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 63:36 note "in instantiation of default member initializer 'same_initializer::P<Later2, Own>::k' requested here"
//@ diag: 64:27 note "in evaluation of exception specification for 'same_initializer::P<Later2, Own>::P' needed here"
//@ diag: 65:37 note "in evaluation of exception specification for 'same_initializer::Z::Z' needed here"
//@ diag: 66:9 note "in instantiation of function template specialization 'same_initializer::f<int>' requested here"
//@ diag: 61:8 note "forward declaration of 'Later2'"
//@ diag: 53:59 error "no member named 'none' in 'Own'"
//@ diag: 63:73 note "in instantiation of static data member 'V<Own>::v' requested here"
//@ diag: 63:36 note "in instantiation of default member initializer 'same_initializer::P<Later2, Own>::k' requested here"
//@ diag: 66:9 note "in instantiation of function template specialization 'same_initializer::f<int>' requested here"
//@ diag: 52:44 error "invalid application of 'sizeof' to an incomplete type 'Later3'"
//@ diag: 70:57 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 70:36 note "in instantiation of default member initializer 'next_initializer::P<Later3, Own>::j' requested here"
//@ diag: 71:27 note "in evaluation of exception specification for 'next_initializer::P<Later3, Own>::P' needed here"
//@ diag: 72:37 note "in evaluation of exception specification for 'next_initializer::Z::Z' needed here"
//@ diag: 73:9 note "in instantiation of function template specialization 'next_initializer::f<int>' requested here"
//@ diag: 68:8 note "forward declaration of 'Later3'"
//@ diag: 70:77 error "no member named 'nope' in 'Own'"
//@ diag: 70:36 note "in instantiation of default member initializer 'next_initializer::P<Later3, Own>::k' requested here"
//@ diag: 73:9 note "in instantiation of function template specialization 'next_initializer::f<int>' requested here"
//@ diag: 76:47 error "no member named 'nope' in 'Own'"
//@ diag: 77:19 note "in instantiation of exception specification for 'P' requested here"
//@ diag: 78:37 note "in evaluation of exception specification for 'specification::Z::Z' needed here"
//@ diag: 79:9 note "in instantiation of function template specialization 'specification::f<int>' requested here"
//@ diag: 83:47 error "no member named 'nope' in 'Own'"
//@ diag: 84:19 note "in instantiation of exception specification for 'P' requested here"
//@ diag: 86:37 note "in evaluation of exception specification for 'two_templates::Z::Z' needed here"
//@ diag: 87:9 note "in instantiation of function template specialization 'two_templates::g<int>' requested here"
//@ diag: 92:53 error "allocating an object of abstract class type 'abstract_class::A'"
//@ diag: 93:17 note "in instantiation of exception specification for 'P' requested here"
//@ diag: 94:37 note "in evaluation of exception specification for 'abstract_class::Z::Z' needed here"
//@ diag: 95:9 note "in instantiation of function template specialization 'abstract_class::f<int>' requested here"
//@ diag: 91:25 note "unimplemented pure virtual method 'f' in 'A'"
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
// The notes of the first diagnostic about a class are still there.
namespace abstract_class {
struct A { virtual void f() = 0; };
template <class U> struct P { P() noexcept(noexcept(U())) {} };
struct Z { P<A> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
int n = f<int>();
}
