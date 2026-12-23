// structured binding of a variable template specialization
#ifndef FLIP
#define FLIP 0
#endif
#ifndef TYPE
#define TYPE T
#endif
struct X { X() noexcept(FLIP); };
template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8 && noexcept(X())); };
using W = Cl<long>;
struct P { int a, b; };
template <class U> constexpr P w = {noexcept(U()) ? 1 : 2, 0};
const auto &[a, b] = w<W>;
#ifndef ALONE
constexpr int earlier() { return a; }
#endif
template <class T> constexpr TYPE v = a;
template <int N> struct I { static constexpr int n = N; };
template <class T> using R = I<v<T>>;
using r = R<int>;
static_assert(r::n == 2 - FLIP);
