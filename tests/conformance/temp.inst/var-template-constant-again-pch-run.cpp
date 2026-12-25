//@ expect: run
//@ std: c++20
//@ stdout: 23 23 23 23 | 23 23 23 23 | 23 23 23 23 | 23 23 23 23 | 23 23 23 23 | 23 23 23 23 | 4 2 2 2
//@ stdout: 26
//@ pch: Inputs/var-template-constant-again-uses.h
// WP-6004: var-template-constant-again-run.cpp through a precompiled header.
#include "Inputs/var-template-constant-again-uses.h"
#include "Inputs/var-template-constant-again-check.h"
