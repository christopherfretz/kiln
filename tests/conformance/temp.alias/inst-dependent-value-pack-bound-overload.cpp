// [temp.alias]/3, [temp.deduct.general]/7: as
// inst-dependent-value-pack-bound-signature.cpp, with a second overload. An
// array bound over the pack fails clang's substitution of the first `f` for
// every argument (WP-6040); in kiln it is viable, and `f<A>` calls it:
//   kiln before WP-5845 at 19   crash
//   kiln before WP-5845 at 22   1 9
//   kiln, at 19 and 22          1 9
//   clang 19 and 22             9 9
//@ expect: run
//@ std: c++20
//@ oracle: none
//@ xfail(clang): an array bound over an unexpanded pack is a substitution failure (WP-6040)
//@ stdout: 1 9
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
template <class T> struct Hold { T v; };
struct A { int x; };
struct N {};
int ov(long) { return 1; }
int ov(char) { return 2; }

template <class... T> int f(Ct<sizeof(Hold<char[__is_same(V<decltype(T::x)>, void) + 1]> *) == 8, long, char>... v) { return (ov(v) + ...); }
template <class...> int f(...) { return 9; }

int main() { printf("%d %d\n", f<A>(1), f<N>(1)); }
