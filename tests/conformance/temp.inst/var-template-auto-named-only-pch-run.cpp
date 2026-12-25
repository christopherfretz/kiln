//@ expect: run
//@ std: c++20
//@ pch: Inputs/var-template-auto-named-only.h
//@ skip(clang): clang 19/22 start `plain<3>` and its like from a PCH only
// WP-6004: as var-template-auto-named-only-run.cpp, with the naming and the using
// half on either side of a precompiled header. The answer is the text's
// (docs/status/deviations.md).
#include "Inputs/var-template-auto-named-only.h"
#include "Inputs/var-template-auto-named-only-check.h"
