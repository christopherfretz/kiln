struct A {
#pragma clang attribute push(__attribute__((annotate("x"))), apply_to = function)
  void f();
#pragma clang attribute pop
};
