//@ expect: run
//@ std: c++20
//@ header-unit: "Inputs/var-template-auto-named-only.h"
//@ skip(clang): clang 19/22 start `plain<3>` and its like from a header unit
// WP-6004: as var-template-auto-named-only-pch-run.cpp for a header unit and its
// importer.
import "Inputs/var-template-auto-named-only.h";
#include "Inputs/var-template-auto-named-only-check.h"
