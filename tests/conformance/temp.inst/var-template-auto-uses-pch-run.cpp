//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 21 31 32 33 34 35 36 37 38 | 1 2 3 4 5 6 7 8 9 10 11 12 13! 14 15 16 17 18 19 20 .
//@ pch: Inputs/var-template-auto-uses.h
//@ skip(clang): clang 19/22 start what is only named in a PCH, too
// WP-6004: var-template-auto-{template,initializer}-use-run.cpp through a
// precompiled header: the answer is the text's (docs/status/deviations.md).
#include "Inputs/var-template-auto-uses.h"
#include "Inputs/var-template-auto-uses-check.h"
