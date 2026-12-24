// WP-6079: the line of alias:A is the same on both sides of the edit (cert=1), and the type it stands for is not.
// kiln++ --target=x86_64-unknown-linux-gnu -std=c++20 -w -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs [-DFLIP] same-v-written-head.cpp
// and the same with -fclang-compat=19.
// Seen on main a48f1b596 (level 22 and 19 alike):
// without -DFLIP: sizeof(A<P>) is 4
//   keys  key=alias:A@25:25<P> rows=2 unaccounted=0 cert=1
//   keys  key=sat:Same@15:36<P, int> rows=0 unaccounted=0 unsatisfied cert=1
//   keys  key=sat:f@23:23<P> rows=0 unaccounted=0 unsatisfied cert=1
// with -DFLIP: sizeof(A<P>) is 8
//   keys  key=alias:A@25:25<P> rows=2 unaccounted=0 cert=1
//   keys  key=sat:Same@15:36<P, int> rows=0 unaccounted=0 cert=1
//   keys  key=sat:f@23:23<P> rows=0 unaccounted=0 cert=1

template<class T, class U> constexpr bool same_v = __is_same(T, U);
template<class T, class U> concept Same = same_v<T, U>;
struct P {};
#ifdef FLIP
template<> constexpr bool same_v<P, int> = true;
#endif
using One = char (&)[1];
using Two = char (&)[2];
template<class T> T &&DV() noexcept;
template<class V> Two f(V u) requires (Same<V, int>);
One f(...);
template<class T> using A = int[sizeof(f(DV<T>()))];
A<P> x;
#ifdef FLIP
static_assert(sizeof(A<P>) == 8);
#else
static_assert(sizeof(A<P>) == 4);
#endif
