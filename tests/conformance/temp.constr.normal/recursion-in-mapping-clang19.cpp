// [temp.constr.normal]/1.4 at level 19: an argument of a concept-id that
// asks for the normal form it is part of (WP-5802).
//@ expect: compile-ok
//@ std: c++20
//@ requires: clang<22
#include "Inputs/recursion-in-mapping.h"
