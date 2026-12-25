// [module.global.frag]/1: the functions of a header that the module and its
// importer both include are the module's candidates too, whichever text declared
// them last; here the importer includes the header before the import (WP-6408).
//@ expect: run
//@ std: c++20
//@ module: aocs=Inputs/adl-own-context-shared.cppm
#include "Inputs/adl-own-context-shared.h"
import aocs;

int main() {
  n::S s{};
  return in() == 393 && call(s) == 3 ? 0 : 1;
}
