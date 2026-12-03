// [cpp.pragma]/1: '#pragma clang optimize' syntax errors and attribute
// conflict note location (pointing to 'optimize'). WP-4111.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 16:23 error "missing argument to '#pragma clang optimize'; expected 'on' or 'off'"
//@ diag: 17:29 error "missing argument to '#pragma clang optimize'; expected 'on' or 'off'"
//@ diag: 18:24 error "unexpected argument 'foo' to '#pragma clang optimize'; expected 'on' or 'off'"
//@ diag: 19:24 error "unexpected argument '123' to '#pragma clang optimize'; expected 'on' or 'off'"
//@ diag: 20:24 error "unexpected argument '(' to '#pragma clang optimize'; expected 'on' or 'off'"
//@ diag: 21:24 error "unexpected argument '\"off\"' to '#pragma clang optimize'; expected 'on' or 'off'"
//@ diag: 22:28 error "unexpected extra argument 'extra' to '#pragma clang optimize'"
//@ diag: 23:27 error "unexpected extra argument ';' to '#pragma clang optimize'"
//@ diag: 27:27 warning "'always_inline' attribute ignored"
//@ diag: 24:15 note "conflicting attribute is here"
#define EMPTY
#pragma clang optimize
#pragma clang optimize EMPTY
#pragma clang optimize foo
#pragma clang optimize 123
#pragma clang optimize (off)
#pragma clang optimize "off"
#pragma clang optimize off extra
#pragma clang optimize on ;
#pragma clang optimize off
template<typename T> T t_off(T x) { return x; }
#pragma clang optimize on
template<> __attribute__((always_inline)) int t_off<int>(int x) { return x + 1; }
