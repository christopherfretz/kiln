// WP-5909: without `errno` the `__builtin_` math functions are `const`, as the
// library's are: at -O2 the optimizer answers `__builtin_constant_p` of a call.
//@ expect: run
//@ std: c++20
//@ args: -O2 -fno-math-errno -Wno-everything
//@ stdout: 1111111 111 00 0
extern "C" int printf(const char *, ...);
#define F static inline __attribute__((always_inline)) int
int calls;
double call(double d) { ++calls; return d; }
F root(double d) { return __builtin_constant_p(({ __builtin_sqrt(d); })); }
F rootf(float f) { return __builtin_constant_p(({ __builtin_sqrtf(f); })); }
F sine(double d) { return __builtin_constant_p(({ __builtin_sin(d); })); }
F exponential(double d) { return __builtin_constant_p(({ __builtin_exp(d); })); }
F logarithm(double d) { return __builtin_constant_p(({ __builtin_log(d); })); }
F power(double d) { return __builtin_constant_p(({ __builtin_pow(d, 2); })); }
F remainder_of(double d) { return __builtin_constant_p(({ __builtin_fmod(d, 3); })); }
F bare_root(double d) { return __builtin_constant_p(__builtin_sqrt(d)); }
F bare_sine(double d) { return __builtin_constant_p(__builtin_sin(d)); }
F bare_power(double d) { return __builtin_constant_p(__builtin_pow(d, 2)); }
F argument(double d) { return __builtin_constant_p(({ __builtin_sqrt(call(d)); })); }
F bare_argument(double d) { return __builtin_constant_p(__builtin_sin(call(d))); }
int main() {
  printf("%d%d%d%d%d%d%d ", root(4), rootf(4), sine(4), exponential(4), logarithm(4), power(4),
         remainder_of(4));
  printf("%d%d%d ", bare_root(4), bare_sine(4), bare_power(4));
  printf("%d%d %d\n", argument(4), bare_argument(4), calls);
}
