// [basic.start.dynamic]/1 (WP-5852, WP-6326): a constructor defaulted in a class
// template, not constexpr and with a written exception specification, is
// defined when the template that names it is instantiated, not where its
// definition names it. So what its default member initializers name starts
// after a variable that the same definition names. The second form is in a
// generic lambda called in a discarded statement.
// clang 22 and 19, GCC 14, and kiln before WP-5852: 1 2 and 3 4; kiln: 2 1
// and 4 3. The standard leaves the order open.
//@ expect: run
//@ std: c++17
//@ oracle: none
//@ xfail(kiln): WP-6326, a defaulted constructor that is not constexpr starts its variables after those named beside it
extern "C" int printf(const char *, ...);
int order[16], n;
int start(int i) { return order[n++] = i; }
template <int N> int v = start(N);
struct Plain {
  int k;
  Plain() { k = 1; }
};
template <int N> struct Class {
  int a = v<N>;
  Plain p;
  Class() noexcept = default;
};
template <class T> int instantiated(T) {
  Class<1> c;
  return c.a + v<2>;
}
int use() { return instantiated(0); }
int discarded() {
  if constexpr (false) {
    [](auto) { return Class<3>().a + v<4>; }(0);
  }
  return 0;
}
// Fails for kiln's present order only: any other answer is an XPASS.
int main() {
  constexpr int known[] = {2, 1, 4, 3};
  bool same = n == 4;
  for (int i = 0; same && i < n; ++i) same = order[i] == known[i];
  for (int i = 0; i < n; ++i) printf("%d ", order[i]);
  return same;
}
