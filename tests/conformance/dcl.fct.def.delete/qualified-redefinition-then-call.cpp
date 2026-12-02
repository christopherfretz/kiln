// A classified qualified call still diagnoses use of a rejected deleted function.
//@ std: c++26
//@ expect: compile-fail
//@ strict-diags
//@ diag: 16:6 error "redefinition of 'q'"
//@ diag: 15:6 note "previous definition is here"
//@ diag: 17:19 error "attempt to use a deleted function"
//@ diag: 16:6 note "'q' has been explicitly marked deleted here"
//@ diag: 22:8 error "redefinition of 'q'"
//@ diag: 21:8 note "previous definition is here"
//@ diag: 24:20 error "attempt to use a deleted function"
//@ diag: 22:8 note "'q' has been explicitly marked deleted here"
//@ diag: 25:22 error "attempt to use a deleted function"
//@ diag: 22:8 note "'q' has been explicitly marked deleted here"
void q(int) {}
void q(int) = delete;
void direct() { ::q(1); }
void returned() { return ::q(1); }
auto address = &::q;
namespace N {
  void q(int) {}
  void q(int) = delete;
}
void paren() { (N::q(1)); }
void comma() { 0, N::q(1); }
