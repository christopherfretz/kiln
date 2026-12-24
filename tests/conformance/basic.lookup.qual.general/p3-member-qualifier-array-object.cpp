// [temp.dep.type]: for clang 19 and 22 the `->` of an array of the current instantiation
// has no known class, so the qualifier is looked up in the instantiation only, whether the
// class has a dependent base or not: `A`, which is found nowhere, and `Q`, which the `N`
// of the definition does not have. For `this->N::Q::m()` the missing `Q` is an error
// (p3-member-qualifier-enclosing-class-diag.cpp). g++ 13, 14 and 16.1 accept the lines
// with `A` and reject those with `Q`. Without a dependent base no instantiation can
// have an `A`: ill-formed, no diagnostic required ([temp.res.general]/6), and no compiler
// gives one. Nothing here is instantiated.
//@ expect: compile-ok
template <class T> struct NoBase {
  int f() { NoBase a[1]; return a->A::m(); }
  int g(NoBase (&a)[2]) { return a->A::m(); }
  template <class U> struct Inner {
    int f() { Inner a[1]; return a->A::m(); }
  };
};
template <class T> struct NoBase<T *> {
  int f() { NoBase a[1]; return a->A::m(); }
};
struct Plain { struct InPlain {}; };
template <class T> struct PlainBase : Plain {
  int f() { PlainBase a[1]; return a->A::m(); }
  int g() { PlainBase a[1]; return a->InPlain::Q::m(); }
};

namespace N { namespace O {} }
struct S {};
template <class T> struct Second {
  int ns() { Second a[1]; return a->N::Q::m(); }
  int cls() { Second a[1]; return a->S::Q::m(); }
  int third() { Second a[1]; return a->N::O::Q::m(); }
  int data(Second (&a)[2]) { return a->N::Q::x; }
  friend int fr(Second (&a)[1]) { return a->N::Q::m(); }
};
