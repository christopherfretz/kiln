// the same through a base class D::k
#ifndef FLIP
#define FLIP 0
#endif
#ifndef TYPE
#define TYPE T
#endif
struct X { X() noexcept(FLIP); };
template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8 && noexcept(X())); };
using W = Cl<long>;
template <class U> struct S { static constexpr int k = noexcept(U()) ? 1 : 2; };
struct D : S<W> {};
#ifndef ALONE
constexpr int earlier() { return D::k; }
#endif
template <class T> constexpr TYPE v = D::k;
template <int N> struct I { static constexpr int n = N; };
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2 - FLIP);
