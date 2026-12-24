// [temp.alias]/2, [temp.variadic]/8: an alias argument that calls a function
// template with a template argument over a pack. `tid<TRAIT>` is chosen in the
// pattern, where the trait reads the placeholder `false`, and is not chosen
// again for the elements (WP-6028); the trait is `true` for both. The first
// operand has the value `true` after the expansion, so the whole argument is
// the ordinary value `false`. In `f`:
//   kiln before WP-5845 at 19   rejected (it read the unresolved type that
//                               the pattern left in the alias cache)
//   kiln before WP-5845 at 22   4
//   kiln, at 19 and 22          4
//   clang 19 and 22             2
// `g` has the class template in place of its alias: kiln gave 4 before too.
//@ expect: run
//@ std: c++20
//@ oracle: none
//@ xfail(clang): the function is chosen for each element there (WP-6028)
//@ stdout: 4 4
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
