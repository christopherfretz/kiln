// A module unit's using-directives hold their names (spec/ast.md §18.3,
// WP-3901); the image carries the holders (§18.10.2), so the importer's
// dump is the one a replay of the unit gives
// (enclosing-udir-module-replay.cpp has the same golden).
//@ module: udir_mod=Inputs/udir_mod.cppm
//@ two-step
//@ written-refs: enclosing-udir-module.refs
//@ args: -fkiln-written-refs -fkiln-bmi-image
//@ std: c++20
import udir_mod;
int use() { return via() + inner_ns::k; }
