// [dcl.init.list]/3 with [dcl.init.general]/16.6.1, [class.temporary]/4: the
// element of `take({y})`, a prvalue of the parameter's class, IS the parameter's
// object. It is destroyed once, whatever is written around the construction and
// makes no new object. kiln knew the unwrapped construction only and destroyed
// the others twice (a double free for a class that owns memory; WP-6319).
//@ expect: run
//@ std: c++17
//@ stdout: parentheses: +2 [2] -2
//@ stdout: functional cast: +2 [2] -2
//@ stdout: functional cast in parentheses: +2 [2] -2
//@ stdout: three functional casts: +2 [2] -2
//@ stdout: static_cast of a list: +2 [2] -2
//@ stdout: converting static_cast: +2 [2] -2
//@ stdout: C-style cast of a list: +2 [2] -2
//@ stdout: converting C-style cast: +2 [2] -2
//@ stdout: const typedef: +2 [2] -2
//@ stdout: conditional: +2 [2] -2
//@ stdout: conditional, second arm: +2 [2] -2
//@ stdout: conditional, a call in one arm: +2 [2] -2
//@ stdout: conditional, throw in one arm: +2 [2] -2
//@ stdout: comma: +2 [2] -2
//@ stdout: comma, functional cast: +2 [2] -2
//@ stdout: statement expression: +2 [2] -2
//@ stdout: statement expression, two statements: +2 [2] -2
//@ stdout: _Generic: +2 [2] -2
//@ stdout: __extension__: +2 [2] -2
//@ stdout: call in parentheses: +8 [8] -8
//@ stdout: converted, functional cast: +8 [8] -8
//@ stdout: converted, in parentheses: +8 [8] -8
//@ stdout: lambda call: +2 [2] -2
//@ stdout: nested wrappers: +2 [2] -2
extern "C" int printf(const char *, ...);
struct C {
  int v;
  C(int x) : v(x) { printf(" +%d", v); }
  C(const C &o) : v(o.v + 100) { printf(" c%d", v); }
  C(C &&o) : v(o.v + 1000) { printf(" m%d", v); }
  ~C() { printf(" -%d", v); }
};
typedef const C CC;
struct Conv {
  operator C() { return C(8); }
} conv;
C make() { return C(8); }
int k = 1;
void take(C c) { printf(" [%d]", c.v); }
#define FORM(name, ...) \
  { \
    printf("%s:", name); \
    { __VA_ARGS__; } \
    printf("\n"); \
  }
int main() {
  FORM("parentheses", take({(C{C{2}})}))
  FORM("functional cast", take({C(2)}))
  FORM("functional cast in parentheses", take({((C(2)))}))
  FORM("three functional casts", take({C(C(C(2)))}))
  FORM("static_cast of a list", take({static_cast<C>(C{C{2}})}))
  FORM("converting static_cast", take({static_cast<C>(2)}))
  FORM("C-style cast of a list", take({(C)C{2}}))
  FORM("converting C-style cast", take({(C)2}))
  FORM("const typedef", take({CC(C{2})}))
  FORM("conditional", take({k ? C{C{2}} : C{3}}))
  FORM("conditional, second arm", take({!k ? C{3} : C(2)}))
  FORM("conditional, a call in one arm", take({k ? C(2) : make()}))
  FORM("conditional, throw in one arm", take({k ? C(2) : throw 1}))
  FORM("comma", take({(void(), C{2})}))
  FORM("comma, functional cast", take({(k, (C(2)))}))
  FORM("statement expression", take({({ C(2); })}))
  FORM("statement expression, two statements", take({({ int q = k + 1; (C{q}); })}))
  FORM("_Generic", take({_Generic(0, int: C(2), default: C(3))}))
  FORM("__extension__", take({__extension__ C(2)}))
  FORM("call in parentheses", take({(make())}))
  FORM("converted, functional cast", take({C(conv)}))
  FORM("converted, in parentheses", take({(C(conv))}))
  FORM("lambda call", take({[] { return C(2); }()}))
  FORM("nested wrappers", take({(void(), k ? static_cast<C>((C(2))) : (C)3)}))
}
