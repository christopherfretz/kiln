// [temp.res.general]/6, [over.over]/1, /3, [expr.const]/18-20:
// taking the address of a consteval function template specialization in a
// non-dependent context inside a template definition is diagnosed at definition
// time (and again on instantiation, matching clang), while dependent targets
// and retargetable overloads remain deferred until instantiation or retargeted
// without error.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 21:20 error "cannot take address of consteval function 'c<int>' outside of an immediate invocation"
//@ diag: 17:33 note "declared here"
//@ diag: 25:20 error "cannot take address of consteval function 'c<int>' outside of an immediate invocation"
//@ diag: 17:33 note "declared here"
//@ diag: 25:20 error "cannot take address of consteval function 'c<int>' outside of an immediate invocation"
//@ diag: 37:3 note "in instantiation of function template specialization 't_used<int>' requested here"
//@ diag: 17:33 note "declared here"
template<class T> consteval int c(T x) { return x; }
template<class T> consteval int co(T x) { return x; }
template<class T, class U> constexpr int co(T x, U) { return x; }
template<class T> void t_unused() {
  int (*p)(int) = &c<int>;
  (void)p;
}
template<class T> void t_used() {
  int (*p)(int) = &c<int>;
  (void)p;
}
template<class P> P t_dep() {
  P p = &co<int>;
  return p;
}
template<class T> void t_retarget() {
  int (*p)(int, long) = &co<int>;
  (void)p;
}
void trigger() {
  t_used<int>();
  (void)t_dep<int (*)(int, long)>();
}
