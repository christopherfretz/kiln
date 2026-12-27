// [temp.nondep]/1, [namespace.udecl]: what a template gets through a
// block-scope using-declaration whose qualifier is not dependent, for each
// kind of entity, with declarations that follow the template: a
// specialization of the bound variable template is used, a later overload is
// not (WP-6501).
//@ expect: run
//@ stdout: 9 1 1 1 1 1 6 7 3 8 1 2
extern "C" int printf(const char *, ...);
namespace d {
template <class T> constexpr int vt = 1;
constexpr int g(long) { return 1; }
constexpr int c(long) { return 1; }
int o(long) { return 1; }
struct K;
enum E : int;
enum class S { a = 3 };
}
template <class T> int spec(T) { using d::vt; return vt<T>; }
template <class T> struct M { int m(T t) { using d::g; return g(t); } };
template <class T> constexpr int ce(T t) { using d::c; return c(t); }
constexpr int k0 = ce(1);
template <int (*F)(long)> int through() { return F(1); }
template <class T> int argument(T) { using d::o; return through<&o>(); }
template <class T> int completed(T) { using d::K; return T::template get<K>(); }
template <class T> int enumeration(T t) { using d::E; return static_cast<int>(E(t)); }
template <class T> int enumerators(T) { using enum d::S; return static_cast<int>(a); }
template <class T> int inner(T t) {
  using d::g;
  int r = g(t);
  { int g = 7; r += g; }
  return r;
}
int o(int) { return 5; }
template <class T> int hidden(T t) { using d::o; return o(t); }
template <class T> int unhidden(T t) { using d::o; { using ::o; return o(t) - 3; } }
namespace d {
template <> constexpr int vt<int> = 9;
constexpr int g(int) { return 2; }
constexpr int c(int) { return 2; }
int o(int) { return 2; }
struct K { int v = 6; };
enum E : int { z = 7 };
}
struct G { template <class U> static int get() { return U().v; } };
static_assert(ce(1L) == 1);
int main() {
  printf("%d %d %d %d %d %d %d %d %d %d %d %d\n", spec(1), spec(1L), M<int>().m(1), k0, ce(1),
         argument(1), completed(G()), enumeration(7), enumerators(1), inner(1), hidden(1),
         unhidden(1));
}
