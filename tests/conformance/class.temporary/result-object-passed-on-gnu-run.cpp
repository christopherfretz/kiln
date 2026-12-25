// GNU forms that pass their operand's object on: a statement expression,
// `__extension__`, `a ?: b`, `_Generic`, `__builtin_choose_expr` and a
// compound literal. Written in braces of the same class, each makes one
// object that is destroyed once ([class.temporary]/4; WP-5995).
//@ expect: run
//@ stdout: statement expression 4/4/0
//@ stdout: __extension__ 1/1/0
//@ stdout: ?: first 4/4/0
//@ stdout: ?: second 4/4/0
//@ stdout: _Generic 1/1/0
//@ stdout: __builtin_choose_expr 1/1/0
//@ stdout: compound literal 3/3/0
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
struct Y { M a; explicit operator bool() const { return a.v; } };
Y mk(int v = 0) { return Y{M(v)}; }
void f(const Y&) {}
void v(Y) {}
// Each entry prints objects made/destroyed/destroyed where none lives.
#define T(name, ...) made = gone = wrong = n = 0; { __VA_ARGS__; } printf("%s %d/%d/%d%s", name, made, gone, wrong, n ? "!" : "\n");
int main() {
  T("statement expression", f(Y{({ Y{Y{}}; mk(); })}); v({({ Y y; y; })}))
  T("__extension__", f(Y{__extension__ Y{}}))
  T("?: first", f(Y{mk(1) ?: mk(2)}); v({mk(1) ?: mk(2)}))
  T("?: second", f(Y{mk(0) ?: mk(2)}); v({mk(0) ?: mk(2)}))
  T("_Generic", f(Y{_Generic(0, int: Y{})}))
  T("__builtin_choose_expr", f(Y{__builtin_choose_expr(1, Y{}, 0)}))
  T("compound literal", f((Y){Y{}}); v({(Y){mk()}}); f(Y{(Y){Y{}}}))
}
