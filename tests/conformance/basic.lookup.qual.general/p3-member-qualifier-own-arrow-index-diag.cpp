// [basic.lookup.qual.general]/2: `A` of `a[i]->A::m()`, a class template where the
// expression is, and `a` an array of the class itself with an own `operator->`: an error
// at the definition if the type of `i` is known there, as in clang 19 and 22, also where
// `i` holds a member of an object of dependent type that does not count for it (WP-5817).
// `p3-member-qualifier-own-arrow-index-run.cpp` has the others.
//@ expect: compile-fail
//@ diag: 32 error "use of class template 'A' requires template arguments"
//@ diag: 33 error "use of class template 'A' requires template arguments"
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
//@ diag: 46 error "use of class template 'A' requires template arguments"
//@ diag: 47 error "use of class template 'A' requires template arguments"
//@ diag: 48 error "use of class template 'A' requires template arguments"
//@ diag: 49 error "use of class template 'A' requires template arguments"
//@ diag: 50 error "use of class template 'A' requires template arguments"
template <class U> struct A;
template <class T> struct C : T {
  C *operator->();
  C &r;
  int n;
  struct H { int z; };
  int literal(C *a, H h, int z, int *zz) { return a[0]->A::m(); }
  int size(C *a, H h, int z, int *zz) { return a[sizeof(h.z) - 4]->A::m(); }
  int alignment(C *a, H h, int z, int *zz) { return a[alignof(decltype(h.z)) - 4]->A::m(); }
  int no_throw(C *a, H h, int z, int *zz) { return a[noexcept(h.z) - 1]->A::m(); }
  int cast(C *a, H h, int z, int *zz) { return a[(int)h.z]->A::m(); }
  int static_cast_(C *a, H h, int z, int *zz) { return a[static_cast<int>(h.z) + 0]->A::m(); }
  int braces(C *a, H h, int z, int *zz) { return a[int{h.z}]->A::m(); }
  int assign(C *a, H h, int z, int *zz) { return a[z += 0]->A::m(); }
  int condition(C *a, H h, int z, int *zz) { return a[z ? 0 : z]->A::m(); }
  int gnu_condition(C *a, H h, int z, int *zz) { return a[z ?: 0]->A::m(); }
  int statement(C *a, H h, int z, int *zz) { return a[({ int q = h.z; q; })]->A::m(); }
  int element(C *a, H h, int z, int *zz) { return a[zz[0]]->A::m(); }
  int not_selected(C *a, H h, int z, int *zz) { return a[_Generic(0, int: 0, long: h.z)]->A::m(); }
  int not_chosen(C *a, H h, int z, int *zz) { return a[__builtin_choose_expr(1, 0, h.z)]->A::m(); }
  int nested(C *a, H h, int z, int *zz) { return a[-({ zz[(z, 0)]; })]->A::m(); }
  int member(C *a, H h, int z, int *zz) { return a[a[0].n]->A::m(); }
  int own_reference(C *a, H h, int z, int *zz) { return a[r.n]->A::m(); }
  int member_of(C *a, int z) { return a[z += 0].r->A::m(); }
  int selected_object(C *a, int z) { return _Generic(0, int: a[0])->A::m(); }
};
