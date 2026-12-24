// [temp.inst]/8 (WP-5852, WP-5982): two default arguments used in a default
// member initializer, with no discarded statement. Each calls a function
// template that names a variable, and another function in between names the
// first variable itself. The functions are used where the initializer is
// written, the first variable is named after that, so it is queued behind both
// functions, and the second function's variable is started before it.
// clang 22 and 19, GCC 13 and 14: 1 2; kiln before WP-5852: 1 2; kiln: 2 1 at
// both levels. The standard leaves the order open ([basic.start.dynamic]/1).
//@ expect: run
//@ std: c++17
//@ xfail(kiln): WP-5982, the queue of definitions moves a variable that is named again
extern "C" int printf(const char *, ...);
int order[4], n;
int start(int i) { return order[n++] = i; }
template <int N> struct X {
  static int m;
};
template <int N> int X<N>::m = start(N);
template <int N> int g() { return X<N>::m; }
template <int N> int d(int i = g<N>()) { return i; }
struct S {
  int a = d<1>() + d<2>();
};
int t() { return X<1>::m; }
int u() { return S{}.a; }
int main() {
  if (n != 2) printf("%d started\n", n);
  if (order[0] != 1) printf("%d %d\n", order[0], order[1]);
  return n != 2 || order[0] != 1;
}
