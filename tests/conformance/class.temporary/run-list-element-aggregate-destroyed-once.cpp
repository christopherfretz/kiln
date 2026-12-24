// `T{y}`, `(T){y}` and `take({y})` with a prvalue `y` of the class `T`, an
// aggregate with a destructor too: `y` is the object, whatever is written around
// it, and is destroyed once ([dcl.init.list]/3.2, [class.temporary]/4). An
// initializer-list constructor still gets a list of the elements (WP-6319).
//@ expect: run
//@ std: c++17
//@ stdout: argument: +2 [2] -2
//@ stdout: argument, conditional: +2 [2] -2
//@ stdout: argument, functional cast: +2 [2] -2
//@ stdout: argument, static_cast: +2 [2] -2
//@ stdout: const parameter: +2 [2] -2
//@ stdout: destructor only: [2] -2 [3] -3 [5] -5
//@ stdout: reference: +2 [2] -2 +3 [3] -3
//@ stdout: temporary: +2 -2 +3 -3 -4
//@ stdout: const temporary: +2 -2 +3 -3 +4 -4
//@ stdout: in a template: +2 [2] -2 +3 -3
//@ stdout: compound literal: +2 [2] -2 +3 -3 +4 +5 -5 -4
//@ stdout: initializer list: +2 list of 1 -2 +2 +3 list of 2 -3 -2
extern "C" int printf(const char *, ...);
namespace std {
template <class T> struct initializer_list {
  const T *b;
  decltype(sizeof 0) n;
};
}
struct C {
  int v;
  C(int x) : v(x) { printf(" +%d", v); }
  C(const C &o) : v(o.v + 100) { printf(" c%d", v); }
  C(C &&o) : v(o.v + 1000) { printf(" m%d", v); }
  ~C() { printf(" -%d", v); }
};
struct A {
  C c;
  int i;
};
struct D {
  int v;
  ~D() { printf(" -%d", v); }
};
struct L {
  L(std::initializer_list<C> l) { printf(" list of %d", (int)l.n); }
  L(C) { printf(" one"); }
};
typedef const C CC;
typedef const A CA;
int k = 1;
A make() { return A{C(5), 1}; }
void take(A a) { printf(" [%d]", a.c.v); }
void take_const(const A a) { printf(" [%d]", a.c.v); }
void take_d(D d) { printf(" [%d]", d.v); }
void take(C c) { printf(" [%d]", c.v); }
void take_list(L) {}
void by_ref(const A &a) { printf(" [%d]", a.c.v); }
void by_rvalue(A &&a) { printf(" [%d]", a.c.v); }
template <class T> void dependent() {
  take({(T{C(2), 1})});
  T{k ? T{C(3), 1} : make()};
}
#define FORM(name, ...) \
  { \
    printf("%s:", name); \
    { __VA_ARGS__; } \
    printf("\n"); \
  }
int main() {
  FORM("argument", take({(A{C(2), 1})}))
  FORM("argument, conditional", take({k ? A{C(2), 1} : make()}))
  FORM("argument, functional cast", take({A(A{C(2), 1})}))
  FORM("argument, static_cast", take({static_cast<A>(A{C(2), 1})}))
  FORM("const parameter", take_const({(A{C(2), 1})}))
  FORM("destructor only", take_d({(D{2})}); take_d({k ? D{3} : D{4}}); take_d({(void(), D{5})}))
  FORM("reference", by_ref({(A{C(2), 1})}); by_rvalue({k ? A{C(3), 1} : make()}))
  FORM("temporary", A{(A{C(2), 1})}; A{k ? A{C(3), 1} : make()}; D{(D{4})})
  FORM("const temporary", CA{(A{C(2), 1})}; CC{(C(3))}; CC{k ? C(4) : C(5)})
  FORM("in a template", dependent<A>())
  FORM("compound literal", take((C){C(2)}); (A){(A{C(3), 1})}; C c = (C){(C{4})}; const C &r = (C){C(5)})
  FORM("initializer list", take_list({C(2)}); take_list({(C(2)), k ? C(3) : C(4)}))
}
