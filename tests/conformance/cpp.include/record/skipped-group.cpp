// [cpp.cond]/6, [cpp.include]: inclusion directives (`#include`,
// `#include_next`, `#import`, `#embed`) in skipped groups are recorded in
// `PpRecord::skipped_inclusions()` with their raw operand (`header-name`,
// `macro`, or `malformed`) and enclosing conditional, without macro expansion,
// lookup, or diagnostics (spec/pp.md "Preprocessing record", WP-3728).
//@ expect: compile-ok
//@ strict-diags
//@ pp-record: skipped-group.record
#define HDR "never-expanded.h"
#if 0
#include "y.h"
#include_next <a.h>
#import "b.h"
#include HDR
#embed "data.bin" limit(4)
#if NESTED
#include "dead.h"
#endif
#include "unterminated
#include <x
#include
#endif
int ok;
