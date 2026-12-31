// [temp.inst]/5: the deleted pointer is global.
//@ expect: compile-fail
//@ std: c++23
//@ diag: 8 error "invalid application of 'sizeof' to an incomplete type"
struct P;
P* gp;
template<class T> constexpr void check() {
  static_assert(sizeof(T) > 0);
  delete gp;
}
void g() { check<P>(); }
struct P {};
