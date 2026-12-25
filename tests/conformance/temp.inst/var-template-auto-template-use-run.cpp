//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 21 31 32 33 34 35 36 37 38 .
// WP-6004: an odr-use written in a template (its head, signature, constraint,
// alias, default argument, guide) defines and starts what it names.
#include "Inputs/var-template-auto-template-use.h"
#include "Inputs/var-template-auto-template-use-check.h"
