//@ expect: run
//@ std: c++20
//@ stdout: 23 23 23 23 | 23 23 23 23 | 23 23 23 23 | 23 23 23 23 | 23 23 23 23 | 23 23 23 23 | 4 2 2 2
//@ stdout: 26
// WP-6004: a variable that the end of the unit starts reads a constant that a
// function uses, too: the constant starts between the two, as with clang 19/22 and
// g++ 14/16.1. It read 0 of the first and was 1.
#include "Inputs/var-template-constant-again-uses.h"
#include "Inputs/var-template-constant-again-check.h"
