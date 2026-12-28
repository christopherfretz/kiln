// An evaluation that reaches the depth limit leaves no verdict at the declaration and is made
// again at the end of the unit: the variable is dynamic there too. Below the limit it is constant.
constexpr int f(int n) { return n ? f(n - 1) + 1 : 0; }
int below = f(400);
int above = f(600);
static int internal = f(600);
inline int inl = f(600);
int fallback = __builtin_is_constant_evaluated() ? f(600) : 6;
template <int N> struct Chain : Chain<N - 1> {
  long m = N;
  constexpr long sum() const { return m + Chain<N - 1>::sum(); }
};
template <> struct Chain<0> {
  long m = 0;
  constexpr long sum() const { return m; }
};
Chain<3> short_chain;
Chain<600> long_chain;
struct S {
  static const int member;
};
const int S::member = f(600);
int *local() {
  static int l = f(600);
  return &l;
}
int main() {
  int ok = below == 400 && above == 600 && internal == 600 && inl == 600 && fallback == 6;
  ok &= short_chain.sum() == 6 && long_chain.m == 600 && S::member == 600 && *local() == 600;
  return ok ? 7 : 1;
}
