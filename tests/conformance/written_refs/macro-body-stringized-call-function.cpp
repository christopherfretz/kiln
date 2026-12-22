// Call spelled in an outer macro's body and stringized by an inner macro in an
// ordinary function (reduced from real code, WP-5512).
//@ written-refs: macro-body-stringized-call-function.refs
//@ args: --target=aarch64-unknown-linux-gnu -fkiln-written-refs
//@ std: c++20
#include "Inputs/macro_body_stringized_call.h"
int run(int x) { return OUTER(x, 1); }
