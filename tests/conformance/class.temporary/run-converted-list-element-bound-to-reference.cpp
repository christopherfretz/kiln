// [dcl.init.list]/3.9, [class.temporary]/4: a reference bound to `{k}`, where
// `k` has a conversion function to the class, binds the function's result. That
// object is destroyed once: with its call it was bound to a temporary already
// (WP-811, WP-6319).
//@ expect: run
//@ std: c++17
//@ stdout: argument: +5 u5 -5 |
//@ stdout: rvalue reference argument: +5 v5 -5 |
//@ stdout: variable: +5 [5] | -5
//@ stdout: variable, = {k}: +5 [5] | -5
//@ stdout: rvalue reference: +5 [5] | -5
//@ stdout: named operand: +5 u5 -5 | +5 [5] | -5
//@ stdout: constructor argument: +5 h5 -5 |
//@ stdout: member of an aggregate: +5 [5] | -5
//@ stdout: function returning a reference to it: +5 u5 -5 |
//@ stdout: template: +5 u5 -5 +5 [5] | -5
// clang-format off
extern "C" int printf(const char *, ...);
struct C {
  int v;
  C(int x) : v(x) { printf(" +%d", v); }
  C(const C &o) : v(o.v + 100) { printf(" c%d", v); }
  C(C &&o) : v(o.v + 1000) { printf(" m%d", v); }
  ~C() { printf(" -%d", v); }
};
struct K { operator C() const { return C(5); } };
struct Holder { Holder(const C &c, int) { printf(" h%d", c.v); } };
struct Aggregate { const C &r; };
const K k;
void u(const C &c) { printf(" u%d", c.v); }
void v(C &&c) { printf(" v%d", c.v); }
const C &same(const C &c) { return c; }
template <class T> void dependent() {
  u({T()});
  const C &r{T()};
  printf(" [%d] |", r.v);
}
#define FORM(name, ...) { printf("%s:", name); { __VA_ARGS__; } printf("\n"); }
int main() {
  FORM("argument", u({K()}); printf(" |"))
  FORM("rvalue reference argument", v({K()}); printf(" |"))
  FORM("variable", const C &r{K()}; printf(" [%d] |", r.v))
  FORM("variable, = {k}", const C &r = {K()}; printf(" [%d] |", r.v))
  FORM("rvalue reference", C &&r{K()}; printf(" [%d] |", r.v))
  FORM("named operand", u({k}); printf(" |"); const C &r{k}; printf(" [%d] |", r.v))
  FORM("constructor argument", Holder h({K()}, 0); printf(" |"))
  FORM("member of an aggregate", Aggregate a{{K()}}; printf(" [%d] |", a.r.v))
  FORM("function returning a reference to it", u(same({K()})); printf(" |"))
  FORM("template", dependent<K>())
}
