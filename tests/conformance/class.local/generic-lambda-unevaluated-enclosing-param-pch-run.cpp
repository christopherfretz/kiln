// [class.local]/1, [expr.prim.lambda.closure]: PCH round-trip for a generic
// lambda containing a local class with unevaluated uses of the enclosing
// lambda parameter (basic, on-demand `constexpr` method, and class-template
// `static constexpr` lambda) (WP-4097).
//@ expect: run
//@ std: c++23
//@ pch: Inputs/generic-lambda-local-class.h

int main() {
  if (pch_basic(char{}) != sizeof(char)) return 1;
  if (pch_basic(1) != sizeof(int)) return 2;
  if (pch_basic(1.0) != sizeof(double)) return 3;
  if (pch_on_demand(char{}) != 3 * sizeof(char)) return 4;
  if (pch_on_demand(1) != 3 * sizeof(int)) return 5;
  if (pch_on_demand(1.0) != 3 * sizeof(double)) return 6;
  if (PchStruct<char>::g(1) != sizeof(char) + sizeof(int)) return 7;
  if (PchStruct<double>::g(short{}) != sizeof(double) + sizeof(short)) return 8;
  return 0;
}
