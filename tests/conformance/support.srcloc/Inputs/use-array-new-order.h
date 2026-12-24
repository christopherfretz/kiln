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
// These uses stand before those of the file.
#line 1000
inline int smallBefore() { return SmallBefore{}.p[1].v; }
#line 2000
inline int largeBefore() { return LargeBefore{}.p[3].v; }
