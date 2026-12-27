// The same as p3-member-qualifier-array-object.cpp for a class with a dependent base,
// where an instantiation can find `A`, and an `N` with a `Q`.
//@ expect: compile-ok
template <class T> struct Base : T {
  int f() { Base a[1]; return a->A::m(); }
  template <class U> struct Inner : T {
    int f() { Inner a[1]; return a->A::m(); }
  };
};
template <class T> struct Base<T *> : T {
  int f() { Base a[1]; return a->A::m(); }
};

namespace N { namespace O {} }
struct S {};
template <class T> struct Second : T {
  int ns() { Second a[1]; return a->N::Q::m(); }
  int cls() { Second a[1]; return a->S::Q::m(); }
  int third() { Second a[1]; return a->N::O::Q::m(); }
  int data(Second (&a)[2]) { return a->N::Q::x; }
  friend int fr(Second (&a)[1]) { return a->N::Q::m(); }
};
template <class T> struct Second<T *> : T {
  int f() { Second a[1]; return a->N::Q::m(); }
};
