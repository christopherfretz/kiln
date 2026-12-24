// Mangling differential (WP-6030): a constant argument of a concept mangles
// as it is written (`2 - 1`, `k`), not as the value it compares as; a
// template declared twice takes the spelling of its definition.
constexpr int k = 1;
template <class T, int N> concept S = sizeof(T) >= N;
template <class T, auto N> concept A = sizeof(T) >= N;
template <S<1> T> void f1(T) {}
template <class T> requires S<T, 2 - 1> void f2(T) {}
template <class T> void f3(T) requires S<T, k> {}
template <S<sizeof(int)> T> void f4(T) {}
void f5(S<2 - 1> auto) {}
template <class T> S<k> auto f6(T t) { return t; }
template <A<1L> T> void f7(T) {}
template <class T> requires S<T, 2 - 1> void f8(T);
template <class T> requires S<T, 1> void f8(T) {}
void use() { f1(0); f2(0); f3(0); f4(0); f5(0); f6(0); f7(0); f8(0); }
