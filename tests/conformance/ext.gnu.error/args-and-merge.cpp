// GNU `error` / `warning` arguments and merging (clang `handleErrorAttr`,
// `mergeErrorAttr`, `MergeFunctionDecl`; WP-4308): the parser wants a
// string literal first; then the subject, then exactly one argument. On
// one declaration a second attribute replaces the first: the other
// spelling is an error (and is dropped), another message a
// -Wignored-attributes warning. A redeclaration may not add one, inherits
// the previous one (whose message wins, with the same warning), and may
// not change the spelling.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 27:22 error "expected string literal as argument of 'error' attribute"
//@ diag: 28:16 error "'error' attribute only applies to functions"
//@ diag: 29:16 error "'error' attribute only applies to functions"
//@ diag: 30:22 error "expected string literal as argument of 'error' attribute"
//@ diag: 31:16 error "'error' attribute takes one argument"
//@ diag: 32:16 error "'error' attribute takes one argument"
//@ diag: 34:16 error "'error' and 'warning' attributes are not compatible"
//@ diag: 34:46 note "conflicting attribute is here"
//@ diag: 35:28 warning "attribute 'error' is already applied with different arguments"
//@ diag: 35:16 note "previous attribute is here"
//@ diag: 39:16 error "'warning' attribute does not appear on the first declaration"
//@ diag: 38:5 note "previous declaration is here"
//@ diag: 41:16 error "'error' and 'warning' attributes are not compatible"
//@ diag: 40:16 note "conflicting attribute is here"
//@ diag: 42:16 warning "attribute 'error' is already applied with different arguments"
//@ diag: 43:16 note "previous attribute is here"
__attribute__((error(1))) int bad1;
__attribute__((error)) int bad2;
__attribute__((error("a", "b"))) int bad3;
__attribute__((error(1, "b"))) int bad4();
__attribute__((error("a", 1))) int bad5();
__attribute__((error)) int bad6();

__attribute__((warning("y"))) __attribute__((error("x"))) int c1();
__attribute__((error("x"), error("z"))) int c2();
__attribute__((error("x"), error("x"))) int c3();

int r1();
__attribute__((warning("late"))) int r1();
__attribute__((error("x"))) int r2();
__attribute__((warning("y"))) int r2();
__attribute__((error("m1"))) int r3();
__attribute__((error("m2"))) int r3();
int r3();
__attribute__((error("m1"))) int r3();
