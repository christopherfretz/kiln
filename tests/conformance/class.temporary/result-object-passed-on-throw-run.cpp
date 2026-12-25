// [except.throw]/3, [except.ctor]/3, [class.temporary]/4: exception objects
// and the objects alive when an initialization throws. `throw Y{Y{}}` makes
// one exception object, destroyed once; when the initialization or a
// later one in the same full-expression throws, every object made so far is
// destroyed once and none that was not (WP-5995).
//@ expect: run
//@ stdout: throw 1/1/0
//@ stdout: throw parens 1/1/0
//@ stdout: throw, by value 3/3/0
//@ stdout: caught inner operand 0/0/0
//@ stdout: caught second member 1/1/0
//@ stdout: caught call operand 1/1/0
//@ stdout: caught later argument 1/1/0
//@ stdout: caught later element 2/2/0
//@ stdout: caught later member 1/1/0
//@ stdout: caught after 2/2/0
//@ stdout: caught in the callee 1/1/0
//@ stdout: caught new 0/0/0
extern "C" int printf(const char*, ...);
int made, gone, wrong, n;
void* live[64];
void born(void* p) { ++made; live[n++] = p; }
void dead(void* p) {
  ++gone;
  for (int i = 0; i < n; ++i) if (live[i] == p) { live[i] = live[--n]; return; }
  ++wrong;
}
struct M {
  int v;
  M(int v = 0) : v(v) { born(this); }
  M(const M& o) : v(o.v) { born(this); }
  ~M() { dead(this); }
};
struct Y { M a; };
struct Two { M a; M b; };
struct Pair { Y a, b; };
Y mk() { return Y{}; }
int bad() { throw 1; }
Y mkbad() { Y y; throw 2; }
void f(const Y&) {}
void g(const Y&, const Y&) {}
void v(Y) {}
void vthrow(Y) { throw 3; }
// Each entry prints objects made/destroyed/destroyed where none lives.
#define T(name, ...) made = gone = wrong = n = 0; { __VA_ARGS__; } printf("%s %d/%d/%d%s", name, made, gone, wrong, n ? "!" : "\n");
#define X(name, ...) T(name, try { __VA_ARGS__; } catch (int) { printf("caught "); })
int main() {
  T("throw", try { throw Y{Y{}}; } catch (const Y&) {})
  T("throw parens", try { throw Y{(mk())}; } catch (const Y&) {})
  T("throw, by value", try { throw Y{Y{}}; } catch (Y y) { Y z{Y{y}}; })
  X("inner operand", f(Y{Y{M(bad())}}))
  X("second member", (void)Two{Two{M(), M(bad())}})
  X("call operand", f(Y{(mkbad())}))
  X("later argument", g(Y{Y{}}, Y{Y{M(bad())}}))
  X("later element", Y a[3] = {Y{Y{}}, Y{(mk())}, Y{Y{M(bad())}}})
  X("later member", Pair p{Y{Y{}}, Y{Y{M(bad())}}})
  X("after", (f(Y{Y{}}), v({Y{}}), bad()))
  X("in the callee", vthrow({Y{}}))
  X("new", Y* p = new Y{Y{M(bad())}})
}
