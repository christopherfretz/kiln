// [expr.pre]/4: the overflow check reads a reference that is not constant
// through its value, also when the initializer reads another variable that is
// not constant for the same reason (WP-5804). spec/ast.md 25.1.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ diag: 21:18 warning "overflow in expression; result is -2'147'483'648 with type 'int'"
//@ diag: 22:17 warning "overflow in expression; result is -2'147'483'648 with type 'int'"
//@ diag: 23:22 warning "overflow in expression; result is -2'147'483'648 with type 'int'"
//@ diag: 24:14 warning "overflow in expression; result is -2'147'483'648 with type 'int'"
//@ diag: 25:15 warning "overflow in expression; result is -2'147'483'648 with type 'int'"

const int arr[2] = {1, 2147483647};
const int one = 1;
const int late = 1.0 / 0.0 > 0;
const int &through_late = arr[late];
int f() {
  const int &direct = arr[1.0 / 0.0 > 0];
  const int &through = arr[late];
  const int &plain = arr[one];
  int s = direct + 1;
  s += (through + 1);
  s += (through_late + 1);
  s += (late + 2147483647);
  s += (plain + 1);
  return s;
}
