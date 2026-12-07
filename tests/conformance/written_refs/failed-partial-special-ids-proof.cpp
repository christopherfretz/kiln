// Supplying the destructor types, operators, and member template flips every partial to match.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-special-ids-proof.refs

#define PROOF
#include "failed-partial-special-ids.cpp"
