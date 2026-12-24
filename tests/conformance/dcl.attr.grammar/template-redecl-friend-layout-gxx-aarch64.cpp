// [class.friend], [dcl.attr.grammar], GNU `packed` / `aligned`: a friend
// declaration's layout attributes hold for the class, wherever its definition
// stands. As g++ 13, 14 and 16.1; docs/status/deviations.md,
// spec/sema-templates.md "Attributes of a specialization" (WP-5800).
//@ expect: compile-ok
//@ std: c++20
//@ args: --target=aarch64-unknown-linux-gnu
//@ skip(clang): clang 19 and 22 give or drop them by where the definition stands
#include "Inputs/template-redecl-friends-gxx.h"
