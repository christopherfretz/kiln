// Itanium ABI 5.1.5 (WP-6037). The bound inside sizeof keeps the trait
// expression in kiln's symbol at both levels. The old bound of one no
// longer appears. Clang 19 and 22 encode the value of the alias argument.
// The parameter types and the call agree.
//@ expect: run
//@ std: c++17
//@ oracle: none
//@ xfail(clang): it mangles the value of the argument (WP-6037)
//@ stdout: 0 0 1
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
template <class...> struct L {};
template <class T> struct Hold { T v; };
struct A { int x; };
template <class... T> struct O {
  template <class... U> static int g(L<Ct<sizeof(Hold<char[__is_same(V<decltype(T::x)>, void) + 1]> *) == 8, U, char>...>) { return 1; }
};
extern "C" __attribute__((weak)) int old_bound(L<long>) __asm__("_ZN1OIJ1AEE1gIJlEEEi1LIJDpN1CIXeqstP4HoldIA1_cELi8EET_cE4typeEEE");
extern "C" __attribute__((weak)) int value(L<long>) __asm__("_ZN1OIJ1AEE1gIJlEEEi1LIJDpN1CILb1ET_cE4typeEEE");
extern "C" __attribute__((weak)) int expression(L<long>) __asm__("_ZN1OIJ1AEE1gIJlEEEi1LIJDpN1CIXeqstP4HoldIAplu9__is_samevvELi1E_cELi8EET_cE4typeEEE");
int main() {
  int r = O<A>::g<long>(L<long>{});
  printf("%d %d %d\n", &old_bound != nullptr, &value != nullptr, r);
  return &expression == nullptr;
}
