// operator-from-macro-module-image.cpp's unit replayed by the importer
// (spec/ast.md §18.2.1): the importer records the unit's names by
// parsing them; the same golden (the two files keep their code on the
// same lines; WP-3866).
//
//@ module: opmacro_mod=Inputs/opmacro_mod.cppm
//@ written-refs: operator-from-macro-module.refs
//@ args: -fkiln-written-refs
//@ std: c++20
//
import opmacro_mod;
bool run() { return om::eq({}, {}) && om::conv({}) == 0 && om::ptr(); }
