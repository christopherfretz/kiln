// [basic.lookup.qual.general]/2: `A` of `x->A::m()`, a class template where the expression
// is, and an `x` of the class itself with an own `operator->`: an error at the definition,
// as in clang 19 and 22 and g++ 13, 14 and 16.1, for each kind of `x` or index whose type is
// known whatever is in it (`h.z` is of dependent type) or is that of its operand (WP-5817).
// g++ refuses `_Generic` for its syntax.
//@ expect: compile-fail
//@ diag: 26 error "use of class template 'A' requires template arguments"
//@ diag: 27 error "use of class template 'A' requires template arguments"
//@ diag: 28 error "use of class template 'A' requires template arguments"
//@ diag: 29 error "use of class template 'A' requires template arguments"
//@ diag: 30 error "use of class template 'A' requires template arguments"
//@ diag: 31 error "use of class template 'A' requires template arguments"
//@ diag: 32 error "use of class template 'A' requires template arguments"
//@ diag: 33 error "use of class template 'A' requires template arguments"
//@ diag: 34 error "use of class template 'A' requires template arguments"
//@ diag: 35 error "use of class template 'A' requires template arguments"
//@ diag: 36 error "use of class template 'A' requires template arguments"
namespace std { struct type_info; }
template <class U> struct A;
struct V { int k; V(int, int); };
struct S { int k; };
struct P { int k; int w[2]; };
template <class T> struct C : T {
  C *operator->();
  struct H { int z; C *p; };
  int temporary(C *a, H h) { return a[V(h.z, h.z).k]->A::m(); }
  int compound_literal(C *a, H h) { return a[((S){h.z}).k]->A::m(); }
  int type_id(C *a, H h) { return a[&typeid(h.z) == &typeid(char)]->A::m(); }
  int offset(C *a, H h) { return a[__builtin_offsetof(P, w[h.z]) - 4]->A::m(); }
  int increment(C *a, H h) { return (*++a)->A::m(); }
  int decrement(C *a, H h) { return (*--a)->A::m(); }
  int decrement_after(C *a, H h) { return (*a--)->A::m(); }
  int extension(C *a, H h) { return (__extension__ *a)->A::m(); }
  int index_first(C *a, H h) { return 0[a]->A::m(); }
  int type_operand(C *a, H h) { return _Generic(int, int: *a, char: h.p)->A::m(); }
  int copy(C *a) { return a[({ auto q = V(0, 0); q; }).k]->A::m(); }
};
