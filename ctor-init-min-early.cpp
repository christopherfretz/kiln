struct X { X(); };
#ifdef FLIP
template <class V> struct Cl { Cl() noexcept; };
#else
template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8 && noexcept(X())); };
#endif
using W = Cl<long>;
int early[noexcept(W()) ? 1 : 2];
template <int N> struct I { static constexpr int n = N; };
template <class V> struct Z { V i; constexpr Z() : i(noexcept(W()) ? 1 : 2) {} };
template <class T> using R = I<Z<int>().i>;
R<int> r;
#ifdef VAL
extern "C" int printf(const char *, ...);
int main() { printf("%d\n", R<int>::n); }
#endif
