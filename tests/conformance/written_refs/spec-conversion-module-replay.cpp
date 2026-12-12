// spec-conversion-module-image.cpp's unit replayed by the importer
// (spec/ast.md §18.15, WP-5042): the dump the image import must give
// (the two files keep their code on the same lines).
//
//
//
//
//@ module: scv=Inputs/spec_conversion_mod.cppm
//
//@ written-refs: spec-conversion-module.refs
//@ args: -fkiln-written-refs
//@ std: c++20
import scv;
int run() { return module_use() + f<int>(2) + G<long>::touch + (int)vt<long>; }
