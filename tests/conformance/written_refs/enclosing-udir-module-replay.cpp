// enclosing-udir-module-image.cpp's unit replayed by the importer
// (spec/ast.md §18.3, WP-3901): the importer records the directives'
// holders by parsing; the same golden (the two files keep their code on
// the same lines).
//@ module: udir_mod=Inputs/udir_mod.cppm
//@ written-refs: enclosing-udir-module.refs
//@ args: -fkiln-written-refs
//@ std: c++20
//
import udir_mod;
int use() { return via() + inner_ns::k; }
