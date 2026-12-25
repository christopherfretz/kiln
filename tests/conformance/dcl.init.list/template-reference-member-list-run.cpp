// [dcl.init.list]/3.2, [dcl.init.aggr]: `A x = {{a}};` with `struct A { const
// A &r; };` initializes the member r with `{a}`, so r is bound to a; `A x =
// {a};` copies a. A template kept the inner braces nowhere: the instantiation
// copied a, and `const A &x = {{a}};` was refused or bound to a itself
// (WP-6441). Each row: outside a template, in one, with a dependent type.
//@ expect: run
//@ std: c++20
//@ stdout: ok 48
extern "C" int printf(const char *, ...);
struct A { const A &r; };
struct D : A {};
struct Two { const Two &r; int n = 3; };
struct Holder { const A &m; };
A &self() { static A a{a}; return a; }
bool value(A x, A &a) { return &x.r == &a; }
bool ref(const A &x, A &a) { return &x != &a && &x.r == &a; }
bool (*through)(const A &, A &) = ref;

#define ROWS(X, T) \
  X(1, T x = {{a}}; return &x.r == &a;) \
  X(2, T x{{a}}; return &x.r == &a;) \
  X(3, T x = {a}; return &x.r == &a.r;) \
  X(4, const T &x = {{a}}; return &x != &a && &x.r == &a;) \
  X(5, T &&x = {{a}}; return &x != &a && &x.r == &a;) \
  X(6, const T &x = {a}; return &x == &a;) \
  X(7, return &T{{a}}.r == &a;) \
  X(8, return &(new T{{a}})->r == &a;) \
  X(9, T x[1] = {{{a}}}; return &x[0].r == &a;) \
  X(10, return value({{a}}, a);) \
  X(11, return ref({{a}}, a);) \
  X(12, return through({{a}}, a);) \
  X(13, Holder h{{{a}}}; return &h.m != &a && &h.m.r == &a;) \
  X(14, D d{{self()}}; T x = {{d}}; return &x.r == &d;) \
  X(15, T x = {.r = {a}}; return &x.r == &a;) \
  X(16, Two b{b}; Two x = {{b}}; return &x.r == &b && &a == &a;)

#define PLAIN(N, ...) bool plain##N() { A a{self()}; __VA_ARGS__ }
#define PATTERN(N, ...) template <class T> bool pattern##N() { A a{self()}; __VA_ARGS__ }
#define DEPENDENT(N, ...) template <class T> bool dependent##N() { A a{self()}; __VA_ARGS__ }
ROWS(PLAIN, A)
ROWS(PATTERN, A)
ROWS(DEPENDENT, T)

int good, rows;
void check(int row, const char *where, bool ok) {
  ++rows;
  good += ok;
  if (!ok) printf("%s %d\n", where, row);
}
#define RUN(N, ...) check(N, "plain", plain##N()); check(N, "pattern", pattern##N<int>()); check(N, "dependent", dependent##N<A>());
int main() {
  ROWS(RUN, A)
  if (good == rows) printf("ok %d\n", good);
}
