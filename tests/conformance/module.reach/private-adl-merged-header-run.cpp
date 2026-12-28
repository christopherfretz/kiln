// [module.reach]/3, [basic.lookup.argdep]/4 (WP-5941). The importer
// includes the header itself after x included it in its private fragment.
//@ expect: run
//@ std: c++20
//@ module: x=Inputs/private-adl-merged-x.cppm
//@ stdout: 3 1
import x;
#include "Inputs/private-adl-merged.h"
extern "C" int printf(const char *, ...);
int main() { n::S s{3}; printf("%d %d\n", g(s), local()); }
