// [expr.const] (WP-5584): binding a reference at the end of an empty
// allocation disqualifies the first overload at level 22. At level 19 it
// remains viable, but neither level folds the call for __builtin_constant_p.
//@ expect: run
//@ std: c++20
extern "C" int printf(const char *, ...);
constexpr int f(int n) {
  int *p = new int[n];
  const int &r = p[n];
  delete[] p;
  return 1;
}
template <int> struct X {};
template <int N> int pick(X<f(N)> *) { return 1; }
template <int N> int pick(...) { return 2; }
int a = __builtin_constant_p(f(0)) ? 10 : 20;
int main() {
  int selected = pick<0>(nullptr);
  printf("%d %d\n", selected, a);
  return selected != (__clang_major__ >= 22 ? 2 : 1) || a != 20;
}
