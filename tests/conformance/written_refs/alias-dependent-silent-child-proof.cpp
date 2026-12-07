// Clang resolves W<A>::value to true and diagnoses a redefinition here.
// Kiln still accepts the source and must retain evidence of the incomplete lookup.
//@ std: c++20
//@ args: -fkiln-written-ref-keys -DPROOF=1
//@ written-refs: alias-dependent-silent-child-proof.refs

#include "alias-dependent-silent-child.cpp"
