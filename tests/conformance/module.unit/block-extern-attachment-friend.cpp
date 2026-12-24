// [basic.link]/11, [module.unit]/7: a friend declaration in the purview is
// attached to the module, an earlier declaration of the function in the
// global module fragment is not, so the two do not agree: at namespace scope,
// and for a qualified friend also at block scope. clang accepts a friend here;
// GCC 16 rejects it. An unqualified friend after a block-scope declaration
// declares the module's own function, as in clang, unless the two types
// differ (WP-5751). A linkage-specification attaches the friend to the global
// module.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang does not check the attachment of a friend
//@ diag: 30:14 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 23:70 note "previous declaration is here"
//@ diag: 31:14 error "declaration of 'space' in module m follows declaration in the global module"
//@ diag: 24:5 note "previous declaration is here"
//@ diag: 32:17 error "declaration of 'qualified' in module m follows declaration in the global module"
//@ diag: 23:49 note "previous declaration is here"
//@ diag: 27:63 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 34:8 note "in instantiation of template class 'R<int>' requested here"
//@ diag: 23:86 note "previous declaration is here"
module;
void f() { int block(int); int linked(int); int qualified(int); long type(int); long inst(int); }
int space(int);
export module m;
extern "C++" { struct L { friend int linked(int); }; }
template <class T> struct R { friend int block(T); friend int inst(T); };
struct S {
  friend int block(int);
  friend int type(int);
  friend int space(int);
  friend int (::qualified)(int);
};
R<int> r;
