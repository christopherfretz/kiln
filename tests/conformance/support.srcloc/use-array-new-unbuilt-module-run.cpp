// [expr.new]/9, [temp.inst]/4, [module.interface] (WP-6073):
// use-array-new-unbuilt-run.cpp with the initializers in a module.
//@ expect: run
//@ std: c++20
//@ module: use_array_new_unbuilt=Inputs/use-array-new-unbuilt.cppm
//@ stdout: full 12 2 2
//@ stdout: full argument 12 2 2
//@ stdout: full never 12 2 2
//@ stdout: full never argument 12 2 2
//@ stdout: full member 12 2 2
//@ stdout: both 121255 6 6
//@ stdout: part 1255 4 4
//@ stdout: part argument 1255 4 4
import use_array_new_unbuilt;
#include "Inputs/use-array-new-unbuilt.inc"
