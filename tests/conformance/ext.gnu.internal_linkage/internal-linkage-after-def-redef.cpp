// [clang ext] `internal_linkage` on an invalid variable or static data
// member redefinition after a definition emits `-Wignored-attributes`
// "attribute declaration must precede definition" before the redefinition
// error, matching clang; on a function redeclaration after a definition it
// emits "'internal_linkage' attribute does not appear on the first
// declaration" (WP-3958).
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 32:16 warning "attribute declaration must precede definition"
//@ diag: 31:8 note "previous definition is here"
//@ diag: 32:42 error "redefinition of 'sm'"
//@ diag: 31:8 note "previous definition is here"
//@ diag: 35:3 warning "attribute declaration must precede definition"
//@ diag: 34:8 note "previous definition is here"
//@ diag: 35:36 error "redefinition of 'sm2'"
//@ diag: 34:8 note "previous definition is here"
//@ diag: 38:16 warning "attribute declaration must precede definition"
//@ diag: 37:5 note "previous definition is here"
//@ diag: 38:39 error "redefinition of 'g'"
//@ diag: 37:5 note "previous definition is here"
//@ diag: 41:3 warning "attribute declaration must precede definition"
//@ diag: 40:5 note "previous definition is here"
//@ diag: 41:33 error "redefinition of 'g2'"
//@ diag: 40:5 note "previous definition is here"
//@ diag: 44:40 error "'internal_linkage' attribute does not appear on the first declaration"
//@ diag: 43:6 note "previous declaration is here"

struct S { static int sm; static int sm2; };

int S::sm = 4;
__attribute__((internal_linkage)) int S::sm;

int S::sm2 = 4;
[[clang::internal_linkage]] int S::sm2;

int g = 4;
__attribute__((internal_linkage)) int g;

int g2 = 4;
[[clang::internal_linkage]] int g2;

void f() {}
__attribute__((internal_linkage)) void f();

// Valid controls: internal_linkage on the first declaration.
struct SValid { __attribute__((internal_linkage)) static int sm; };
int SValid::sm = 4;
__attribute__((internal_linkage)) extern int ok_g;
int ok_g = 4;
