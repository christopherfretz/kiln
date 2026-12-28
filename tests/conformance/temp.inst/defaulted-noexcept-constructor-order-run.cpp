// [basic.start.dynamic]/1 (WP-5852): a defaulted noexcept constructor that
// cannot be constexpr uses a variable before the one beside it, both in an
// instantiated template and in a generic lambda called in a discarded
// statement. The order is unspecified. Both clang levels give 1 2 3 4.
//@ expect: run
//@ std: c++17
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
int main() {
  constexpr int want[] = {1, 2, 3, 4};
  for (int i = 0; i < n; ++i) printf("%d ", order[i]);
  if (n != int(sizeof(want) / sizeof(int))) return 1;
  for (int i = 0; i < n; ++i)
    if (order[i] != want[i]) return 1;
  return 0;
}
