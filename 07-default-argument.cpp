// initializer: member of a partial specialization chosen by a default template argument
#ifndef FLIP
#define FLIP 0
#endif
#ifndef TYPE
#define TYPE T
#endif
struct X { X() noexcept(FLIP); };
template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8 && noexcept(X())); };
using W = Cl<long>;
template <class U, bool = noexcept(U())> struct Da { static constexpr int k = 1; };
template <class U> struct Da<U, false> { static constexpr int k = 2; };
template <class U> constexpr int wv = Da<U>::k;
#ifndef ALONE
constexpr int earlier() { return wv<W>; }
#endif
template <class T> constexpr TYPE v = wv<W>;
template <int N> struct I { static constexpr int n = N; };
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2 - FLIP);
