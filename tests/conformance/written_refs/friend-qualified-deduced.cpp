// WP-5992: the declarator-id of a qualified friend that names a function
// template specialization by deduction (spec/ast.md §18.4), in a class and
// in a class template, for a namespace and a class qualifier. Its entity is
// the template that the declaration matched, not the first one lookup
// found. Beside it: the friend with a template argument list and the friend
// that names a non-template function.
//@ written-refs: friend-qualified-deduced.refs
//@ std: c++20
struct A {};
namespace acme {
template <class T> int f(T *);
template <class T> int f(T &);
int plain(A &);
template <class T> int plain(T &);
} // namespace acme
struct C {
  template <class T> int g(T &);
  int h(int);
};
class S {
  friend int ::acme::f(S &);
  friend int ::acme::f<>(S *);
  friend int ::acme::plain(A &);
  friend int C::g(S &);
  friend int C::h(int);
};
template <class U> class D {
  friend int ::acme::f(D &);
  friend int ::acme::f<>(D *);
  friend int ::acme::f(A &);
  friend int ::acme::plain(A &);
  friend int C::g(D<U> &);
  friend int C::g(A &);
  friend int C::h(int);
};
D<int> d;
D<long> e;
