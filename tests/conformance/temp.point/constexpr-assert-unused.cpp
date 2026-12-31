// [temp.point]/7: substitution precedes evaluation. The evaluation
// takes the null branch and never needs the completeness check.
//@ expect: run
//@ std: c++23
//@ skip(clang): clang checks the assertion at the earlier reference
struct P;
template<class T> constexpr void bad(T* p) {
  static_assert(sizeof(T) > 0);
  delete p;
}
template<class T> constexpr int f(T* p) {
  if (p) bad<T>(p);
  return 1;
}
constexpr int k = f<P>(nullptr);
struct P {};
int main() { return k != 1; }
