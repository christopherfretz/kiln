// The address of a specialization with a deduced return type taken in an
// alias template, through a module file's image (spec/ast.md §18.10.2,
// §18.14.5, WP-5126): the unit's keys come whole with their accounts, and
// the importer's uses of the same and of new specializations verify. The
// dump is the one a replay of the unit gives
// (addr-deduced-return-module-replay.cpp has the same golden).
//@ module: addr_deduced_return_mod=Inputs/addr_deduced_return_mod.cppm
//@ two-step
//@ written-refs: addr-deduced-return-module.refs
//@ args: -fkiln-written-ref-keys -fkiln-bmi-image
//@ std: c++26
import addr_deduced_return_mod;
int use() { return am::x_addr_auto_A<int>::value + am::x_addr_auto_A<long>::value + am::x_addr_A<long>::value + am::x_addr_mf_A<long>::value + am::x_addr_ovs_A<long>::value + am::in_unit(); }
