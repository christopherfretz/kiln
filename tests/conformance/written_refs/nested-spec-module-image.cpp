// The specializations the unit's initializers and default arguments
// name, nested in the ones the interface names (vt3<int> names vt2<int>,
// which names vt<int> and vt<int *>; f<int>'s default argument names
// G<int>::touch and vt2<int>), have their rows after the unit's
// declaration image (spec/modules.md §11.11, WP-5044): the importer,
// which makes them again while it reads the image, does so once the
// unit's rows and pattern nodes are in, so it records what a replay of
// the unit records (nested-spec-module-replay.cpp, same golden) and no
// spec-miss.
//@ module: nsm=Inputs/nested_spec_mod.cppm
//@ two-step
//@ written-refs: nested-spec-module.refs
//@ args: -fkiln-written-refs -fkiln-bmi-image
//@ std: c++20
import nsm;
int run() { return module_use() + vt2<long> + vd<int>; }
