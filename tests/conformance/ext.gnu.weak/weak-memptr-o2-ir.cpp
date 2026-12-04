// GNU `weak` / clang `weak_import` pointer-to-member-function null checks at
// -O2 (WP-4376): the runtime null guard against `extern_weak` survives
// optimization, matching clang 19 and 22.
//@ expect: ir
//@ std: c++20
//@ args: -O2
#include "Inputs/weak-memptr.h"
