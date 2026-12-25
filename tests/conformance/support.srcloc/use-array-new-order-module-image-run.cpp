// [expr.new]/9, [temp.inst]/4, [module.interface] (WP-6073):
// use-array-new-order-module-run.cpp from the module's declaration image.
//@ expect: run
//@ std: c++20
//@ module: use_array_new_order=Inputs/use-array-new-order.cppm
//@ args: -fkiln-bmi-image
//@ oracle: none
//@ skip(clang): a kiln flag; use-array-new-order-module-run.cpp runs clang
//@ stdout: large, small 5555 2222
//@ stdout: small, large 2222 5555
//@ stdout: nested 22 55
//@ stdout: pending 222 5575 7
import use_array_new_order;
#include "Inputs/use-array-new-order.inc"
