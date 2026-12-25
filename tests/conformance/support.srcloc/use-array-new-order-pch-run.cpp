// [expr.new]/9, [temp.inst]/4 (WP-6073): use-array-new-order-run.cpp with
// the initializers in a precompiled header.
//@ expect: run
//@ std: c++20
//@ pch: Inputs/use-array-new-order.h
//@ stdout: large, small 5555 2222
//@ stdout: small, large 2222 5555
//@ stdout: nested 22 55
//@ stdout: pending 222 5575 7
#include "Inputs/use-array-new-order.inc"
