// p3-member-qualifier-own-class-as-base-diag.cpp at level 19: clang 19 takes a base that
// is the current instantiation for a dependent one, so it accepts the three lines, which
// are never instantiated; clang 22 and g++ 13, 14 and 16.1 reject them (WP-5817).
//@ expect: compile-ok
//@ args: -fclang-compat=19
//@ skip(clang): the option is kiln's
#include "p3-member-qualifier-own-class-as-base-diag.cpp"
