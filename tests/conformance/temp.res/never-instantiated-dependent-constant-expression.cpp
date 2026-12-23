// [expr.const]/21-22, [temp.inst]/5, /8: a constexpr function
// specialization whose name is not dependent is needed for constant
// evaluation where a constant-expression of a template definition names it,
// although the constant-expression itself is value-dependent. It is
// instantiated there, so one that is ill-formed is an error if the template
// is never instantiated. GCC 14.2 and 16.1 accept every line that is
// diagnosed but the last (WP-5599).
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ std: c++20
//@ diag: 31:54 error "static assertion failed due to requirement '1 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '2 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '3 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '4 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '5 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '6 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '7 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '8 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '9 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '10 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '11 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '12 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '13 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '14 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '15 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '16 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '18 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '17 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '19 < 0'"
//@ diag: 31:54 error "static assertion failed due to requirement '20 < 0'"
template <int N> constexpr int bad() { static_assert(N < 0); return 1; }
template <bool> struct TA {};

template <class T> int body(int i) {
  static_assert(bad<1>() && sizeof(T));
  int a[bad<2>() + sizeof(T)];
  enum { A = bad<3>() + sizeof(T) };
  TA<bad<4>() && sizeof(T)> b;
  if constexpr (bad<5>() && sizeof(T)) return 1;
  switch (i) {
  case bad<6>() + sizeof(T): return 1;
  }
  return sizeof(int[bad<7>() ? sizeof(T) : 1]);
}
template <class T> int list() { return sizeof(char{bad<8>() && sizeof(T)}); }
template <class T> using Al = TA<bad<9>() && sizeof(T)>;
template <class T> void ne() noexcept(bad<10>() && sizeof(T));
template <class T, bool B = bad<11>() && sizeof(T)> int def();
template <class T> struct S {
  static_assert(bad<12>() && sizeof(T));
  enum { A = bad<13>() + sizeof(T) };
  int a[bad<14>() + sizeof(T)];
  int b : (bad<15>() ? sizeof(T) : 1);
  alignas(bad<16>() ? alignof(T) : 1) int c;
  void f() noexcept(bad<17>() && sizeof(T));
  explicit(bad<18>() && sizeof(T)) S(T);
};
// In a branch that an instantiation discards.
template <class T> int discarded() {
  if constexpr (sizeof(T) > 100) { static_assert(bad<19>() && sizeof(T)); }
  return 1;
}
int x = discarded<int>();
// Not needed for the value; every compiler reports it.
template <class T> int unneeded() { static_assert(sizeof(T) == 4 || bad<20>()); return 1; }
int y = unneeded<int>();
