// As anonymous-struct-copy-deleted.cpp, at every level: kiln gives the same
// answers with -fclang-compat=19 (docs/status/deviations.md, WP-6272).
//@ std: c++20
//@ skip(clang): clang 19 answers yes for the traits and then refuses the copy itself
//@ args: -Wno-defaulted-function-deleted
//@ skip(gcc): g++ allows no member with a constructor in an anonymous struct
#include "Inputs/anonymous-struct-copy-deleted.h"
