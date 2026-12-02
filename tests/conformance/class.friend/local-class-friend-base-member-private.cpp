//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(gcc): GCC 16.1 accepts the private inherited tag in a local friend declaration
//@ diag: 9:51 error "'X' is a private member of 'B'"
//@ diag: 7:18 note "implicitly declared private here"
class B { struct X {}; };
int f() {
  struct Outer : B { struct Inner { friend struct X; }; };
  return 0;
}
