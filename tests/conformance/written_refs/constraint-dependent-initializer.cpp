// A resolved variable in a constraint can read a value computed by
// dependent lookup in its initializer ([temp.constr.atomic], WP-4618).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: constraint-dependent-initializer.refs
#include "Inputs/constraint-dependent-initializer.h"
