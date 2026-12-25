// The object of `this->A::m()` and of `self->A::m()` in a class template without a
// base is of the current instantiation, and `A` is a member of nothing there
// ([temp.dep.type]/5): rejected at the definition, unlike `h.p->A::m()` with a member
// class `H` (p3-member-qualifier-data-member-object-uninstantiated.cpp, WP-6021).
//@ expect: compile-fail
//@ diag: 10 error "'A'"
//@ diag: 11 error "'A'"
template <class T> struct S {
  S *self;
  int by_this() { return this->A::m(); }
  int by_member() { return self->A::m(); }
};
