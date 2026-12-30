// [lex.ext], [cpp.replace]. The identifier ends in a dollar sign. Only the missing semicolon is diagnosed.
//@ expect: compile-fail
//@ std: c++17
//@ strict-diags
//@ diag: 8:7 error "expected ';' after top level declarator"

#define FMT 1
int a$ FMT;
