//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(gcc): GCC 16.1 ICEs while popping the local binding
//@ diag: 12:34 error "member 'X' found in multiple base classes of different types"
//@ diag: 8:20 note "member type 'B1::X' found by ambiguous name lookup"
//@ diag: 9:20 note "member type 'B2::X' found by ambiguous name lookup"
struct B1 { struct X {}; };
struct B2 { struct X {}; };
int test() {
  struct Outer : B1, B2 {
    struct Inner { friend struct X; };
  };
  return 0;
}
