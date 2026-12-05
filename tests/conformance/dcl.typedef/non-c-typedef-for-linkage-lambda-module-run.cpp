// [dcl.typedef]/9 (WP-4096): C++20 module export/import of unnamed structs
// with lambdas named by alias declarations (L1-L6).
//@ expect: run
//@ std: c++20
//@ module: non_c_typedef_lambda=Inputs/non-c-typedef-lambda.cppm
import non_c_typedef_lambda;

static_assert(sizeof(L1) >= 1);
static_assert(sizeof(L2::a) == 2 * sizeof(int));
static_assert(sizeof(L4) >= 1);
static_assert(L5::Q == 1);

int main() {
  L2 l2{{10, 20}};
  L3 l3{42};
  L5 l5{L5::Q};
  L6 l6{3};
  Ok ok{7};
  return (l2.a[0] + l2.a[1] == 30 && l3.x == 42 && l5.e == 1 && l6.b == 3 && ok.x == 7) ? 0 : 1;
}
