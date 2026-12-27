// [basic.lookup.qual.general]/2-3, [temp.dep.type]/1: `AL` of `this->AL::m()` and
// `c->AL::m()` is the one that the definition found, also in a partial
// specialization, a member class template and a friend function defined in a class
// template, and also where the instantiation's base has a member `AL` that would
// give 2: clang 19 and 22 and g++ 13, 14 and 16.1 agree on 1 (WP-5770).
//@ expect: run
//@ std: c++20
//@ stdout: with a member: partial 1, member template 1, friend 1
//@ stdout: without: partial 1, member template 1, friend 1
extern "C" int printf(const char *, ...);
namespace legacy {
struct B { int m() { return 1; } };
typedef B AL;
}
using legacy::AL;
struct Own { int m() { return 2; } };
struct H : Own { typedef Own AL; };
struct N {};
template <class T, class U> struct Partial {};
template <class T> struct Partial<T, int> : T, legacy::B {
  int f() { return this->AL::m(); }
};
template <class U> struct Outer {
  template <class T> struct Member : T, legacy::B {
    int f() { return this->AL::m(); }
  };
};
template <class T> struct Befriending : T, legacy::B {
  friend int g(Befriending *c) { return c->AL::m(); }
};
template <class T> void show(const char *what) {
  Befriending<T> c;
  printf("%s: partial %d, member template %d, friend %d\n", what, Partial<T, int>().f(),
         typename Outer<int>::template Member<T>().f(), g(&c));
}
int main() {
  show<H>("with a member");
  show<N>("without");
}
