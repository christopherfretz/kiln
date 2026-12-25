// The template of inst-dependent-value-pack-mixed-link-run-clang19.cpp.
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
constexpr unsigned long pointer_size = 8;
constexpr int at(const char *p, unsigned long n) { return p[n - 8]; }
template <class T> constexpr T deduced(T t) { return t; }
#define SIZE sizeof(V<decltype(T::x)> *)
#define CONSTANT (SIZE == pointer_size)
#define FIRST (at("ab", SIZE) == 'a')
#define SECOND (at("ca", SIZE) == 'a')
#define TRAIT (!__is_same(V<decltype(T::x)>, int) && deduced(SIZE) == 8)
template <class... T> struct O {
  template <class... U> static int constant(Ct<CONSTANT, U, char>...);
  template <class... U> static int string(Ct<FIRST, U, char>...);
  template <class... U> static int string(Ct<SECOND, U, char>...);
  template <class... U> static int trait(Ct<TRAIT, U, char>...);
};
