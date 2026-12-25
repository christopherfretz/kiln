// Itanium C++ ABI 5.1.5: the member templates of `O` are only declared here;
// an object of clang 19 defines them. Both compilers mangle the value of the
// alias argument, so each call finds its function: with a constant beside the
// operand, with two overloads that differ in the text of a string literal, and
// with a type trait over the pack (WP-6382).
//@ expect: run
//@ requires: clang<22
//@ std: c++20
//@ clang-unit: Inputs/inst-dependent-value-pack-mixed-link-def.cpp
//@ stdout: 3 1 2 4
extern "C" int printf(const char *, ...);
#include "Inputs/inst_dependent_value_pack_mixed_link.h"
int main() {
  printf("%d %d %d %d\n", O<A>::constant<long *>(nullptr), O<A>::string<long *>(nullptr), O<A>::string<long *>('a'),
         O<A>::trait<long *>(nullptr));
}
