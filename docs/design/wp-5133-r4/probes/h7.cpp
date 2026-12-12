#include "kiln_meta.h"
int gv1, gv2, gv3, gv4;
constexpr int gc1 = 5;
struct S { static int sm; };
int S::sm;
int n1() { constexpr int& r = std::meta::extract<int&>(^^gv1); return r; }
int n2() { constexpr int* p = std::meta::extract<int*>(std::meta::reflect_constant(&gv2)); return *p; }
int n5() { constexpr const int& r = std::meta::extract<const int&>(^^gc1); return r; }
int n6() { constexpr int& r = std::meta::extract<int&>(^^S::sm); return r; }
