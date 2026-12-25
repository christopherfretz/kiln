// Itanium ABI 5.1.5, row 1 of 4 of WP-6037: an alias argument over a pack
// that names a variable template specialization, at clang compat 22. The symbol
// of `g` has the expression:
//   kiln at 22:             ...DpN1CIL_Z4sameIvvEET_cE4typeEEE
//   clang 19 and 22,
//   kiln at 19:             ...DpN1CILb1ET_cE4typeEEE
// The parameter types and the call are right. For level 19 see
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
template <class X, class Y> constexpr bool same = false;
template <class X> constexpr bool same<X, X> = true;
template <class...> struct L {};
struct A { int x; };
template <class... T> struct O {
  template <class... U> static int g(L<Ct<same<V<decltype(T::x)>, void>, U, char>...>) { return 1; }
};
extern "C" __attribute__((weak)) int expression(L<long>) __asm__("_ZN1OIJ1AEE1gIJlEEEi1LIJDpN1CIL_Z4sameIvvEET_cE4typeEEE");
extern "C" __attribute__((weak)) int value(L<long>) __asm__("_ZN1OIJ1AEE1gIJlEEEi1LIJDpN1CILb1ET_cE4typeEEE");
int main() {
  int r = O<A>::g<long>(L<long>{});
  printf("%d %d %d\n", &expression != nullptr, &value != nullptr, r);
}
