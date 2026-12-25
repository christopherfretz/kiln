// [class.temporary]/4: the result of a conversion function initializes the
// object of the literal `(C){conv}` itself, one object. Its call is bound when
// it is built; the literal was bound again and destroyed it twice, before the
// use in the reference forms (WP-6319).
//@ expect: run
//@ std: c++17
//@ stdout: statement: +5 -5
//@ stdout: statement, an lvalue: +5 -5
//@ stdout: statement, in parentheses: +5 -5
//@ stdout: statement, a const class: +5 -5
//@ stdout: statement, a const result: +6 -6
//@ stdout: literal in a literal: +5 -5
//@ stdout: literal in a list: +5 -5 +5 [5] -5
//@ stdout: argument: +5 [5] -5
//@ stdout: reference argument: +5 [5] -5 +5 [5] -5
//@ stdout: variable: +5 +5 [5 5] -5 -5
//@ stdout: reference: +5 [5] -5
//@ stdout: rvalue reference: +5 [5] -5
//@ stdout: reference to a member: +5 [5] -5
//@ stdout: member access: +5 [5] -5
//@ stdout: conditional: +5 [5] -5
//@ stdout: comma: +5 -5
//@ stdout: lambda capture: +5 [5] -5
//@ stdout: new: +5 [5] -5
//@ stdout: throw: +5 [5] -5
//@ stdout: return: +5 -5 +5 [5] -5
//@ stdout: member initializer: +5 [5] -5
//@ stdout: array elements: +5 +5 [5 5] -5 -5
//@ stdout: member of an aggregate: +5 -5 +5 -5
//@ stdout: in a template, dependent: +5 -5 +5 [5] -5 +5 [5] -5
//@ stdout: in a template, not dependent: +5 -5 +5 [5] -5
//@ stdout: the conversion throws: caught
extern "C" int printf(const char *, ...);
struct C {
  int v;
  C(int x) : v(x) { printf(" +%d", v); }
  C(const C &o) : v(o.v + 100) { printf(" c%d", v); }
  C(C &&o) : v(o.v + 1000) { printf(" m%d", v); }
  ~C() { printf(" -%d", v); }
};
struct Conv {
  operator C() const { return C(5); }
};
struct ConstConv {
  operator const C() const { return C(6); }
};
struct Throws {
  operator C() const { throw 1; }
};
void take(C c) { printf(" [%d]", c.v); }
void by_ref(const C &c) { printf(" [%d]", c.v); }
void by_rvalue_ref(C &&c) { printf(" [%d]", c.v); }
C ret() { return (C){Conv()}; }
struct Member {
  C c;
  Member() : c((C){Conv()}) {}
};
struct Pair {
  C c;
  int i;
};
template <class T, class U> void dependent() {
  (T){U()};
  take((T){U()});
  const T &r = (T){U()};
  printf(" [%d]", r.v);
}
template <class T> void nondependent() {
  (C){Conv()};
  take((C){Conv()});
}
Conv conv;
int k = 1;
#define FORM(name, ...) \
  { \
    printf("%s:", name); \
    { __VA_ARGS__; } \
    printf("\n"); \
  }
int main() {
  FORM("statement", (C){Conv()})
  FORM("statement, an lvalue", (C){conv})
  FORM("statement, in parentheses", (C){(Conv())})
  FORM("statement, a const class", (const C){Conv()})
  FORM("statement, a const result", (C){ConstConv()})
  FORM("literal in a literal", (C){(C){Conv()}})
  FORM("literal in a list", C{(C){Conv()}}; take({(C){Conv()}}))
  FORM("argument", take((C){Conv()}))
  FORM("reference argument", by_ref((C){Conv()}); by_rvalue_ref((C){Conv()}))
  FORM("variable", C c = (C){Conv()}; C d((C){Conv()}); printf(" [%d %d]", c.v, d.v))
  FORM("reference", const C &r = (C){Conv()}; printf(" [%d]", r.v))
  FORM("rvalue reference", C &&r = (C){Conv()}; printf(" [%d]", r.v))
  FORM("reference to a member", const int &r = (C){Conv()}.v; printf(" [%d]", r))
  FORM("member access", printf(" [%d]", (C){Conv()}.v))
  FORM("conditional", take(k ? (C){Conv()} : (C){2}))
  FORM("comma", (void(), (C){Conv()}))
  FORM("lambda capture", auto l = [c = (C){Conv()}] { printf(" [%d]", c.v); }; l())
  FORM("new", C *p = new C((C){Conv()}); printf(" [%d]", p->v); delete p)
  FORM("throw", try { throw (C){Conv()}; } catch (C &c) { printf(" [%d]", c.v); })
  FORM("return", ret(); C c = ret(); printf(" [%d]", c.v))
  FORM("member initializer", Member m; printf(" [%d]", m.c.v))
  FORM("array elements", C a[2] = {(C){Conv()}, Conv()}; printf(" [%d %d]", a[0].v, a[1].v))
  FORM("member of an aggregate", (Pair){Conv(), 1}; (Pair){(C){Conv()}, 1})
  FORM("in a template, dependent", dependent<C, Conv>())
  FORM("in a template, not dependent", nondependent<int>())
  FORM("the conversion throws", try { (C){Throws()}; } catch (int) { printf(" caught"); })
}
