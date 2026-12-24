// The positions of a braced list whose element is a prvalue of the class with
// something around its construction: every one makes one object and destroys it
// once ([dcl.init.general]/16.6.1, [class.temporary]/4, WP-6319).
//@ expect: run
//@ std: c++17
//@ stdout: start: +1 [1] -1
//@ stdout: argument: +2 [2] -2
//@ stdout: const parameter: +2 [2] -2
//@ stdout: two arguments: +2 +3 [2 3] -3 -2
//@ stdout: default argument: +2 [2] -2 +2 [2] -2
//@ stdout: reference parameter: +2 [2] -2
//@ stdout: reference: +2 [2] -2
//@ stdout: variable: +2 +3 [2 3] -3 -2
//@ stdout: temporary: +2 -2 | +3 -3
//@ stdout: lambda capture: +2 [2] -2
//@ stdout: default member initializer: +2 [2] -2
//@ stdout: member initializer: +2 [2] -2
//@ stdout: constructor argument: +2 [2] -2 +3 [3] -3 +4 [4] -4
//@ stdout: operators: +2 [2] -2 +3 [3] -3
//@ stdout: member function: +2 [2] -2 +3 [3] -3
//@ stdout: function pointer: +2 [2] -2
//@ stdout: function template: +2 [2] -2
//@ stdout: in a template, dependent: +2 [2] -2
//@ stdout: in a template, not dependent: +2 [2] -2
//@ stdout: return: +2 [2] -2 +2 [2] -2
//@ stdout: new: +2 [2] -2
//@ stdout: array: +2 +3 [2 3] -3 -2
//@ stdout: aggregate: +2 [2] -2 +3 [3] -3
//@ stdout: nested aggregates: +2 +3 [2] -3 -2
//@ stdout: exception before the call: +2 -2 caught
//@ stdout: exception in the call: +2 -2 caught
extern "C" int printf(const char *, ...);
struct C {
  int v;
  C(int x) : v(x) { printf(" +%d", v); }
  C(const C &o) : v(o.v + 100) { printf(" c%d", v); }
  C(C &&o) : v(o.v + 1000) { printf(" m%d", v); }
  ~C() { printf(" -%d", v); }
};
typedef const C CC;
struct Pair { C a; int i; };
struct Over { Pair p; C d; };
struct Holder {
  explicit Holder(C c, int = 0) { printf(" [%d]", c.v); }
  void operator()(C c) const { printf(" [%d]", c.v); }
  int operator[](C c) const { return c.v; }
  void member(C c) const { printf(" [%d]", c.v); }
};
struct Default { C c = {(C{C{2}})}; };
struct Init {
  C c;
  Init() : c{C(2)} {}
};
int k = 1;
void take(C c) { printf(" [%d]", c.v); }
void take_const(CC c) { printf(" [%d]", c.v); }
void two(C a, C b) { printf(" [%d %d]", a.v, b.v); }
void by_default(C c = {(C{C{2}})}) { printf(" [%d]", c.v); }
void by_ref(const C &c) { printf(" [%d]", c.v); }
void pair(Pair p) { printf(" [%d]", p.a.v); }
void over(Over o) { printf(" [%d]", o.p.a.v); }
template <class T> void deduced_from(T c) { printf(" [%d]", c.v); }
template <class T> void dependent() { take({(T{T{2}})}); }
template <class T> void nondependent() { take({k ? C(2) : C(3)}); }
void (*pointer)(C) = take;
C ret() { return {(C{C{2}})}; }
int thrower() { throw 1; }
void sink(C, int) {}
void throwing(C) { throw 1; }
template <class F> void guarded(F f) {
  try {
    f();
  } catch (int) {
    printf(" caught");
  }
}
#define FORM(name, ...) \
  { \
    printf("%s:", name); \
    { __VA_ARGS__; } \
    printf("\n"); \
  }
int main() {
  printf("start:");
  Holder h(C(1));
  printf("\n");
  FORM("argument", take({C(2)}))
  FORM("const parameter", take_const({(C{C{2}})}))
  FORM("two arguments", two({C(2)}, {(C(3))}))
  FORM("default argument", by_default(); by_default())
  FORM("reference parameter", by_ref({C(2)}))
  FORM("reference", const C &r = {C(2)}; printf(" [%d]", r.v))
  FORM("variable", C c = {(C{C{2}})}; C d{C(3)}; printf(" [%d %d]", c.v, d.v))
  FORM("temporary", C{(C{C{2}})}; printf(" |"); C{C(3)})
  FORM("lambda capture", auto l = [c = C{C(2)}] { printf(" [%d]", c.v); }; l())
  FORM("default member initializer", Default d; printf(" [%d]", d.c.v))
  FORM("member initializer", Init i; printf(" [%d]", i.c.v))
  FORM("constructor argument", Holder({C(2)}, 1); Holder{{(C{3})}}; delete new Holder({C(4)}))
  FORM("operators", h({C(2)}); printf(" [%d]", h[{(C(3))}]))
  FORM("member function", h.member({C(2)}); (&h)->member({C(3)}))
  FORM("function pointer", pointer({C(2)}))
  FORM("function template", deduced_from<C>({C(2)}))
  FORM("in a template, dependent", dependent<C>())
  FORM("in a template, not dependent", nondependent<int>())
  FORM("return", take(ret()); C c = ret(); printf(" [%d]", c.v))
  FORM("new", C *p = new C{C(2)}; printf(" [%d]", p->v); delete p)
  FORM("array", C a[2] = {{C(2)}, (C{3})}; printf(" [%d %d]", a[0].v, a[1].v))
  FORM("aggregate", pair({{C(2)}, 1}); pair({(C{3}), 1}))
  FORM("nested aggregates", over({{{C(2)}, 1}, {(C(3))}}))
  FORM("exception before the call", guarded([] { sink({C(2)}, thrower()); }))
  FORM("exception in the call", guarded([] { throwing({(C{C{2}})}); }))
}
