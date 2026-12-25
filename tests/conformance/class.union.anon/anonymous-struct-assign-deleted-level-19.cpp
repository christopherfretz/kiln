// As anonymous-struct-assign-deleted.cpp, at every level: kiln gives the same
// answers with -fclang-compat=19 (docs/status/deviations.md, WP-6272).
//@ std: c++20
//@ skip(clang): clang 19 answers yes for the traits and then refuses the copy itself
#include "Inputs/anonymous-struct-assign-deleted.h"
