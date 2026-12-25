// [class.copy.assign]/7: at level 19 the assignment operators of these anonymous
// structs are not deleted, and the use refuses the body, as clang 19 does
// (WP-6566; docs/status/deviations.md). At level 22: anonymous-struct-copy-use.cpp.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang<22
//@ diag: 15:16 error "cannot define the implicit copy assignment operator for 'Const::(anonymous struct at "
//@ diag: 15:8 note "in implicit copy assignment operator for 'Const::(anonymous struct at "
//@ diag: 18:5 note "in implicit copy assignment operator for 'Const' first required here"
//@ diag: 15:35 note "declared here"
//@ diag: 16:20 error "cannot define the implicit copy assignment operator for 'Reference::(anonymous struct at "
//@ diag: 16:8 note "in implicit copy assignment operator for 'Reference::(anonymous struct at "
//@ diag: 19:5 note "in implicit copy assignment operator for 'Reference' first required here"
//@ diag: 16:34 note "declared here"
struct Const { struct { const int c = 1; }; };
struct Reference { struct { int &r; }; };
void f(Const &c, Reference &r) {
  c = c;
  r = r;
}
