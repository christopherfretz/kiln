// [temp.expl.spec]/17 (WP-3861): with one `template<>`, taken by the
// implicit specialization `W<int>` (`E<int *>`), the out-of-line
// declaration names a member that is not a template; the class-scope
// specialization of the constructor template does not match it, and no
// specialization of the template is deduced.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ requires: clang>=22
//@ diag: 24:21 error "out-of-line definition of 'W' does not match any declaration in 'W<int>'"
//@ diag: 14:27 note "W defined here"
//@ diag: 25:23 error "out-of-line definition of 'E' does not match any declaration in 'E<int *>'"
//@ diag: 19:27 note "E defined here"
template <class T> struct W {
  int v;
  template <class U> explicit W(U) : v(1) {}
  template <> W(short);
};
template <class T> struct E {
  int v;
  template <class U> explicit E(U *) : v(1) {}
  template <> E(T);
};
template <> W<int>::W(short) : v(3) {}
template <> E<int *>::E(int *) : v(3) {}
