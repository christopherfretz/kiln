// [temp.expl.spec]/7, [dcl.fct.default]/4 (WP-4063).
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ diag: 14:23 error "explicit specialization of 'Late' after instantiation"
//@ diag: 13:11 note "implicit instantiation first required here"
//@ diag: 17:26 error "redefinition of default argument"
//@ diag: 16:36 note "previous definition is here"

template<class T> struct Late {
  Late(int n = 1) {}
};
Late<int> before;
template<> Late<int>::Late(int n) {}

template<class T> struct D { D(int x = 1); };
template<> D<int>::D(int x = 1) {}
