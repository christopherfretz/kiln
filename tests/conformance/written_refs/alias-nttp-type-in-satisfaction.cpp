// WP-4556. An alias parameter type can perform lookup before the alias RHS.
//@ std: c++20
//@ written-refs: alias-nttp-type-in-satisfaction.refs
//@ args: -fkiln-written-ref-keys

template<int N> struct W {};
template<class A> constexpr int wv = -1;
template<int N> constexpr int wv<W<N>> = N;
template<class T> T mk();
long g(...);
#ifndef HIDE_OVERLOAD
int g(int);
#endif

template<class T, decltype(g(mk<T>())) N = 0> using AD = W<sizeof(N)>;
template<class T> concept KAD = wv<AD<T>> == sizeof(int);
template<class T> concept KADx = wv<AD<T, 0>> == sizeof(int);
template<class T> using Plain = W<sizeof(T)>;
template<class T> concept Control = wv<Plain<T>> == sizeof(int);

#ifndef HIDE_OVERLOAD
static_assert(KAD<int> && KADx<int>);
#else
static_assert(!KAD<int> && !KADx<int>);
#endif
static_assert(Control<int>);
