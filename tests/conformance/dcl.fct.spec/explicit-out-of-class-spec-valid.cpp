// [dcl.fct.spec]/4: valid controls for explicit and explicit(bool) inside
// class definitions, in-class explicit specializations of constructor
// templates, and out-of-class explicit specializations without explicit.
//@ expect: compile-ok
//@ std: c++20

namespace a {
struct X {};
struct Y {};
}

struct S {
  explicit S(int) {}
  explicit(true) S(double) {}
  explicit(false) S(char) {}
  template <class U> explicit(sizeof(U) > 0) constexpr S(U) {}
  explicit operator int() { return 0; }
  explicit(true) operator double() { return 0.0; }
  explicit(false) operator char() { return 0; }
  template <class T> explicit(sizeof(T) > 0) operator T() { return {}; }
};
template <> constexpr S::S(a::X) {}
template <> S::operator a::X() { return {}; }

template <class T> struct C {
  explicit C(int) {}
  template <class U> explicit(sizeof(U) > 0) C(U) {}
  template <class U> explicit(sizeof(U) > 0) operator U() { return {}; }
};
template <> C<int>::C(int) {}
template <> template <> C<int>::C(a::Y) {}
template <> template <> C<int>::operator a::Y() { return {}; }

struct InClassSpec {
  template <class U> InClassSpec(U) {}
  template <> explicit InClassSpec(a::X) {}
  template <> explicit(true) InClassSpec(a::Y) {}
};
