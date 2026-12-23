//@ expect: run
//@ std: c++20
// WP-5674: as var-template-late-bound-run.cpp, but before its definition the
// specialization is only named, in an unevaluated operand. g++ 16 accepts
// this form and gives 3 as well.
struct M { template<class T> static T a[]; };
unsigned long early() { return sizeof(M::a<int>[0]); }
template<class T> T M::a[3] = {1};
constexpr int bound = sizeof(M::a<int>) / sizeof(int);
int main() {
  if (bound != 3) return 1;
  return early() == sizeof(int) && M::a<int>[0] == 1 && M::a<int>[2] == 0 ? 0 : 2;
}
