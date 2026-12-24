// [support.srcloc.cons]/2, [temp.inst]/3, [module.interface], spec/ast.md
// §5.8 "Position" (WP-6073): use-template-module-run.cpp from the module's
// declaration image.
//@ expect: run
//@ std: c++20
//@ module: use_template=Inputs/use-template.cppm
//@ args: -fkiln-bmi-image
//@ oracle: none
//@ skip(clang): a kiln flag; use-template-module-run.cpp runs clang
//@ stdout: 84 values, 0 wrong
import use_template;
#include "Inputs/use-template.inc"
