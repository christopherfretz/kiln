// Itanium ABI 5.1.5, row 4 of 4 of WP-6037: an alias argument over a pack
// with a type trait in an array bound below `sizeof`, at clang compat 22. The symbol
// of `g` has the expression:
//   kiln at 22:             ...DpN1CIXeqstP4HoldIAplu9__is_samevvELi1E_cELi8EET_cE4typeEEE
//   kiln at 22 before the trait lost its value in the pattern (WP-5832):
//                           ...DpN1CIXeqstP4HoldIA1_cELi8EET_cE4typeEEE
//   clang 19 and 22,
//   kiln at 19:             ...DpN1CILb1ET_cE4typeEEE
// The symbol at 22 is not clang's (WP-6037); the parameter types and the call
// are right. For level 19 see
// inst-dependent-value-pack-symbols-ir-clang19.cpp (WP-6382).
//@ expect: run
//@ requires: clang>=22
//@ std: c++17
//@ oracle: none
//@ xfail(clang): it mangles the value of the argument (WP-6037)
//@ stdout: 1 0 1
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
extern "C" __attribute__((weak)) int expression(L<long>) __asm__("_ZN1OIJ1AEE1gIJlEEEi1LIJDpN1CIXeqstP4HoldIAplu9__is_samevvELi1E_cELi8EET_cE4typeEEE");
extern "C" __attribute__((weak)) int value(L<long>) __asm__("_ZN1OIJ1AEE1gIJlEEEi1LIJDpN1CILb1ET_cE4typeEEE");
int main() {
  int r = O<A>::g<long>(L<long>{});
  printf("%d %d %d\n", &expression != nullptr, &value != nullptr, r);
}
