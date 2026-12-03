// [cpp.pragma]/1: '#pragma comment' diagnostics on ELF (ignored kinds do not
// macro-expand remaining operands; unknown kind and malformed forms are
// errors). WP-4111.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 23:17 warning "'#pragma comment linker' ignored"
//@ diag: 20:13 note "expanded from macro 'LNK'"
//@ diag: 26:17 warning "'#pragma comment compiler' ignored"
//@ diag: 27:17 warning "'#pragma comment user' ignored"
//@ diag: 28:17 warning "'#pragma comment exestr' ignored"
//@ diag: 29:17 error "unknown kind of pragma comment"
//@ diag: 30:9 error "pragma comment requires parenthesized identifier and optional string"
//@ diag: 31:9 error "pragma comment requires parenthesized identifier and optional string"
//@ diag: 32:22 error "expected string literal in pragma comment"
//@ diag: 33:22 error "expected string literal in pragma comment"
//@ diag: 21:17 note "expanded from macro 'NOT_STR'"
//@ diag: 34:26 error "pragma comment requires parenthesized identifier and optional string"
//@ diag: 35:29 error "pragma comment requires parenthesized identifier and optional string"
#define CNT __COUNTER__
#define LNK linker
#define NOT_STR 123
constexpr int c0 = __COUNTER__;
#pragma comment(LNK, CNT)
constexpr int c1 = __COUNTER__;
static_assert(c1 == c0 + 1);
#pragma comment(compiler, CNT)
#pragma comment(user, "u")
#pragma comment(exestr, "e")
#pragma comment(bogus, "x")
#pragma comment
#pragma comment()
#pragma comment(lib, L"wide")
#pragma comment(lib, NOT_STR)
#pragma comment(lib, "x" extra)
#pragma comment(lib, "foo") extra
