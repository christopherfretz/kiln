// An added ADL candidate changes the result in each constraint.
// WP-4635, [temp.constr.atomic].
//@ std: c++20
//@ args: -fkiln-written-ref-keys -DPROOF
//@ written-refs: constraint-dependent-trait-proof.refs
#include "Inputs/constraint-dependent-trait.h"
