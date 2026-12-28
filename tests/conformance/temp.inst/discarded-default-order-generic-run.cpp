// [basic.start.dynamic]/1 (WP-6856). The default argument of a generic lambda
// is used first in a discarded statement, then normally.
// The order is unspecified. The clang order in this test is 1 52 3.
//@ expect: run
//@ std: c++20
//@ requires: clang>=22
//@ xfail(kiln): WP-6856, the call starts v<52> before v<1>
extern "C" int printf(const char *, ...);
int start(int i) { printf("%d ", i); return i; }
template <int N> int v = start(N);
template <int N> int f() { return v<N + 50>; }
int main() {
  auto l = [](auto, int i = v<1> + f<2>() + v<3>) { return i; };
  if constexpr (false) (void)l(0);
  (void)l(0);
}
