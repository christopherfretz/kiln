// The defaults can be substituted before or after the bodies are parsed.
// Both units must link without a default lambda replacing a body lambda.
//@ expect: run
//@ skip(clang): Clang 19 and 22 reject the early unit with a duplicate mangled name
//@ unit: Inputs/explicit-specialization-default-arg-early.cpp
#include "Inputs/explicit-specialization-default-arg-order.h"

int early_member();
int early_function();

int main() {
  return early_member() == 11 && C<int>{}.f() == 11 &&
         early_function() == 22 && free_fn(1) == 22 ? 0 : 1;
}
