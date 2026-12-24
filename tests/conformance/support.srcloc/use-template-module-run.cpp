// [support.srcloc.cons]/2, [temp.inst]/3, [module.interface], spec/ast.md
// §5.8 "Position" (WP-6073): use-template-run.cpp with the templates in a
// module and instantiated in its importer.
//@ expect: run
//@ std: c++20
//@ module: use_template=Inputs/use-template.cppm
//@ stdout: 84 values, 0 wrong
import use_template;
#include "Inputs/use-template.inc"
