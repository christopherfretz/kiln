// [dcl.init.list]/3.9, /3.10: `{{i}}` initializes a reference to a scalar with
// a copy of i wherever the reference is: a member of an aggregate, an array
// element, a parameter of a call without overload resolution, or a variable.
// In a template the scalar's list lost the inner braces, and the reference was
// bound to i: a later change of i showed, and `int &&` was refused (WP-6441).
// Each row: outside a template, in a function template, with a dependent type.
//@ expect: run
//@ std: c++14
//@ args: -Wno-many-braces-around-scalar-init
//@ stdout: ok 78
extern "C" int printf(const char *, ...);
enum E { one = 1, nine = 9 };
struct S { int a; int b : 5; };
struct W { int v; operator int() const { return v; } };
template <class T> struct Ref { T r; };
template <class T> struct Nested { Ref<T> m; int n; };
template <class T> int through(T r, int &i) { i = 9; return r; }
template <class T> struct Object { int f(T r, int &i) { i = 9; return r; } };

#define ROWS(X, T) \
  X(1, T i = 1; const Ref<const T &> &m = {{{i}}}; i = 9; return m.r;) \
  X(2, T i = 1; Ref<const T &> m = {{{i}}}; i = 9; return m.r;) \
  X(3, T i = 1; Ref<const T &> m{{{i}}}; i = 9; return m.r;) \
  X(4, T i = 1; Ref<T &&> m = {{{i}}}; i = 9; return m.r;) \
  X(5, T i = 1; const Ref<const T &> &m = Ref<const T &>{{{{i}}}}; i = 9; return m.r;) \
  X(6, T i = 1; Ref<const T &> m[1] = {{{{i}}}}; i = 9; return m[0].r;) \
  X(7, T i = 1; Nested<const T &> m = {{{{i}}}, 1}; i = 9; return m.m.r;) \
  X(8, T i = 1; int (*p)(const T &, int &) = through<const T &>; return p({{i}}, i);) \
  X(9, T i = 1; int (&p)(const T &, int &) = through<const T &>; return p({{{i}}}, i);) \
  X(10, T i = 1; int (*p)(T &&, int &) = through<T &&>; return p({{i}}, i);) \
  X(11, T i = 1; Object<const T &> s; int (Object<const T &>::*q)(const T &, int &) = &Object<const T &>::f; return (s.*q)({{i}}, i);) \
  X(12, T i = 1; T &&r = {{i}}; i = 9; return r;) \
  X(13, T i = 1; const T &r = {{static_cast<T &&>(i)}}; i = 9; return r;) \
  X(14, T i = 1; Ref<const T &> m = {{{static_cast<T &&>(i)}}}; i = 9; return m.r;) \
  X(15, E i = one; Ref<const E &> m = {{{i}}}; i = nine; return m.r;) \
  X(16, T a = 1, b = 9, *i = &a; Ref<T *const &> m = {{{i}}}; i = &b; return *m.r;) \
  X(17, decltype(nullptr) n = nullptr; const decltype(nullptr) &r = {{n}}; return &r != &n;) \
  X(18, decltype(nullptr) n = nullptr; Ref<const decltype(nullptr) &> m = {{{n}}}; return &m.r != &n;) \
  X(19, S x{1, 1}; Ref<const T &> m = {{{x.a}}}; x.a = 9; return m.r;) \
  X(20, S x{1, 1}; Ref<const T &> m = {{{x.b}}}; x.b = 9; return m.r;) \
  X(21, W w{1}; Ref<const T &> m = {{{w}}}; w.v = 9; return m.r;) \
  X(22, T i = 1; Ref<const long &> m = {{{i}}}; i = 9; return m.r == 1;) \
  X(23, static T i = 1; static Ref<const T &> m = {{{i}}}; i = 9; int r = m.r; i = 1; return r;) \
  X(24, T i = 9; Ref<const T &> m = {{i}}; i = 1; return m.r;) \
  X(25, T i = 1; T k = {{i}}; i = 9; return k;) \
  X(26, T i = 1; T k[2] = {{{i}}, 2}; i = 9; return k[0];)
#define PLAIN(N, ...) int p##N() { __VA_ARGS__ }
#define TEMPLATE(N, ...) template <class Z> int t##N() { __VA_ARGS__ }
#define DEPENDENT(N, ...) template <class T> int d##N() { __VA_ARGS__ }
ROWS(PLAIN, int)
ROWS(TEMPLATE, int)
ROWS(DEPENDENT, T)
int good;
void check(int n, const char *where, int v) {
  if (v == 1) ++good;
  else printf("%d %s: %d\n", n, where, v);
}
#define RUN(N, ...) check(N, "outside", p##N()), check(N, "template", t##N<int>()), check(N, "dependent type", d##N<int>());
int main() {
  ROWS(RUN, int)
  printf("ok %d\n", good);
}
