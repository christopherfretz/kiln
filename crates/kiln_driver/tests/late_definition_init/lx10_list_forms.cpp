// Internal variables that are emitted only because their initializer makes a
// call: the failed evaluation of the declaration is kept, but clang folds an
// initializer list element by element, and looks through casts and parentheses
// to it, not through a conditional or a parenthesized aggregate, and not for
// a class with bases.
struct P { int a, b; };
struct Q { int a; P p; };
struct B : P { int c; };
constexpr int f(int);
extern "C++" {
const P list{f(0), 1};
const P prvalue = P{f(0), 1};
const P in_parens = (P{f(0), 1});
const P nested_casts = P(P{f(0), 1});
const P static_casted = static_cast<P>(P{f(0), 1});
const P paren_list(f(0), 1);
const P paren_prvalue = P(f(0), 1);
const P conditional = 1 ? P{f(0), 1} : P{2, 3};
const P array[2] = {{f(0), 1}, {2, 3}};
const P array_of_prvalues[2] = {P{f(0), 1}, {2, 3}};
const Q inner_list = {f(0), {f(0), 1}};
const Q inner_prvalue = Q{f(0), P{f(0), 1}};
const B with_base = {{f(0), 1}, 2};
const int scalar{f(0)};
const int scalar_array[2] = {f(0), 1};
constexpr int f(int) { return __builtin_is_constant_evaluated() ? 1 : 3; }
}
const void *all[] = {&list, &prvalue, &in_parens, &nested_casts, &static_casted, &paren_list, &paren_prvalue,
  &conditional, array, array_of_prvalues, &inner_list, &inner_prvalue, &with_base, &scalar, scalar_array};
int main() {
  int n = 0;
  for (const void *p : all) n += *static_cast<const int *>(p);
  return n;
}
