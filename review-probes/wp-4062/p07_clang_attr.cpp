struct O {
  void f() {
#pragma clang attribute push(__attribute__((annotate("x"))), apply_to = function)
  }
  static void m();
};
void O::m() {}
void outside() {}
#pragma clang attribute pop
void after() {}
