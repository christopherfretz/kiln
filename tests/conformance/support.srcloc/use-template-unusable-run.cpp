// [expr.new]/9, [dcl.init.aggr]/5, [temp.inst], spec/ast.md §5.8
// "Position" (WP-6073): use-array-new-unusable-run.cpp for initializers
// that are instantiated. The list has a value for each element, so the
// default constructor may be private, deleted, explicit or missing; a use
// with another bound builds and destroys as many elements as it says.
//@ expect: run
//@ std: c++20
//@ stdout: Private 12 12 12 12
//@ stdout: Deleted 12 12 12 12
//@ stdout: Explicit 12 12 12 12
//@ stdout: Missing 12 12 12 12
//@ stdout: more 1200 4 4
//@ stdout: more argument 1200 4 4
//@ stdout: fewer 12 2 2
extern "C" int printf(const char *, ...);
constexpr int line(int l = __builtin_LINE()) { return l; }
class Private { constexpr Private() : v(9) {} public: int v; constexpr Private(int x) : v(x) {} };
struct Deleted { int v; constexpr Deleted(int x) : v(x) {} Deleted() = delete; };
struct Explicit { int v; constexpr Explicit(int x) : v(x) {} explicit constexpr Explicit() : v(9) {} };
struct Missing { int v; constexpr Missing(int x) : v(x) {} };
template <class T> constexpr int sum(T *p) { int r = p[0].v * 10 + p[1].v; delete[] p; return r; }
template <class T> struct Uses {
  int list = sum(new T[line() < 1000 ? 2 : 2]{1, 2});
  static int member(int n = sum(new T[line() < 1000 ? 2 : 2]{1, 2})) { return n; }
};
template <class T> int argument(const T *, int n = sum(new T[line() < 1000 ? 2 : 2]{1, 2})) { return n; }
template <class T> int local() {
  struct Local { int list = sum(new T[line() < 1000 ? 2 : 2]{1, 2}); };
  return Local{}.list;
}
// `built` counts the constructors that run, `gone` the destructors.
static int built, gone;
struct Counted {
  int v = 0;
  Counted() { ++built; }
  Counted(int x) : v(x) { ++built; }
  ~Counted() { ++gone; }
};
template <class T> int four(T *p) {
  int r = p[0].v * 1000 + p[1].v * 100 + p[2].v * 10 + p[3].v;
  delete[] p;
  return r;
}
template <class T> struct More { int v = four(new T[line() < 1000 ? 2 : 4]{1, 2}); };
template <class T> int more(int v = four(new T[line() < 1000 ? 2 : 4]{1, 2})) { return v; }
template <class T> struct Fewer { int v = sum(new T[line() < 1000 ? 4 : 2]{1, 2}); };
static void row(const char *name, int v) {
  printf("%s %d %d %d\n", name, v, built, gone);
  built = gone = 0;
}
#define SAME(T) \
  printf(#T " %d %d %d %d\n", Uses<T>{}.list, Uses<T>::member(), argument((T *)nullptr), local<T>());
#line 1000
int main() {
  SAME(Private)
  SAME(Deleted)
  SAME(Explicit)
  SAME(Missing)
  row("more", More<Counted>{}.v);
  row("more argument", more<Counted>());
  row("fewer", Fewer<Counted>{}.v);
}
