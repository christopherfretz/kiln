// [dcl.fct.def.delete]: retain the deleted flag when recovering a redefinition.
//@ std: c++26
//@ expect: compile-fail
//@ strict-diags
//@ diag: 24:6 error "redefinition of 'q'"
//@ diag: 23:6 note "previous definition is here"
//@ diag: 25:12 error "call to deleted function 'q'"
//@ diag: 24:6 note "candidate function has been implicitly deleted"
//@ diag: 27:28 error "deleted definition must be first declaration"
//@ diag: 26:6 note "previous declaration is here"
//@ diag: 30:6 error "redefinition of 'w'"
//@ diag: 29:6 note "previous definition is here"
//@ diag: 31:12 error "call to deleted function 'w'"
//@ diag: 30:6 note "candidate function has been implicitly deleted"
//@ diag: 33:6 error "redefinition of 'h'"
//@ diag: 32:6 note "previous definition is here"
//@ diag: 35:21 error "call to deleted function 'h'"
//@ diag: 33:6 note "candidate function has been implicitly deleted"
//@ diag: 34:6 note "candidate function"
//@ diag: 36:20 error "call to deleted function 'h'"
//@ diag: 33:6 note "candidate function has been implicitly deleted"
//@ diag: 34:6 note "candidate function"
void q(int) {}
void q(int) = delete;
void u() { q(1); }
void only_declared(long);
void only_declared(long) = delete;
void v() { only_declared(1L); }
void w(char) {}
void w(char) = delete;
void z() { w(1.0); }
void h(int) {}
void h(int) = delete("cannot call h");
void h(double) {}
void overloaded() { h(3); h(3.0); }
void qualified() { ::h(3); }
