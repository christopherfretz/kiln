// The definition-only routes (spec/ast.md §18.16.9) of a member qualifier on an unsettled
// object whose class has no dependent base (WP-6021). The object of `h.p->` is a `C`, but
// an explicit specialization of `H` can give it another class, as that for `C<int>` does:
// `dependent-object` with `base=unknown`, and rows with `spec=` for `Other::legacy` and
// `OB::m`. An `M` has `templated-class,base=no`, reached directly or through `H`; it does
// not speak about explicit specializations (`h.m`). In a local class (`l.p->`), which
// nothing can specialize, it is `dependent-object` with `base=no`. `this->`, a cast and an
// object of a class that is not dependent (`h.d->`) have proven routes.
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
