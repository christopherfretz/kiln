// WP-5730 pins the present answer: through an alias template, a written
// guide with an atomic constraint that the enclosing argument makes invalid
// is no candidate (232, as g++), where an implicit guide stays one and gives
// 221. Without the alias template the written guide gives 221.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang substitutes the enclosing argument when it forms the alias template's guide, "no member named 'nope' in 'Y'"
struct Y { static constexpr bool v = true; };
struct Z { static constexpr bool v = false; };
template <class O> struct M {
  template <class T> struct G { G(...) {} };
  template <class T> requires(O::nope || T::v) G(T, O) -> G<T>;
  template <class T> using A = G<T>;
};
template <class T, class O>
auto a(int) -> decltype(typename M<O>::A(T{}, O{}), 1) { return 1; }
template <class T, class O> int a(long) { return 2; }
template <class T, class O>
auto g(int) -> decltype(typename M<O>::G(T{}, O{}), 1) { return 1; }
template <class T, class O> int g(long) { return 2; }
int main() {
  int alias = a<Z, Y>(0) * 100 + a<Y, Z>(0) * 10 + a<Y, Y>(0) + a<Z, Z>(0) * 5;
  int plain = g<Z, Y>(0) * 100 + g<Y, Z>(0) * 10 + g<Y, Y>(0) + g<Z, Z>(0) * 5;
  return alias == 232 && plain == 221 ? 0 : 1;
}
