// [dcl.fct.default]/4 (WP-5751): instantiation finds the earlier block declaration.
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang accepts the instantiated friend despite the earlier declaration
//@ strict-diags
//@ diag: 11:14 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 13:8 note "in instantiation of template class 'S<int>' requested here"
//@ diag: 9:15 note "previous declaration is here"
int g() { int p(int, int); return p(1, 2); }
template<class T> struct S {
  friend int p(T, int = 1) { return 1; }
};
S<int> a;
