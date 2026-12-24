// [class.prop]/1, [expr.prim.lambda.closure]/13: a closure with a captured
// `const` object is trivially copyable exactly if a closure with a captured
// non-`const` one is. C++17; see the header (WP-6272).
//@ std: c++17
//@ oracle: gcc
//@ strict-diags
#include "Inputs/trivially-copyable-const-capture.h"
