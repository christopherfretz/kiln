// [temp.dep.constexpr]/2, [temp.over.link]/5: `Bool<ARG>::value` is not
// value-dependent when `ARG` is only instantiation-dependent, so it is a value
// as an alias argument. kiln takes it as value-dependent and keeps the
// expression in the symbol, which does not show the text of the string
// literal: both overloads get one symbol and `g` prints 11, at clang compat 19
// and 22, also before WP-5845 (WP-6604).
//@ expect: run
//@ std: c++20
//@ xfail(kiln): two functions share one symbol (WP-6604)
//@ stdout: 12
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
template <bool B> struct Bool { static constexpr bool value = B; };
struct A { int x; };
#define SIZE sizeof(V<decltype(T::x)> *)
template <class... T> struct O {
  template <class... U> static int g(Ct<Bool<"ab"[SIZE - 8] == 'a'>::value, U, char>...) { return 1; }
  template <class... U> static int g(Ct<Bool<"ca"[SIZE - 8] == 'a'>::value, U, char>...) { return 2; }
};
int main() { printf("%d\n", O<A>::g<long *>((long *)0) * 10 + O<A>::g<long *>('a')); }
