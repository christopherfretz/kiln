//@ expect: run
//@ std: c++20
//@ stdout: 0 0 0 0 0 0 0 0 0
//@ stdout: 5 5 5
//@ pch: Inputs/static-member-unevaluated.h
//@ skip(clang): clang 19/22 start some of the named ones from a PCH only
// WP-6004: static-member-unevaluated-run.cpp through a precompiled header.
#include "Inputs/static-member-unevaluated.h"
#include "Inputs/static-member-unevaluated-check.h"
