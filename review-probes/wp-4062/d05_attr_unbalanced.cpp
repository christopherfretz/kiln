struct A {
  void f() {
#pragma clang attribute push(__attribute__((annotate("x"))), apply_to = function)
  }
#pragma clang attribute pop
};
