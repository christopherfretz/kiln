// WP-3971: `#define` and `#undef` inside `-include` and `-imacros` files — and
// transitively in files `#include`d from them — carry `forced-include` and
// `cmdline` provenance into downstream conditionals (spec/pp.md "Preprocessing
// record").
//@ expect: compile-ok
//@ strict-diags
//@ args: -include %{test_dir}/Inputs/forced_pre.h -imacros %{test_dir}/Inputs/forced_imacros.h
//@ pp-record: forced-include-provenance.record
#ifdef _GNU_SOURCE
#include "own.h"
#endif
#ifdef FORCED_SUB
#define DERIVED_SUB 1
#endif
#ifdef IMACROS_MAC
int ok = FORCED_TOP + FORCED_SUB + IMACROS_MAC + DERIVED_SUB;
#endif
