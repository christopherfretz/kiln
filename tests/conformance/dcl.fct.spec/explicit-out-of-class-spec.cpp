// [dcl.fct.spec]/4: the explicit-specifier can only be specified inside the
// class definition (and only on a constructor or conversion function),
// including out-of-class definitions, member template definitions, and
// out-of-class explicit specializations of constructor, conversion, and
// operator= templates.
// Verified against clang 19 and clang 22.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 46:1 error "'explicit' can only be specified inside the class definition"
//@ diag: 47:1 error "'explicit' can only be specified inside the class definition"
//@ diag: 48:1 error "'explicit' can only be specified inside the class definition"
//@ diag: 54:23 error "'explicit' can only be specified inside the class definition"
//@ diag: 55:13 error "'explicit' can only be specified inside the class definition"
//@ diag: 56:13 error "'explicit' can only be specified inside the class definition"
//@ diag: 57:13 error "'explicit' can only be specified inside the class definition"
//@ diag: 60:20 error "'explicit' can only be specified inside the class definition"
//@ diag: 66:39 error "'explicit' can only be specified inside the class definition"
//@ diag: 67:13 error "'explicit' can only be specified inside the class definition"
//@ diag: 68:25 error "'explicit' can only be specified inside the class definition"
//@ diag: 70:1 error "'explicit' can only be specified inside the class definition"
//@ diag: 71:20 error "'explicit' can only be specified inside the class definition"
//@ diag: 73:13 error "'explicit' can only be specified inside the class definition"
//@ diag: 74:13 error "'explicit' can only be specified inside the class definition"
//@ diag: 75:13 error "'explicit' can only be specified inside the class definition"
//@ diag: 76:25 error "'explicit' can only be specified inside the class definition"
//@ diag: 78:13 error "'explicit' can only be specified inside the class definition"
//@ diag: 82:15 error "'explicit' can only be applied to a constructor or conversion function"

namespace a {
struct X {};
struct Y {};
struct Z {};
struct W {};
struct U {};
struct V {};
}
template <class T> struct Box {};

struct Plain {
  Plain(int);
  Plain(double);
  Plain(char);
  operator int();
};
explicit Plain::Plain(int) {}
explicit(true) Plain::Plain(double) {}
explicit(false) Plain::Plain(char) {}

struct S {
  template <class U> explicit(sizeof(U) > 0) constexpr S(U) {}
  template <class U> S& operator=(U) { return *this; }
};
template <> constexpr explicit S::S(a::X) {}
template <> explicit(true) S::S(a::Y) {}
template <> explicit(false) S::S(a::Z) {}
template <> explicit S::S(a::W);

struct M { template <class U> M(U); template <class U> operator U(); };
template <class U> explicit M::M(U) {}
template <class T> struct C {
  C(int);
  template <class U> C(U);
  template <class U> operator U() { return {}; }
};
template <class T> template <class U> explicit C<T>::C(U) {}
template <> explicit C<int>::C(int) {}
template <> template <> explicit C<int>::C(double) {}

explicit Plain::operator int() { return 0; }
template <class U> explicit M::operator U() { return {}; }
struct Conv { template <class T> operator T() { return {}; } };
template <> explicit Conv::operator Box<int>() { return {}; }
template <> explicit(true) Conv::operator a::U() { return {}; }
template <> explicit(false) Conv::operator a::V();
template <> template <> explicit C<int>::operator double() { return 0.0; }

template <> explicit S& S::operator=(int) { return *this; }

struct InClassAssign {
  template <class U> InClassAssign& operator=(U) { return *this; }
  template <> explicit InClassAssign& operator=(int) { return *this; }
};
