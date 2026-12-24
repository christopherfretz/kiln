// The definition-only routes (spec/ast.md §18.16.9) of a member qualifier on an unsettled
// object whose class has no dependent base (WP-6021). The object of `h.p->` is a `C`:
// `dependent-object` with `base=no`, a pair that only such an object has. `base=no` does not
// speak about explicit specializations: that of `H` for `C<int>` gives `h.p` another class,
// which the rows with `spec=` tell (`Other::legacy`, `OB::m`). `templated-class,base=no`,
// which an `M` has reached directly or through `H`, treats `h.m` alike. The routes of the two
// kinds of record have the same form (`both`). In a local class (`l.p->`), which nothing can
// specialize, `base=no` is weaker than necessary. `this->`, a cast and an object of a class
// that is not dependent (`h.d->`) have proven routes.
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ written-refs: spec-member-qualifier-data-member-no-dependent-base.refs
namespace legacy { struct B { int m(); }; }
struct OB { int m(); };
struct Other : legacy::B, OB { struct legacy { typedef OB B; }; };
struct D : legacy::B {};
template <class T> struct C : legacy::B {
  struct M : legacy::B {};
  struct H { C *p; M *m; D *d; };
  int through(H h) { return h.p->legacy::B::m(); }
  int both(H h, M *m) { return h.p->legacy::B::m() + m->legacy::B::m(); }
  int member_class(H h, M *m) { return m->legacy::B::m() + h.m->legacy::B::m(); }
  int not_dependent(H h) { return h.d->legacy::B::m(); }
  int by_this() { return this->legacy::B::m(); }
  int cast(H h) { return static_cast<C *>(h.p)->legacy::B::m(); }
  int local() { struct L { C *p; } l{this}; return l.p->legacy::B::m(); }
};
template <> struct C<int>::H { Other *p, *m; };
template int C<int>::through(H);
template int C<char>::through(H);
template int C<int>::member_class(H, M *);
