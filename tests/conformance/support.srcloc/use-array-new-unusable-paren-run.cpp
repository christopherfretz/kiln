// [expr.new]/9, [dcl.init.general]/16.5, spec/ast.md §5.8 "Position"
// (WP-6073): use-array-new-unusable-run.cpp with a parenthesized
// initializer, whose elements left out are value-initialized: there an
// explicit default constructor is one that can be used.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 22 rejects a parenthesized initializer here; clang 19 gives these values
//@ stdout: 12 12 12 12
//@ stdout: more 1200 4 4
//@ stdout: more explicit 1200 4 4
//@ stdout: fewer 12 2 2
extern "C" int printf(const char *, ...);
constexpr int line(int l = __builtin_LINE()) { return l; }
class Private { constexpr Private() : v(9) {} public: int v; constexpr Private(int x) : v(x) {} };
struct Deleted { int v; constexpr Deleted(int x) : v(x) {} Deleted() = delete; };
struct Explicit { int v; constexpr Explicit(int x) : v(x) {} explicit constexpr Explicit() : v(9) {} };
struct Missing { int v; constexpr Missing(int x) : v(x) {} };
template <class T> constexpr int sum(T *p) { int r = p[0].v * 10 + p[1].v; delete[] p; return r; }
template <class T> int four(T *p) {
  int r = p[0].v * 1000 + p[1].v * 100 + p[2].v * 10 + p[3].v;
  delete[] p;
  return r;
}
struct Uses {
  int a = sum(new Private[line() < 1000 ? 2 : 2](1, 2)), b = sum(new Deleted[line() < 1000 ? 2 : 2](1, 2));
  int c = sum(new Explicit[line() < 1000 ? 2 : 2](1, 2)), d = sum(new Missing[line() < 1000 ? 2 : 2](1, 2));
};
// `built` counts the constructors that run, `gone` the destructors.
static int built, gone;
struct Counted {
  int v = 0;
  Counted() { ++built; }
  Counted(int x) : v(x) { ++built; }
  ~Counted() { ++gone; }
};
struct ExplicitCounted : Counted { explicit ExplicitCounted() {} ExplicitCounted(int x) : Counted(x) {} };
struct More { int v = four(new Counted[line() < 1000 ? 2 : 4](1, 2)); };
struct MoreExplicit { int v = four(new ExplicitCounted[line() < 1000 ? 2 : 4](1, 2)); };
struct Fewer { int v = sum(new Counted[line() < 1000 ? 4 : 2](1, 2)); };
static void row(const char *name, int v) {
  printf("%s %d %d %d\n", name, v, built, gone);
  built = gone = 0;
}
#line 1000
int main() {
  Uses u{};
  printf("%d %d %d %d\n", u.a, u.b, u.c, u.d);
  row("more", More{}.v);
  row("more explicit", MoreExplicit{}.v);
  row("fewer", Fewer{}.v);
}
