// The program of inst-dependent-value-pack-named-function.cpp at clang compat
// 22. A type trait over a pack is not evaluated in a pattern there: `tid` is
// chosen with the placeholder `false` and not again for the elements
// (WP-6028). kiln prints 4 4, also before WP-5845; clang 22 prints 2 2.
//@ expect: run
//@ requires: clang>=22
//@ std: c++20
//@ xfail(kiln): the function is chosen with the placeholder of the trait (WP-6028)
//@ stdout: 2 2
#include "inst-dependent-value-pack-named-function.cpp"
