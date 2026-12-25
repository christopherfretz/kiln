//@ expect: run
//@ std: c++20
//@ stdout: 23 23 | 23 23 | 23 23 | 23 23 | 3 3 3 | 11
//@ skip(clang): clang 19/22 print 12 12 | 12 12 | 12 12 | 12 12 | 2 2 2 | 11
// WP-6004: static data members of class template instances start in the order in
// which their initializers read them, as with g++ 14/16.1, also a constant one
// that a function uses, and a reference. Clang starts a constant one where the
// function uses it, before what it reads. The standard leaves the order open
// ([basic.start.dynamic]/1; docs/status/deviations.md).
#include "Inputs/static-member-constant-start.h"
#include "Inputs/static-member-constant-start-check.h"
