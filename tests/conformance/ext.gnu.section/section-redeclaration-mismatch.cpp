// A declaration whose `section` names another section than the nearest
// earlier declaration's is a warning, and its own counts (clang
// `mergeSectionAttr`): functions, variables, members, templates and the
// instantiation of a static data member's definition. The same name, or none on one side, is not reported.
//@ verify
//@ std: c++20

__attribute__((section("a"))) void f1(); // expected-note {{previous attribute is here}}
__attribute__((section("b"))) void f1() {} // expected-warning {{section does not match previous declaration}}
__attribute__((section("da"))) extern int v1; // expected-note {{previous attribute is here}}
__attribute__((section("db"))) int v1 = 1; // expected-warning {{section does not match previous declaration}}
struct P {
  __attribute__((section("a"))) void h(); // expected-note {{previous attribute is here}}
  __attribute__((section("da"))) static int s; // expected-note {{previous attribute is here}}
};
__attribute__((section("b"))) void P::h() {} // expected-warning {{section does not match previous declaration}}
__attribute__((section("db"))) int P::s = 1; // expected-warning {{section does not match previous declaration}}

template <class T> struct A {
  __attribute__((section("a"))) int h(); // expected-note {{previous attribute is here}}
  __attribute__((section("da"))) static int s; // expected-note 2 {{previous attribute is here}}
  __attribute__((section("da"))) static int same;
  template <class U> __attribute__((section("a"))) void m(); // expected-note {{previous attribute is here}}
};
template <class T> __attribute__((section("b"))) int A<T>::h() { return 3; } // expected-warning {{section does not match previous declaration}}
template <class T> __attribute__((section("db"))) int A<T>::s = 3; // expected-warning 2 {{section does not match previous declaration}}
template <class T> __attribute__((section("da"))) int A<T>::same = 3;
template <class T> template <class U> __attribute__((section("b"))) void A<T>::m() {} // expected-warning {{section does not match previous declaration}}

template <class T> __attribute__((section("a"))) void ft(); // expected-note {{previous attribute is here}}
template <class T> __attribute__((section("b"))) void ft() {} // expected-warning {{section does not match previous declaration}}

void none(); // no section here
__attribute__((section("b"))) void none();
__attribute__((section("b"))) void none(); // expected-note {{previous attribute is here}}
void none();
__attribute__((section("a"))) void none() {} // expected-warning {{section does not match previous declaration}}

int u() {
  A<int> a;
  a.m<int>();
  ft<char>();
  return a.h() + a.s + a.same; // expected-note {{in instantiation of static data member 'A<int>::s' requested here}}
}
