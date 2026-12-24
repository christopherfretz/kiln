// -Wsection on a static data member of a class template: once at the
// definition, once more for each instantiated definition, not for a member
// that is not instantiated, nor for a specialization without a `section`.
//@ verify
//@ std: c++20

template <class T> struct A {
  __attribute__((section("da"))) static int s; // expected-note 5 {{previous attribute is here}}
  __attribute__((section("da"))) static int unused; // expected-note 2 {{previous attribute is here}}
};
template <class T> __attribute__((section("db"))) int A<T>::s = 3; // expected-warning 4 {{section does not match previous declaration}}
template <class T> __attribute__((section("db"))) int A<T>::unused = 3; // expected-warning 2 {{section does not match previous declaration}}
int u() {
  return A<int>::s // expected-note {{in instantiation of static data member 'A<int>::s' requested here}}
         + A<long>::s // expected-note {{in instantiation of static data member 'A<long>::s' requested here}}
         + A<int>::s;
}
template struct A<char>; // expected-note {{in instantiation of static data member 'A<char>::s' requested here}} expected-note {{in instantiation of static data member 'A<char>::unused' requested here}}
template <> int A<short>::s = 1;
template <> __attribute__((section("dc"))) int A<double>::s = 1; // expected-warning {{section does not match previous declaration}}

template <class T> struct A<T *> {
  __attribute__((section("da"))) static int s; // expected-note 2 {{previous attribute is here}}
};
template <class T> __attribute__((section("db"))) int A<T *>::s = 3; // expected-warning 2 {{section does not match previous declaration}}
int v() { return A<int *>::s; } // expected-note {{in instantiation of static data member 'A<int *>::s' requested here}}
