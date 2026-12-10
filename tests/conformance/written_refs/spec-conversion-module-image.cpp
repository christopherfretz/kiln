// The implicit conversions a template's definition builds whatever its
// arguments (size_t to int, to bool, an enumerator to int or long) have
// one row each, of the pattern, after the unit's declaration image
// (spec/ast.md §18.15, WP-5042): the importer, which makes G<int>'s
// members, f<int>'s default arguments and vt<int> again before it
// appends the unit's rows, keeps no row of those specializations, as a
// replay of the unit (spec-conversion-module-replay.cpp, same golden).
//@ module: scv=Inputs/spec_conversion_mod.cppm
//@ two-step
//@ written-refs: spec-conversion-module.refs
//@ args: -fkiln-written-refs -fkiln-bmi-image
//@ std: c++20
import scv;
int run() { return module_use() + f<int>(2) + G<long>::touch + (int)vt<long>; }
