// [dcl.typedef]/9 (WP-4096): PCH round-trip of unnamed structs with lambdas
// named by alias declarations (L1-L6).
//@ expect: run
//@ std: c++20
#include "Inputs/non-c-typedef-lambda.h"

static_assert(sizeof(L2::a) == 2 * sizeof(int));
static_assert(L5::Q == 1);

int main() {
  L1 l1{};
  L2 l2{{10, 20}};
  L3 l3{42};
  L4 l4{};
  L5 l5{L5::Q};
  L6 l6{3};
  Ok ok{7};
  (void)l1;
  (void)l4;
  return (l2.a[0] + l2.a[1] == 30 && l3.x == 42 && l5.e == 1 && l6.b == 3 && ok.x == 7) ? 0 : 1;
}
