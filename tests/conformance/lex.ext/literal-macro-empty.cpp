// [lex.ext], [cpp.replace]. An empty character constant keeps its own warning before a macro.
//@ expect: compile-fail
//@ std: c++17
//@ strict-diags
//@ diag: 9:10 warning "empty character constant"
//@ diag: 9:10 error "expected expression"

#define FMT 1
char c = '' FMT;
