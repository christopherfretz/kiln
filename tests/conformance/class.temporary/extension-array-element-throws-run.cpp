// [except.ctor]/2, [class.temporary]/6: an element of an array whose
// destructor reads the temporary its reference member binds, and a later
// element that throws before it extends anything. The destructor sees the
// temporary alive. (The temporary itself is leaked, as in clang 19 and 22:
// WP-6592. The members of a class, also of an unfinished element:
// extension-later-element-destructor-reads-run.cpp.)
//@ expect: run
//@ std: c++20
//@ skip(gcc): GCC destroys the temporary
extern "C" int printf(const char *, ...);
namespace std {
template <class T> struct initializer_list {
  const T *b;
  decltype(sizeof 0) n;
};
}
struct Y {
  int v;
  Y(int v) : v(v) {}
  ~Y() {
    printf("~%d ", v);
    v = -1;
  }
};
Y mk(int i) { return Y(i); }
int th(int i) { if (i) throw i; return 0; }
struct R {
  const Y &r;
  ~R() { printf("R%d ", r.v); }
};
struct A { const Y &r; };
struct Nest { R a; int k; };
struct Arr { R a[2]; int k; };
struct ArrArr { Arr a; int k; };
struct List { std::initializer_list<R> l; int k; };
template <class T> struct C1 { T c[1]; int k; };
#define L(i) [q = R{mk(i)}] {}
#define T(...)                                                                 \
  for (int i = 1; i >= 0; --i) {                                               \
    try {                                                                      \
      Y a(10);                                                                 \
      __VA_ARGS__;                                                             \
      Y b(20);                                                                 \
      printf("- ");                                                            \
    } catch (int) { printf("caught "); }                                       \
    printf("|\n");                                                             \
  }
template <class E> void tmpl() { T(E x[2]{{mk(1)}, {(th(i), mk(2))}}) }
int main() {
  T(R x[2]{{mk(1)}, {(th(i), mk(2))}})
  T(R x[3]{{mk(1)}, {mk(2)}, {(th(i), mk(3))}})
  T(R x[2]({mk(1)}, {(th(i), mk(2))}))
  T(Nest x[2]{{{mk(1)}, 1}, {{(th(i), mk(2))}, 2}})
  T(R x[2][2]{{{mk(1)}, {mk(2)}}, {{mk(3)}, {(th(i), mk(4))}}})
  T(Arr x{{{mk(1)}, {(th(i), mk(2))}}, 1})
  T(Arr x{{{mk(1)}, {mk(2)}}, th(i)})
  T(ArrArr x{{{{mk(1)}, {(th(i), mk(2))}}, 1}, 2})
  T(const Arr &x = Arr{{{mk(1)}, {(th(i), mk(2))}}, 1})
  T(std::initializer_list<R> x{{mk(1)}, {(th(i), mk(2))}})
  T(List x{{{mk(1)}, {(th(i), mk(2))}}, 1})
  T(C1 x{{L(1)}, th(i)})
  T(auto x = [a = Arr{{{mk(1)}, {(th(i), mk(2))}}, 1}] {})
  tmpl<R>();
  // Elements without a destructor.
  T(A x[2]{{mk(1)}, {(th(i), mk(2))}})
}
