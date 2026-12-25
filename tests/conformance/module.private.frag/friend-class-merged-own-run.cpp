// [module.reach]/3: the same class, defined by a header in the private module
// fragment of `mm` and in this unit (WP-6408).
//@ expect: run
//@ std: c++20
//@ module: mm=Inputs/friend-class-merged.cppm
//@ skip(clang): clang 19 and 22 do not find `g` when the import stands before the header
import mm;
#include "Inputs/friend-class-merged.h"

int main() { Shared x; return g(x) + one() - 2; }
