// [cpp.pragma]/1: '#pragma pack' alignment literal diagnostics match clang's
// Parser::HandlePragmaPack / Actions.ActOnNumericConstant: 64-bit overflow,
// implicitly-unsigned literals, user-defined suffixes, invalid digits, and
// syntax errors suppressing literal diagnostics. WP-4072.
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 23:14 error "integer literal is too large to be represented in any integer type"
//@ diag: 23:9 warning "expected #pragma pack parameter to be '1', '2', '4', '8', or '16'"
//@ diag: 24:20 error "integer literal is too large to be represented in any integer type"
//@ diag: 24:9 warning "expected #pragma pack parameter to be '1', '2', '4', '8', or '16'"
//@ diag: 25:14 error "integer literal is too large to be represented in any integer type"
//@ diag: 26:14 warning "integer literal is too large to be represented in a signed integer type, interpreting as unsigned"
//@ diag: 26:9 warning "expected #pragma pack parameter to be '1', '2', '4', '8', or '16'"
//@ diag: 27:15 error "numeric literal with user-defined suffix cannot be used here"
//@ diag: 28:17 error "numeric literal with user-defined suffix cannot be used here"
//@ diag: 29:15 error "invalid digit 'b' in octal constant"
//@ diag: 30:37 warning "missing ')' after '#pragma pack' - ignoring"
//@ diag: 31:39 warning "extra tokens at end of '#pragma pack' - ignored"
//@ diag: 32:9 warning "expected #pragma pack parameter to be '1', '2', '4', '8', or '16'"
//@ diag: 33:9 warning "value of #pragma pack(show) == 8"

#pragma pack(99999999999999999999999)
#pragma pack(push, 99999999999999999999999)
#pragma pack(18446744073709551616)
#pragma pack(18446744073709551615)
#pragma pack(2_udl)
#pragma pack(1.0_udl)
#pragma pack(0b2)
#pragma pack(99999999999999999999999
#pragma pack(99999999999999999999999) extra
#pragma pack(1.0)
#pragma pack(show)
int x;
