// [meta.reflection.layout], [module.interface]: the carried result's
// identity and typedef alignment survive import independently.
//@ std: c++26
//@ args: -freflection -I tests/support
//@ skip(clang): clang does not implement P2996 reflection
//@ expect: compile-ok
//@ strict-diags
//@ module: carried_aligned_reflections=Inputs/carried_aligned_reflections.cppm
#include "kiln_meta.h"
import carried_aligned_reflections;
using std::meta::alignment_of;
static_assert(from_cv == (^^const int) && from_decltype == (^^int));
static_assert(from_cv != from_decltype && boxed.r == from_decltype);
static_assert(alignment_of(from_cv) == 16);
static_assert(alignment_of(from_decltype) == 16);
static_assert(alignment_of(boxed.r) == 16);
static_assert(alignment_of(^^const int) == alignof(int));
static_assert(wrapped == std::meta::reflect_constant(^^const int));
static_assert(alignment_of(std::meta::extract<std::meta::info>(wrapped)) == 16);
