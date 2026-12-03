// [module.import], spec/modules.md §4 (WP-4165):
// `export import` inside a header unit is accepted, matching clang 19 and 22.
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wno-experimental-header-units
//@ as-header-unit
//@ two-step
//@ header-unit: "Inputs/huei-inner.h"
export import "Inputs/huei-inner.h";
inline int huei_outer() { return huei_inner() + HUEI_INNER_MACRO; }
