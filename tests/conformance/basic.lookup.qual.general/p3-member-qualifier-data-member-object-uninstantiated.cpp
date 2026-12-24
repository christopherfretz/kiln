// [temp.res.general]/6: the qualifier of `h.p->A::m()` is a name of the class of `h.p`
// in the instantiation, which a dependent base can declare, so a template never
// instantiated is accepted although no `A` is visible at the definition, also when
// `C` has no base (WP-6021): a specialization of `H` can declare `p` differently.
// clang 19 and 22 and g++ 13, 14 and 16.1 accept it. A name after `this->` or a
// member of `C` itself has to be there:
// p3-member-qualifier-data-member-object-diag.cpp.
template <class T> struct S {
  struct H { S *p; S *a[1]; };
  int arrow() { H h{this}; return h.p->A::m(); }
  int star() { H h{this}; return (*h.p).A::B::m(); }
  int element() { H h{this}; return h.a[0]->A::template B<int>::m(); }
  int local() { struct L { S *p; } l{this}; return l.p->A::m(); }
  int address() { S *p = this; return (*&p)->A::m(); }
};
