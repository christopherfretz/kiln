// [expr.prim.lambda.closure], [temp.constr.atomic]: negative control for
// requires-enclosing-local.cpp — when an enclosing static constexpr local
// evaluates to 0, the lambda's requires-clause is unsatisfied (WP-3953).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 17:3 error "no matching function for call to object of type"
//@ diag: 16:12 note "candidate template ignored: constraints not satisfied [with T = int]"
//@ diag: 16:37 note "because 'N > 0' (0 > 0) evaluated to false"
//@ diag: 24:3 error "no matching function for call to object of type"
//@ diag: 28:3 note "in instantiation of function template specialization 'template_fail<0>' requested here"
//@ diag: 23:12 note "candidate template ignored: constraints not satisfied [with T = int]"
//@ diag: 23:37 note "because 'N > 0' (0 > 0) evaluated to false"
void non_template_fail() {
  static constexpr int N = 0;
  auto l = []<class T>(T) requires (N > 0) {};
  l(1);
}

template <int K>
void template_fail() {
  static constexpr int N = K;
  auto l = []<class T>(T) requires (N > 0) {};
  l(1);
}

void entry() {
  template_fail<0>();
}
