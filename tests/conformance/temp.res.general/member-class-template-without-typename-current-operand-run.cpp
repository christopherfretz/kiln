// [temp.type]/4, CWG2064: `decltype` of an operand that is not type-dependent
// is no dependent type, so `M<decltype(F::n)>::G(x)` needs no `typename`
// ([temp.res.general]/4), as `M<decltype(n)>::G(x)`. With a member of
// dependent type or of a dependent base it does.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 19 and 22 accept only `decltype(n)` of these; GCC accepts all
struct Z { char c[2]; };
template <class O> struct M {
  template <class T> requires(sizeof(T) == 2) struct G { int v = 100 + sizeof(O); G(T) {} };
};
template <class T> struct B { static constexpr int in_base = 1; };
template <class Q> struct F : B<Q> {
  static constexpr int n = 1;
  static constexpr Q d = 1;
  static int m;
  static int plain() { return M<decltype(n)>::G(Z{}).v; }
  static int qualified() { return M<decltype(F::n)>::G(Z{}).v; }
  static int arguments() { return M<decltype(F<Q>::n)>::G(Z{}).v; }
  static int variable() { return M<decltype(m)>::G(Z{}).v + M<decltype(F::m)>::G(Z{}).v; }
  static int size() { return M<decltype(sizeof(m))>::G(Z{}).v; }
  static constexpr bool variable_ok = requires { M<decltype(m)>::G(Z{}); };
  static constexpr bool size_ok = requires { M<decltype(sizeof(m))>::G(Z{}); };
  static constexpr bool plain_ok = requires { M<decltype(n)>::G(Z{}); };
  static constexpr bool qualified_ok = requires { M<decltype(F::n)>::G(Z{}); };
  static constexpr bool other = requires { M<decltype(F<Q *>::n)>::G(Z{}); };
  static constexpr bool dependent_type = requires { M<decltype(F::d)>::G(Z{}); };
  static constexpr bool base = requires { M<decltype(F::in_base)>::G(Z{}); };
};
template <class Q> struct Overload {
  static constexpr int n = 1;
  template <class X> static constexpr auto f(int) -> decltype(X(), M<decltype(Overload::n)>::G(Z{}).v, 0) { return 1; }
  template <class X> static constexpr int f(...) { return 2; }
  template <class X> static constexpr auto g(int) -> decltype(X(), M<decltype(n)>::G(Z{}).v, 0) { return 1; }
  template <class X> static constexpr int g(...) { return 2; }
};
static_assert(F<char>::plain_ok && F<char>::qualified_ok);
static_assert(F<char>::variable_ok && F<char>::size_ok);
static_assert(!F<char>::other && !F<char>::dependent_type && !F<char>::base);
static_assert(Overload<char>::f<int>(0) == 1 && Overload<char>::g<int>(0) == 1);
int main() {
  using T = F<char>;
  if (T::variable() != 208 || T::size() != 100 + sizeof(sizeof(0))) return 2;
  return T::plain() == 104 && T::qualified() == 104 && T::arguments() == 104 ? 0 : 1;
}
