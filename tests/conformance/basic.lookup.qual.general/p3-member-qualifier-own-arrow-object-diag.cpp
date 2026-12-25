// [basic.lookup.qual.general]/2: `A` of `x->A::m()` with a class template or an alias
// template `A` where the expression is, and an `x` of the class itself with an own
// `operator->`: an error at the definition for each `x` whose type is known there, as in
// clang 19 and 22 (WP-5817). `p3-member-qualifier-template-name-run.cpp` has the others.
//@ expect: compile-fail
//@ diag: 24 error "use of alias template 'A' requires template arguments"
//@ diag: 34 error "use of class template 'A' requires template arguments"
//@ diag: 35 error "use of class template 'A' requires template arguments"
//@ diag: 36 error "use of class template 'A' requires template arguments"
//@ diag: 37 error "use of class template 'A' requires template arguments"
//@ diag: 38 error "use of class template 'A' requires template arguments"
//@ diag: 39 error "use of class template 'A' requires template arguments"
//@ diag: 40 error "use of class template 'A' requires template arguments"
//@ diag: 41 error "use of class template 'A' requires template arguments"
//@ diag: 42 error "use of class template 'A' requires template arguments"
//@ diag: 43 error "use of class template 'A' requires template arguments"
//@ diag: 44 error "use of class template 'A' requires template arguments"
//@ diag: 45 error "use of class template 'A' requires template arguments"
//@ diag: 47 error "use of class template 'A' requires template arguments"
//@ diag: 49 error "use of class template 'A' requires template arguments"
//@ diag: 50 error "use of class template 'A' requires template arguments"
namespace own_arrow_alias {
template <class U> using A = U;
template <class T> struct C : T { C *operator->(); int f(C &c) { return c->A::m(); } };
}  // namespace own_arrow_alias
// The type of `x` is written in the class, or that of an object with such a type.
namespace own_arrow_objects {
template <class U> struct A;
template <class U> using Same = U;
template <class T> struct C : T {
  C *operator->();
  C &r;
  struct H { C &r; };
  int cast(H h) { return static_cast<C &>(h.r)->A::m(); }
  int c_cast(H h) { return ((C &)h.r)->A::m(); }
  int new_() { return (*new C)->A::m(); }
  int temporary() { return C()->A::m(); }
  int braces() { return C{}->A::m(); }
  int element(C *c) { return c[0]->A::m(); }
  int step(C *c) { return (*c++)->A::m(); }
  int statement(C &c) { return __extension__({ c; })->A::m(); }
  int member() { return this->r.r->A::m(); }
  int alias(Same<C> &c) { return c->A::m(); }
  int typedef_(C &c) { typedef C D; D &d = c; return d->A::m(); }
  int typeof_(__typeof__(C) &c) { return c->A::m(); }
  int i;
  int member_index(C *c) { return c[c->i + 1]->A::m(); }
  union { C *p; int j; };
  int anonymous() { return (*p)->A::m(); }
  int local_anonymous() { union { C *q; int k; }; return (*q)->A::m(); }
};
}  // namespace own_arrow_objects
