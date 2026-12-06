// The supplied binding allows the partial to match.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-child-proof.refs

#define PROOF
#include "failed-partial-child.cpp"
