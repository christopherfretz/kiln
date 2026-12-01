// [lex.phases]/1.2, /1.7: blank lines at the end of a file are part of it;
// the end of the file is reported on its last line (the final new-line, as
// clang's end-of-file token is placed), not on a line after the file. WP-3846.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 11:1 error "expected '}'"
//@ diag: 8:9 note "to match this '{'"
int f() {
  return 0;


