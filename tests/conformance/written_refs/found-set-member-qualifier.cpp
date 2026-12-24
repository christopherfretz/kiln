// The definition's found set (spec/ast.md §18.12) of a member named with a
// qualifier. A set without a flag is closed: every instantiation selects from
// it. The first name of the qualifier is looked up again in the class of an
// open object (spec/sema-templates.md, "The first name of a member access's
// qualifier"), so there the set has `DEPENDENT_BASE` (`+base`), or is absent if
// the definition found nothing it could keep (WP-5792).
//@ args: --target=x86_64-unknown-linux-gnu
//@ written-refs: found-set-member-qualifier.refs
struct B1 { int m(); int d; int ov(int); int ov(long); template <class U> int t(U); };
struct B2 { int m(); int d; int ov(int); int ov(long); template <class U> int t(U); };
struct HN { struct N { using B = B2; }; };
namespace N { using B = B1; }
struct Has : B1, B2, HN {};
struct Plain : B1 {};
struct HasNone {};
// Open, and `B1` is a base at the definition: `def=<n>+base`.
template <class T> int open_base(T t) {
  struct L : T, virtual B1 {} l;
  return l.N::B::m() + l.N::B::d + l.N::B::ov(t.i()) + l.N::B::t(t);
}
template <class T> struct A {
  struct M : B1 {};
  int member_class(M &m) { return m.N::B::m(); }
};
template <> struct A<long>::M : B1, B2, HN {};
template <class T> struct C {
  struct M : B1, T {};
  int member_class_with_base(M &m) { return m.N::B::m(); }
};
// Open, and only the dependent base can have the member: no set.
template <class T> int open_dependent(T) {
  struct L : T {} l;
  return l.N::B::m() + l.N::B::d;
}
using GB = B1;
template <class T> int open_dependent_type(T) {
  struct L : T {} l;
  return l.GB::m();
}
// The class of the object is the same in every instantiation: closed.
template <class T> int known(T t, Has &o) { return o.N::B::ov(t.i()); }
template <class T> int known_local(T t) {
  struct L : B1 {} l;
  return l.N::B::ov(t.i());
}
// An object of a dependent type: no set.
template <class T> int dependent(T t) { return t.N::B::m(); }
struct HasI : B2, HN { int i(); };
struct PlainI : Plain { int i(); };
int a = open_dependent(Has()) + open_dependent(Plain()) + dependent(Has());
int a2 = open_dependent_type(Plain());
int b(A<int> &o, A<int>::M &m) { return o.member_class(m); }
int b2(A<long> &o, A<long>::M &m) { return o.member_class(m); }
struct OnlyB2 : B2, HN {};
int b3(C<OnlyB2> &o, C<OnlyB2>::M &m) { return o.member_class_with_base(m); }
int b4(C<HasNone> &o, C<HasNone>::M &m) { return o.member_class_with_base(m); }
int c = open_base(HasI()) + known_local(PlainI());
// The current instantiation: the definition's `N` stands (spec/sema-templates.md),
// so the member is `B1::m` in every instantiation. The definition found it if `B1`
// is a base there; if only the dependent base can bring `B1`, there is no set.
template <class T> struct P;
template <class T> struct P<T *> : T {
  int self() { return this->N::B::m(); }
  int written(P<T *> &o) { return o.N::B::ov(1); }
};
template <class T> struct O {
  template <class U> struct Q : U { int self() { return this->N::B::m(); } };
};
template <class T> struct F : T {
  int self() { return this->N::B::m(); }
  friend int of_f(F *o) { return o->N::B::m(); }
};
template <class T> struct G : B1, T {
  int self() { return this->N::B::m(); }
  friend int of_g(G<T> *o) { return o->N::B::m(); }
};
int d = P<Has *>().self() + O<int>::Q<Has>().self() + F<Has>().self() + of_f((F<Has> *)0);
int e(P<Has *> &o) { return o.written(o); }
int f(G<OnlyB2> &o) { return o.self() + of_g(&o); }
// The same with an implicit `this`: `B1` is no base at the definition, and `D<Has>`
// selects `B1::m`.
template <class T> struct D : T {
  int implicit() { return B1::m() + N::B::d; }
};
int g(D<Has> &o) { return o.implicit(); }
