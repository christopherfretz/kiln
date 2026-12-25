// [temp.deduct.general]/7, spec/ast.md §5.8 "Position" (WP-6073): the use
// of a default argument in a call that depends on a template parameter
// leaves out elements that have no initializer. That is a substitution
// failure, as in clang. GCC 16.1 finds no failure: true, true and 1
// (docs/status/deviations.md).
//@ expect: run
//@ std: c++20
extern "C" int printf(const char *, ...);
constexpr int line(int l = __builtin_LINE()) { return l; }
struct None { int v; constexpr None(int a) : v(a) {} };
constexpr int first(int i, None *p = new None[line() < 1000 ? 2 : 4]{{1}, {2}}) {
  int r = p[i].v;
  delete[] p;
  return r;
}
// Written before line 1000 the call leaves nothing out.
template <class T> concept Full = requires(T t) { first(t); };
static_assert(Full<int>);
#line 1500
template <class T> concept Usable = requires(T t) { first(t); };
template <class T> bool body() { return requires(T t) { first(t); }; }
template <class T> auto result(T t) -> decltype(first(t)) { return 1; }
int result(...) { return 2; }
int main() {
  int bad = Usable<int> + 2 * body<int>() + 4 * (result(1) != 2);
  if (bad)
    printf("bad %d\n", bad);
  return bad;
}
