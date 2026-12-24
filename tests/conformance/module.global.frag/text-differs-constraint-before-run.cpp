// [over.match.best], [module.global.frag]/1, spec/modules.md §6 (WP-5893): a
// header with a constrained function template in a module and in its importer
// before the import, with another concept of as many tokens. These are two
// templates; the importer's is the more constrained one.
//@ expect: run
//@ std: c++20
//@ module: td_pick=Inputs/td-pick.cppm
//@ stdout: 2 1
#include "Inputs/td-pick.h"
#define PICK C2
#define VALUE 2
#include "Inputs/td-pick.inc"
import td_pick;
extern "C" int printf(const char *, ...);

int main() { printf("%d %d\n", pick(Y()), from_module()); }
