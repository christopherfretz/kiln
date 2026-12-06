// An ADL candidate flips each constraint through its subobject constructors.
// [class.base.init], [temp.constr.atomic]. WP-4647.
//@ std: c++20
//@ args: -std=gnu++20 -DPROOF
#include "Inputs/constraint-subobject-paths.h"
