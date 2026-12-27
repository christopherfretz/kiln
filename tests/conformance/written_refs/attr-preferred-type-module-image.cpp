// The type named in clang's `preferred_type` in a module unit (WP-6602,
// spec/ast.md §18.8, §18.10.2): the arguments' names leave no pattern node, so
// the unit keeps its declaration image and the image carries the entries;
// attr-preferred-type-module-replay.cpp has the same golden.
//@ module: attr_preferred_type_mod=Inputs/attr_preferred_type_mod.cppm
//@ two-step
//@ written-refs: attr-preferred-type-module.refs
//@ args: -fkiln-bmi-image
//@ std: c++20
import attr_preferred_type_mod;
sys::holder h;
sys::Pattern<sys::Box<int>> p;
