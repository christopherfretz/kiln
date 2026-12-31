// [temp.inst]/5: the pattern does not declare a pointer parameter.
//@ expect: compile-fail
//@ std: c++23
//@ diag: 7 error "invalid application of 'sizeof' to an incomplete type"
struct P;
template<class T, class W> constexpr void check(W w) {
  static_assert(sizeof(T) > 0);
  delete w;
}
void g(P* p) { check<P>(p); }
struct P {};
