// [temp.variadic] (WP-6382): the pack in the written argument of a
// reference, or in its qualifier, is the pack the diagnostic names.
//@ expect: compile-fail
//@ std: c++20
//@ requires: clang<22
//@ strict-diags
//@ diag: 15:3 error "expression contains unexpanded parameter pack 'T'"
//@ diag: 16:3 error "expression contains unexpanded parameter pack 'T'"
//@ diag: 17:3 error "expression contains unexpanded parameter pack 'T'"
template <class> int value = 1;
template <class X, class...> using F = X;
template <class> void fc() {}
template <class> struct XS { static void m() {} };
template <class... T> void bare() {
  fc<F<int, T>>();
  XS<F<int, T>>::m();
  (void)value<F<int, T>>;
}
