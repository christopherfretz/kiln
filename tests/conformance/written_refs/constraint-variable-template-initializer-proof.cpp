// WP-4629: ADL in the initializer changes the caller's satisfaction.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: constraint-variable-template-initializer-proof.refs
#define PROOF
#include "Inputs/constraint-variable-template-initializer.h"
