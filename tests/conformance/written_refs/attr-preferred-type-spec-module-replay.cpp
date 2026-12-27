// attr-preferred-type-spec-module-image.cpp's unit replayed by the importer
// (WP-6602, spec/ast.md §18.8): the same golden (the two files keep their
// code on the same lines).
//
//
//
//@ module: attr_preferred_type_spec_mod=Inputs/attr_preferred_type_spec_mod.cppm
//@ written-refs: attr-preferred-type-spec-module.refs
//
//
//@ std: c++20
import attr_preferred_type_spec_mod;
sys::holder h;
sys::Pattern<int> p;
