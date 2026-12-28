// The value of such an initializer is stored, and read by the initializers
// of other variables, without a start-up function. The last two read a
// `const` object that is not usable in constant expressions.
extern "C" int printf(const char *, ...);
#define W (__builtin_is_constant_evaluated() ? 1000 : 5000)
struct S { double d; int k; };
double inf = 1.0 / 0.0;
double big = 1e308 * 10;
double builtin = __builtin_inf();
const double cinf = 1.0 / 0.0;
double read_scalar = cinf + 1;
const S cs = {1.0 / 0.0, 4};
double read_class = cs.d;
const double ca[2] = {1.0 / 0.0, 2.0};
double read_array = ca[0];
const int ci = 7;
const double two = 2.0;
const double read_double = (double)(int)two + W;
struct L { int v; constexpr L(int x) : v(x) {} };
const L lc(4);
const double read_member = (double)lc.v + W;
int main() {
  printf("%g %g %g %g %g %g %g %g\n", inf, big, builtin, read_scalar, read_class, read_array,
         read_double, read_member);
}
