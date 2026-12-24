// The written-reference table (spec/ast.md §18.9.1), a member qualifier on
// an object of the current instantiation: the definition's `AL` (`::AL`)
// stands in every specialization ([basic.lookup.qual.general]/2-3), so no
// specialization row names `Val::AL`, and the member's row names `Base::m`,
// in a partial specialization, a member class template and a friend as in
// the primary template (WP-5595). `outside` is the control: its object is not
// of the current instantiation, and its rows name `Val::AL` and `OB::m`.
//@ written-refs: spec-member-qualifier-current-instantiation.refs
struct Base { int m(); };
struct OB { int m(); };
using AL = Base;
struct Val : Base, OB { using AL = OB; };
template <class T> struct P : T { int f() { return this->AL::m(); } };
template <class T> struct C;
template <class T> struct C<T *> : T { int f() { return this->AL::m(); } };
template <class T> struct O {
  template <class U> struct N : T { int f() { return this->AL::m(); } };
};
template <class T> struct F : T {
  friend int fr(F *c) { return c->AL::m(); }
};
template <class T> int outside(P<T> *p) { return p->AL::m(); }
F<Val> f;
P<Val> p;
int a = p.f();
int b = C<Val *>().f();
int c = O<Val>::N<int>().f();
int d = fr(&f);
int e = outside(&p);
// Not of the current instantiation, and the object's class names the same
// `Base`: a row for the known class (`L`, here through an array), none for a
// dependent object (`T`).
struct Same : Base { using AL = Base; };
template <class T> int known(int n) {
  struct L : T {} l[1];
  return l->AL::m() + n;
}
template <class T> int unknown(T t) { return t.AL::m(); }
int g = known<Same>(1) + unknown(Same());
