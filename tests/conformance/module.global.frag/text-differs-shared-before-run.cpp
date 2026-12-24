// [basic.def.odr]/15, [module.global.frag]/1, spec/modules.md §6 (WP-5893):
// a header in a module and in its importer before the import. The bodies differ in the same number of tokens; the
// functions have external linkage and are the same entities, so one
// definition is used and the others are no redefinitions, nor are their
// default arguments. (Which definition is used is not specified.)
//@ expect: run
//@ std: c++20
//@ module: td_shared_a=Inputs/td-shared-a.cppm
#define VALUE 2
#define CHECK(x) ((void)(0))
#include "Inputs/td-shared.inc"
import td_shared_a;

int main() {
  int here = all(), there = from_a();
  return here >= 18 && here <= 36 && there >= 18 && there <= 36 ? 0 : 1;
}
