// [temp.alias]/2, [temp.variadic]/8: a pack of alias template-ids handed on
// through an alias with a pack parameter, `La<Arg...>`, has one element per
// element of the pack, also when no element depends on it: `La<F<T>...>` is
// `L<F<T>...>` (WP-6382). clang 19 keeps one element of the first four.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19 drops elements of La<F<T>...>; clang 22 agrees with kiln
//@ stdout: 3 3 3 3
//@ stdout: 3 3 3 3
//@ stdout: 3 3 3
extern "C" int printf(const char *, ...);
template <class...> struct L { static constexpr int n = 0; };
template <class X, class... Y> struct L<X, Y...> { static constexpr int n = 1 + L<Y...>::n; };
template <class... X> using La = L<X...>;
template <class T, class...> using F = long;
template <class> using V = void;
template <class T> using Id = T;
template <class T> struct Hold {};
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
struct B { int x; double y; };
template <class... T> void counts() {
  printf("%d %d %d %d\n", La<F<T>...>::n, La<V<T>...>::n,
         La<Ct<sizeof(V<decltype(T::x)> *) == 8, long, char>...>::n,
         La<Ct<__is_same(V<decltype(T::x)>, void), long, char>...>::n);
  // The same with the outer alias written out.
  printf("%d %d %d %d\n", L<F<T>...>::n, L<V<T>...>::n,
         L<Ct<sizeof(V<decltype(T::x)> *) == 8, long, char>...>::n,
         L<Ct<__is_same(V<decltype(T::x)>, void), long, char>...>::n);
  // The elements depend on the pack.
  printf("%d %d %d\n", La<T...>::n, La<Id<T>...>::n, La<Hold<T>...>::n);
}
int main() { counts<A, B, A>(); }
