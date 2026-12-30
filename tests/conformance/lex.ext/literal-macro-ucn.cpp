// [lex.ext], [cpp.replace]. An invalid universal character name is an error even in an unused macro.
//@ expect: compile-fail
//@ std: c++17
//@ strict-diags
//@ diag: 8:16 error "character 'A' cannot be specified by a universal character name"

#define FMT
#define UNUSED \u0041 FMT
