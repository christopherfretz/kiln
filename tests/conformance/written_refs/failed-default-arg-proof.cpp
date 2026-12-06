// The supplied nested type allows the default template argument to succeed.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-default-arg-proof.refs

#define PROOF
#include "failed-default-arg.cpp"
