// An initializer that converts an out-of-range value to an unscoped
// enumeration without a fixed underlying type: not constant at compat >= 22
// (clang 22), constant at 19. Always initialized statically.
extern "C" int printf(const char *, ...);
#define W (__builtin_is_constant_evaluated() ? 1000 : 5000)
enum E { A, B };
enum N { NA = -1, NB = 3 };
double e_double = (double)E(5) + W;
int e_int = (int)E(5) + W;
const int e_const_int = (int)E(5) + W;
const double e_const_double = (double)E(5) + W;
thread_local double e_thread = (double)E(5) + W;
struct S { static inline const double e_member = (double)E(5) + W; };
template <class T> const double e_template = (double)E(sizeof(T) * 0 + 5) + W;
double &local() { static double e_local = (double)E(5) + W; return e_local; }
namespace n { double e_namespace = (double)E(5) + W; }
double e_functional = E(5) + W;
double e_c_cast = (E)5 + W;
double e_static_cast = static_cast<E>(5) + W;
double e_negative = N(-9) + 14 + W;
double e_lambda = [] { return (int)E(5); }() + W;
double e_compare = (E(5) == 5 ? 5 : 0) + W;
double e_from_const = (int)E((int)e_const_int * 0 + 5) + W;
struct G { double v; };
G e_aggregate{(double)E(5) + W};
double e_array[1] = {(double)E(5) + W};
int main() {
  printf("%g %d %d %g %g %g %g %g %g ", e_double, e_int, e_const_int, e_const_double, e_thread,
         S::e_member, e_template<int>, local(), n::e_namespace);
  printf("%g %g %g %g %g %g %g %g %g\n", e_functional, e_c_cast, e_static_cast, e_negative, e_lambda,
         e_compare, e_from_const, e_aggregate.v, e_array[0]);
}
