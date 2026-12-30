// [lex.ext], [cpp.replace]. The warning stays in its diagnostic group.
//@ expect: compile-ok
//@ std: c++17
//@ args: -Wno-reserved-user-defined-literal
//@ strict-diags

#define FMT "lu"
const char *p = "%"FMT;
