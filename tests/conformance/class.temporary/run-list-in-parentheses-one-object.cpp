// `C c({y})`, `throw C({y})`, `new C({y})` with a prvalue `y` of the class: the
// argument is a braced list, so a constructor is selected and its parameter
// binds a temporary. kiln, as GCC, constructs the temporary in the object's
// place, as it does for the other temporaries a copy or move constructor is
// called with; clang calls the move constructor (docs/status/deviations.md,
// WP-6319). Each object is destroyed once in all of them.
//@ skip(clang): clang moves from the temporary, " +2 m1002 -2 [1002] -1002"
//@ expect: run
//@ std: c++17
//@ stdout: variable: +2 [2] -2
//@ stdout: throw: +2 [2] -2
//@ stdout: new: +2 [2] -2
extern "C" int printf(const char *, ...);
struct C {
  int v;
  C(int x) : v(x) { printf(" +%d", v); }
  C(const C &o) : v(o.v + 100) { printf(" c%d", v); }
  C(C &&o) : v(o.v + 1000) { printf(" m%d", v); }
  ~C() { printf(" -%d", v); }
};
#define FORM(name, ...) \
  { \
    printf("%s:", name); \
    { __VA_ARGS__; } \
    printf("\n"); \
  }
int main() {
  FORM("variable", C c({C{2}}); printf(" [%d]", c.v))
  FORM("throw", try { throw C({C{2}}); } catch (C &c) { printf(" [%d]", c.v); })
  FORM("new", C *p = new C({C{2}}); printf(" [%d]", p->v); delete p)
}
