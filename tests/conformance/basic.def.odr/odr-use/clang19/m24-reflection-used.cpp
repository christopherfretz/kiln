// WP-5133 odr-use matrix, M24 (used twin): [basic.def.odr]/5: a variable read through a reflection (`extract`), in and outside a template definition.
// Spec: spec/sema.md §5.2 (`use_reflected_var`); each variable read is recorded `reflection`. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m24-reflection-used.odr
//@ args: -fclang-compat=19 -w -freflection -I tests/support
//@ std: c++26
#include "kiln_meta.h"
int gv1, gv2, gv3;
constexpr int gc1 = 5;
struct S { static int sm; };
int S::sm;
// Reading a variable through a reflection uses it.
int n1() { constexpr int &r = std::meta::extract<int &>(^^gv1); return r; }
int n2() { constexpr int *p = std::meta::extract<int *>(std::meta::reflect_constant(&gv2)); return *p; }
int n5() { constexpr const int &r = std::meta::extract<const int &>(^^gc1); return r; }
int n6() { constexpr int &r = std::meta::extract<int &>(^^S::sm); return r; }
template <class T> int r5() { constexpr int &r = std::meta::extract<int &>(^^gv3); return r; }
int u5 = r5<int>();
