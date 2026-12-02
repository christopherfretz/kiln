// [cpp.pragma]/1: diagnostics for macro-expanded '#pragma pack' and
// '_Pragma("pack(...)")' match clang's PragmaPackHandler. WP-4057.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 34:9 warning "value of #pragma pack(show) == 8"
//@ diag: 35:9 warning "expected #pragma pack parameter to be '1', '2', '4', '8', or '16'"
//@ diag: 36:9 warning "expected #pragma pack parameter to be '1', '2', '4', '8', or '16'"
//@ diag: 37:9 warning "expected #pragma pack parameter to be '1', '2', '4', '8', or '16'"
//@ diag: 38:14 warning "unknown action for '#pragma pack' - ignored"
//@ diag: 39:14 warning "unknown action for '#pragma pack' - ignored"
//@ diag: 28:13 note "expanded from macro 'BAD'"
//@ diag: 40:25 warning "expected integer or identifier in '#pragma pack' - ignored"
//@ diag: 29:19 note "expanded from macro 'BAD_ALIGN'"
//@ diag: 41:25 warning "expected integer or identifier in '#pragma pack' - ignored"
//@ diag: 42:16 warning "missing ')' after '#pragma pack' - ignoring"
//@ diag: 43:19 warning "missing ')' after '#pragma pack' - ignoring"
//@ diag: 45:9 warning "specifying both a name and alignment to 'pop' is undefined"
//@ diag: 46:9 warning "value of #pragma pack(show) == 4"
//@ diag: 48:1 warning "expected #pragma pack parameter to be '1', '2', '4', '8', or '16'"
//@ diag: 49:1 warning "value of #pragma pack(show) == 8"
//@ diag: 50:16 warning "missing ')' after '#pragma pack' - ignoring"
//@ diag: 51:14 warning "missing ')' after '#pragma pack' - ignoring"
#define SHOW show
#define P3 3
#define P4 4
#define P32 32
#define FLT 1.0
#define BAD bogus
#define BAD_ALIGN foo
#define EMPTY
#define LBL lbl

// Diagnostics through macro expansion:
#pragma pack(SHOW)
#pragma pack(P3)
#pragma pack(push, P32)
#pragma pack(FLT)
#pragma pack(UNDEFINED_IDENT)
#pragma pack(BAD)
#pragma pack(push, lbl, BAD_ALIGN)
#pragma pack(push, EMPTY, 2)
#pragma pack(P4
#pragma pack(EMPTY
#pragma pack(push, LBL, 2)
#pragma pack(pop, LBL, P4)
#pragma pack(SHOW)
#pragma pack()
_Pragma("pack(P3)")
_Pragma("pack(SHOW)")
#pragma pack(1 << 1)
#pragma pack(-2)
struct S { char c; int i; };
static_assert(sizeof(S) == 8);
