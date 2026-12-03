// [meta.reflection.layout]: alignment_of measures the alignment requested
// by the reflected type, including GNU aligned typedefs under cv and
// decltype. The reflected type's ordinary identity is unchanged.
//@ args: -freflection -I tests/support
//@ skip(clang): clang does not implement P2996 reflection
//@ expect: compile-ok
//@ strict-diags
//@ oracle: gcc
#ifdef __KILN__
#include "kiln_meta.h"
#else
#include <meta>
#endif
using namespace std::meta;

typedef int A8 [[gnu::aligned(16)]];
using Nested = A8;
A8 x;
const A8 y = 0;
const Nested z = 0;

static_assert(alignment_of(^^const A8) == 16);
static_assert(alignment_of(^^decltype(x)) == 16);
static_assert(alignment_of(^^decltype(y)) == 16);
static_assert(alignment_of(^^decltype(z)) == 16);
static_assert(alignment_of(^^Nested) == 16);
static_assert(alignment_of(^^int) == alignof(int));
static_assert(size_of(^^decltype(x)) == sizeof(int));
static_assert(^^const A8 == ^^const int);
static_assert(^^decltype(x) == ^^int);
static_assert(!is_type_alias(^^decltype(x)) && !is_type_alias(^^const A8));
