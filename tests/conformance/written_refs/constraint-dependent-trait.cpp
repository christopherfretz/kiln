// An enum value, constexpr body or dependent base can hide a lookup.
// WP-4635, [temp.constr.atomic].
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: constraint-dependent-trait.refs
#include "Inputs/constraint-dependent-trait.h"
