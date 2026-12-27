// `preferred_type` arguments that make a specialization or a closure
// (WP-6602, spec/ast.md §18.8): the unit has no declaration image although
// one is asked for, and the importer has the rows of a replay.
// attr-preferred-type-spec-module-replay.cpp has the same golden, and
// `preferred_type_corpus_units_have_an_image` (`written_refs_carry.rs`)
// asserts that there is no image, and why.
//@ module: attr_preferred_type_spec_mod=Inputs/attr_preferred_type_spec_mod.cppm
//@ two-step
//@ written-refs: attr-preferred-type-spec-module.refs
//@ args: -fkiln-bmi-image
//@ std: c++20
import attr_preferred_type_spec_mod;
sys::holder h;
sys::Pattern<int> p;
