// initializer: sizeof of an alias template specialization
#ifndef FLIP
#define FLIP 0
#endif
#ifndef TYPE
#define TYPE T
#endif
struct X { X() noexcept(FLIP); };
template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8 && noexcept(X())); };
using W = Cl<long>;
template <bool B> struct Pick { char c[1]; };
template <> struct Pick<false> { char c[2]; };
template <class U> using Al = Pick<noexcept(U())>;
template <class U> constexpr int wv = (int)sizeof(Al<U>);
#ifndef ALONE
constexpr int earlier() { return wv<W>; }
#endif
template <class T> constexpr TYPE v = wv<W>;
template <int N> struct I { static constexpr int n = N; };
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2 - FLIP);
