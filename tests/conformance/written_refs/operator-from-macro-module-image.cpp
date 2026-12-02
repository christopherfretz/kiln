// A module image carries the expression location of an entry whose
// range was mapped into one location space (spec/ast.md §18.2.1,
// §18.11.2: `operator` spelled by a macro, `==` in the file); the
// importer's dump equals a replay's (operator-from-macro-module-replay.cpp
// has the same golden; WP-3866).
//@ module: opmacro_mod=Inputs/opmacro_mod.cppm
//@ two-step
//@ written-refs: operator-from-macro-module.refs
//@ args: -fkiln-written-refs -fkiln-bmi-image
//@ std: c++20
import opmacro_mod;
bool run() { return om::eq({}, {}) && om::conv({}) == 0 && om::ptr(); }
