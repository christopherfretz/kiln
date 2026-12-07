// ADL changes the dependent initializer reached through each construction.
// WP-4647, [class.base.init], [temp.constr.atomic].
//@ std: c++20
//@ args: -fkiln-written-ref-keys -DPROOF
//@ written-refs: constraint-implicit-subobject-proof.refs
#include "Inputs/constraint-implicit-subobject.h"
