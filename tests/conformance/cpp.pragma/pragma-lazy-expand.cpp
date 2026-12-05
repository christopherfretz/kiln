// [cpp.pragma]/1: parser pragmas expand operands lazily token-by-token,
// matching clang's pragma handlers: stopping on a syntax warning discards the
// rest of the directive line unexpanded (no macro expansion errors or
// __COUNTER__ increments for unconsumed trailing tokens). WP-4072.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 40:14 warning "unknown action for '#pragma pack' - ignored"
//@ diag: 41:14 warning "unknown action for '#pragma pack' - ignored"
//@ diag: 42:14 warning "missing '(' after '#pragma pack' - ignoring"
//@ diag: 43:31 warning "missing ')' after '#pragma pack' - ignoring"
//@ diag: 44:25 warning "expected integer or identifier in '#pragma pack' - ignored"
//@ diag: 45:21 warning "missing ')' after '#pragma pack' - ignoring"
//@ diag: 46:17 warning "extra tokens at end of '#pragma pack' - ignored"
//@ diag: 47:17 warning "extra tokens at end of '#pragma pack' - ignored"
//@ diag: 48:20 warning "extra tokens at end of '#pragma pack' - ignored"
//@ diag: 49:18 warning "missing ')' after '#pragma pack' - ignoring"
//@ diag: 50:1 warning "unknown action for '#pragma pack' - ignored"
//@ diag: 51:1 warning "unknown action for '#pragma pack' - ignored"
//@ diag: 53:14 warning "expected identifier in '#pragma weak' - ignored"
//@ diag: 54:20 warning "expected identifier in '#pragma weak' - ignored"
//@ diag: 55:18 warning "extra tokens at end of '#pragma weak' - ignored"
//@ diag: 56:18 warning "extra tokens at end of '#pragma weak' - ignored"
//@ diag: 57:24 warning "extra tokens at end of '#pragma weak' - ignored"
//@ diag: 59:17 warning "expected 'align' following '#pragma options' - ignored"
//@ diag: 60:23 warning "invalid alignment option in '#pragma options align' - ignored"
//@ diag: 61:30 warning "extra tokens at end of '#pragma options' - ignored"
//@ diag: 62:22 warning "extra tokens at end of '#pragma align' - ignored"
//@ diag: 63:26 warning "expected identifier in '#pragma redefine_extname' - ignored"
//@ diag: 64:34 warning "extra tokens at end of '#pragma redefine_extname' - ignored"
//@ diag: 65:19 warning "incorrect use of '#pragma ms_struct on|off' - ignored"
//@ diag: 66:22 warning "extra tokens at end of '#pragma ms_struct' - ignored"
//@ diag: 67:25 warning "invalid or unsupported rounding mode in '#pragma STDC FENV_ROUND' - ignored"
//@ diag: 68:38 warning "extra tokens at end of '#pragma STDC FENV_ROUND' - ignored"
//@ diag: 71:18 warning "extra tokens at end of '#pragma nounroll' - ignored"
//@ diag: 72:19 warning "extra tokens at end of '#pragma unroll' - ignored"
//@ diag: 73:19 warning "extra tokens at end of '#pragma unroll' - ignored"
//@ diag: 74:23 warning "extra tokens at end of '#pragma unroll' - ignored"
#define F(a, b) a

#pragma pack(bogus F(1))
#pragma pack(bogus __COUNTER__ __COUNTER__)
#pragma pack bogus __COUNTER__
#pragma pack(push, __COUNTER__, bogus __COUNTER__)
#pragma pack(push, lbl, bogus F(1))
#pragma pack(push, 2, F(1))
#pragma pack(2) extra F(1)
#pragma pack(2) __COUNTER__ __COUNTER__
#pragma pack(show) __COUNTER__ __COUNTER__
#pragma pack(show, F(1))
_Pragma("pack(bogus F(1))")
_Pragma("pack(bogus __COUNTER__ __COUNTER__)")

#pragma weak 123 F(1)
#pragma weak foo = 123 F(1)
#pragma weak foo bar F(1)
#pragma weak foo __COUNTER__ __COUNTER__
#pragma weak foo = bar __COUNTER__ __COUNTER__

#pragma options bogus F(1)
#pragma options align=bogus F(1)
#pragma options align=native extra F(1)
#pragma align=native extra __COUNTER__ __COUNTER__
#pragma redefine_extname 123 F(1)
#pragma redefine_extname foo bar __COUNTER__ __COUNTER__
#pragma ms_struct bogus F(1)
#pragma ms_struct on __COUNTER__ __COUNTER__
#pragma STDC FENV_ROUND bogus F(1)
#pragma STDC FENV_ROUND FE_TONEAREST __COUNTER__ __COUNTER__

void loop_fn() {
#pragma nounroll __COUNTER__ __COUNTER__
#pragma unroll(4) extra F(1)
#pragma unroll(4) __COUNTER__ __COUNTER__
#pragma GCC unroll(4) __COUNTER__ __COUNTER__
  for (int i = 0; i < 4; ++i) {}
}

// Consumed __COUNTER__ expansions (each line above consumes at most 1):
// L43(0), L47(1), L48(2), L56(3), L57(4), L64(5), L66(6), L68(7), L71(8), L73(9), L74(10).
static_assert(__COUNTER__ == 11);
