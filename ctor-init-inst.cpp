// kiln++ -std=c++20 -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs -DBODY=<n> g.cpp
struct X { X(); };
#ifdef FLIP
template <class V> struct Cl { Cl() noexcept; };
#else
template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8 && noexcept(X())); };
#endif
using W = Cl<long>;
template <int N> struct I { static constexpr int n = N; };
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
template <class U> struct S { static constexpr int k = noexcept(U()) ? 1 : 2; };
template <class U> concept C = noexcept(U());
constexpr int h() { return noexcept(W()) ? 1 : 2; }
template <class U> constexpr int ht() { return noexcept(U()) ? 1 : 2; }
#if BODY == 1
template <class V> struct Z { V i; constexpr Z() : i(wv<W>) {} };
#elif BODY == 2
template <class V> struct Z { V i; constexpr Z() : i(S<W>::k) {} };
#elif BODY == 3
template <class V> struct Z { V i; constexpr Z() : i(h()) {} };
#elif BODY == 4
template <class V> struct Z { V i; constexpr Z() : i(ht<W>()) {} };
#elif BODY == 5
template <class V> struct Z { V i; constexpr Z() : i(noexcept(W()) ? 1 : 2) {} };
#elif BODY == 6
template <class V> struct Z { V i; constexpr Z() : i(C<W> ? 1 : 2) {} };
#elif BODY == 7
template <class V> struct Z { V i; constexpr Z() { i = wv<W>; } };
#elif BODY == 8
template <class V> struct Z { int i; constexpr Z() : i(wv<W>) {} };
#elif BODY == 9
template <class V> struct Z { V i; constexpr Z() : i{wv<W>} {} };
#elif BODY == 10
template <class V> struct Z { V i = wv<W>; };
#elif BODY == 11
template <class V> struct B { V i; constexpr B(int j) : i(j) {} }; template <class V> struct Z : B<V> { constexpr Z() : B<V>(wv<W>) {} };
#elif BODY == 12
struct Z0 { int i; template <class V> constexpr Z0(V) : i(wv<W>) {} }; template <class V> struct Z : Z0 { constexpr Z() : Z0(0) {} };
#elif BODY == 13
template <class V> struct Z { V i; constexpr Z() : i(wv<Cl<V>>) {} };
#elif BODY == 14
template <class V> struct Z { int i = m(); static constexpr V m() { return wv<W>; } };
#elif BODY == 15
template <class V> constexpr V f() { return wv<W>; } template <class V> struct Z { int i = f<V>(); };
#elif BODY == 16
template <class V> struct Z { V i; constexpr Z(); }; template <class V> constexpr Z<V>::Z() : i(wv<W>) {}
#endif
#ifndef A
#define A int
#endif
#ifdef INST
constexpr int inst = Z<A>().i;
#endif
template <class T> using R = I<Z<A>().i>;
R<int> r;
#ifdef FLIP
static_assert(R<int>::n == 1);
#else
static_assert(R<int>::n == 2);
#endif
