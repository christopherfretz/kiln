// [GNU] compound literal, [basic.lval]/2, [dcl.init.general]/16.6.1,
// [class.temporary]/1 (WP-5995): the compound literal passes the result object of
// its initializer on, so there is one object and one destruction, and an
// inaccessible destructor is one error, at the operand that creates the
// object. Clang 19/22 bind the literal a second time and report it again;
// g++ reports it once (docs/status/deviations.md).
//@ expect: compile-fail
//@ std: c++17
//@ strict-diags
//@ skip(clang): clang 19/22 repeat the error for the compound literal
//@ diag: 23:10 error "temporary of type 'P' has private destructor"
//@ diag: 18:26 note "declared private here"
//@ diag: 24:10 error "temporary of type 'Q' has protected destructor"
//@ diag: 19:28 note "declared protected here"
//@ diag: 25:9 error "temporary of type 'P' has private destructor"
//@ diag: 18:26 note "declared private here"
struct M { ~M(); };
struct P { M a; private: ~P(); };
struct Q { M a; protected: ~Q(); };
void f(const P &);
void g(const Q &);
void t() {
  f((P){P{}});
  g((Q){Q{}});
  (void)(P){};
}
