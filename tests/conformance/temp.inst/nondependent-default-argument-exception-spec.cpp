// [dcl.fct.default]/5 and [temp.inst]/14 (WP-3984).
//@ expect: compile-fail
//@ strict-diags
//@ std: c++23
//@ diag: 11:44 error "static assertion failed"
//@ diag: 12:15 note "in instantiation of function template specialization 'g<int>' requested here"
//@ diag: 19:44 error "static assertion failed"
//@ diag: 20:15 note "in instantiation of function template specialization 'LocalSpec::g<int>' requested here"
//@ diag: 25:14 note "in instantiation of function template specialization 'LocalSpec::h<int>' requested here"

template<class T> int g(T) { static_assert(false); return 1; }
int f(int x = g(0)) { return x; }
template<class T> struct C {
  void member() noexcept(noexcept(f())) {}
};
void use() { C<int>{}.member(); }

namespace LocalSpec {
template<class T> int g(T) { static_assert(false); return 1; }
int f(int x = g(0)) { return x; }
template<class T> int h(T) {
  struct Local { void member() noexcept(noexcept(f())) {} };
  return 0;
}
int result = h(1);
}
