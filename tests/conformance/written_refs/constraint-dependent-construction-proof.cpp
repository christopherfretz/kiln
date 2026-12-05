// Adding an ADL candidate changes the value from each constructor and initializer.
// WP-4635, [temp.constr.atomic].
//@ std: c++20
//@ args: -fkiln-written-ref-keys -DPROOF
//@ written-refs: constraint-dependent-construction-proof.refs
#include "Inputs/constraint-dependent-construction.h"
