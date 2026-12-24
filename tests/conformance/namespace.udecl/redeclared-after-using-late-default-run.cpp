// Open (WP-6341): a default argument added after a class template is used by
// calls in it whose member name is not dependent. The template has a
// using-declaration of its own, which its instantiation makes again after the
// redeclaration. Such a program is ill-formed, no diagnostic required
// ([temp.res.general]/2). clang 22 and 19 and GCC 13, 14 and 16.1 do not use
// it in the first two lines: 2 for each 5, and an error in `XOne`, which has
// no other function. The last line, a call whose argument is the address of a
// member or a compound literal, is 5 in GCC too and 2 in clang (WP-5941 pins
// the forms).
//@ expect: run
//@ std: c++20
//@ stdout: 5 5 5 5 5 5 5
//@ stdout: 5 5 5 5 5 5 5 5 5 5 5 5
//@ stdout: 5 5
//@ skip(clang): clang does not see the default argument
// clang-format off
extern "C" int printf(const char *, ...);
struct B {
  int m(int, int);
  int m(long);
  static int s(int, int);
  static int s(long);
};
struct Any { Any(...) {} template <class U> Any(U &&) {} };
struct J {
  int j(Any, int);
  int j(...);
};
template <class T> struct X : B {
  using B::m;
  using B::s;
  X() {}
  X(int) {}
  int qualified() { return B::m(0); }
  int this_qualified() { return this->B::m(0); }
  int new_object() { return (new X)->m(0); }
  int from_dependent() { T t = 1; return X(t).m(0); }
  friend int by_value(X x) { return x.m(0); }
  friend int by_value_t(X<T> x) { return x.m(0); }
};
template <class T> struct Y : J {
  using J::j;
  int f = 0;
  static int ks() { return 0; }
  int static_member() { return this->j(ks()); }
  int address() { return this->j(&Y::f); }
  int compound() { return this->j((int[]){1}); }
};

// The function beside m(int, int): one that already has a default argument
// for a later parameter, none, m(long), and a template.
struct Had { int m(int, int, int = 1); int m(long); };
struct One { int m(int, int); };
struct Ovl { int m(int, int); int m(long); };
struct Tmpl { int m(int, int); template <class... A> int m(A...); };
#define FORMS(NAME, BASE)                                                      \
  template <class T> struct NAME : BASE {                                      \
    using BASE::m;                                                             \
    int size(T t) { return m(int(sizeof(t))); }                                \
    friend int fr(NAME &o) { return o.m(0); }                                  \
    friend int frt(NAME<T> &o, int) { return o.m(0); }                         \
  };
FORMS(XHad, Had)
FORMS(XOne, One)
FORMS(XOvl, Ovl)
FORMS(XTmpl, Tmpl)

int B::m(int, int b = 5) { return b; }
int B::m(long) { return 2; }
int B::s(int, int b = 5) { return b; }
int B::s(long) { return 2; }
int J::j(Any, int b = 5) { return b; }
int J::j(...) { return 2; }
int Had::m(int, int b = 5, int) { return b; }
int Had::m(long) { return 2; }
int One::m(int, int b = 5) { return b; }
int Ovl::m(int, int b = 5) { return b; }
int Ovl::m(long) { return 2; }
int Tmpl::m(int, int b = 5) { return b; }
template <class... A> int Tmpl::m(A...) { return 2; }

int main() {
  X<int> x;
  Y<int> y;
  printf("%d %d %d %d %d %d %d\n", x.qualified(), x.this_qualified(),
         x.new_object(), x.from_dependent(), by_value(x), by_value_t(x),
         y.static_member());
  XHad<int> h;
  XOne<int> n;
  XOvl<int> o;
  XTmpl<int> t;
  printf("%d %d %d %d %d %d %d %d %d %d %d %d\n", h.size(0), fr(h), frt(h, 0),
         n.size(0), fr(n), frt(n, 0), o.size(0), fr(o), frt(o, 0), t.size(0),
         fr(t), frt(t, 0));
  printf("%d %d\n", y.address(), y.compound());
}
