// [temp.res.general]/4, [temp.dep.type]/6: `M<Q>::G` with dependent `Q` is
// a member of an unknown specialization. Written without `typename` in a
// function-style cast it is not a type, although lookup in the primary
// template `M` finds a class template, an alias template or a class there:
// substitution fails and the fallback is chosen. With `typename` and
// arguments, for the current instantiation and for a non-dependent `M<X>` it
// is a type, and a specialization of `M` may declare a function of that name.
//@ expect: run
//@ stdout: 2222222|2222|111|11
#include <cstdio>
struct X {};
template <class T> struct H { constexpr H(T) {} };
template <class O> struct M {
  template <class T> struct G { constexpr G(T) {} };
  template <class T> requires (sizeof(T) == 1) struct R { constexpr R(T) {} };
  template <class T> using A = H<T>;
  struct C { constexpr C(int) {} };
  static constexpr int current() { return (M<O>::G(1), M<O>::template G<int>(1), 1); }
};
template <class Q> auto g(int) -> decltype(M<Q>::G(1), 1) { return 1; }
template <class Q> int g(...) { return 2; }
template <class Q> auto r(int) -> decltype(M<Q>::R('a'), 1) { return 1; }
template <class Q> int r(...) { return 2; }
template <class Q> auto a(int) -> decltype(M<Q>::A(1), 1) { return 1; }
template <class Q> int a(...) { return 2; }
template <class Q> auto c(int) -> decltype(M<Q>::C(1), 1) { return 1; }
template <class Q> int c(...) { return 2; }
template <class Q> auto t(int) -> decltype(M<Q>::template G<int>(1), 1) { return 1; }
template <class Q> int t(...) { return 2; }
template <class Q, int N = ((void)(::M<Q>::G(1)), 1)> int d(int) { return N; }
template <class Q> int d(...) { return 2; }
template <class Q> int q() {
  if constexpr (requires { M<Q>::G(1); }) return 1; else return 2;
}
// The same through a template parameter.
template <class P> auto pg(int) -> decltype(P::G(1), 1) { return 1; }
template <class P> int pg(...) { return 2; }
template <class P> auto pa(int) -> decltype(P::A(1), 1) { return 1; }
template <class P> int pa(...) { return 2; }
template <class P> auto pc(int) -> decltype(P::C(1), 1) { return 1; }
template <class P> int pc(...) { return 2; }
template <class P> auto pt(int) -> decltype(P::template G<int>(1), 1) { return 1; }
template <class P> int pt(...) { return 2; }
template <class Q> auto z(int) -> decltype(typename M<Q>::template G<int>(1), 1) { return 1; }
template <class Q> int z(...) { return 2; }
template <class Q> auto n(int) -> decltype(M<X>::G(Q{}), 1) { return 1; }
template <class Q> int n(...) { return 2; }
// `M<char>` has a function `G` and a function template `R`.
template <> struct M<char> {
  static int G(int) { return 1; }
  template <class T> static int R(T) { return 1; }
};
template <class Q> int f() { return M<Q>::G(1); }
int main() {
  std::printf("%d%d%d%d%d%d%d|", g<X>(0), r<X>(0), a<X>(0), c<X>(0), t<X>(0), d<X>(0), q<X>());
  std::printf("%d%d%d%d|", pg<M<X>>(0), pa<M<X>>(0), pc<M<X>>(0), pt<M<X>>(0));
  std::printf("%d%d%d|", z<X>(0), n<X>(0), M<X>::current());
  std::printf("%d%d\n", f<char>(), g<char>(0));
}
