// With the members and the functions every partial specialization matches, and
// every key of failed-qualifier-member.cpp is another one.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-qualifier-member-proof.refs

#define PROOF
#include "failed-qualifier-member.cpp"
