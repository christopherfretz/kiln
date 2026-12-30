// [lex.ext], [cpp.replace]. An exact, current definition is required.
//@ expect: compile-fail
//@ std: c++17
//@ skip(gcc): GCC accepts these unused replacement lists
//@ strict-diags
//@ diag: 11:19 error "invalid suffix on literal; C++11 requires a space between literal and identifier"
//@ diag: 12:18 error "invalid suffix on literal; C++11 requires a space between literal and identifier"
//@ diag: 14:19 error "invalid suffix on literal; C++11 requires a space between literal and identifier"
//@ diag: 16:17 error "invalid suffix on literal; C++11 requires a space between literal and identifier"

#define ABSENT "%"MISSING
#define EARLY "%"LATER
#define LATER "lu"
#define LONGER "%"LATER_EXTRA
#undef LATER
#define LATE "%"LATER
