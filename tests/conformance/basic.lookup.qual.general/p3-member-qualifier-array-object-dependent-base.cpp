// The same as p3-member-qualifier-array-object.cpp for a class with a dependent base,
// where an instantiation can find `A`.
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
