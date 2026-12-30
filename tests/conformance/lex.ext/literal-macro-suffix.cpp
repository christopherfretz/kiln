// [lex.ext], [cpp.replace]. These suffixes are part of the literal token.
//@ expect: compile-ok
//@ std: c++17
//@ strict-diags

#define _fmt "lu"
#define s "lu"
#define USER "%"_fmt
#define STANDARD "x"s
