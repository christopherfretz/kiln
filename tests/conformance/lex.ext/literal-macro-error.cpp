// [lex.ext], [cpp.replace]. The warning stays in its diagnostic group.
//@ expect: compile-fail
//@ std: c++17
//@ args: -Werror=reserved-user-defined-literal
//@ skip(gcc): GCC uses -Wliteral-suffix
//@ strict-diags
//@ diag: 10:20 error "invalid suffix on literal; C++11 requires a space between literal and identifier"

#define FMT "lu"
const char *p = "%"FMT;
