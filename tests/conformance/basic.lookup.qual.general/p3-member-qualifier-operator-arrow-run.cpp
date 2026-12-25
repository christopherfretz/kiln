// [basic.lookup.qual.general]/2-3, [temp.dep.type]/5.2, /5.4: the first name of a
// member access's qualifier is looked up in the object's class. It is dependent, and
// the class of the instantiation decides, if that class is not the current
// instantiation, or is (a local class in its function, /1.5) and has a dependent base
// and no such name (WP-5792).
// `x->N::B::m()` on an `x` of class type is `x.operator->()->N::B::m()`
// ([over.ref]/1): the object is what the last `operator->` returns, and the class
// searched is that one's. clang 19 and 22 agree on every value; g++ 13, 14 and
// 16.1 give 1 (`lifetime` 11) for `SP<T>` as for `T *`, and so did kiln for
// `SP<T>`.
//@ expect: run
//@ stdout: specialization=2 only_at_instantiation=2 built_in_arrow=2 chain=2 inherited_operator=2 of_local_class=2 of_member_class=2 incomplete_pointee=2 lifetime=21 overload_set=2
extern "C" int printf(const char *, ...);

struct B1 {
  int m() { return 1; }
  static int s() { return 1; }
  int d = 1;
  template <int I> int f() { return 1; }
  operator int() { return 1; }
  enum { e = 1 };
  char (&r())[1];
};
struct B2 {
  int m() { return 2; }
  static int s() { return 2; }
  int d = 2;
  template <int I> int f() { return 2; }
  operator int() { return 2; }
  enum { e = 2 };
  char (&r())[2];
  int only() { return 2; }
};
namespace N { using B = B1; }
struct HN { struct N { using B = B2; using Only = B2; }; };
struct X : B1, B2, HN {};

namespace specialization {
template <class T> struct SP { T *p; T *operator->() { return p; } };
template <class T> int g(SP<T> t) { return t->N::B::m(); }
int run() { X x; return g(SP<X>{&x}); }
}  // namespace specialization

// `operator->` is found at instantiation only.
namespace only_at_instantiation {
template <class T> struct SP { T *p; T *operator->() { return p; } };
template <class T> int g(T t) { return t->N::B::m(); }
int run() { X x; return g(SP<X>{&x}); }
}  // namespace only_at_instantiation

namespace built_in_arrow {
template <class T> int g(T *x) { return x->N::B::m(); }
int run() { X x; return g(&x); }
}  // namespace built_in_arrow

namespace chain {
template <class T> struct SP { T *p; T *operator->() { return p; } };
template <class T> struct Q { SP<T> s; SP<T> operator->() { return s; } };
template <class T> int g(Q<T> t) { return t->N::B::m(); }
int run() { X x; return g(Q<X>{{&x}}); }
}  // namespace chain

namespace inherited_operator {
template <class T> struct SP { T *p; T *operator->() { return p; } };
template <class T> int g(T t) { struct L : T {} l{t}; return l->N::B::m(); }
int run() { X x; return g(SP<X>{&x}); }
}  // namespace inherited_operator

namespace of_local_class {
  template <class T> int g(T t) { struct L { T *p; T *operator->() { return p; } } l{&t};
      return l->N::B::m(); }
int run() { return g(X{}); }
}  // namespace of_local_class

namespace of_member_class {
  template <class T> struct A { struct M { T *p; T *operator->() { return p; } }; int g(T t) {
      M l{&t}; return l->N::B::m(); } };
int run() { return A<X>{}.g(X{}); }
}  // namespace of_member_class

namespace incomplete_pointee {
template <class T> struct SP { T *p; T *operator->() { return p; } };
template <class T> struct Z : X {};
template <class T> int g(SP<T> t) { return t->N::B::m(); }
int run() { static X b; return g(SP<Z<int>>{(Z<int> *)(void *)&b}); }
}  // namespace incomplete_pointee

// The operator is called once, and its temporary lives to the end of the full-expression.
namespace lifetime {
  int live; struct G { X *p; G(X *p) : p(p) { ++live; } G(const G &o) : p(o.p) { ++live; } ~G() {
      --live; } X *operator->() { return p; } };
template <class T> struct F { T *p; G operator->() { return G(p); } };
template <class T> int g(F<T> t) { return t->N::B::m() * 10 + live; }
int run() { X x; return g(F<X>{&x}); }
}  // namespace lifetime

namespace overload_set {
  struct O1 { int m(int) { return 1; } int m(char) { return 1; } }; struct O2 { int m(int) {
      return 2; } int m(char) { return 2; } }; namespace O { using B = O1; } struct Y : O1, O2 {
      struct O { using B = O2; }; };
template <class T> struct SP { T *p; T *operator->() { return p; } };
template <class T> int g(SP<T> t) { return t->O::B::m(0); }
int run() { Y x; return g(SP<Y>{&x}); }
}  // namespace overload_set

int main() {
  const char *sep = "";
#define SHOW(c) printf("%s%s=%d", sep, #c, c::run()), sep = " "
  SHOW(specialization);
  SHOW(only_at_instantiation);
  SHOW(built_in_arrow);
  SHOW(chain);
  SHOW(inherited_operator);
  SHOW(of_local_class);
  SHOW(of_member_class);
  SHOW(incomplete_pointee);
  SHOW(lifetime);
  SHOW(overload_set);
  printf("\n");
}
