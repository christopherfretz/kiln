// The default arguments of the members of a class specialization the
// module unit instantiated (G<int>, by naming G<int>::touch) survive its
// declaration image ([temp.inst]/12, WP-5040): the importer defers them
// as replay does, and its dump is the one a replay of the unit gives
// (spec-member-default-module-replay.cpp has the same golden), with the
// spec=G<int>::o row of the overload set's default.
//@ module: smd=Inputs/spec_member_default_mod.cppm
//@ two-step
//@ written-refs: spec-member-default-module.refs
//@ args: -fkiln-written-refs -fkiln-bmi-image
//@ std: c++20
import smd;
int run() { G<int> a; return G<int>::g() + G<int>::o() + a() + a.v + G<int>::h(1) + G<int>::d() + G<int>::N::n() + module_use(); }
