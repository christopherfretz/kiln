// C23 names the thread storage specifier _Thread_local in diagnostics.
//@ std: c23
//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:14 error "cannot combine with previous '_Thread_local' declaration specifier"
//@ diag: 13:27 error "illegal storage class on file-scoped variable"
//@ diag: 14:10 error "cannot combine with previous 'register' declaration specifier"
//@ diag: 14:27 error "illegal storage class on file-scoped variable"
//@ diag: 16:16 error "cannot combine with previous '_Thread_local' declaration specifier"
//@ diag: 17:12 error "cannot combine with previous 'register' declaration specifier"
//@ diag: 18:17 error "cannot combine with previous '_Thread_local' declaration specifier"
//@ diag: 19:12 error "cannot combine with previous '__thread' declaration specifier"
thread_local register int a;
register thread_local int b;
void f(void) {
  thread_local register int c;
  register thread_local int d;
  _Thread_local register int e;
  __thread register int g;
}
