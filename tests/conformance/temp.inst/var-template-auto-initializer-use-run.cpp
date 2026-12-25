//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 4 5 6 7 8 9 10 11 12 13! 14 15 16 17 18 19 20 .
// WP-6004: what an initializer uses that is only instantiated for the type.
#include "Inputs/var-template-auto-initializer-use.h"
#include "Inputs/var-template-auto-initializer-use-check.h"
