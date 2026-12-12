// nested-spec-module-image.cpp's unit replayed by the importer
// (spec/modules.md §11.11, WP-5044): the dump the image import must give
// (the two files keep their code on the same lines).
//
//
//
//
//
//
//@ module: nsm=Inputs/nested_spec_mod.cppm
//
//@ written-refs: nested-spec-module.refs
//@ args: -fkiln-written-refs
//@ std: c++20
import nsm;
int run() { return module_use() + vt2<long> + vd<int>; }
