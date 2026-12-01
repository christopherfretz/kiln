// [lex.phases]/1.2, /1.7: the end of a source file that ends in a new-line
// is reported on that last new-line, not on a line after it: clang
// (`Preprocessor::getCurLexerEndPos`) places the end-of-file token on the
// final `\n`, so "expected '}'" at the end of the file names the last line
// written. Exposed by the skip-to-end-of-file recovery after a malformed
// `[[` (GCC g++.dg/cpp0x/gen-attrs-46.C). WP-3846.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:9 error "expected '}'"
//@ diag: 14:10 note "to match this '{'"
//@ diag: 15:9 error "expected ';' after struct"
int f() { return 0; }
struct T { int j; };
struct S {
  int i;
