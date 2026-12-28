// [temp.inst]/8 (WP-5852): two default arguments used in a member initializer
// each call a function template. Another function names the first variable
// directly before the initializer is used. Its second mention must not
// move it behind the other variable. Both clang levels start 1 then 2.
//@ expect: run
//@ std: c++17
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
