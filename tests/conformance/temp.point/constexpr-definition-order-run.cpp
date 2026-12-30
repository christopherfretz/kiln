// [temp.point]/7: measured order in kiln, not a portable way to
// detect completeness. An unrelated later overload stays invisible.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19 and 22 return 1 from probe<P>
//@ skip(gcc): g++ 13 and 14 select the later overload in apply
struct P;
template<class T> constexpr int probe() {
  if constexpr (requires { sizeof(T); }) return 2;
  return 1;
}
int read() { return probe<P>(); }
struct P {};
namespace n { struct X {}; constexpr int pick(...) { return 1; } }
template<class T> constexpr int apply(T x) { return pick(x); }
int first() { return apply(n::X{}); }
namespace n { constexpr int pick(X) { return 2; } }
int main() { return read() != 2 || first() != 1; }
