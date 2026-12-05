// WP-4553: the qualifying class can make an inherited name dependent.
//@ std: c++20
//@ requires: clang>=22
//@ verify
struct Base { static constexpr int n = 1; };
template<class T> struct D : Base, T {
  template<class U> friend int fr(D*, U) requires (D::n > 0); // expected-error {{friend declaration with a constraint that depends on an enclosing template parameter must be a definition}}
};
template<class T> struct E : Base {
  template<class U> friend int control(E*, U) requires (E::n > 0);
};
