// WP-6056: the line of alias:A is the same on both sides of the edit (cert=1), and the type it stands for is not.
// kiln++ --target=x86_64-unknown-linux-gnu -std=c++20 -w -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs [-DFLIP] named-enum-concept.cpp
// and the same with -fclang-compat=19.
// Seen on main a48f1b596 (level 22 and 19 alike):
// without -DFLIP: sizeof(A<int>) is 8
//   keys  key=alias:A@16:25<int> rows=0 unaccounted=0 cert=1
// with -DFLIP: sizeof(A<int>) is 4
//   keys  key=alias:A@16:25<int> rows=0 unaccounted=0 cert=1

template<class> struct Tr { using type = int; };
#ifdef FLIP
template<> struct Tr<int> { using type = char; };
#endif
enum G : typename Tr<int>::type {};
template<class V> concept K = sizeof(G) == 4;
template<class T> using A = int[K<T> ? 2 : 1];
A<int> x;
#ifdef FLIP
static_assert(sizeof(A<int>) == 4);
#else
static_assert(sizeof(A<int>) == 8);
#endif
