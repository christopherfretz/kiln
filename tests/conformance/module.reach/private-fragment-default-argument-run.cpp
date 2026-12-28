// [module.reach]/3, [over.match.viable]/2.3: a default argument or an array bound
// that a module adds in its private module fragment is not reachable from an
// importer: `n::f(0)` calls f(long) and `n::a` keeps its unknown bound; the
// module itself sees both. The default argument of a class member is still used
// in a direct call: B().m(0) is 5, as in clang 22 and 19, which agree on every
// value here; GCC has no private module fragment (WP-5941, WP-6627).
//@ expect: run
//@ std: c++20
//@ module: private_default=Inputs/private-fragment-default-argument.cppm
//@ stdout: importer: 2 0 2 5
//@ stdout: module: 5 3
import private_default;
extern "C" int printf(const char *, ...);
template <class T> int bound(T (&)[]) { return 0; }
template <class T, int N> int bound(T (&)[N]) { return N; }
template <class T> int in_template(T) { return n::f(0); }
int main() {
  printf("importer: %d %d %d %d\n", n::f(0), bound(n::a), in_template(0), B().m(0));
  printf("module: %d %d\n", inside_function(), inside_bound());
}
