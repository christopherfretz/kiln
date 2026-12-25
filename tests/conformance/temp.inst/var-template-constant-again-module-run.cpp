//@ expect: run
//@ std: c++20
//@ stdout: 23 23 23 23 | 23 23 23 23 | 23 23 23 23 | 23 23 23 23 | 23 23 23 23 | 23 23 23 23 | 4 2 2 2
//@ stdout: 26
//@ module: constant_again=Inputs/var-template-constant-again.cppm
//@ skip(clang): with an imported template clang 19/22 leave the constant first if `c` is used before it
// WP-6004: var-template-constant-again-run.cpp with the templates of a named
// module: the answer is the text's.
import constant_again;
#define IMPORTED
#include "Inputs/var-template-constant-again-uses.h"
#include "Inputs/var-template-constant-again-check.h"
