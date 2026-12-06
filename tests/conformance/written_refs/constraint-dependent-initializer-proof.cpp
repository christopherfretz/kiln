// Adding an overload changes the value read by the same resolved
// variable rows ([temp.constr.atomic], WP-4618).
//@ std: c++20
//@ args: -fkiln-written-ref-keys -DPROOF
//@ written-refs: constraint-dependent-initializer-proof.refs
#include "Inputs/constraint-dependent-initializer.h"
