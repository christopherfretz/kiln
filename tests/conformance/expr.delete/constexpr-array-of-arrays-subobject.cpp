// [expr.delete]/2: the operand of `delete[]` must be the pointer the array
// new-expression returned. A pointer to a base of the first element, or to
// the first element of the first row, is refused in a constant expression,
// for an array of arrays as for an array of objects.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 28:15 error "static assertion expression is not an integral constant expression"
//@ diag: 25:3 note "delete of pointer to subobject '&{*new D[2]#0}[0]'"
//@ diag: 28:15 note "in call to 'base_of_element()'"
//@ diag: 35:15 error "static assertion expression is not an integral constant expression"
//@ diag: 32:3 note "delete of pointer to subobject '&{*new D[2][2]#0}[0][0]'"
//@ diag: 35:15 note "in call to 'base_in_row()'"
//@ diag: 42:15 error "static assertion expression is not an integral constant expression"
//@ diag: 39:3 note "delete of pointer to subobject '&{*new B[2][2]#0}[0][0]'"
//@ diag: 42:15 note "in call to 'element_of_row()'"
struct B {
  constexpr ~B() {}
};
struct D : B {
  constexpr ~D() {}
};

constexpr int base_of_element() {
  B *p = new D[2];
  delete[] p;
  return 1;
}
static_assert(base_of_element());

constexpr int base_in_row() {
  B *p = *new D[2][2];
  delete[] p;
  return 1;
}
static_assert(base_in_row());

constexpr int element_of_row() {
  B *p = *new B[2][2];
  delete[] p;
  return 1;
}
static_assert(element_of_row());
