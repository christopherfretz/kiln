// spec-member-default-module-image.cpp's unit replayed by the importer
// ([temp.inst]/12, WP-5040): the dump the image import must give (the
// two files keep their code on the same lines).
//
//
//
//@ module: smd=Inputs/spec_member_default_mod.cppm
//
//@ written-refs: spec-member-default-module.refs
//@ args: -fkiln-written-refs
//@ std: c++20
import smd;
int run() { G<int> a; return G<int>::g() + G<int>::o() + a() + a.v + G<int>::h(1) + G<int>::d() + G<int>::N::n() + module_use(); }
