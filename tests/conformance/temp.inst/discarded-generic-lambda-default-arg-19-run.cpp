// [basic.start.dynamic]/1 (WP-5852, WP-6326), as clang 19: variables named in the
// default argument of a generic lambda called in a discarded statement.
// clang 19: 1 2 3 and 4 5; kiln: 3 1 2 (after what the body names) and 5 4
// (reversed). Before WP-5852 kiln had 1 2 3 and started neither 4 nor 5. GCC 14:
// 4 5 1 2 3. The standard leaves the order open. At level 22, clang 22
// starts 3 only; kiln 1 2 3, as before.
//@ expect: run
//@ std: c++17
//@ args: -fclang-compat=19
//@ skip(clang): -fclang-compat is kiln's option
//@ xfail(kiln): WP-6326, what a called generic lambda's default argument names starts late and in reverse at level 19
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
// Fails for kiln's present order only: any other answer is an XPASS.
int main() {
  constexpr int known[] = {3, 1, 2, 5, 4};
  bool same = n == 5;
  for (int i = 0; same && i < n; ++i) same = order[i] == known[i];
  for (int i = 0; i < n; ++i) printf("%d ", order[i]);
  return same;
}
