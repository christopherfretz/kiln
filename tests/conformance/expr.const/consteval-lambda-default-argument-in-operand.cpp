// [expr.const]/18 (WP-6464): a consteval call in the default argument of a generic lambda that
// stands in an unevaluated operand. It is checked in the instantiation of the default argument,
// where a call of the lambda uses it, as clang does, called or not in an evaluated expression.
// Clang reports the call a second time, for the use. GCC accepts it.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 13:44 error "call to consteval function 'same' is not a constant expression"
consteval int same(int i) { return i; }
int global = 1;
// Not used by a call.
auto never() -> decltype([](auto, int i = same(global)) { return i; });
auto constant() -> decltype([](auto, int i = same(1)) { return i; }(0));
auto called() -> decltype([](auto, int i = same(global)) { return i; }(0));
