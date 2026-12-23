// initializer: concept-id NC<U>
#ifndef FLIP
#define FLIP 0
#endif
#ifndef TYPE
#define TYPE T
#endif
struct X { X() noexcept(FLIP); };
using W = X;
template <class U> concept NC = noexcept(U());
template <class U> constexpr int wv = NC<U> ? 1 : 2;
#ifndef ALONE
constexpr int earlier() { return wv<W>; }
#endif
template <class T> constexpr TYPE v = wv<W>;
template <int N> struct I { static constexpr int n = N; };
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2 - FLIP);
