// [temp.constr.normal]/1.4: substituting an argument of a concept-id asks
// for the normal form that concept-id is part of (WP-5802). The inner
// question is answered with that concept-id as one atom, and only the outer
// answer is kept. The text gives the recursion no rule.
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 22 rejects ("no type named 'x'", or the instantiation depth limit); clang 19 is checked in recursion-in-mapping-clang19.cpp
#include "Inputs/recursion-in-mapping.h"
