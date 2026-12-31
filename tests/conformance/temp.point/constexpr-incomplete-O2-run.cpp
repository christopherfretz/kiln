// [expr.delete]: delete must run the destructor defined later.
//@ expect: run
//@ std: c++23
//@ args: -O2
//@ skip(clang): clang 19 and 22 check sizeof at the first use of the deleter
#include "Inputs/complete-delete.h"
