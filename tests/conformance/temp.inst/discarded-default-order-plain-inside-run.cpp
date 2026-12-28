// [basic.start.dynamic]/1 (WP-6856). A plain lambda defined inside the discarded statement
// is used only in the discarded statement.
// The order is unspecified. The clang order in this test is 1 52 3.
//@ expect: run
//@ std: c++20
//@ requires: clang<22
//@ xfail(kiln): WP-6856, the call starts v<52> before v<1>
extern "C" int printf(const char *, ...);
int start(int i) { printf("%d ", i); return i; }
template <int N> int v = start(N);
template <int N> int f() { return v<N + 50>; }
int main() {
  if constexpr (false) {
    auto l = [](int, int i = v<1> + f<2>() + v<3>) { return i; };
    (void)l(0);
  }
}
