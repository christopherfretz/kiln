// [dcl.stc]: register and thread_local conflict in either order.
//@ std: c++26
//@ expect: compile-fail
//@ strict-diags
//@ diag: 19:14 error "cannot combine with previous 'thread_local' declaration specifier"
//@ diag: 19:14 error "ISO C++17 does not allow 'register' storage class specifier [-Wregister]"
//@ diag: 19:27 error "illegal storage class on file-scoped variable"
//@ diag: 20:10 error "cannot combine with previous 'register' declaration specifier"
//@ diag: 20:1 error "ISO C++17 does not allow 'register' storage class specifier [-Wregister]"
//@ diag: 20:27 error "illegal storage class on file-scoped variable"
//@ diag: 22:16 error "cannot combine with previous 'thread_local' declaration specifier"
//@ diag: 22:16 error "ISO C++17 does not allow 'register' storage class specifier [-Wregister]"
//@ diag: 23:12 error "cannot combine with previous 'register' declaration specifier"
//@ diag: 23:3 error "ISO C++17 does not allow 'register' storage class specifier [-Wregister]"
//@ diag: 26:16 error "cannot combine with previous 'thread_local' declaration specifier"
//@ diag: 26:16 error "storage class specified for a member declaration"
//@ diag: 27:12 error "cannot combine with previous 'register' declaration specifier"
//@ diag: 27:3 error "storage class specified for a member declaration"
thread_local register int a;
register thread_local int b;
void f() {
  thread_local register int c;
  register thread_local int d;
}
struct S {
  thread_local register int e;
  register thread_local int g;
};
extern thread_local int ok;
thread_local static int other;
