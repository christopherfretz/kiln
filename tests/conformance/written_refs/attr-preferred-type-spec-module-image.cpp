// `preferred_type` arguments that make a specialization or a closure which
// nothing else in the module unit holds (WP-6602, spec/ast.md §18.8): the
// declaration image carries them for the entries that name them.
// attr-preferred-type-spec-module-replay.cpp has the same golden, and
// `preferred_type_corpus_units_have_an_image` (`written_refs_carry.rs`)
// asserts that there is an image and that it is read.
//@ module: attr_preferred_type_spec_mod=Inputs/attr_preferred_type_spec_mod.cppm
//@ two-step
//@ written-refs: attr-preferred-type-spec-module.refs
//@ args: -fkiln-bmi-image
//@ std: c++20
import attr_preferred_type_spec_mod;
sys::holder h;
sys::Pattern<int> p;
