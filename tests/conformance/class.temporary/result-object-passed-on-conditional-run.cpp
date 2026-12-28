// [expr.cond]/6, [class.temporary]/4: a conditional operator passes on the
// object of the arm that is evaluated. Whichever arm that is, one object is
// made and destroyed once, also when an arm is an lvalue (which is copied),
// a throw, or another conditional (WP-5995).
//@ expect: run
//@ stdout: Y{?:} 1/1/0
//@ stdout: calls 1/1/0
//@ stdout: v({?:}) 1/1/0
//@ stdout: constructor 2/2/0
//@ stdout: nested 1/1/0
//@ stdout: lvalue arm 3/3/0
//@ stdout: throw arm 1/1/0
//@ stdout: condition 2/2/0
//@ stdout: variable 2/2/0
//@ stdout: Y{?:} 1/1/0
//@ stdout: calls 1/1/0
//@ stdout: v({?:}) 1/1/0
//@ stdout: constructor 2/2/0
//@ stdout: nested 2/2/0
//@ stdout: lvalue arm 3/3/0
//@ stdout: throw arm 1/1/0
//@ stdout: condition 2/2/0
//@ stdout: variable 2/2/0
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
struct C { C() {} M a; };
Y mk() { return Y{}; }
bool f(const Y&) { return true; }
void fc(const C&) {}
void v(Y) {}
void vc(C) {}
// Each entry prints objects made/destroyed/destroyed where none lives.
#define T(name, ...) made = gone = wrong = n = 0; { __VA_ARGS__; } printf("%s %d/%d/%d%s", name, made, gone, wrong, n ? "!" : "\n");
void both(bool k) {
  T("Y{?:}", f(Y{k ? Y{} : mk()}))
  T("calls", f(Y{k ? mk() : mk()}))
  T("v({?:})", v({k ? Y{} : mk()}))
  T("constructor", fc(C{k ? C{(C{})} : C{}}); vc({k ? C{} : C()}))
  T("nested", f(Y{k ? (k ? Y{Y{}} : mk()) : (Y{}, Y{(mk())})}))
  T("lvalue arm", Y y; f(Y{k ? y : Y{}}); v({k ? Y{} : y}))
  T("throw arm", try { f(Y{k ? Y{} : throw 1}); } catch (int) {} try { v({k ? throw 2 : mk()}); } catch (int) {})
  T("condition", Y y = Y{f(Y{Y{}}) && k ? Y{mk()} : Y{Y{}}})
  T("variable", Y y = k ? Y{Y{}} : mk(); const Y& r = Y{k ? mk() : Y{}})
}
int main() {
  both(true);
  both(false);
}
