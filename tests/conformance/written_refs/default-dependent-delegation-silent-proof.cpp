// The alias removes the last dependency. Kiln still accepts this world.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: default-dependent-delegation-silent-proof.refs

#define PROOF 1
#include "default-dependent-delegation-silent.cpp"
