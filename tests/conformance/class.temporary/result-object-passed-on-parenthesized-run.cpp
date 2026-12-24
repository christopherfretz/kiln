// [dcl.init.general]/16.6.1, [class.temporary]/4: a braced list whose only
// element is a parenthesized temporary of the same class (`C{(C{})}`, a class
// with constructors) initializes one object: no copy, one destruction, and a
// reference bound to it reads a live object (WP-5995).
//@ expect: run
//@ std: c++20
//@ stdout: init: made 1 moved 0 gone 1
//@ stdout: direct: made 1 moved 0 gone 1
//@ stdout: no parentheses: made 1 moved 0 gone 1
//@ stdout: reference argument: made 1 moved 0 gone 1
//@ stdout: value argument: made 1 moved 0 gone 1
//@ stdout: return: made 1 moved 0 gone 1
//@ stdout: new: made 1 moved 0 gone 1
//@ stdout: member initializer: made 1 moved 0 gone 1
//@ stdout: array: made 2 moved 0 gone 2
//@ stdout: aggregate: made 1 moved 0 gone 1
//@ stdout: receiver: made 1 moved 0 gone 1
//@ stdout: throw: made 1 moved 0 gone 1
//@ stdout: cast: made 1 moved 0 gone 1
//@ stdout: live 5 C&&: made 1 moved 0 gone 1
extern "C" int printf(const char*, ...);
int made, moved, gone;
struct C {
  int v;
  C() : v(5) { ++made; }
  C(const C& o) : v(o.v) { ++moved; }
  C(C&& o) : v(o.v) { ++moved; }
  ~C() { ++gone; *(volatile int*)&v = -1; }
};
void row(const char* name) {
  printf("%s: made %d moved %d gone %d\n", name, made, moved, gone);
  made = moved = gone = 0;
}
int f(const C& c) { return c.v; }
int g(C c) { return c.v; }
C r() { return C{(C{})}; }
struct W {
  C c;
  W() : c{C{(C{})}} {}
};
struct A { C c; };
int main() {
  { C c = C{(C{})}; } row("init");
  { C c{(C{})}; } row("direct");
  { C c = C{C{}}; } row("no parentheses");
  { f(C{(C{})}); } row("reference argument");
  { g(C{(C{})}); } row("value argument");
  { r(); } row("return");
  { delete new C{(C{})}; } row("new");
  { W w; } row("member initializer");
  { C a[2] = {C{(C{})}, C{}}; } row("array");
  { A a{C{(C{})}}; } row("aggregate");
  { int i = (C{(C{})}).v; } row("receiver");
  { try { throw (C{(C{})}); } catch (C&) {} } row("throw");
  { (void)static_cast<C>(C{(C{})}); } row("cast");
  { C&& x = C{(C{})}; printf("live %d ", x.v); } row("C&&");
}
