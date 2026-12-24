// WP-5834: the line of alias:A is the same on both sides of the edit (cert=1), and the type it stands for is not.
// kiln++ --target=x86_64-unknown-linux-gnu -std=c++20 -w -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs [-DFLIP] empty-v-concept.cpp
// and the same with -fclang-compat=19.
// Seen on main a48f1b596 (level 22 and 19 alike):
// without -DFLIP: sizeof(A<D<int>>) is 8
//   keys  key=alias:A@24:25<D<int>> rows=0 unaccounted=0 cert=1
//   keys  key=sat:K@23:27<D<int>> rows=1 unaccounted=0 cert=1
//   keys  key=var-init:empty_v@22:34<D<int>> rows=0 unaccounted=0 cert=1
// with -DFLIP: sizeof(A<D<int>>) is 4
//   keys  key=alias:A@24:25<D<int>> rows=0 unaccounted=0 cert=1
//   keys  key=sat:K@23:27<D<int>> rows=1 unaccounted=0 unsatisfied cert=1
//   keys  key=var-init:empty_v@22:34<D<int>> rows=0 unaccounted=0 cert=1

struct Empty {};
struct Full { int b; };
#ifdef FLIP
template<class T> struct Tr { using type = Empty; };
#else
template<class T> struct Tr { using type = Full; };
#endif
template<class T> struct D : Tr<T>::type { D() = default; D(const D &) = default; };
template<class T> constexpr bool empty_v = __is_empty(T);
template<class V> concept K = !empty_v<V>;
template<class T> using A = int[K<T> ? 2 : 1];
A<D<int>> x;
#ifdef FLIP
static_assert(sizeof(A<D<int>>) == 4);
#else
static_assert(sizeof(A<D<int>>) == 8);
#endif
