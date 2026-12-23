// element of a variable template specialization w<W>[0], its initializer calls a constexpr function template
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
template <class U> constexpr int w[1] = {f((U *)nullptr)};
#ifndef ALONE
constexpr int earlier() { return w<W>[0]; }
#endif
template <class T> constexpr TYPE v = w<W>[0];
template <int N> struct I { static constexpr int n = N; };
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2 - FLIP);
