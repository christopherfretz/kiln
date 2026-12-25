// The first error about an abstract class names its pure virtual functions.
// An error that a type trait in a template holds back until an instantiation
// (WP-5832) is not printed and does not count, also when it is a conversion
// that would make an object of the class (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 24:3 error "variable type 'A' is an abstract class"
//@ diag: 16:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ skip(clang): clang 19/22 diagnose the error in the template definition
//@ skip(gcc): clang's diagnostics
template <class T> T declval() noexcept;
template <class U> struct Source { operator U() noexcept; };

struct A {
  virtual void f() = 0;
};
template <class U> struct Holder {
  Holder() noexcept(noexcept(static_cast<const U &>(declval<Source<U>>()))) {}
};
struct Z { Holder<A> h; };
template <class T> int f() { return __is_nothrow_constructible(Z); }

A a;
