// [expr.new]/9, [temp.inst]/4 (WP-6073): use-array-new-unbuilt-run.cpp with
// the initializers in a precompiled header.
//@ expect: run
//@ std: c++20
//@ pch: Inputs/use-array-new-unbuilt.h
//@ stdout: full 12 2 2
//@ stdout: full argument 12 2 2
//@ stdout: full never 12 2 2
//@ stdout: full never argument 12 2 2
//@ stdout: full member 12 2 2
//@ stdout: both 121255 6 6
//@ stdout: part 1255 4 4
//@ stdout: part argument 1255 4 4
#include "Inputs/use-array-new-unbuilt.inc"
