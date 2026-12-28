// The type named in clang's `preferred_type` in a module unit (WP-6602,
// spec/ast.md §18.8, §18.10.2), imported through the unit's declaration
// image: an enumeration, a member type and dependent names. The image has
// the entries; attr-preferred-type-module-replay.cpp has the same golden.
// That there is an image, and that it is read, is asserted by
// `preferred_type_corpus_units_have_an_image` (`written_refs_carry.rs`).
//@ module: attr_preferred_type_mod=Inputs/attr_preferred_type_mod.cppm
//@ two-step
//@ written-refs: attr-preferred-type-module.refs
//@ args: -fkiln-bmi-image
//@ std: c++20
import attr_preferred_type_mod;
sys::holder h;
sys::Pattern<sys::Box<int>> p;
