// [temp.constr.atomic]/3: a lambda in the declarator of a generic lambda, in
// templates of a module that are instantiated here: the constraint reads
// the argument of `X`, S<2>, not that of `Q`, S<3> (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ module: rebuilt_lambda=Inputs/p3-rebuilt-lambda.cppm
//@ skip(clang): clang 19 and 22 read S<3> for X in the exception specification
import rebuilt_lambda;
static_assert(__is_same(Spec<S<1>, 2>, int));
static_assert(chosen<S<1>, 2> == 10);
static_assert(chosen<S<1>, 3> == 20);
int main() {
  Spec<S<1>, 2> a = 0;
  if (size<S<1>, 2>() != 10)
    return 1;
  if (size<S<1>, 3>() != 20)
    return 2;
  return a;
}
