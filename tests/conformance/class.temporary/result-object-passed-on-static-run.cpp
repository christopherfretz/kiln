// [basic.stc.static]/1, [class.temporary]/4: `static T s = T{T{}}` makes the
// variable itself, which lives until the program ends. kiln destroyed it
// right after its initialization (WP-5995). The same for a namespace-scope
// variable, a thread-local one and an extended temporary.
//@ expect: run
//@ stdout: +1;+2;main;+3;+4;+5;+6;1 2 3 4 5 6;-6;-5;-4;-3;-2;-1
extern "C" int printf(const char*, ...);
struct M { int v; M(int v) : v(v) { printf("+%d;", v); } M(const M& o) : v(o.v + 100) { printf("+%d;", v); } ~M() { printf("-%d%s", v, v == 1 ? "\n" : ";"); v = -1; } };
struct T { M a; };
struct C { C(int v) : a(v) {} M a; };
T mk(int v) { return T{M(v)}; }
T global = T{T{M(1)}};
const T& extended = T{(T{M(2)})};
int main() {
  printf("main;");
  static T s = T{T{M(3)}};
  static T t{T{(mk(4))}};
  static C c = C{(C(5))};
  thread_local T l = T{T{M(6)}};
  printf("%d %d %d %d %d %d;", global.a.v, extended.a.v, s.a.v, t.a.v, c.a.v, l.a.v);
}
