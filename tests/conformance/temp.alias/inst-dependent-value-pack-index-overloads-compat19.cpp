// [expr.prim.pack.index], [temp.over.link]/5: as
// inst-dependent-value-pack-overloads-clang19.cpp, with overloads that differ
// in the element an alias argument selects from a second pack. clang 19
// rejects a pack index in this place; clang 22 prints 12 12 (WP-6382).
//@ expect: run
//@ requires: clang<22
//@ std: c++26
//@ oracle: none
//@ xfail(clang): a pack index in an alias argument over another pack
//@ stdout: 12 12
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
template <int...> struct List {};
struct A { int x; };
template <class T> constexpr T deduced(T t) { return t; }
template <class N, class... T> struct O;
template <int... N, class... T> struct O<List<N...>, T...> {
  template <class... U> static int g(Ct<(deduced(sizeof(V<decltype(T::x)> *)) == 8 && N...[0] == 1), U, char>...) { return 1; }
  template <class... U> static int g(Ct<(deduced(sizeof(V<decltype(T::x)> *)) == 8 && N...[1] == 1), U, char>...) { return 2; }
  template <class... U> static int h(Ct<(__is_same(V<decltype(T::x)>, void) && N...[0] == 1), U, char>...) { return 1; }
  template <class... U> static int h(Ct<(__is_same(V<decltype(T::x)>, void) && N...[1] == 1), U, char>...) { return 2; }
};
int main() {
  using X = O<List<1, 2>, A>;
  printf("%d %d\n", X::g<long *>((long *)0) * 10 + X::g<long *>('a'), X::h<long *>((long *)0) * 10 + X::h<long *>('a'));
}
