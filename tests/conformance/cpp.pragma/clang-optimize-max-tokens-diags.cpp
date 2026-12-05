// [cpp.pragma]/1: '#pragma clang optimize', '#pragma clang max_tokens_here',
// and '#pragma clang max_tokens_total' validate and lazily macro-expand their
// operands matching clang 19 & 22. WP-4072.
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 30:23 error "missing argument to '#pragma clang optimize'; expected 'on' or 'off'"
//@ diag: 31:24 error "unexpected argument 'bogus' to '#pragma clang optimize'; expected 'on' or 'off'"
//@ diag: 32:24 error "unexpected argument '123' to '#pragma clang optimize'; expected 'on' or 'off'"
//@ diag: 33:27 error "unexpected extra argument 'extra' to '#pragma clang optimize'"
//@ diag: 34:27 error "unexpected extra argument '0' to '#pragma clang optimize'"
//@ diag: 39:30 error "missing argument to '#pragma clang max_tokens_here'; expected integer"
//@ diag: 40:31 error "expected an integer argument in '#pragma clang max_tokens_here'"
//@ diag: 41:31 error "expected an integer argument in '#pragma clang max_tokens_here'"
//@ diag: 42:31 error "expected an integer argument in '#pragma clang max_tokens_here'"
//@ diag: 43:31 error "expected an integer argument in '#pragma clang max_tokens_here'"
//@ diag: 44:31 error "expected an integer argument in '#pragma clang max_tokens_here'"
//@ diag: 45:32 error "invalid digit 'b' in octal constant"
//@ diag: 45:31 error "expected an integer argument in '#pragma clang max_tokens_here'"
//@ diag: 46:35 warning "extra tokens at end of '#pragma clang max_tokens_here' - ignored"
//@ diag: 47:35 warning "extra tokens at end of '#pragma clang max_tokens_here' - ignored"
//@ diag: 49:31 error "missing argument to '#pragma clang max_tokens_total'; expected integer"
//@ diag: 50:32 error "expected an integer argument in '#pragma clang max_tokens_total'"
//@ diag: 51:36 warning "extra tokens at end of '#pragma clang max_tokens_total' - ignored"
#define F(a, b) a
#define ON on
#define OFF off
#define LIM 100

#pragma clang optimize
#pragma clang optimize bogus F(1)
#pragma clang optimize 123 __COUNTER__
#pragma clang optimize on extra F(1)
#pragma clang optimize on __COUNTER__ __COUNTER__
#pragma clang optimize OFF
#pragma clang optimize ON

#pragma clang max_tokens_here LIM
#pragma clang max_tokens_here
#pragma clang max_tokens_here bogus F(1)
#pragma clang max_tokens_here -5 F(1)
#pragma clang max_tokens_here 1.5 F(1)
#pragma clang max_tokens_here 18446744073709551616 F(1)
#pragma clang max_tokens_here 100_udl F(1)
#pragma clang max_tokens_here 0b2 F(1)
#pragma clang max_tokens_here 100 extra F(1)
#pragma clang max_tokens_here 100 __COUNTER__ __COUNTER__
#pragma clang max_tokens_total LIM
#pragma clang max_tokens_total
#pragma clang max_tokens_total bogus F(1)
#pragma clang max_tokens_total 100 __COUNTER__ __COUNTER__

// Only L34(0), L47(1), L51(2) consume their first __COUNTER__.
static_assert(__COUNTER__ == 3);
