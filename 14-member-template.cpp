// static data member template S<W>::t<W>
#ifndef FLIP
#define FLIP 0
#endif
#ifndef TYPE
#define TYPE T
#endif
struct X { X() noexcept(FLIP); };
template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8 && noexcept(X())); };
using W = Cl<long>;
template <class U> struct S { template <class V> static constexpr int t = noexcept(V()) ? 1 : 2; };
#ifndef ALONE
constexpr int earlier() { return S<W>::t<W>; }
#endif
template <class T> constexpr TYPE v = S<W>::t<W>;
template <int N> struct I { static constexpr int n = N; };
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2 - FLIP);
