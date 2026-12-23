// no other variable: noexcept(W()) directly
#ifndef FLIP
#define FLIP 0
#endif
#ifndef TYPE
#define TYPE T
#endif
struct X { X() noexcept(FLIP); };
template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8 && noexcept(X())); };
using W = Cl<long>;
#ifndef ALONE
constexpr int earlier() { return noexcept(W()) ? 1 : 2; }
#endif
template <class T> constexpr TYPE v = noexcept(W()) ? 1 : 2;
template <int N> struct I { static constexpr int n = N; };
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2 - FLIP);
