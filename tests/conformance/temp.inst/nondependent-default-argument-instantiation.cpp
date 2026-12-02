//@ expect: compile-fail
//@ strict-diags
//@ diag: 6:44 error "static assertion failed"
//@ diag: 7:15 note "in instantiation of function template specialization 'g<int>' requested here"
// [dcl.fct.default]/5, [temp.inst]/5 (WP-3984).
template<class T> int g(T) { static_assert(false); return 1; }
int f(int x = g(0)) { return x; }
template<class T> struct Owner {
  int member(int x = f()) { return x; }
};
int use() { return Owner<int>{}.member(); }
