// [class.static.data], [temp.inst]/3, [expr.prim.lambda], [module.interface],
// spec/modules.md §11.11 (WP-5041): static data members of class templates
// whose initializers are lambdas, in an imported module whose declaration
// image carries them (members the interface never names, a non-constant
// `static inline` one it odr-uses, a pattern it never instantiates, a class
// that is not a template, a section initializer of placeholder type);
// under `--bmi-image` they come from the declaration image and the program
// behaves exactly as with the replayed source.
//@ expect: run
//@ std: c++20
//@ module: imglm=Inputs/img-lambda-members.cppm
import imglm;

using namespace lm;

static_assert(V<int>::v == 7 && V<char>::v == 4);
static_assert(P<int>::lam(1) == 5 && P<long>::vl<int>(2) == 2);

int main() {
  S::L l = S::lam;
  int a = module_use();  // 1 + 5 + 3 + 5
  int b = V<int>::fp(3) + V<long>::v + Z<int>::z + Z<char>::z + P<char>::lam(2) + l(2);
  // 6 + 11 + 5 + 5 + 3 + 6
  return a == 14 && b == 36 ? 0 : 1;
}
