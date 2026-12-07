// Supplying the destructor types and conversion targets flips every alias,
// default argument, and partial specialization to succeed.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-alias-default-special-ids-proof.refs

#define PROOF
#include "failed-alias-default-special-ids.cpp"
