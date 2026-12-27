// [expr.cond]/6, [expr.const]/16, [class.temporary]/4: when only one arm of a
// conditional operator makes a bound temporary, the object of the other arm
// is bound at that arm. The value of an immediate invocation is stored
// without a constructor call at run time, so its object is destroyed (+1)
// without having been counted as made (WP-5995).
//@ expect: run
//@ std: c++20
//@ skip(clang): never destroys the object that receives the value of an immediate invocation here
//@ stdout: discarded 1/1/0 0/1/0
//@ stdout: discarded, other arm 0/1/0 1/1/0
//@ stdout: void 1/1/0 0/1/0
//@ stdout: void parentheses 1/1/0 0/1/0
//@ stdout: extension 1/1/0 0/1/0
//@ stdout: left of a comma 1/1/0 0/1/0
//@ stdout: v(Y{?:}) 1/1/0 0/1/0
//@ stdout: v({?:}) 1/1/0 0/1/0
//@ stdout: constructor argument 1/1/0 0/1/0
//@ stdout: operator argument 1/1/0 0/1/0
//@ stdout: nested arms 1/1/0 0/1/0
//@ stdout: nested arms, one bound 0/1/0 1/1/0
//@ stdout: parenthesized arm 1/1/0 0/1/0
//@ stdout: comma arm l0/1/0 1/1/0
//@ stdout: comma arm, second 1/1/0 l0/1/0
//@ stdout: throw arm 0/1/0 t0/0/0
//@ stdout: throw arm, one bound 0/0/0 1/1/0
//@ stdout: v({ce()}) 0/1/0 0/1/0
//@ stdout: template 1/1/0 0/1/0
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
};
consteval Y ce() { return Y{M(1)}; }
Y mk() { return Y{M(2)}; }
struct C { C(Y) {} };
struct O {} o;
void operator+(O, Y) {}
void v(Y) {}
template <class T> void tt(bool k) { T{k ? mk() : ce()}; }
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
  T("discarded", Y{k ? mk() : ce()})
  T("discarded, other arm", Y{k ? ce() : mk()})
  T("void", (void)Y{k ? mk() : ce()})
  T("void parentheses", (void)(Y{k ? mk() : ce()}))
  T("extension", __extension__ Y{k ? mk() : ce()})
  T("left of a comma", Y{k ? mk() : ce()}, 0)
  T("v(Y{?:})", v(Y{k ? mk() : ce()}))
  T("v({?:})", v({k ? Y{M(3)} : ce()}))
  T("constructor argument", C(Y{k ? mk() : ce()}))
  T("operator argument", o + Y{k ? mk() : ce()})
  T("nested arms", Y{k ? mk() : q ? ce() : ce()})
  T("nested arms, one bound", Y{k ? (q ? mk() : ce()) : q ? ce() : mk()})
  T("parenthesized arm", Y{k ? mk() : (0, (ce()))})
  T("comma arm", (void)Y{k ? (printf("l"), ce()) : mk()})
  T("comma arm, second", v(Y{k ? mk() : (printf("l"), ce())}))
  T("throw arm", Y{k ? ce() : throw 1})
  T("throw arm, one bound", if (!k) Y{q ? throw 1 : !q ? mk() : ce()})
  T("v({ce()})", v({ce()}))
  T("template", tt<Y>(k))
}
