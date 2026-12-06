// The supplied condition allows the alias substitution to succeed.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-alias-enable-proof.refs

#define PROOF
#include "failed-alias-enable.cpp"
