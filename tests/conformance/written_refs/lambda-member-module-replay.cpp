// lambda-member-module-image.cpp's unit replayed by the importer
// (spec/modules.md §11.11, WP-5041): the dump the image import must give
// (the two files keep their code on the same lines).
//
//
//
//@ module: lmm=Inputs/lambda_member_mod.cppm
//
//@ written-refs: lambda-member-module.refs
//@ args: -fkiln-written-refs
//@ std: c++20
import lmm;
int run() { typename G<int>::L l = G<int>::lam; return l(1) + G<int>::v + module_use(); }
