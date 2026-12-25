// [temp.res.general]/4: `M<decltype(sizeof(Q))>::G(x)` without `typename`
// and without a constraint on the member class template `G` is accepted.
// The deduction uses the class with the pattern's argument, `M<Q>`, so the
// type is that of another class, and a specialization without a `G` is not
// seen. The values here are wrong and are to change (WP-6539); clang 19,
// clang 22 and GCC reject the first and take the fallback in the second.
//@ std: c++20
//@ expect: run
//@ skip(clang): pins an answer that is to change (WP-6539)
struct Z { char c[2]; };
template <class O> struct M {
  template <class T> struct G { static constexpr int size = sizeof(O); G(T) {} };
};
template <class O> struct NoG { template <class T> struct G { G(T) {} }; };
template <> struct NoG<decltype(sizeof(0))> {};
template <class Q> int value() { return M<decltype(sizeof(Q))>::G(Z{}).size; }
template <class Q> auto pick(int) -> decltype(NoG<decltype(sizeof(Q))>::G(Z{}), 1) { return 1; }
template <class Q> int pick(...) { return 2; }
int main() { return value<char>() == 1 && pick<char>(0) == 1 ? 0 : 1; }
