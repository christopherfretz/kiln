// [class.copy.assign]/2,4, [class.friend]/1: a class of a precompiled header
// keeps its implicit copy assignment operator when the header (M, L) or the
// file that uses it (N, G) befriends its member template `operator=` or the
// implicit operator (WP-6009).
//@ expect: run
//@ std: c++20
//@ pch: Inputs/befriended-template-assignment.h
//@ stdout: 3 2 2 2 2 2 1 1
extern "C" int printf(const char *, ...);
struct ZN { template<class U> friend N& N::operator=(const U&); };
class ZG { friend constexpr G& G::operator=(const G&) noexcept; };
template<class T> int copy() { T a{1}; const T b{2}; a = b; return a.k; }
int main() {
  M a{1};
  const M b{2};
  assign(a, b);
  printf("%d %d %d %d %d %d %d %d\n", size_m, a.k, copy<M>(), copy<L>(), copy<N>(), copy<G>(),
         __is_trivially_copyable(M), __is_trivially_copyable(N));
}
