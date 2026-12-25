// [expr.prim.lambda.capture]/6, [class.temporary]/6: closures whose
// reference init-captures extend a temporary, defined in a precompiled
// header and used here: inline variables (dynamic, constant, a reference),
// an inline function and a function template.
//@ expect: run
//@ std: c++20
//@ pch: Inputs/init-capture-extended.h
int arr[con()];
int main() {
  static_assert(con() == 3);
  printf("%d %d %d %d ", dyn(), con(), ref(), (int)(sizeof arr / sizeof(int)));
  int n = local();
  printf("%d ", n);
  n = inst(6);
  printf("%d main\n", n);
}
