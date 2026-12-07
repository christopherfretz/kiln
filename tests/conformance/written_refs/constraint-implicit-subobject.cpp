// Implicit subobject construction reaches a dependent member initializer.
// WP-4647, [class.base.init], [temp.constr.atomic].
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: constraint-implicit-subobject.refs
#include "Inputs/constraint-implicit-subobject.h"
