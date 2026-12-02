// [cpp.pragma], [cpp.replace], [cpp.cond]: a volatile macro that pushes
// `M` is mentioned in stable text, and a stable pop follows. Without the
// volatile files `OWN_PUSH` is a plain identifier and `M` ends as 1; here
// it ends as 0. The final `#if M` read diverges (indirect), and the rows
// after it in the same conditional are influenced (spec/pp.md "Shadow
// preprocessing").
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): kiln-only flags
//@ args: -fkiln-pp-record -fkiln-pp-shadow-volatile=%{test_dir}/Inputs/own
//@ pp-record: stack-havoc.record
#include "Inputs/own/pp.h"
#define M 0
OWN_PUSH
#undef M
#define M 1
OWN_POP
#if M
#error taken
#else
#endif
