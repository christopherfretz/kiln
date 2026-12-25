// The initializers of use-array-new-order{,-pch,-module}-run.cpp. The first
// use of `Small...` leaves no element out, a later one does; `Large...` the
// other way round. Each has a class of its own, whose default constructor is
// instantiated only for the use that leaves elements out.
constexpr int line(int l = __builtin_LINE()) { return l; }
template <int> struct S { int v; S() : v(5) {} S(int x) : v(x) {} };
#define NEW(N) new S<N>[line() < 2000 ? 2 : 4]{1, 2}
struct SmallMember { S<0> *p = NEW(0); };
struct LargeMember { S<1> *p = NEW(1); };
inline int small(int i, S<2> *p = NEW(2)) { return p[i].v; }
inline int large(int i, S<3> *p = NEW(3)) { return p[i].v; }
struct SmallBefore { S<4> *p = NEW(4); };
struct LargeBefore { S<5> *p = NEW(5); };
template <class T> struct Template { T *p = new T[line() < 2000 ? 2 : 4]{1, 2}; };
struct SmallOuter { SmallMember m{}; int r = small(1); };
struct LargeOuter { int r = large(3); };
// What the default constructor needs is not instantiated here, so the
// initializer of the elements left out is built by the first use that has
// such elements.
template <int> struct Pending {
  int v;
  constexpr Pending(int x, int) : v(x) {}
  template <class T = int> constexpr Pending(int c = T(5)) : v(c) {}
};
template <class T> struct Aggregate { int v; T w = T(7); };
#define PAIRS(...) new __VA_ARGS__[line() < 2000 ? 2 : 4]{{1, 1}, {2, 2}}
struct PendingMember { Pending<0> *p = PAIRS(Pending<0>); };
struct PendingBefore { Pending<1> *p = PAIRS(Pending<1>); };
inline int pending(int i, Aggregate<int> *p = PAIRS(Aggregate<int>)) { return p[i].w; }
struct PendingOuter { int r = pending(3); };
constexpr int constant(int i, Pending<2> *p = PAIRS(Pending<2>)) {
  int r = p[i].v;
  delete[] p;
  return r;
}
// These uses stand before those of the file.
#line 1000
inline int smallBefore() { return SmallBefore{}.p[1].v; }
inline int pendingBefore() { return PendingBefore{}.p[1].v; }
static_assert(constant(1) == 2);
#line 2000
inline int largeBefore() { return LargeBefore{}.p[3].v; }
