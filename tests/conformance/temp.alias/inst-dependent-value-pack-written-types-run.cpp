// [temp.variadic]/8: where a type trait over an unexpanded pack is found in
// the types that an alias argument writes. The trait has no value before the
// expansion and is `true` for both elements, so each function gives 11; 22
// would be the value `false` the pattern reads (WP-5845).
//   cast            in the written type of a cast
//   non_type        a template argument that is no type
//   function        below a type form whose parts are not looked at
//   element         the element type of an array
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
template <int N> using Chars = char[N];
template <class T> struct Hold { T t; };
template <class> struct Fs { char c[1]; };
template <> struct Fs<char (*)(char (*)[2])> { char c[2]; };

#define TRAIT __is_same(V<decltype(T::x)>, void)
#define FOLD(name, ...) \
  template <class... T> int name() { int r = 0; return ((r = 10 * r + ov(Ct<(__VA_ARGS__), long, char>(1))), ...); }
FOLD(cast, sizeof(*(Hold<char[TRAIT + 1]> *)0) == 2)
FOLD(non_type, sizeof(Chars<TRAIT + 1>) == 2)
FOLD(function, sizeof(Fs<char (*)(char (*)[TRAIT + 1])>) == 2)
FOLD(element, sizeof(char[2][TRAIT + 1]) == 4)
int main() { printf("%d %d %d %d\n", cast<A, B>(), non_type<A, B>(), function<A, B>(), element<A, B>()); }
