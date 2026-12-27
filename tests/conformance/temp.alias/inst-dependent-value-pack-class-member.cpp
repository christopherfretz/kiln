// [temp.alias]/2, [temp.variadic]/8: an alias argument in a pattern over the
// pack `T` that names a member of a class template specialization with an array
// bound over the pack in its arguments. At clang compat 19 the type trait in
// the bound is evaluated in the pattern and is `true` (WP-6382); at 22 it has
// no value there and each element chooses the specialization (WP-5832).
//   kiln before at 19 (before WP-5845) and 22    crash, 22 22 22 22 (WP-6347)
//   kiln, clang 19 and 22                        11 11 11 11
//@ expect: run
//@ std: c++20
//@ stdout: 11 11 11 11
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
struct B { int x; char p[20]; };
int ov(long) { return 1; }
int ov(char) { return 2; }
template <class X> struct Size {
  using type = X;
  static constexpr bool two = sizeof(X) == 2;
  enum { is_two = sizeof(X) == 2 };
  static constexpr bool f() { return sizeof(X) == 2; }
};
#define SIZE (sizeof(V<decltype(T::x)> *) != 0)
#define BOUND char[__is_same(V<decltype(T::x)>, void) + 1]
#define FOLD(name, ...) \
  template <class... T> int name() { int r = 0; return ((r = 10 * r + ov(Ct<(__VA_ARGS__), long, char>(1))), ...); }
FOLD(variable, SIZE && Size<BOUND>::two)
FOLD(enumerator, SIZE && Size<BOUND>::is_two)
FOLD(function, SIZE && Size<BOUND>::f())
FOLD(member_type, SIZE && sizeof(typename Size<BOUND>::type) == 2)
int main() { printf("%d %d %d %d\n", variable<A, B>(), enumerator<A, B>(), function<A, B>(), member_type<A, B>()); }
