// The program of inst-dependent-value-pack-class-member.cpp at clang compat
// 22. A type trait over a pack is not evaluated in a pattern there: the
// specialization is chosen with the placeholder `false` and not again for the
// elements (WP-6347). kiln prints 22 22 22 22, also before WP-5845; clang 22
// prints 11 11 11 11.
//@ expect: run
//@ requires: clang>=22
//@ std: c++20
//@ xfail(kiln): the specialization is chosen with the placeholder of the trait (WP-6347)
//@ stdout: 11 11 11 11
#include "inst-dependent-value-pack-class-member.cpp"
