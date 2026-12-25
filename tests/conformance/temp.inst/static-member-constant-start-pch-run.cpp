//@ expect: run
//@ std: c++20
//@ stdout: 23 23 | 23 23 | 23 23 | 23 23 | 3 3 3 | 11
//@ skip(clang): clang 19/22 start the constant ones first (static-member-constant-start-run.cpp)
//@ pch: Inputs/static-member-constant-start.h
// WP-6004: static-member-constant-start-run.cpp through a precompiled header.
#include "Inputs/static-member-constant-start.h"
#include "Inputs/static-member-constant-start-check.h"
