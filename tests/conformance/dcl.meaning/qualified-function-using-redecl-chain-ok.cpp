// [dcl.meaning.general]/3, [basic.scope.scope]/7: valid qualified definitions
// beside using-declarations (WP-5515):
// - `extern "C"` redeclaration chain crossing a namespace boundary and global
//   scope with a `using ::cf;` in the namespace (walks `ast.prev(d)`).
// - Out-of-line definitions of a class template's own member beside a
//   dependent-base using-declaration (primary, partial specialization, and
//   current instantiation as base).
//@ std: c++20

extern "C" int cf(int);
namespace N {
extern "C" int cf(int);
using ::cf;
}
extern "C" int cf(int);
int N::cf(int x) { return x; }

template <class T> struct B {
  void m(int);
};
template <class T> struct D : B<T> {
  using B<T>::m;
  void m(double);
};
template <class T> void D<T>::m(double) {}

template <class T> struct P;
template <class T> struct P<T *> : B<T> {
  using B<T>::m;
  void m(double);
};
template <class T> void P<T *>::m(double) {}

template <class T> struct Cur {
  void m(int);
  struct Inner;
};
template <class T> struct Cur<T>::Inner : Cur<T> {
  using Cur<T>::m;
  void m(double);
};
template <class T> void Cur<T>::Inner::m(double) {}

template <class T> struct InClassVal : B<T> {
  using B<T>::m;
  void m();
};

int use() {
  D<int> d;
  d.m(1.0);
  P<int *> p;
  p.m(1.0);
  Cur<int>::Inner c;
  c.m(1.0);
  return N::cf(1);
}
