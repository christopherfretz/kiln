// The copy members of a class with an anonymous struct, against clang 22
// (WP-6272). At level 19: -level-19.cpp.
//@ std: c++20
//@ min-oracle: 22
//@ args: -Wno-defaulted-function-deleted
//@ skip(gcc): g++ allows no member with a constructor in an anonymous struct
#include "Inputs/anonymous-struct-copy-deleted.h"
