// [module.interface]/6: a friend declaration in an exported class came first,
// but the first declaration at namespace scope has no `export`, so a later one
// shall not have it (WP-6408).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 29:12 error "cannot export redeclaration 'f' here since the previous declaration has module linkage"
//@ diag: 28:5 note "previous declaration is here"
//@ diag: 32:31 error "cannot export redeclaration 'ft' here since the previous declaration has module linkage"
//@ diag: 31:24 note "previous declaration is here"
//@ diag: 35:15 error "cannot export redeclaration 'S' here since the previous declaration has module linkage"
//@ diag: 34:8 note "previous declaration is here"
//@ diag: 38:34 error "cannot export redeclaration 'ST' here since the previous declaration has module linkage"
//@ diag: 37:27 note "previous declaration is here"
//@ diag: 42:12 error "cannot export redeclaration 'g' here since the previous declaration has module linkage"
//@ diag: 41:5 note "previous declaration is here"
//@ diag: 45:31 error "cannot export redeclaration 'gt' here since the previous declaration has module linkage"
//@ diag: 44:24 note "previous declaration is here"
//@ diag: 48:15 error "cannot export redeclaration 'R' here since the previous declaration has module linkage"
//@ diag: 47:8 note "previous declaration is here"
//@ diag: 51:34 error "cannot export redeclaration 'RT' here since the previous declaration has module linkage"
//@ diag: 50:27 note "previous declaration is here"
//@ skip(clang): clang 19 and 22 say "is not exported" for "has module linkage", and also refuse the last line, a redeclaration with `export` of an exported function after one without
//@ args: -x c++-module
export module m;
export struct E {};
export struct A_f { friend int f(E); };
int f(E);
export int f(E);
export struct A_ft { template <class T> friend int ft(T); };
template <class T> int ft(T);
export template <class T> int ft(T);
export struct A_S { friend struct S; };
struct S;
export struct S;
export struct A_ST { template <class T> friend struct ST; };
template <class T> struct ST;
export template <class T> struct ST;
namespace n {
export struct A_g { friend int g(E); };
int g(E);
export int g(E);
export struct A_gt { template <class T> friend int gt(T); };
template <class T> int gt(T);
export template <class T> int gt(T);
export struct A_R { friend struct R; };
struct R;
export struct R;
export struct A_RT { template <class T> friend struct RT; };
template <class T> struct RT;
export template <class T> struct RT;
}
// The friend only, or a namespace-scope declaration with `export` first: valid.
export struct B { friend int h(E); friend int k(E); };
export int h(E);
export int k(E);
int k(E);
export int k(E);
