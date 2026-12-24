// [class.friend]/1, [class.virtual]/2: objects of classes that befriend
// virtual member functions of other classes, as bases, members, array
// elements, class template instances and local classes, beside the calls
// through the befriended virtual functions (WP-5993).
//@ expect: run
//@ std: c++20
//@ requires: target-lp64
//@ stdout: 4 8 24 16 1 4
//@ stdout: 110 10 230 9
//@ stdout: 2 3 5 41 51
//@ stdout: 30 31 3 1 x 7
//@ stdout: 31 30 2
extern "C" int printf(const char*, ...);
struct P; struct Q; template<class T> struct A;
struct M { virtual int m(P&); virtual int pv(P&) = 0; virtual int t(); virtual ~M() {} };
struct M2 : M { int m(P&) override; int pv(P&) override; int t() override { return 9; } };
struct Base { virtual int who() { return 1; } virtual ~Base() {} int b = 5; };
struct P { P(int v) : i(v) {} int get() { return i; } friend int M::m(P&); friend int M::pv(P&); friend int M2::m(P&); friend int M2::pv(P&); friend M::~M(); private: int i; };
struct D : P { D() : P(30), d(31) {} int d; };
struct V : P, Base { V() : P(40) {} int who() override { return 2; } friend int M::t(); int v = 41; };
struct W : Base { friend int M::t(); int who() override { return 3; } int w = 51; };
template<class T> struct A { friend int M::t(); T x; };
int M::m(P& p) { return p.i; } int M::t() { return 8; }
int M2::m(P& p) { return p.i + 100; } int M2::pv(P& p) { return p.i + 200; }
int main() {
  M2 m; M* pm = &m; P p(10); D d; V v; W w; A<char> a{'x'}; struct L { friend int M::t(); int l; } l{7};
  Base* bv = &v; Base* bw = &w; P* pd = &d; P arr[3] = {1, 2, 3};
  printf("%zu %zu %zu %zu %zu %zu\n", sizeof(P), sizeof(D), sizeof(V), sizeof(W), sizeof a, sizeof l);
  printf("%d %d %d %d\n", pm->m(p), pm->M::m(p), pm->pv(*pd), pm->t());
  printf("%d %d %d %d %d\n", bv->who(), bw->who(), bv->b, v.v, w.w);
  printf("%d %d %d %d %c %d\n", pd->get(), d.d, arr[2].get(), (int)(&arr[1] - &arr[0]), a.x, l.l);
  D d2 = d; d2 = d; V v2 = v; v2 = v; printf("%d %d %d\n", d2.d, d2.get(), static_cast<Base&>(v2).who());
}
