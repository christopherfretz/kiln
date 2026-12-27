// [temp.alias]/2, [temp.variadic]/8: an alias argument that calls a function
// template with a type trait over the pack as template argument. At clang
// compat 19 the trait is evaluated in the pattern and is `true`, so `tid` is
// chosen with `true` there, as by clang 19 (WP-6382); at 22 it has no value
// there and each element chooses `tid` (WP-5832). In `f`:
//   kiln before WP-5845 at 19   rejected (it read the unresolved type that
//                               the pattern left in the alias cache)
//   kiln before WP-5832 at 22   4 (WP-6028)
//   kiln, clang 19 and 22       2
// `g` has the class template in place of its alias: kiln gave 4 before.
//@ expect: run
//@ std: c++20
//@ stdout: 2 2
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
template <bool N> constexpr bool tid() { return N; }
struct A { int x; };
struct B { int x; double y; };
int ov(long) { return 1; }
int ov(char) { return 2; }
template <class... T> int f() {
  return (ov(Ct<(sizeof(V<decltype(T::x)> *) != 0 && tid<__is_same(V<decltype(T::x)>, void)>()), long, char>(1)) + ...);
}
template <class... T> int g() {
  return (ov(typename C<(sizeof(V<decltype(T::x)> *) != 0 && tid<__is_same(V<decltype(T::x)>, void)>()), long, char>::type(1)) + ...);
}
int main() { printf("%d %d\n", f<A, B>(), g<A, B>()); }
