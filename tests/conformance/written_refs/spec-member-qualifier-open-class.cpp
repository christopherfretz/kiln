// The written-reference table (spec/ast.md §18.9.1), the qualifier of a member
// access whose object is of a local or member class of a template that an
// instantiation can change (WP-5792; a destructor name:
// spec-destructor-qualifier-object-class.cpp). The pattern's
// `N` and `B` keep what the definition found; each specialization whose class
// has its own `N` gets rows for what the instantiation bound: `HN::N`,
// `HN::N::B` and the member `B2::m`. In one whose class finds
// the same declaration (`B1` in `Same`, as the injected-class-name of its base)
// the first component has a row too, `how=member` and without a route: the name
// was found in the class, so what brought it into scope at the definition is not
// used. One whose class has no such name (`None`) has rows for the definition's
// names, with their routes. A second instantiation with the same class adds none.
//@ args: --target=x86_64-unknown-linux-gnu
//@ written-refs: spec-member-qualifier-open-class.refs
struct B2 { int m(); };
struct HN { struct N { using B = B2; using Only = B2; }; };
namespace Z { struct B1 { int m(); }; }
namespace N { using B = Z::B1; }
using Z::B1;
struct Has : Z::B1, B2, HN {};
struct None : Z::B1 {};
struct Same : Z::B1 {};
template <class T> int local(T t) {
  struct L : T {} l;
  return l.N::B::m();
}
template <class T> int only(T t) {
  struct L : T {} l;
  return l.N::Only::m();
}
template <class T> int same(T t) {
  struct L : T {} l;
  return l.B1::m();
}
template <class T> struct A {
  struct M : Z::B1 {};
  int f(M &m) { return m.N::B::m(); }
};
template <> struct A<int>::M : Has {};
template <class T> struct Ptr { T *operator->(); };
template <class T> int arrow(Ptr<T> p) { return p->N::B::m(); }
int a = local(Has()) + local(None()) + local(Has());
int b = only(Has());
int c = same(Same());
int d(A<int> i, A<int>::M &im, A<char> j, A<char>::M &jm) { return i.f(im) + j.f(jm); }
int e = arrow(Ptr<Has>()) + arrow(Ptr<None>());
