// A dependent value can exclude the partial, the function default and the
// class default's same-type check (WP-4636).
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
#include "Inputs/constraint-accepted-dependent-values.h"
