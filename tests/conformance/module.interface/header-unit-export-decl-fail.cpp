// [module.interface]/1, spec/modules.md §4 (WP-4165):
// while `export import` is accepted in a header unit, ordinary `export`
// declarations remain rejected, matching clang 19 and 22.
//@ expect: compile-fail
//@ std: c++20
//@ args: -Wno-experimental-header-units
//@ as-header-unit
export inline int f() { return 1; }
