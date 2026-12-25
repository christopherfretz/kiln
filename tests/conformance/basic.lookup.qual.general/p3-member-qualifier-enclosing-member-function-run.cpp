// [basic.lookup.qual.general]/2-3, [temp.dep.expr]/3: a call of a member function has no known
// type while its object is of the current instantiation, whichever class that is: the class
// template, its member class `H` or a local class `L`, with `this->` written or not. A static
// function that is not overloaded has one, unless it is named through `this->` or in a class that
// does not enclose the name (`L::s()` outside of `L`). With an unsettled index the object `a[E]`
// is not known to be a `C`, and `N` in `a[E]->N::B::m()` is looked up again in its class at the
// instantiation: 50; with a settled one it is the definition's: 4. As in clang 19 and 22
// (WP-6021).
// GCC keeps the definition's (docs/status/deviations.md, WP-6021).
//@ expect: run
//@ std: c++20
//@ stdout: 6 classes
extern "C" int printf(const char *, ...);
struct B1 { int m() { return 4; } };
struct B2 { int m() { return 50; } };
namespace N { using B = B1; }
struct X : B2 { struct N { using B = B2; }; };
inline int gi(int) { return 0; }
#define FUNCTIONS                                                           \
  int f() { return 0; }                                                     \
  static int s() { return 0; }                                              \
  static int so(int) { return 0; }                                          \
  static int so(char *) { return 1; }                                       \
  int operator()(int) { return 0; }                                         \
  int v = 0;
// Each bit is one row that is wrong.
#define ROW(n, want, index) \
  if (a[index]->N::B::m() != want) r |= 1u << n;
#define ROWS(H)                                                             \
  {                                                                         \
    unsigned r = 0;                                                         \
    int z = 0;                                                              \
    auto kf = f();                                                          \
    auto ks = s();                                                          \
    auto kt = this->s();                                                    \
    int bf[sizeof(f())] = {}, bs[sizeof(s())] = {}, bt[sizeof(this->s())] = {}; \
    int nf[noexcept(f()) + 1] = {};             \
    ROW(0, 50, f()) ROW(1, 50, this->f()) ROW(2, 50, this->s())             \
    ROW(3, 50, (*this).s()) ROW(4, 50, H::f()) ROW(5, 50, this->H::s())     \
    ROW(6, 50, -f()) ROW(7, 50, z ? f() : 0) ROW(8, 50, gi(f()))            \
    ROW(9, 50, (*this)(0)) ROW(10, 50, this->so(0)) ROW(11, 50, kf)         \
    ROW(12, 50, kt) ROW(13, 50, bf[0]) ROW(14, 50, bt[0]) ROW(15, 50, nf[0]) \
    ROW(16, 4, s()) ROW(17, 4, H::s()) ROW(18, 50, so(0))ROW(19, 4, ks)     \
    ROW(20, 4, bs[0]) ROW(22, 4, v) ROW(23, 4, this->v)   \
    return r;                                                               \
  }
template <class T> struct C : T, B1 {
  struct H { C *a[4]; FUNCTIONS unsigned rows() ROWS(H) };
  template <class U> struct M { C *a[4]; FUNCTIONS unsigned rows() ROWS(M) };
  struct O { C *a[4]; FUNCTIONS unsigned rows(); };
  C *a[4];
  FUNCTIONS
  unsigned rows() ROWS(C)
  unsigned local() {
    struct L { C *a[4]; FUNCTIONS unsigned rows() ROWS(L) } l{{this, this, this, this}};
    unsigned r = l.rows();
    ROW(24, 50, L::s()) ROW(25, 50, l.f()) ROW(26, 50, l.s())
    return r;
  }
};
template <class T> unsigned C<T>::O::rows() ROWS(O)
template <class T> struct P;
template <class T> struct P<T *> : T, B1 {
  struct H { P *a[4]; FUNCTIONS unsigned rows() ROWS(H) };
};
int classes = 0;
void check(const char *name, unsigned wrong) {
  ++classes;
  if (wrong) printf("%s %x\n", name, wrong);
}
template <class H, class C> unsigned rows(H &h, C &c) {
  for (C *&e : h.a) e = &c;
  return h.rows();
}
int main() {
  static C<X> c;
  static C<X>::H h;
  static C<X>::M<int> m;
  static C<X>::O o;
  static P<X *> p;
  static P<X *>::H ph;
  check("the class", rows(c, c));
  check("member class", rows(h, c));
  check("member class template", rows(m, c));
  check("defined outside", rows(o, c));
  check("local class", c.local());
  check("partial specialization", rows(ph, p));
  printf("%d classes\n", classes);
}
