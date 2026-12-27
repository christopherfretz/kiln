// [dcl.struct.bind]/1, [dcl.init.general]/16.6.1: a structured binding of an
// array prvalue (GNU: `(C[2]){1, 2}`, `Arr{1, 2}`) makes the array once. Its
// elements are not copied and are destroyed in reverse order with the
// binding. The compiler stopped with an internal error when the class has a
// non-trivial destructor, and asked for a copy constructor (WP-6319). GCC
// copies in `comma`.
//@ expect: run
//@ std: c++17
//@ stdout: literal: +1 +2 [1 2] -2 -1
//@ stdout: list: +1 +2 [1 2] -2 -1
//@ stdout: parentheses: +1 +2 [1 2] -2 -1 +1 +2 [1 2] -2 -1
//@ stdout: const: +1 +2 [1 2] -2 -1
//@ stdout: comma: x +1 +2 [1 2] -2 -1
//@ stdout: two dimensions: +1 +2 +3 +4 [2 3] -4 -3 -2 -1
//@ stdout: for: +1 +2 [1 2] [2 2] -2 -3 |
//@ stdout: if: +1 +2 [1 2] -2 -1 |
//@ stdout: loop: +0 +5 -5 -0 +1 +5 -5 -1
//@ stdout: lambda: +1 +2 [1 2] -2 -1
//@ stdout: an element throws: +1 -1 caught
//@ stdout: template, dependent: +1 +2 [1 2] -2 -1 +3 +4 [3 4] -4 -3
//@ stdout: template, not dependent: +1 +2 [1 2] -2 -1
//@ stdout: conversions: +5 +7 [5 7] -7 -5
//@ stdout: no copy constructor: [1 2] -2 -1
//@ stdout: explicit copy constructor: [1 2] -2 -1
//@ stdout: reference: +1 +2 [1 2] -2 -1
//@ stdout: an lvalue is copied: +1 +2 c101 c102 [101 102] -102 -101 -2 -1
//@ stdout: an xvalue is copied: +1 +2 c101 c102 -2 -1 [101 102] -102 -101
//@ stdout: reference members: +1 +2 -2 -1 | ~R ~R +3 +4 -4 -3 | ~R ~R
//@ stdout: scalar elements: [1 2] [3 2]
//@ stdout: static: +1 +2 [1 2]
//@ stdout: namespace: [8 9] -2 -1
//@ stdout: end -9 -8
// clang-format off
extern "C" int printf(const char *, ...);
struct C {
  int v;
  C(int x) : v(x) { printf(" +%d", v); }
  C(const C &o) : v(o.v + 100) { printf(" c%d", v); }
  ~C() { printf(" -%d", v); }
};
struct Conv { operator C() const { return C(5); } };
struct Quiet { int v; constexpr Quiet(int x) : v(x) {} Quiet(const Quiet &) = delete; ~Quiet() { printf(" -%d", v); } };
struct Explicit { int v; Explicit(int x) : v(x) {} explicit Explicit(const Explicit &o) : v(o.v + 100) {} ~Explicit() { printf(" -%d", v); } };
struct R { const C &r; ~R() { printf(" ~R"); } };
C make(int x) { return C(x); }
typedef C Two[2];
typedef R TwoR[2];
typedef Quiet Quiets[2];
typedef int Ints[2];
int two() { return 2; }
int thrower() { throw 1; }
template <class T> void dependent() {
  { auto [a, b] = (T[2]){1, 2}; printf(" [%d %d]", a.v, b.v); }
  typedef T U[2];
  auto [a, b] = U{3, 4};
  printf(" [%d %d]", a.v, b.v);
}
template <class T> void nondependent() { auto [a, b] = (C[2]){1, 2}; printf(" [%d %d]", a.v, b.v); }
#define SHOW printf(" [%d %d]", a.v, b.v)
#define FORM(name, ...) { printf("%s:", name); { __VA_ARGS__; } printf("\n"); }
struct Print { const char *s; ~Print() { printf("%s", s); } };
Print last = {"\n"};
auto [g, h] = Quiets{8, 9};
Print end = {"\nend"};
int main() {
  FORM("literal", auto [a, b] = (C[2]){1, 2}; SHOW)
  FORM("list", auto [a, b] = Two{1, 2}; SHOW)
  FORM("parentheses", { auto [a, b]((C[2]){1, 2}); SHOW; } auto [a, b] = (Two{1, 2}); SHOW)
  FORM("const", const auto [a, b] = (C[2]){1, 2}; SHOW)
  FORM("comma", auto [a, b] = (printf(" x"), (C[2]){1, 2}); SHOW)
  FORM("two dimensions", auto [a, b] = (C[2][2]){{1, 2}, {3, 4}}; printf(" [%d %d]", a[1].v, b[0].v))
  FORM("for", for (auto [a, b] = (C[2]){1, 2}; a.v < 3; ++a.v) { SHOW; } printf(" |"))
  FORM("if", if (auto [a, b] = (C[2]){1, 2}; a.v) { SHOW; } printf(" |"))
  FORM("loop", for (int i = 0; i < 2; ++i) auto [a, b] = (C[2]){i, 5})
  FORM("lambda", [] { auto [a, b] = (C[2]){1, 2}; SHOW; }())
  FORM("an element throws", try { auto [a, b] = (C[2]){1, thrower()}; } catch (int) { printf(" caught"); })
  FORM("template, dependent", dependent<C>())
  FORM("template, not dependent", nondependent<int>())
  FORM("conversions", auto [a, b] = (C[2]){Conv(), {7}}; SHOW)
  FORM("no copy constructor", auto [a, b] = (Quiet[2]){1, 2}; SHOW)
  FORM("explicit copy constructor", auto [a, b] = (Explicit[2]){1, 2}; SHOW)
  FORM("reference", auto &&[a, b] = (C[2]){1, 2}; SHOW)
  FORM("an lvalue is copied", C x[2] = {1, 2}; auto [a, b] = x; SHOW)
  FORM("an xvalue is copied", auto [a, b] = (Two &&)Two{1, 2}; SHOW)
  FORM("reference members", { auto [a, b] = (R[2]){{make(1)}, {make(2)}}; printf(" |"); } auto [a, b] = TwoR{{make(3)}, {make(4)}}; printf(" |"))
  FORM("scalar elements", static auto [a, b] = Ints{1, two()}; auto [c, d] = Ints{3, two()}; printf(" [%d %d] [%d %d]", a, b, c, d))
  printf("static:");
  static auto [a, b] = (C[2]){1, 2};
  SHOW;
  printf("\nnamespace: [%d %d]", g.v, h.v);
}
