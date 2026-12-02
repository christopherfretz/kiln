//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 8:52 error "'internal_linkage' attribute does not appear on the first declaration"
//@ diag: 8:52 note "previous declaration is here"

template <class T> void f();
template <> __attribute__((internal_linkage)) void f<int>();

template <class T> __attribute__((internal_linkage)) void g();
template <> __attribute__((internal_linkage)) void g<int>();
