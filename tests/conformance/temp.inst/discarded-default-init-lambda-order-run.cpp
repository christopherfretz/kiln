// [stmt.if]/2 (WP-5852, WP-5982): a default member initializer first used in a
// discarded statement names one variable itself and one in the body of a
// lambda. Its own is held back for the later use; the lambda's body is a
// context of its own, and its variable is started at once, so before the
// other. clang 22 and 19, GCC 13 and 14: 1 2; kiln before WP-5852: 1 2; kiln:
// 2 1, at level 19 1 2. The standard leaves the order open
// ([basic.start.dynamic]/1).
//@ expect: run
//@ std: c++17
//@ min-oracle: 22
//@ xfail(kiln): WP-5982, a lambda in a default initializer used in a discarded statement starts what it names
extern "C" int printf(const char *, ...);
int order[4], n;
int start(int i) { return order[n++] = i; }
template <int N> int v = start(N);
template <int N> struct S {
  int a = v<N> + [] { return v<N + 1>; }();
};
int f() {
  if constexpr (false) (void)S<1>().a;
  return S<1>().a;
}
int main() {
  if (n != 2) printf("%d started\n", n);
  if (order[0] != 1) printf("%d %d\n", order[0], order[1]);
  return n != 2 || order[0] != 1;
}
