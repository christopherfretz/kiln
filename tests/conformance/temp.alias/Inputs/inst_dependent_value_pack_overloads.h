// The templates of inst-dependent-value-pack-overloads-clang19.cpp and of
// inst-dependent-value-pack-overloads-compat22.cpp, which defines
// COMPLEX_IN_CLASS to leave out `Complex::outside`.
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
template <class T> constexpr T deduced(T t) { return t; }
constexpr int at(const char *p, unsigned long n) { return p[n - 8]; }
constexpr int operator""_a(const char *p, unsigned long) { return p[0] == 'a'; }
#define SIZE sizeof(V<decltype(T::x)> *)
#define OVERLOADS(name, first, second) \
  template <class... T> struct name { \
    template <class... U> static int in_class(Ct<(first), U, char>...) { return 1; } \
    template <class... U> static int in_class(Ct<(second), U, char>...) { return 2; } \
    template <class... U> static int outside(Ct<(first), U, char>...); \
    template <class... U> static int outside(Ct<(second), U, char>...); \
  }; \
  template <class... T> template <class... U> int name<T...>::outside(Ct<(first), U, char>...) { return 1; } \
  template <class... T> template <class... U> int name<T...>::outside(Ct<(second), U, char>...) { return 2; }
OVERLOADS(StringSubscript, "ab"[SIZE - 8] == 'a', "ca"[SIZE - 8] == 'a')
OVERLOADS(StringArgument, at("ab", SIZE) == 'a', at("ca", SIZE) == 'a')
OVERLOADS(LiteralOperator, "ab"_a + SIZE == 9, "ca"_a + SIZE == 9)
OVERLOADS(TwoLiterals, at("ab", SIZE) + "ab"_a == 'b', at("ab", SIZE) + "ca"_a == 'b')
#ifdef COMPLEX_IN_CLASS
template <class... T> struct Complex {
  template <class... U> static int in_class(Ct<(__real__(deduced(SIZE) * (1.0 + 0.0i)) == 8), U, char>...) { return 1; }
  template <class... U> static int in_class(Ct<(__imag__(deduced(SIZE) * (1.0 + 0.0i)) == 8), U, char>...) { return 2; }
};
#else
OVERLOADS(Complex, __real__(deduced(SIZE) * (1.0 + 0.0i)) == 8, __imag__(deduced(SIZE) * (1.0 + 0.0i)) == 8)
#endif
OVERLOADS(TraitAndString, __is_same(V<decltype(T::x)>, void) && "ab"[0] == 'a', __is_same(V<decltype(T::x)>, void) && "ca"[0] == 'a')
