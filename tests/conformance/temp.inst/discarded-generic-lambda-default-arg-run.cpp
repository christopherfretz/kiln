// [stmt.if]/2 (WP-5852): the default arguments of generic lambdas called
// in a discarded statement name variables directly and as template arguments.
// Clang 22 starts only the variable named by the body. Clang 19 starts the
// variables in each default argument in source order, before the body.
//@ expect: run
//@ std: c++17
extern "C" int printf(const char *, ...);
int order[16], n;
int start(int i) { return order[n++] = i; }
template <int N> int v = start(N);
template <int N> int body() { return v<N>; }
template <int *A, int *B> int sum() { return *A + *B; }
int discarded() {
  if constexpr (false) {
    [](auto, int k = sum<&v<1>, &v<2>>()) { return body<3>(); }(0);
    [](auto, int k = v<4> + v<5>) { return k; }(0);
  }
  return 0;
}
int main() {
#if __clang_major__ >= 22
  constexpr int want[] = {3};
#else
  constexpr int want[] = {1, 2, 3, 4, 5};
#endif
  for (int i = 0; i < n; ++i) printf("%d ", order[i]);
  if (n != int(sizeof(want) / sizeof(int))) return 1;
  for (int i = 0; i < n; ++i)
    if (order[i] != want[i]) return 1;
  return 0;
}
