// Mangling differential (WP-6030): a constant argument of a concept mangles
// as it is written (`2 - 1`, `k`), not as the value it compares as.
constexpr int k = 1;
enum U { ua, ub };
template <class X> constexpr int size() { return sizeof(X); }
template <class T, int N> concept S = sizeof(T) >= N;
template <class T, auto N> concept A = sizeof(T) >= N;
template <S<1> T> void f1(T) {}
template <class T> requires S<T, 2 - 1> void f2(T) {}
template <class T> void f3(T) requires S<T, k> {}
template <S<size<char>()> T> void f4(T) {}
void f5(S<2 - 1> auto) {}
template <class T> S<k> auto f6(T t) { return t; }
template <A<1L> T> void f7(T) {}
template <class T> requires S<T, ub> void f8(T);
template <class T> requires S<T, ub> void f8(T) {}
void use() { f1(0); f2(0); f3(0); f4(0); f5(0); f6(0); f7(0); f8(0); }

// Placeholder types: a return type is part of a template's name, so
// `1` and `2 - 1` name two templates there.
template <class T> S<1> auto g1(T t) { return t; }
template <class T> S<2 - 1> auto g2(T t) { return t; }
template <class T> S<(1)> auto g3(T t) { return t; }
template <class T> S<size<char>()> auto g4(T t) { return t; }
template <class T> S<ub> auto g5(T t) { return t; }
template <class T> auto g6(T t) -> S<1L> auto { return t; }
template <class T> S<true> decltype(auto) g7(T t) { return t; }
struct M {
  template <class T> S<2 - 1> auto g(T t) { return t; }
  template <class T> S<k> auto h(T t);
};
template <class T> S<k> auto M::h(T t) { return t; }
template <S<2 - 1> auto V> void g8() {}
template <S<size<char>()> auto... V> void g9() {}
template <S<1> auto V> struct N { void m() {} };
// Declared twice with one spelling, and once with another.
template <class T> S<1> auto twice(T t);
template <class T> S<1> auto twice(T t) { return t; }
template <class T> S<2 - 1> auto twice(T t, int = 0) { return t; }
void use_placeholders() {
  g1(0); g2(0); g3(0); g4(0); g5(0); g6(0); g7(0); M().g(0); M().h(0); g8<1>(); g9<1, 2>();
  N<1>().m(); twice(0, 0);
}
