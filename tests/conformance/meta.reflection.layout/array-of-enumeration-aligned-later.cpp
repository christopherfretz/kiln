// [meta.reflection.layout]: size_of an array of an enumeration written before the
// definition that raises the alignment to 8 is its `sizeof`.
//@ args: -freflection -I tests/support
//@ skip(clang): clang does not implement P2996 reflection
//@ skip(gcc): ignores the attribute of the definition
//@ expect: compile-ok
//@ strict-diags
#include "kiln_meta.h"
enum E : char;
typedef E A[3];
typedef E Rows[2][3];
typedef A Attributed[2] __attribute__((aligned(4)));
struct M { A m[4]; };
enum __attribute__((aligned(8))) E : char { X };
A a;
static_assert(std::meta::size_of(^^A) == sizeof(A) && sizeof(A) == 3);
static_assert(std::meta::size_of(^^Rows) == sizeof(Rows) && sizeof(Rows) == 6);
static_assert(std::meta::size_of(^^Attributed) == sizeof(Attributed) && sizeof(Attributed) == 6);
static_assert(std::meta::size_of(^^M::m) == sizeof(M::m) && sizeof(M::m) == 12);
static_assert(std::meta::size_of(^^a) == sizeof(a));
