// [temp.explicit]/10, [temp.expl.spec]/2 (CWG 727, WP-3987, WP-4056):
// Completing nested dynamic class `O<short>::I<int>::N` before
// `extern template struct O<short>;` keeps `N`'s vtable `linkonce_odr`
// (matching clang 19 and 22) while `N::f()` is supplied by the explicit
// instantiation definition unit, so linking the two units succeeds.
//@ expect: run
//@ unit: Inputs/class-scope-precompleted-vtable-def.cpp
//@ stdout: 1
#include "Inputs/class_scope_precompleted_vtable.h"

extern "C" int printf(const char *, ...);

extern template struct O<short>;

int main() {
  O<short>::I<int>::N one;
  printf("%d\n", static_cast<int>(one.f()));
}
