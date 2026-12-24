// A trait over types that depend on no template parameter is evaluated
// where the template is defined. What its computation instantiates there
// cannot be explicitly specialized any more ([temp.expl.spec]/7), and an
// argument of a partial specialization cannot wait for an instantiation
// (WP-5832; docs/status/deviations.md). clang 22 and 19 do the same.
//@ std: c++20
//@ expect: compile-fail
//@ skip(gcc): g++ 14 and 16.1 accept the first program
//@ strict-diags
//@ diag: 23:20 error "explicit specialization of 'Tr<int>' after instantiation"
//@ diag: 20:44 note "implicit instantiation first required here"
//@ diag: 28:44 error "invalid application of 'sizeof' to an incomplete type 'Later'"
//@ diag: 29:21 note "in instantiation of exception specification for 'R' requested here"
//@ diag: 31:32 note "in evaluation of exception specification for 'Y::Y' needed here"
//@ diag: 16:8 note "forward declaration of 'Later'"
struct Later;
// The trait is needed where the template is defined, and the specialization
// that would change its answer is declared later.
template <class U> struct Tr { static constexpr bool v = false; };
template <class U> struct P { P() noexcept(Tr<U>::v) {} };
struct Z { P<int> p; };
template <class T> int f() { return __is_nothrow_constructible(Z) ? 1 : 2; }
template <> struct Tr<int> { static constexpr bool v = true; };

// An argument of a partial specialization cannot depend on its parameters
// ([temp.spec.partial.general]/9), and one that waits for the
// instantiation does.
template <class U> struct R { R() noexcept(sizeof(U) == 4) {} };
struct Y { R<Later> r; };
template <class T, bool B> struct S {};
template <class T> struct S<T, __is_nothrow_constructible(Y)> {};
struct Later { int i; };
