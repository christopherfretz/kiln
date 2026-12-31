// [temp.inst]/5: the second operand names a value parameter.
//@ expect: compile-fail
//@ std: c++23
//@ diag: 7 error "invalid application of 'sizeof' to an incomplete type"
struct P;
template<class T, int N> constexpr void check() {
  static_assert(sizeof(T) >= N);
}
void g() { check<P, 1>(); }
struct P {};
