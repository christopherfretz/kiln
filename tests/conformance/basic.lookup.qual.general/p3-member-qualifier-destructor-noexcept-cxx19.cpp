// p3-member-qualifier-destructor-noexcept.cpp at level 19: the same answers.
// clang 19 does not look `N` up in the class ("use of undeclared identifier 'N'"
// in a function template), so its concept is false and it takes the other overload
// (WP-6274).
//@ std: c++20
//@ args: -fclang-compat=19
//@ skip(clang): clang 19 rejects the access, and the option is kiln's
#include "p3-member-qualifier-destructor-noexcept.cpp"
