// [dcl.init.list]/3.9 with [dcl.init.ref]/5 (CWG2352): a reference-related element that
// the reference cannot bind to is an error; no temporary is made for it. kiln bound the
// rvalue references to a copy of `q` (WP-6525).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 16:20 error "rvalue reference to type 'const int *const' cannot bind to lvalue of type 'int *'"
//@ diag: 17:14 error "rvalue reference to type 'const int *' cannot bind to lvalue of type 'int *'"
//@ diag: 18:13 error "binding reference of type 'const int *' to value of type 'int *' not permitted due to incompatible qualifiers"
//@ diag: 19:20 error "rvalue reference to type 'const int *const' cannot bind to lvalue of type 'int *'"
//@ diag: 22:13 error "binding reference of type 'const int *' to value of type 'int *const' drops 'const' qualifier"
//@ diag: 24:12 error "no matching function for call to 'f'"
//@ diag: 23:6 note "candidate function not viable: expects an rvalue for 1st argument"
int *q;
int *const c = nullptr;
const int *const &&r1 = {q};
const int *&&r2 = {q};
const int *&r3 = {q};
const int *const &&r4{q};
int *const &r5 = {c};
const int *const &r6 = {c};
const int *&r7 = {c};
void f(const int *const &&);
void g() { f({q}); }
