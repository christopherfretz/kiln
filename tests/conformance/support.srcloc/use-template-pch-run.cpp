// [support.srcloc.cons]/2, [temp.inst]/3, spec/ast.md §5.8 "Position"
// (WP-6073): use-template-run.cpp with the templates precompiled and
// instantiated here, and with std::source_location in place of
// __builtin_LINE().
//@ expect: run
//@ std: c++20
//@ args: -DUSE_SOURCE_LOCATION
//@ pch: Inputs/use-template.h
//@ stdout: 84 values, 0 wrong
#include "Inputs/use-template.inc"
