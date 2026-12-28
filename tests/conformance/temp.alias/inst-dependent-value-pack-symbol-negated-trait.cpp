// Itanium ABI 5.1.5 (WP-6037). Kiln keeps the negated trait in the
// symbol at both levels, as it already did before WP-5845. Clang 22
// and 19 encode the value of the alias argument. The parameter types
// and the call agree.
//@ expect: run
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
struct A { int x; };
template <class... T> struct O {
  template <class... U> static int g(L<Ct<!__is_same(V<decltype(T::x)>, int), U, char>...>) { return 1; }
};
extern "C" __attribute__((weak)) int expression(L<long>) __asm__("_ZN1OIJ1AEE1gIJlEEEi1LIJDpN1CIXntu9__is_sameviEET_cE4typeEEE");
extern "C" __attribute__((weak)) int value(L<long>) __asm__("_ZN1OIJ1AEE1gIJlEEEi1LIJDpN1CILb1ET_cE4typeEEE");
int main() {
  int r = O<A>::g<long>(L<long>{});
  printf("%d %d %d\n", &expression != nullptr, &value != nullptr, r);
}
