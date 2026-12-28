//@ mode: emit-llvm
//@ args: -w
// 500 instantiations of a static data member whose initializer depends on
// no template parameter and is not constant (spec/ast.md §25.1, WP-5584).
// Whether each one is constant-initialized is decided at its own point of
// instantiation, since a definition between two of them can change the
// answer, so the initializer is evaluated for each: 1000 evaluations, where
// one answer for all took 2. Measures that growth; WP-5712 is to lower it.
// -w: the check for integer overflow evaluates the call once more for each.

constexpr int work(int n) {
  int s = 0;
  for (int i = 0; i < n; ++i) s += i & 3;
  return s;
}
extern int rt;

template <int N> struct X { static int m; };
template <int N> int X<N>::m = work(2000) + rt;

template <class T, T... N> struct Seq {};
template <int... N> int sum(Seq<int, N...>) {
  int *all[] = {&X<N>::m...};
  return *all[1] + *all[sizeof...(N) - 1];
}
int use() { return sum(__make_integer_seq<Seq, int, 500>{}); }
