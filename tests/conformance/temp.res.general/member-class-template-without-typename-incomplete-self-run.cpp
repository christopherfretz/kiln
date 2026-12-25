// Pins a limit, WP-6723: `M<decltype(n)>` in the definition of `M` is a
// known class, `M<const int>`, and not complete there, so the declaration of
// `r` is ill-formed; so is the signature of `f` with `M<int>`. kiln has no
// check for that and gives the value that the complete class has.
// When WP-6723 lands, this becomes an `expect: compile-fail` test.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 19 and 22 refuse the incomplete class (WP-6723), as GCC does
struct Z { char c[2]; };
template <class O> struct M {
  static constexpr int n = 1;
  static int m;
  template <class T> requires(sizeof(O) == 4) struct G { int v = sizeof(O) + 40; G(T) {} };
  static inline M<decltype(n)>::G r = Z{};
  template <class X> static constexpr auto f(int) -> decltype(X(), M<decltype(m)>::G(Z{}).v, 0) { return 1; }
  template <class X> static constexpr int f(...) { return 2; }
};
int main() { return M<char>::r.v == 44 && M<char>::f<int>(0) == 1 ? 0 : 1; }
