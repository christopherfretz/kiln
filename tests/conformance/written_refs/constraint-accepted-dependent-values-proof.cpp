// The added overload makes the partial and function default usable. Their
// dependent value evidence must reach the outer constraint (WP-4636).
//@ std: c++20
//@ args: -fkiln-written-ref-keys -DPROOF
//@ written-refs: constraint-accepted-dependent-values-proof.refs
#include "Inputs/constraint-accepted-dependent-values.h"
