// [class.compare.secondary]/2: a defaulted `!=`, `<`, `<=`, `>` or `>=` is
// deleted when `(x <=> y) @ 0` has no usable candidate, when the result does
// not convert to `bool`, and when the rewritten candidate is ambiguous with
// its own reversed form, so a constraint or a decltype that uses it is not
// satisfied. It was an error, or satisfied (WP-5610).
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wno-defaulted-function-deleted -Wno-ambiguous-reversed-operator
#include "Inputs/unusable-result.inc"
