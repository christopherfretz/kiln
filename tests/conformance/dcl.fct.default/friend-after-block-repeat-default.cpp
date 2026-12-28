// [dcl.fct.default]/4 (WP-5751): the earlier declaration already supplies the default.
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang accepts the repeated default in this class template
//@ strict-diags
//@ diag: 11:23 error "redefinition of default argument"
//@ diag: 13:8 note "in instantiation of template class 'S<int>' requested here"
//@ diag: 9:27 note "previous definition is here"
void g() { int h(int, int = 1); }
template<class T> struct S {
  friend int h(int, T = 2) { return 0; }
};
S<int> s;
