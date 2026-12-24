// [stmt.if]/2, [dcl.fct.def.default]/3 (WP-5852): a copy or move assignment
// operator defaulted in a class template is constexpr before C++23 only where
// the implicit one would be. One that calls a member's or base's operator
// that is not constexpr is not defined for a use in a discarded statement, so
// what the called operator names starts nothing; it does for any other use.
//@ expect: run
//@ std: c++17
#include "Inputs/discarded-defaulted-assignment.h"
