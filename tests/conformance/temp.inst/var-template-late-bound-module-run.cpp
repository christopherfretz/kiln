//@ expect: run
//@ std: c++20
//@ module: late_bound=Inputs/var-template-late-bound.cppm
// WP-5674: a static data member template declared as an array of unknown bound
// and used before its definition has the bound of the definition
// ([temp.inst]/7), also in the constants and types a module file holds.
import late_bound;
int fixed[bound];
static_assert(sizeof(fixed) == 3 * sizeof(int));
static_assert(value == 5 && bound_of<int> == 3 && through == 3 && Boxed::size == 3);
static_assert(sizeof(Holds) == 3 * sizeof(int));
int main() {
  const unsigned long *at_run_time = &bound, *t = &through;
  if (*at_run_time != 3 || *t != 3 || value != 5) return 1;
  if (body() != 3 || visits() != 3 || branch() != 3) return 2;
  if (sizeof(M::a<int>) != 3 * sizeof(int)) return 3;
  return early() == 6 ? 0 : 4;
}
