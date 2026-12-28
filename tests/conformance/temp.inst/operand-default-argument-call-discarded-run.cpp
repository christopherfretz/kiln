// [temp.inst]/12, [stmt.if]/2, [basic.def.odr]/8 (WP-6464, WP-5852).
// The generic lambda's default argument belongs to the discarded call,
// even when the closure type is formed in decltype. At level 22 nothing
// starts. Level 19 and GCC start v<4> once.
//@ expect: run
//@ std: c++20
int started;
int start(int i) {
  ++started;
  return i;
}
template <int N> int v = start(N);
template <int N> int f() { return v<N>; }
int discarded() {
  if constexpr (false) {
    (void)(decltype([](auto, int i = f<4>()) { return i; }){}(0));
  }
  return 1;
}
#if defined(__clang__) && __clang_major__ >= 22
#define EXPECTED_STARTS 0
#else
#define EXPECTED_STARTS 1
#endif
int main() {
  constexpr int expected = EXPECTED_STARTS;
  return discarded() != 1 || started != expected;
}
