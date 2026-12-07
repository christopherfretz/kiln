// Supplying the conversion target types and functions flips every partial to match.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-conversion-proof.refs

#define PROOF
#include "failed-partial-conversion.cpp"
