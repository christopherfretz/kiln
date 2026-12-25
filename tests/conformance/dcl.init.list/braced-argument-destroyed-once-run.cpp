// [dcl.init.list]/3.2, [dcl.init.general]/16.6.1, [class.temporary]/4: a
// braced list whose single element is a prvalue of the class initializes the
// object from that prvalue, and the object is destroyed once. The element has
// bound its temporary already; the list bound it again, so the destructor ran
// twice (WP-6441). Every statement runs outside a template, in a function
// template and in a member function of a class template, each with six forms
// of the element. A statement is right if its value is, every constructed
// object is destroyed, and since C++17 only the statement's own objects exist.
//@ expect: run
//@ std: c++14
//@ stdout: ok 540
extern "C" int printf(const char *, ...);
int made, copied, destroyed;
struct V { int v; };
struct C {
  int v;
  explicit C(int x) : v(x) { ++made; }
  C(V x) : v(x.v) { ++made; }
  C(const C &o) : v(o.v) { ++copied; }
  C(C &&o) : v(o.v) { ++copied; }
  ~C() { ++destroyed; v = -1; }
};
const C constant(int i) { return C(i); }
int value(C x) { return x.v; }
int defaulted(int, C x = {C(1)}) { return x.v; }
template <class T> int deduced(T, C x) { return x.v; }
struct K { int v; K(C x) : v(x.v) {} K(int, C x) : v(x.v) {} };
struct S {
  int v = 0;
  int m(C x) { return x.v; }
  static int s(C x) { return x.v; }
  int operator()(C x) { return x.v; }
  int operator[](C x) { return x.v; }
  S &operator=(C x) { v = x.v; return *this; }
};
struct Aggregate { C x; int y; };
struct Plain { // an aggregate, statement 29
  int v;
  ~Plain() { ++destroyed; }
};
int plain(Plain x) { return x.v; }

// N: the objects of the statement since C++17, L: their element.
#define EACH(X, N, L) \
  X(1, N, value({L})) X(2, N, s.m({L})) X(3, N, S::s({L})) X(4, N, s({L})) X(5, N, s[{L}]) X(6, N, (s = {L}).v) \
  X(7, N, K({L}).v) X(8, N, K(1, {L}).v) X(9, N, ({ K k({L}); k.v; })) X(10, N, ({ K *k = new K({L}); int r = k->v; delete k; r; })) \
  X(11, N, pointer({L})) X(12, N, reference({L})) X(13, N, (s.*member)({L})) X(14, N, deduced(1, {L})) X(15, N, lambda({L})) \
  X(16, 1, defaulted(1)) X(17, N, ({ struct B : K { B(int i) : K({L}) { (void)i; } }; B(i).v; })) \
  X(18, N, C{L}.v) X(19, N, value(C{L})) X(20, N, (C{L}, 1)) X(21, N, ({ C y{L}; y.v; })) X(22, N, ({ C y{C{L}}; y.v; })) \
  X(23, N, ({ const C &y = {L}; y.v; })) X(24, N, ({ const C &y = C{L}; y.v; })) X(25, N, [&]() -> C { return {L}; }().v) \
  X(26, N, ({ C *y = new C{L}; int r = y->v; delete y; r; })) X(27, N, ({ Aggregate y{{L}, 1}; y.x.v; })) \
  X(28, 2 * N, ({ C y[2] = {{L}, {L}}; y[1].v; })) X(29, 0, Plain{Plain{1}}.v * plain({Plain{1}})) \
  X(30, N, ((C){L}).v)
#define FORMS(X) \
  EACH(X, 1, C(i)) EACH(X, 1, (i ? C(i) : C(2))) EACH(X, 1, C(V{i})) EACH(X, 1, C(C(i))) EACH(X, 1, (0, C(i))) EACH(X, 1, constant(i))

int good;
template <class F> void check(const char *where, int n, int objects, F f) {
  made = copied = destroyed = 0;
  bool ok = f() == 1 && (n == 29 || destroyed == made + copied);
#if __cplusplus >= 201703L
  ok = ok && (n == 29 ? destroyed == 2 : made == objects && copied == 0);
#endif
  if (ok) ++good;
  else printf("%s %d: %d made, %d copied, %d destroyed\n", where, n, made, copied, destroyed);
}
#define RUN(N, O, ...) check(where, N, O, [&]() -> int { return __VA_ARGS__; });
#define BODY(W) \
  const char *where = W; S s; int (*pointer)(C) = value; int (&reference)(C) = value; int (S::*member)(C) = &S::m; \
  auto lambda = [](C x) { return x.v; }; FORMS(RUN)
void outside(int i) { BODY("outside") }
template <class T> void function(int i) { BODY("function template") }
template <class T> struct Class { void f(int i) { BODY("class template") } };
int main() {
  outside(1);
  function<int>(1);
  Class<int>().f(1);
  printf("ok %d\n", good);
}
