// [class.copy.assign]/2,4, [class.friend]/1: a class of a module keeps its
// implicit copy assignment operator when the module (M, L) or the importer
// (N, G) befriends its member template `operator=` or the implicit operator
// (WP-6009). `N` is attached to the global module: kiln rejects the importer's
// friend template for a class attached to the module, which clang accepts.
//@ expect: run
//@ std: c++20
//@ module: bta=Inputs/befriended-template-assignment.cppm
//@ stdout: 3 2 2 2 2 2 1 1
import bta;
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
