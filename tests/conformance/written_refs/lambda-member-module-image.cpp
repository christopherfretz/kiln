// A unit whose interface instantiated G<int>, whose lambda members come
// with the declaration image's bodies, makes no image (spec/modules.md
// §11.11, WP-5041: "a specialization of a class template with an
// instantiated static data member initializer the image carries in its
// bodies"); the importer replays it, and its written references are the
// replay's (lambda-member-module-replay.cpp, same golden).
//@ module: lmm=Inputs/lambda_member_mod.cppm
//@ two-step
//@ written-refs: lambda-member-module.refs
//@ args: -fkiln-written-refs -fkiln-bmi-image
//@ std: c++20
import lmm;
int run() { typename G<int>::L l = G<int>::lam; return l(1) + G<int>::v + module_use(); }
