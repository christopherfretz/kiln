// [temp.inst]/8 (WP-6492): the body of a lambda in the default argument of an
// `auto` function, in a module interface: what it names is started once from
// clang 22 on, called here or not, and with a written head never.
//@ expect: run
//@ std: c++20
//@ module: default_argument_lambda_body=Inputs/default-argument-lambda-body-variable.cppm
import default_argument_lambda_body;
int main() {
  if (abbreviated(0) + lambda() + written(0) != 3) return 10;
  for (int i = 1; i <= 4; ++i)
    if (started[i] != (i <= 3 && __clang_major__ >= 22)) return i;
  return 0;
}
