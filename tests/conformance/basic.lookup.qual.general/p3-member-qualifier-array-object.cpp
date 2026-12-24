// [temp.dep.type]: for clang 19 and 22 the `->` of an array of the current instantiation
// has no known class, so `A` is looked up in the instantiation only, whether the class has
// a dependent base or not. g++ 13, 14 and 16.1 accept the lines too. Without a dependent
// base no instantiation can have an `A`: ill-formed, no diagnostic required
// ([temp.res.general]/6), and no compiler gives one. Nothing here is instantiated.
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
struct Plain {};
template <class T> struct PlainBase : Plain {
  int f() { PlainBase a[1]; return a->A::m(); }
};
