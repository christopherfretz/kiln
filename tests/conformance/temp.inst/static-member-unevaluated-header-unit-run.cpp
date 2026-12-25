//@ expect: run
//@ std: c++20
//@ stdout: 0 0 0 0 0 0 0 0 0
//@ stdout: 5 5 5
//@ header-unit: "Inputs/static-member-unevaluated.h"
//@ skip(clang): clang 19/22 start some of the named ones from a header unit only
// WP-6004: static-member-unevaluated-run.cpp through a header unit.
import "Inputs/static-member-unevaluated.h";
#include "Inputs/static-member-unevaluated-check.h"
