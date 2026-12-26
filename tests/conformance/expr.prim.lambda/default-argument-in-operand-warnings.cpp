// [expr.context] (WP-6464): the default argument of a lambda in an unevaluated
// operand. What clang warns about only where it is evaluated it gives to the function or lambda
// around the argument, which drops it for a generic lambda and in a template: no warning in
// `generic` and `in_template`, one in `plain`.
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wall -Wextra
//@ strict-diags
//@ diag: 24:29 warning "division by zero is undefined"
//@ diag: 25:29 warning "shift count is negative"
void generic() {
  (void)sizeof([](auto, int i = 1 / 0) { return i; });
  (void)sizeof([](auto, int i = 1 << -1) { return i; });
  (void)sizeof([](auto, int i = 3000000000000) { return i; });
  (void)noexcept([](auto, int i = *(int *)nullptr) { return i; });
  (void)sizeof([](auto, int i = (1, 2)) { return i; });
}
template <class T> void in_template() {
  (void)sizeof([](int i = 1 / 0) { return i; });
  (void)sizeof([](auto, int i = 1 << -1) { return i; });
  (void)sizeof([](int i = *(int *)nullptr) { return i; });
}
void plain() {
  (void)sizeof([](int i = 1 / 0) { return i; });
  (void)sizeof([](int i = 1 << -1) { return i; });
}
