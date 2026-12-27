// With the member and the function every partial specialization matches, and
// every key of failed-partial-variable.cpp is another one.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-variable-proof.refs

#define PROOF
#include "failed-partial-variable.cpp"
