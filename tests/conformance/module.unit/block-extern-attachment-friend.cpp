// [basic.link]/11, [module.unit]/7: a friend declaration in the purview is
// attached to the module, an earlier block-scope declaration of the function
// in the global module fragment is not, so the two do not agree. clang accepts
// a friend here, also after a namespace-scope declaration; GCC 16 rejects both
// (WP-5751). A linkage-specification attaches the friend to the global module.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang does not check the attachment of a friend
//@ diag: 23:14 error "declaration of 'block' in module m follows declaration in the global module"
//@ diag: 17:16 note "previous declaration is here"
//@ diag: 24:14 error "declaration of 'space' in module m follows declaration in the global module"
//@ diag: 18:5 note "previous declaration is here"
//@ diag: 25:17 error "declaration of 'qualified' in module m follows declaration in the global module"
//@ diag: 17:49 note "previous declaration is here"
module;
void f() { int block(int); int linked(int); int qualified(int); }
int space(int);
export module m;
extern "C++" { struct L { friend int linked(int); }; }
template <class T> struct R { friend int block(T); };
struct S {
  friend int block(int);
  friend int space(int);
  friend int (::qualified)(int);
};
R<int> r;
