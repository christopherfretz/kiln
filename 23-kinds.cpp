// the kinds of variable: static data member (A), const T & (B), partial specialization (C); and a concept as the reader (D)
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
#ifndef ALONE
constexpr int earlier() { return wv<W>; }
#endif
template <int N> struct I { static constexpr int n = N; };
template <class T> struct M { static constexpr T v = wv<W>; };
template <class T> constexpr const T &c = wv<W>;
template <class T> constexpr int pv = 0; template <class T> constexpr T pv<T *> = wv<W>;
template <class T> constexpr T v = wv<W>;
template <class T> using A = I<M<T>::v>; template <class T> using B = I<c<T>>; template <class T> using C = I<pv<T>>;
template <class T> concept D = v<T> == 2;
using a = A<int>; using b = B<int>; using cc = C<int *>; constexpr bool d = D<int>;
static_assert(a::n == 2 - FLIP && b::n == 2 - FLIP && cc::n == 2 - FLIP && d == !FLIP);
