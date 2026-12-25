// Itanium C++ ABI 5.1.5: `O<A>::g<long>` is only declared here and is defined
// by an object of clang. At clang compat 19 both compilers mangle the value of
// the alias argument, `sizeof(..) == pointer_size`: the part that holds the
// pack is evaluated, and the constant beside it does not name the pack
// (WP-5845).
//@ expect: run
//@ requires: clang<22
//@ std: c++20
//@ clang-unit: Inputs/inst-dependent-value-pack-constant-def.cpp
//@ stdout: 3
extern "C" int printf(const char *, ...);
#include "Inputs/inst_dependent_value_pack_constant.h"
extern template int O<A>::g<long>(long);
int main() { printf("%d\n", O<A>::g<long>(1)); }
