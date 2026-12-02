// The second unit of ../templated-closure-linkage-two-units-run.cpp: the
// same closures' statics, and its own TU-local `X`.
#include "templated-closure-linkage.h"
void *DA::f(void *x) { return x; }
namespace { struct X { static constexpr int value = 2; }; }
void *other_shared[] = {SHARED};
int other_local[] = {g(vt<X>), g(VM::v<X>)};
