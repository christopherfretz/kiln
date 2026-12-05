// Constraint evaluation reaches constructors and default member initializers.
// WP-4635, [temp.constr.atomic].
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: constraint-dependent-construction.refs
#include "Inputs/constraint-dependent-construction.h"
