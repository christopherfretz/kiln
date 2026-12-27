// [temp.alias], [temp.variadic]: the array bound is the size of a pointer
// in both expressions. Clang 19 and 22 choose the fallback only in the
// expansion of the alias template-id (WP-6382).
//@ expect: run
//@ std: c++20
//@ oracle: none
//@ skip(clang): clang chooses the fallback for the array trait in the alias argument
//@ stdout: 1 1
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
template <class... T> int o(Ct<__is_same(char[sizeof(V<decltype(T::x)> *)], char[sizeof(void *)]), long *, char *>...) { return 1; }
template <class... T> int o(...) { return 2; }
template <class... T> int v() { return (0 + ... + (__is_same(char[sizeof(V<decltype(T::x)> *)], char[sizeof(void *)]) ? 1 : 2)); }
int main() { printf("%d %d\n", o<A>((long *)0), v<A>()); }
