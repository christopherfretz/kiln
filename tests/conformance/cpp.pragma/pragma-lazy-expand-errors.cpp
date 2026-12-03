// [cpp.pragma]/1: lazy token-by-token operand expansion and diagnostic
// ordering across loop hints, clang attribute, clang fp, float_control, and
// pack pragmas (clang 19 & 22 parity). WP-4072.
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 39:20 error "invalid option 'bogus'; expected vectorize, vectorize_width,"
//@ diag: 40:30 error "too few arguments provided to function-like macro invocation"
//@ diag: 36:9 note "macro 'F' defined here"
//@ diag: 40:27 error "expected '('"
//@ diag: 41:35 error "invalid option 'bogus'; expected vectorize, vectorize_width,"
//@ diag: 42:20 error "invalid option 'bogus'; expected vectorize, vectorize_width,"
//@ diag: 43:35 warning "extra tokens at end of '#pragma clang loop' - ignored"
//@ diag: 47:28 error "expected '.' after pragma attribute namespace 'ns'"
//@ diag: 48:28 error "unexpected argument 'bogus' to '#pragma clang attribute'; expected 'push' or 'pop'"
//@ diag: 49:28 error "namespace can only apply to 'push' or 'pop' directives"
//@ diag: 49:28 note "omit the namespace to add attributes to the most-recently pushed attribute group"
//@ diag: 50:30 error "expected '('"
//@ diag: 51:30 error "expected an attribute after '('"
//@ diag: 53:18 error "invalid option 'bogus'; expected 'contract', 'reassociate', 'reciprocal', or 'exceptions'"
//@ diag: 54:27 error "expected '('"
//@ diag: 55:27 error "unexpected argument 'bogus' to '#pragma clang fp contract'; expected 'fast' or 'on' or 'off'"
//@ diag: 56:32 error "expected ')'"
//@ diag: 58:9 error "expected '('"
//@ diag: 59:23 error "pragma float_control is malformed; use 'float_control({push|pop})' or 'float_control({precise|except}, {on|off} [,push])'"
//@ diag: 60:28 error "pragma float_control is malformed; use 'float_control({push|pop})' or 'float_control({precise|except}, {on|off} [,push])'"
//@ diag: 61:32 error "pragma float_control is malformed; use 'float_control({push|pop})' or 'float_control({precise|except}, {on|off} [,push])'"
//@ diag: 62:29 warning "extra tokens at end of '#pragma float_control' - ignored"
//@ diag: 64:14 warning "unknown action for '#pragma pack' - ignored"
//@ diag: 65:17 error "too few arguments provided to function-like macro invocation"
//@ diag: 36:9 note "macro 'F' defined here"
//@ diag: 65:14 warning "unknown action for '#pragma pack' - ignored"
//@ diag: 66:20 error "too few arguments provided to function-like macro invocation"
//@ diag: 36:9 note "macro 'F' defined here"
//@ diag: 66:17 warning "extra tokens at end of '#pragma pack' - ignored"
#define F(a, b) a

void loop_fn() {
#pragma clang loop bogus F(1)
#pragma clang loop unroll F(1)
#pragma clang loop unroll(enable) bogus F(1)
#pragma clang loop bogus __COUNTER__ __COUNTER__
#pragma clang loop unroll(enable) 123 __COUNTER__
  for (int i = 0; i < 4; ++i) {}
}

#pragma clang attribute ns bogus F(1)
#pragma clang attribute ns.bogus F(1)
#pragma clang attribute ns.(F(1))
#pragma clang attribute push bogus F(1)
#pragma clang attribute push() F(1)

#pragma clang fp bogus F(1)
#pragma clang fp contract bogus F(1)
#pragma clang fp contract(bogus) F(1)
#pragma clang fp contract(fast bogus F(1)

#pragma float_control bogus F(1)
#pragma float_control(123 F(1))
#pragma float_control(push bogus F(1))
#pragma float_control(precise, bogus F(1))
#pragma float_control(push) extra F(1)

#pragma pack(bogus)
#pragma pack(F(1))
#pragma pack(2) F(1)

static_assert(__COUNTER__ == 0);
