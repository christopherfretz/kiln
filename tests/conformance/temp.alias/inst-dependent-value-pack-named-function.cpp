// [temp.alias]/2, [temp.variadic]/8. Choose tid for each pack element.
// The trait is true for both A and B, so both the alias and the class
// template select long twice. Each call of ov(long) contributes one.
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
