// The span of a name spelled in a macro a header defines (spec/ast.md
// §18.5, WP-3918): it ends at the end of the name, measured in the range
// the header's `#include` entered (before, measured in the buffer's own
// range, the end was lost and the span was empty): an explicit
// specialization's template name and a lambda's captures, expanded in
// the header and in the main file.
//@ written-refs: header-macro-span.refs
//@ args: -fkiln-written-refs
#include "Inputs/macro_span.h"
TRAITS_FOR(long)
POSITIVE(positive_in_main)
