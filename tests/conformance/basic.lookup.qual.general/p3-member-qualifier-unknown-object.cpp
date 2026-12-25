// [temp.dep.type]/5: `M` has no base, so no instantiation finds an `A` in it. The lines
// are accepted all the same until they are instantiated, for the object is reached through
// a class that a specialization can declare differently (`Z`, `H`), or is an array: for
// clang 19 and 22 it has no known type. g++ 13, 14 and 16.1 accept them too. The
// counterparts, on an object that is known, are in
// p3-member-qualifier-unknown-object-diag.cpp (WP-5817).
//@ expect: compile-ok
template <class T> struct C {
  struct M {
    struct H { M *p; M &r; M *a[2]; M *g(); };
    int member(H h) { return h.p->A::m(); }
    int member_arrow(H *h) { return h->p->A::m(); }
    int reference_member(H h) { return h.r.A::m(); }
    int element(H h) { return h.a[0]->A::m(); }
    int call(H h) { return h.g()->A::m(); }
    int paren(H h) { return (h.p)->A::m(); }
    int deref(H h) { return (*h.p).A::m(); }
    int addr(H h) { return (&h.r)->A::m(); }
    int addr_known(M &o) { return (&o)->A::m(); }
    int data(H h) { return h.p->A::d; }
    int two_names(H h) { return h.p->A::X::m(); }
    int local() { struct Z { M *p; } z; return z.p->A::m(); }
    int array() { M a[1]; return a->A::m(); }
    int var_auto(H h) { auto q = h.p; return q->A::m(); }
    int var_auto_pointer(H h) { auto *q = h.p; return q->A::m(); }
    int var_auto_reference(H h) { auto &q = h.r; return q.A::m(); }
    int var_decltype(H h) { decltype(h.p) q = 0; return q->A::m(); }
    int var_typedef(H h) { typedef decltype(h.p) Q; Q q = 0; return q->A::m(); }
    int var_init_capture(H h) { return [q = h.p] { return q->A::m(); }(); }
    int cast(H h) { return ((decltype(h.p))0)->A::m(); }
    int of_t() { typedef typename T::Q Q; Q q = 0; return q->A::m(); }
  };
  int in_class(typename M::H h) { return h.p->A::m(); }
};
