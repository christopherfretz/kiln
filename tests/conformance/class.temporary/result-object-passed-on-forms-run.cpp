// [expr.cond]/6, [class.temporary]/4: the arms of `?:` and of `a ?: b`, a
// compound literal and a rewritten comparison pass the object of their
// operand on: it is destroyed once, whichever arm is evaluated, also when
// the other arm is a throw-expression or an immediate invocation, whose
// stored value counts as destroyed but not as made (WP-5995).
//@ expect: run
//@ std: c++20
//@ stdout: compound literal 1/1/0 0/1/0
//@ stdout: v((Y){?:}) 1/1/0 0/1/0
//@ stdout: a ?: b, conversion chosen 0/1/0 0/1/0
//@ stdout: a ?: b, call chosen 1/1/0 1/1/0
//@ stdout: a ?: ce() 2/2/0 2/2/0
//@ stdout: v({k ? throw 2 : mk()}) t0/0/0 1/1/0
//@ stdout: rewritten comparison 1/1/0 1/1/0
//@ stdout: throw arm after a bound one t0/0/0 1/1/0
extern "C" int printf(const char*, ...);
int made, gone, wrong;
struct M {
  int v;
  constexpr M(int v) : v(v) { if (!__builtin_is_constant_evaluated()) ++made; }
  constexpr M(const M& o) : v(o.v) { if (!__builtin_is_constant_evaluated()) ++made; }
  // A second destruction of the same object is `wrong`.
  constexpr ~M() {
    if (__builtin_is_constant_evaluated()) return;
    ++gone;
    if (*(volatile int*)&v == -1) ++wrong;
    *(volatile int*)&v = -1;
  }
};
struct Y {
  M a;
  explicit operator bool() const { return true; }
};
struct Z {
  bool b;
  constexpr explicit operator bool() const { return b; }
  consteval operator Y() const { return Y{M(4)}; }
};
constexpr Z z0{false}, z1{true};
consteval Y ce() { return Y{M(1)}; }
Y mk() { return Y{M(2)}; }
void v(Y) {}
void f(const Y&) {}
struct A { int x; };
struct Ord {};
Y operator<(Ord, int) { return mk(); }
Ord operator<=>(A, A) { return {}; }
// Each line prints made/destroyed/destroyed twice for k = 1 and k = 0; `t`: it threw.
#define T(name, ...)                                                      \
  printf("%s", name);                                                     \
  for (int i = 1; i >= 0; --i) {                                          \
    bool k = i;                                                           \
    (void)k;                                                              \
    made = gone = wrong = 0;                                              \
    printf(" ");                                                          \
    try { __VA_ARGS__; } catch (int) { printf("t"); }                     \
    printf("%d/%d/%d", made, gone, wrong);                                \
  }                                                                       \
  printf("\n");
int main() {
  bool q = false;
  T("compound literal", (Y){k ? mk() : ce()})
  T("v((Y){?:})", v((Y){k ? mk() : ce()}))
  T("a ?: b, conversion chosen", Y{z1 ?: mk()})
  T("a ?: b, call chosen", f(Y{z0 ?: mk()}))
  T("a ?: ce()", f(Y{mk() ?: ce()}))
  T("v({k ? throw 2 : mk()})", v({k ? throw 2 : mk()}))
  T("rewritten comparison", f(Y{A{1} < A{2}}))
  T("throw arm after a bound one", v({k ? throw 2 : q ? ce() : mk()}))
}
