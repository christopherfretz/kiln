// [temp.explicit]/14, [temp.inst]/5: this unit implicitly instantiates
// `TM<int>::h` and defines it (`linkonce_odr`); unit b (Inputs/
// emission-w5-extern-unit.cpp) declares `extern template struct TM<int>`
// and only references `h`, which the explicit instantiation definition in a
// third unit (Inputs/emission-w5-definition-unit.cpp) provides, as the
// standard requires of a program with an explicit instantiation
// declaration. The emission query answers OnUse(ImplicitInstantiation) for
// `h` here and Elsewhere(ExplicitInstDeclaration) in unit b, whatever this
// unit's `linkonce_odr` copy happens to provide at link time (spec/abi.md
// "Emission query"; crates/kiln_codegen/tests/emission_shapes.rs).
//@ expect: run
//@ unit: Inputs/emission-w5-extern-unit.cpp
//@ unit: Inputs/emission-w5-definition-unit.cpp
//@ stdout: 41 42
#include "Inputs/emission_w5.h"
extern "C" int printf(const char*, ...);
int b();
int a() {
  TM<int> t{1};
  return t.h();
}
int main() {
  int x = a();
  int y = b();
  printf("%d %d\n", x, y);
}
