// nothrow-trait-deeper-error-kinds.cpp for a trait that the specification or
// initializer asks itself, for a requires-expression there, for the default
// argument of a class template's member function and for the body of a
// constexpr constructor written by the user: the error is
// diagnosed at the template's definition, as clang 22 and 19 do. The same
// error directly under a noexcept operator is held
// (nothrow-trait-held-error.cpp). g++ 14 and 16.1 accept the program
// (docs/status/deviations.md, WP-5832).
//@ std: c++20
//@ expect: compile-fail
//@ skip(gcc): g++ accepts, see above
//@ diag: 50:44 error "invalid application of 'sizeof' to an incomplete type 'L1'"
//@ diag: 54:44 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 55:18 note "in instantiation of exception specification for 'P' requested here"
//@ diag: 56:37 note "in evaluation of exception specification for 'nothrow_trait::Z::Z' needed here"
//@ diag: 52:8 note "forward declaration of 'L1'"
//@ diag: 50:44 error "invalid application of 'sizeof' to an incomplete type 'L2'"
//@ diag: 60:39 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 60:27 note "in instantiation of default member initializer 'nothrow_trait_in_initializer::P<L2>::k' requested here"
//@ diag: 61:18 note "in evaluation of exception specification for 'nothrow_trait_in_initializer::P<L2>::P' needed here"
//@ diag: 62:37 note "in evaluation of exception specification for 'nothrow_trait_in_initializer::Z::Z' needed here"
//@ diag: 58:8 note "forward declaration of 'L2'"
//@ diag: 50:44 error "invalid application of 'sizeof' to an incomplete type 'L3'"
//@ diag: 66:48 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 66:27 note "in instantiation of default member initializer 'constructible_trait::C<L3>::k' requested here"
//@ diag: 67:44 note "in evaluation of exception specification for 'constructible_trait::C<L3>::C' needed here"
//@ diag: 68:18 note "in instantiation of exception specification for 'P' requested here"
//@ diag: 64:8 note "forward declaration of 'L3'"
//@ diag: 50:44 error "invalid application of 'sizeof' to an incomplete type 'L4'"
//@ diag: 73:73 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 74:18 note "in instantiation of exception specification for 'P' requested here"
//@ diag: 75:37 note "in evaluation of exception specification for 'requires_expression::Z::Z' needed here"
//@ diag: 71:8 note "forward declaration of 'L4'"
//@ diag: 50:44 error "invalid application of 'sizeof' to an incomplete type 'L5'"
//@ diag: 79:48 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 80:52 note "in instantiation of default member initializer 'member_default_argument::A<L5>::m' requested here"
//@ diag: 80:73 note "in instantiation of default function argument expression for 'g<L5>' required here"
//@ diag: 80:27 note "in instantiation of default member initializer 'member_default_argument::P<L5>::k' requested here"
//@ diag: 81:18 note "in evaluation of exception specification for 'member_default_argument::P<L5>::P' needed here"
//@ diag: 82:37 note "in evaluation of exception specification for 'member_default_argument::Z::Z' needed here"
//@ diag: 77:8 note "forward declaration of 'L5'"
//@ diag: 50:44 error "invalid application of 'sizeof' to an incomplete type 'L6'"
//@ diag: 86:48 note "in instantiation of exception specification for 'Q' requested here"
//@ diag: 86:67 note "in instantiation of default member initializer 'constexpr_constructor::A<L6>::m' requested here"
//@ diag: 87:39 note "in instantiation of member function 'constexpr_constructor::A<L6>::A' requested here"
//@ diag: 87:27 note "in instantiation of default member initializer 'constexpr_constructor::P<L6>::k' requested here"
//@ diag: 88:18 note "in evaluation of exception specification for 'constexpr_constructor::P<L6>::P' needed here"
//@ diag: 89:37 note "in evaluation of exception specification for 'constexpr_constructor::Z::Z' needed here"
//@ diag: 84:8 note "forward declaration of 'L6'"
template <class U> struct Q { Q() noexcept(sizeof(U) == 4) {} };

struct L1;
namespace nothrow_trait {
template <class U> struct P { P() noexcept(__is_nothrow_constructible(Q<U>)) {} };
struct Z { P<L1> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L2;
namespace nothrow_trait_in_initializer {
template <class U> struct P { int k = __is_nothrow_constructible(Q<U>); };
struct Z { P<L2> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L3;
namespace constructible_trait {
template <class U> struct C { int k = noexcept(Q<U>()); };
template <class U> struct P { P() noexcept(__is_constructible(C<U>) && __is_nothrow_constructible(C<U>)) {} };
struct Z { P<L3> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L4;
namespace requires_expression {
template <class U> struct P { P() noexcept(requires { requires noexcept(Q<U>()); }) {} };
struct Z { P<L4> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L5;
namespace member_default_argument {
template <class U> struct A { int m = noexcept(Q<U>()); };
template <class U> struct P { static int g(A<U> = {}); int k = noexcept(g()); };
struct Z { P<L5> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L6;
namespace constexpr_constructor {
template <class U> struct A { int m = noexcept(Q<U>()); constexpr A() noexcept {} };
template <class U> struct P { int k = A<U>().m; };
struct Z { P<L6> p; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
}
struct L1 { int i; };
struct L2 { int i; };
struct L3 { int i; };
struct L4 { int i; };
struct L5 { int i; };
struct L6 { int i; };
