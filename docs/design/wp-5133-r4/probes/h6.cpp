#include "kiln_meta.h"
template<int*> struct X {};
int gv1, gv2, gv3, gv4;
int gf1() { return 1; }
int gf2() { return 2; }
int gf3() { return 3; }
int gf4() { return 4; }
constexpr int cf1() { return 1; }
template<class T> int r1() { X<&[:^^gv1:]> x; return [:^^gf1:](); }
int u1 = r1<int>();
template<class T> int r2() { constexpr int (*p)() = std::meta::extract<int(*)()>(^^gf2); return p(); }
int u2 = r2<int>();
template<class T> int r3() { constexpr int* p = &[:^^gv2:]; return *p; }
int u3 = r3<int>();
template<class T> int r4() { static_assert([:^^cf1:]() == 1); return 0; }
int u4 = r4<int>();
template<class T> int r5() { constexpr int& r = std::meta::extract<int&>(^^gv3); return r; }
int u5 = r5<int>();
template<class T> int r6() { int a[std::meta::extract<int(*)()>(^^gf3) != nullptr ? 2 : 1]; return sizeof a; }
int u6 = r6<int>();
template<class T> int r7() { return (&[:^^gf4:])() + [:^^gv4:]; }
int u7 = r7<int>();
