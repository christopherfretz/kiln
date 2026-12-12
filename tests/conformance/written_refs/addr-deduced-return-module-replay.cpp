// The address of a specialization with a deduced return type taken in an
// alias template, in a replayed module unit (spec/ast.md §18.14.5,
// WP-5126): the importer records the unit's keys by parsing it, in its own
// table; addr-deduced-return-module-image.cpp, built from the image, has
// the same golden (the two files keep their code on the same lines).
//
//@ module: addr_deduced_return_mod=Inputs/addr_deduced_return_mod.cppm
//@ written-refs: addr-deduced-return-module.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++26
//
import addr_deduced_return_mod;
int use() { return am::x_addr_auto_A<int>::value + am::x_addr_auto_A<long>::value + am::x_addr_A<long>::value + am::x_addr_mf_A<long>::value + am::x_addr_ovs_A<long>::value + am::in_unit(); }
