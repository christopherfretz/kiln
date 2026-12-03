// [expr.reinterpret.cast]/2, [expr.const.cast]/8 (CWG 330): Clang warns
// about qualifier loss through unrelated levels. A C-style cast can
// perform the corresponding const_cast as well and needs no warning.
//@ expect: compile-ok
//@ std: c++17
//@ strict-diags
//@ diag: 14:9 warning "ISO C++ does not allow reinterpret_cast from 'A *' (aka 'const volatile int (*)[1][2][3]') to 'B2 *' (aka 'int *const X::***') because it casts away qualifiers, even though the source and destination types are unrelated"
//@ diag: 16:9 warning "ISO C++ does not allow reinterpret_cast from 'A *' (aka 'const volatile int (*)[1][2][3]') to 'B2 *&' (aka 'int *const X::***&') because it casts away qualifiers, even though the source and destination types are unrelated"
//@ diag: 18:9 warning "ISO C++ does not allow reinterpret_cast from 'A X::*' to 'B2 X::*' because it casts away qualifiers, even though the source and destination types are unrelated"
struct X {};
typedef const volatile int A[1][2][3];
typedef int *const X::* *B2;
void direct(A *p, A X::*m) {
  (void)reinterpret_cast<B2*>(p);
  (void)(B2*)p;
  (void)reinterpret_cast<B2*&>(p);
  (void)(B2*&)p;
  (void)reinterpret_cast<B2 X::*>(m);
  (void)(B2 X::*)m;
}
