// [intro.execution]/5, [stmt.for]/1: a temporary of the increment of a
// `for` belongs to the increment's full-expression, not to the first one
// of the body: kiln charged it to the `return`, and refused the tail call
// (WP-6206).
//@ expect: compile-ok
//@ strict-diags
struct Step { int value; Step(int); ~Step(); };
int f(int r) {
  for (int i = 0; i < 2; i += Step(1).value) { [[clang::musttail]] return f(r); }
  [[clang::musttail]] return f(r);
}
