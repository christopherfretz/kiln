// [temp.expl.spec]/14, [basic.def.odr]: two defining explicit specializations
// of a static data member template are still a redefinition error, as is a
// non-`extern` redeclaration of a namespace-scope variable template (WP-3892).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 14:27 error "m<int>'"
//@ diag: 13:27 note "previous definition is here"
//@ diag: 17:17 error "redefinition of 'v<int>'"
//@ diag: 16:24 note "previous definition is here"
struct S { template <class T> static inline int m = 1; };
template <> int S::m<int>;
template <> inline int S::m<int> = 9;
template <> inline int S::m<int> = 10;
template <class T> inline int v = 1;
template <> inline int v<int> = 9;
template <> int v<int>;
