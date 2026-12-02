// [basic.def.odr]/15, [basic.link]/15, [expr.prim.lambda.closure]/2
// (WP-3942): a lambda in a default member initializer or in a member
// function's default argument (the function defined out of line) is the
// same closure type in every unit, so its call operator and its static
// local are shared; so is a variable template partial specialization whose
// ignored `internal_linkage` attribute leaves it external. A lambda in a
// variable template's or member variable template's initializer
// instantiated with a TU-local type is TU-local: each unit's `vt<X>` calls
// its own closure. Before WP-3942 kiln gave the default argument's closure
// and the partial specialization internal linkage (those comparisons were
// 0) and the TU-local closures `linkonce_odr`, so the linker merged the
// two units' call operators and one unit read the other's `X::value`.
// (A static data member's initializer runs once, so its closure's linkage
// is not observable here; tests/codegen/lambda_linkage_templated_contexts.cpp
// checks it against clang.)
//@ expect: run
//@ args: %{test_dir}/Inputs/templated-closure-linkage-other.cpp
//@ stdout: 1 1 1 / 1 10 2 20
extern "C" int printf(const char *, ...);
#include "Inputs/templated-closure-linkage.h"
namespace { struct X { static constexpr int value = 1; }; }
extern void *other_shared[];
extern int other_local[];
int main() {
  void *mine[] = {SHARED};
  for (unsigned i = 0; i < sizeof mine / sizeof *mine; ++i)
    printf("%d ", mine[i] == other_shared[i]);
  int a = g(vt<X>);
  int b = g(VM::v<X>);
  printf("/ %d %d %d %d\n", a, b, other_local[0], other_local[1]);
}
