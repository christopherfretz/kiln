// reference variable template w<W>
#ifndef FLIP
#define FLIP 0
#endif
#ifndef TYPE
#define TYPE T
#endif
struct X { X() noexcept(FLIP); };
template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8 && noexcept(X())); };
using W = Cl<long>;
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
template <class U> constexpr const int &w = wv<U>;
#ifndef ALONE
constexpr int earlier() { return w<W>; }
#endif
template <class T> constexpr TYPE v = w<W>;
template <int N> struct I { static constexpr int n = N; };
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2 - FLIP);
