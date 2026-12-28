// An initializer that divides a floating value by zero or gives a NaN: not
// constant at either level, always initialized statically.
extern "C" int printf(const char *, ...);
#define W (__builtin_is_constant_evaluated() ? 1000 : 5000)
constexpr double over(double x) { return 1.0 / x; }
double f_double = (1.0 / 0.0 > 1 ? 5 : 4) + W;
int f_int = (1.0 / 0.0 > 1 ? 5 : 4) + W;
const int f_const_int = (1.0 / 0.0 > 1 ? 5 : 4) + W;
const double f_const_double = (1.0 / 0.0 > 1 ? 5 : 4) + W;
thread_local double f_thread = (1.0 / 0.0 > 1 ? 5 : 4) + W;
struct S { static inline const double f_member = (1.0 / 0.0 > 1 ? 5 : 4) + W; };
template <class T> const double f_template = (1.0 / 0.0 > sizeof(T) ? 5 : 4) + W;
double &local() { static double f_local = (1.0 / 0.0 > 1 ? 5 : 4) + W; return f_local; }
double f_nan = (0.0 / 0.0 > 1 ? 4 : 5) + W;
double f_inf_minus = (__builtin_inf() - __builtin_inf() > 1 ? 4 : 5) + W;
double f_float = (1.0f / 0.0f > 1 ? 5 : 4) + W;
double f_long = (1.0L / 0.0L > 1 ? 5 : 4) + W;
double f_call = (over(0.0) > 1 ? 5 : 4) + W;
const int f_condition = 1.0 / 0.0 > 0 ? W + 5 : 0;
int f_condition_not_const = 1.0 / 0.0 > 0 ? W + 5 : 0;
struct M { static const int f_condition_member; };
const int M::f_condition_member = 1.0 / 0.0 > 0 ? W + 5 : 0;
int in_function() { static const int f_condition_local = 1.0 / 0.0 > 0 ? W + 5 : 0; return f_condition_local; }
struct G { double v; };
G f_aggregate{double(1.0 / 0.0 > 1 ? 5 : 4) + W};
double f_array[1] = {double(1.0 / 0.0 > 1 ? 5 : 4) + W};
int main() {
  printf("%g %d %d %g %g %g %g %g ", f_double, f_int, f_const_int, f_const_double, f_thread,
         S::f_member, f_template<int>, local());
  printf("%g %g %g %g %g %g %g %d %d %d %d\n", f_nan, f_inf_minus, f_float, f_long, f_call, f_aggregate.v,
         f_array[0], f_condition, in_function(), f_condition_not_const, M::f_condition_member);
}
