// C has no evaluated initializer in an unevaluated operand (C23 6.5.4.5p2,
// clang's `ActOnCXXEnterDeclInitializer` is C++ only): the function is not used
// and needs no definition (WP-5599).
//@ expect: compile-ok
//@ std: c17
//@ strict-diags
//@ args: -Wno-gnu-statement-expression -Wundefined-internal
static int f(void);
int g(void) { return sizeof(({ int n = f(); n; })); }
int h(void) { return sizeof(({ int n = 0, m = f() + n; m; })); }
