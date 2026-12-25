//@ expect: run
//@ std: c++20
// WP-5674: [temp.inst]/7: a static data member template declared as an array
// of unknown bound and used before its definition has the bound of the
// definition, not the length of its initializer list. (g++ 16 rejects the
// `sizeof` and the range-`for`: it keeps `int []`.)
struct M { template<class T> static T a[]; };
int early() { return M::a<int>[0]; }
template<class T> T M::a[3] = {1};
constexpr int bound = sizeof(M::a<int>) / sizeof(int);
int main() {
  int visits = 0;
  for (int &x : M::a<int>) { (void)x; ++visits; }
  if (bound != 3) return 1;
  if (visits != 3) return 2;
  return early() == 1 && M::a<int>[2] == 0 ? 0 : 3;
}
