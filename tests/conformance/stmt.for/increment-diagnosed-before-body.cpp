// [stmt.for]/1: the increment of a `for` is a discarded-value expression
// completed before the body, so its diagnostics come before those of the
// body, as they are written (WP-6206).
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=1
//@ diag: 12:31 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 11:6 note "possible target for call"
//@ diag: 10:6 note "possible target for call"
void over(int);
void over(long);
void f(int n) { for (; n < 2; over) over; }
