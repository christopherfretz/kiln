// [cpp.pragma]: a volatile header's balanced push, rebinding and pop
// leaves the stable binding of `M` the same in every variant, so the read
// in the stable header entered from the stable main file stays the same
// (spec/pp.md "Shadow preprocessing").
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): kiln-only flags
//@ args: -fkiln-pp-record -fkiln-pp-shadow-volatile=%{test_dir}/Inputs/own
//@ pp-record: balanced.record
#define M 1
#include "Inputs/own/balanced.h"
#include "Inputs/dep/dep.h"
static_assert(DEP_M == 1);
