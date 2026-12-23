// member of a static data member of class type S<W>::p.a, its initializer calls a constexpr function template
#ifndef FLIP
#define FLIP 0
#endif
#ifndef TYPE
#define TYPE T
#endif
struct X { X() noexcept(FLIP); };
template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8 && noexcept(X())); };
using W = Cl<long>;
template <class U> constexpr int f(U *) { return noexcept(U()) ? 1 : 2; }
struct P { int a; };
template <class U> struct S { static constexpr P p{f((U *)nullptr)}; };
#ifndef ALONE
constexpr int earlier() { return S<W>::p.a; }
#endif
template <class T> constexpr TYPE v = S<W>::p.a;
template <int N> struct I { static constexpr int n = N; };
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2 - FLIP);
