// [class.local]/1, [expr.prim.lambda.closure], [module.interface]: C++20
// module BMI round-trip for a generic lambda containing a local class with
// unevaluated uses of the enclosing lambda parameter (basic, on-demand
// `constexpr` method, and class-template `static constexpr` lambda) (WP-4097).
//@ expect: run
//@ std: c++23
//@ module: wp4097_generic_lambda_local_class=Inputs/generic-lambda-local-class.cppm
import wp4097_generic_lambda_local_class;

int main() {
  if (mod_basic(char{}) != sizeof(char)) return 1;
  if (mod_basic(1) != sizeof(int)) return 2;
  if (mod_basic(1.0) != sizeof(double)) return 3;
  if (mod_on_demand(char{}) != 3 * sizeof(char)) return 4;
  if (mod_on_demand(1) != 3 * sizeof(int)) return 5;
  if (mod_on_demand(1.0) != 3 * sizeof(double)) return 6;
  if (ModStruct<char>::g(1) != sizeof(char) + sizeof(int)) return 7;
  if (ModStruct<double>::g(short{}) != sizeof(double) + sizeof(short)) return 8;
  return 0;
}
