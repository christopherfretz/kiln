// [expr.prim.lambda], [expr.prim.lambda.closure], [dcl.spec.auto.general],
// [class.static.data], [temp.inst], [module.interface], spec/modules.md
// §11.11 "Forms carried by WP-5041": static data members of a class
// template initialized by a lambda (generic and not, naming the template
// parameter, `static inline auto`, a deduced class template, a variable
// template member) in specializations the module interface instantiates,
// and lambdas in namespace-scope inline variables a member calls. Under
// `--bmi-image` the members come from the declaration image (their
// initializers with the bodies, after the importer has instantiated the
// specializations) and the program behaves exactly as with the replayed
// source.
//@ expect: run
//@ std: c++20
//@ module: imglm=Inputs/img-lambda-members.cppm
import imglm;

static_assert(G<int>::lam(3) == 6 && G<int>::plain(1) == 2 && G<char>::dep(1) == 2);
constexpr auto copy = G<int>::lam;

int main() {
  int (*p)(int) = G<int>::fn;
  int r = G<int>::lam(1) + G<char>::lam(2) + G<int>::plain(1) + G<int>::dep(1) + p(1) +
          G<int>::fn(2L) + G<int>::w.f(1) + G<int>::vl<long>(1) + copy(1) + nl(1) + vt<int>(1) +
          C<int>::call() + module_use();
  // 2 + 4 + 2 + 5 + 1 + 2 + 0 + 4 + 2 + 1 + 5 + 4 + 4
  return r == 36 ? 0 : 1;
}
