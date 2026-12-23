// static member of a nested class S<W>::In::k
#ifndef FLIP
#define FLIP 0
#endif
#ifndef TYPE
#define TYPE T
#endif
struct X { X() noexcept(FLIP); };
template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8 && noexcept(X())); };
using W = Cl<long>;
template <class U> struct S { struct In { static constexpr int k = noexcept(U()) ? 1 : 2; }; };
#ifndef ALONE
constexpr int earlier() { return S<W>::In::k; }
#endif
template <class T> constexpr TYPE v = S<W>::In::k;
template <int N> struct I { static constexpr int n = N; };
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2 - FLIP);
