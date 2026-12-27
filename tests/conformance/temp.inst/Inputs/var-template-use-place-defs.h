// The declaring half of var-template-use-place-{pch,module}-run.cpp: `<1x>` is
// used by the importer or includer only, `<2x>` here too, `<3x>` never.
#define SUM(N) (M::m<T<N>>.id + M::i<T<N>>.id + M::b<T<N>>.id + d<T<N>>.id)
#define ARGS(N) (A<&M::m<T<N>>>::f() + A<&M::i<T<N>>>::f() + A<&M::b<T<N>>>::f() + A<&d<T<N>>>::f())
template<class U> int body() { return SUM(11); }
template<class U> int argument() { return ARGS(12); }
template<class U> struct Member { A<&M::m<T<13>>> a; int x = SUM(14); int f() { return a.f() + x; } };
template<class U> int defaulted(int n = SUM(15)) { return n; }
inline int plain_defaulted(int n = SUM(16)) { return n; }
struct Plain { int x = SUM(17); Plain() {} Plain(int) : x(0) {} };
inline auto generic = [](auto) { return SUM(18); };
template<class U> int both() { return SUM(21) + ARGS(22); }
inline int here() { return both<int>(); }
template<class U> int never() { return SUM(31) + ARGS(32); }
template<class U> int discards() { if constexpr (sizeof(U) == 1) return SUM(33) + ARGS(34); else return 0; }
template<class U> struct Unused { A<&M::m<T<35>>> a; int x = SUM(36); };
inline int unused_default(int n = SUM(37)) { return n; }
