// [meta.reflection.result], [expr.const]: the elements of an array that is
// `const` and not `constexpr` are not usable in constant expressions
// (double), so reflect_constant_array(a) is not a constant expression.
// kiln accepts it (WP-6057): today's answer, not the right one. GCC 16.1
// rejects both ("the value of 'a' is not usable in a constant
// expression"). kiln rejected the second until the evaluation of an
// initializer went past a division by zero, for another reason
// ("subobject of type 'double' is not initialized").
//@ expect: compile-ok
//@ args: -freflection -I tests/support
//@ skip(clang): clang 19 does not implement P2996 reflection
//@ xfail(gcc): GCC 16.1 rejects both
#include "kiln_meta.h"

const double a[2] = {1.0, 2};
constexpr auto ra = std::meta::reflect_constant_array(a);

const double b[2] = {1.0 / 0.0, 2};
constexpr auto rb = std::meta::reflect_constant_array(b);
