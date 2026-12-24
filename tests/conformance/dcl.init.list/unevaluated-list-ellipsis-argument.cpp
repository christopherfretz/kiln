// [expr.const]/21-22, [over.over]: a function template-id passed to an
// ellipsis parameter names its specialization there, which a
// braced-init-list instantiates in an unevaluated operand too (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 20:61 error "static assertion failed due to requirement '1 < 0'"
//@ diag: 20:61 error "static assertion failed due to requirement '2 < 0'"
//@ diag: 16:54 error "static assertion failed due to requirement '11 < 0'"
//@ diag: 16:54 error "static assertion failed due to requirement '12 < 0'"
//@ diag: 19:54 error "static assertion failed due to requirement '13 < 0'"
//@ diag: 20:61 error "static assertion failed due to requirement '14 < 0'"
//@ diag: 16:54 error "static assertion failed due to requirement '15 < 0'"
//@ diag: 16:54 error "static assertion failed due to requirement '16 < 0'"
//@ diag: 16:54 error "static assertion failed due to requirement '17 < 0'"
//@ diag: 34:27 error "explicit specialization of 'ok<int>' after instantiation"
template <int N> constexpr int bad() { static_assert(N < 0); return 1; }
template <class T> constexpr int ok() { return 1; }
struct M {
  template <int N> constexpr int m() { static_assert(N < 0); return 1; }
  template <int N> static constexpr int s() { static_assert(N < 0); return 1; }
  void h() { decltype(int{va(s<1>)}) *p; decltype(int{va(&this->s<2>)}) *q; }
  static int va(...);
};
int va(...);
decltype(int{va(bad<11>)}) *a;
decltype(int{va(&bad<12>)}) *b;
decltype(int{va(&M::m<13>)}) *c;
decltype(int{va(&M::s<14>)}) *d;
template <class T> int t() {
  return sizeof(int{va(bad<15>)}) + sizeof(int[(0 && va(bad<16>)) + 1]);
}
int e[(0 && va(bad<17>)) + 1];
decltype(int{va(ok<int>)}) *f;
template <> constexpr int ok<int>() { return 2; }
