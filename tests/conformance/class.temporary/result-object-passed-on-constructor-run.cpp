// [class.temporary]/4, [dcl.init.general]/16.6.1: a class with constructors,
// a user copy constructor or an inherited constructor, initialized in braces
// from an operand that passes its result object on. The object is destroyed
// once (WP-5995).
//@ expect: run
//@ stdout: constructor 16/16/0
//@ stdout: copy constructor 16/16/0
//@ stdout: inherited constructor 16/16/0
//@ stdout: destructor 16/16/0
//@ stdout: by value 5/5/0
//@ stdout: conversion function 4/4/0
//@ stdout: braces 4/4/0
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
struct C { C() {} M a; };
struct K { K() {} K(const K& o) : a(o.a) {} M a; };
struct I { M a; I(int i) : a(i) {} };
struct J : I { using I::I; };
struct P { M a; ~P() {} };
struct From { operator C() const { return C(); } };
template <class X> X mk() { return X(); }
template <> J mk<J>() { return J(1); }
template <class X> void f(const X&) {}
void v(C) {}
void vk(K) {}
void vj(J) {}
template <class X> void all(bool k) {
  f(X{(mk<X>())});
  f(X{(0, mk<X>())});
  f(X{X(mk<X>())});
  f(X{(X)mk<X>()});
  f(X{static_cast<X>(mk<X>())});
  f(X{k ? mk<X>() : mk<X>()});
  X y{(mk<X>())};
  f(X{X(y)});
}
// Each entry prints objects made/destroyed/destroyed where none lives.
#define T(name, ...) made = gone = wrong = n = 0; { __VA_ARGS__; } printf("%s %d/%d/%d%s", name, made, gone, wrong, n ? "!" : "\n");
int main() {
  T("constructor", all<C>(true); all<C>(false))
  T("copy constructor", all<K>(true); all<K>(false))
  T("inherited constructor", all<J>(true); all<J>(false))
  T("destructor", all<P>(true); all<P>(false))
  T("by value", v({(C{})}); vk({(K{})}); vj({(J{1})}); vj({J(M{}.v)}))
  T("conversion function", v({static_cast<C>(From{})}); f(C{(C)From{}}); f(C{C(From{})}); C c = C{(From{}.operator C())})
  T("braces", f(C{C{}}); f(K{K{}}); f(J{J{1}}); v({C{}}))
}
