// [expr.new]/9, [dcl.init.aggr]/5, spec/ast.md §5.8 "Position" (WP-6073):
// the bound of an array new-expression in a default member initializer or
// default argument holds a source location. The initializer has a value for
// each element, so no default constructor is needed: it may be private,
// deleted, explicit or missing. Where a use has another bound than the
// place it is written in, as many elements are built and destroyed as the
// use's bound says.
//@ expect: run
//@ std: c++20
//@ stdout: Private 12 12
//@ stdout: Deleted 12 12
//@ stdout: Explicit 12 12
//@ stdout: Missing 12 12
//@ stdout: Reference 12
//@ stdout: more 1200 4 4
//@ stdout: more argument 1200 4 4
//@ stdout: more list constructor 1299 4 4
//@ stdout: fewer 12 2 2
extern "C" int printf(const char *, ...);
namespace std {
template <class E> class initializer_list { const E *b; decltype(sizeof 0) n; };
}
constexpr int line(int l = __builtin_LINE()) { return l; }
class Private { constexpr Private() : v(9) {} public: int v; constexpr Private(int x) : v(x) {} };
struct Deleted { int v; constexpr Deleted(int x) : v(x) {} Deleted() = delete; };
struct Explicit { int v; constexpr Explicit(int x) : v(x) {} explicit constexpr Explicit() : v(9) {} };
struct Missing { int v; constexpr Missing(int x) : v(x) {} };
constexpr int one = 1, two = 2;
struct Reference { const int &v; };
template <class T> constexpr int sum(T *p) { int r = p[0].v * 10 + p[1].v; delete[] p; return r; }
#define NEW(T, ...) sum(new T[line() < 1000 ? 2 : 2] __VA_ARGS__)
#define USES(T) \
  struct T##Uses { int list = NEW(T, {1, 2}); }; \
  static int argument(const T *, int n = NEW(T, {1, 2})) { return n; }
USES(Private)
USES(Deleted)
USES(Explicit)
USES(Missing)
struct ReferenceUses { int list = NEW(Reference, {{one}, {two}}); };
// `built` counts the constructors that run, `gone` the destructors.
static int built, gone;
struct Counted {
  int v = 0;
  Counted() { ++built; }
  Counted(int x) : v(x) { ++built; }
  ~Counted() { ++gone; }
};
struct ListConstructor {
  int v;
  ListConstructor(int x) : v(x) { ++built; }
  ListConstructor(std::initializer_list<int>) : v(9) { ++built; }
  ~ListConstructor() { ++gone; }
};
template <class T> int four(T *p) {
  int r = p[0].v * 1000 + p[1].v * 100 + p[2].v * 10 + p[3].v;
  delete[] p;
  return r;
}
struct More { int v = four(new Counted[line() < 1000 ? 2 : 4]{1, 2}); };
static int more(int v = four(new Counted[line() < 1000 ? 2 : 4]{1, 2})) { return v; }
struct MoreList { int v = four(new ListConstructor[line() < 1000 ? 2 : 4]{1, 2}); };
struct Fewer { int v = sum(new Counted[line() < 1000 ? 4 : 2]{1, 2}); };
static void row(const char *name, int v) {
  printf("%s %d %d %d\n", name, v, built, gone);
  built = gone = 0;
}
#define SAME(T) { T##Uses u{}; printf(#T " %d %d\n", u.list, argument((T *)nullptr)); }
#line 1000
int main() {
  SAME(Private)
  SAME(Deleted)
  SAME(Explicit)
  SAME(Missing)
  printf("Reference %d\n", ReferenceUses{}.list);
  row("more", More{}.v);
  row("more argument", more());
  row("more list constructor", MoreList{}.v);
  row("fewer", Fewer{}.v);
}
