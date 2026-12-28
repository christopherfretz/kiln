// [temp.inst]/8, [basic.start.dynamic]/1 (WP-5852): the variables that a
// generic lambda called in a discarded statement names start in the order they
// are written, as those of any other body, although its definition held them
// back. The standard leaves the order open; clang 19 and 22 have this one.
//@ expect: run
//@ std: c++17
#include "Inputs/discarded-generic-lambda-order.h"
