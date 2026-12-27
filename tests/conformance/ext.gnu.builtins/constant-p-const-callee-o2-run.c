// WP-5909: the function a call names is `const` or `pure` also when `_Generic`
// or `__builtin_choose_expr` selects it or `__extension__` stands before it:
// at -O2 the optimizer answers `__builtin_constant_p` of the call.
//@ expect: run
//@ std: c17
//@ args: -O2 -Wno-everything
//@ stdout: 1 1 1 3 11 00 0
int printf(const char *, ...);
extern int abs(int);
extern long labs(long);
int calls;
static int call(int i) { ++calls; return i; }
static int ordinary(int i) { return call(i); }
__attribute__((const)) static int twice(int i) { return 2 * i; }
__attribute__((const)) static long twice_long(long i) { return 2 * i; }
#define ABS(x) _Generic((x), int: abs, long: labs)(x)
#define TWICE(x) __builtin_choose_expr(sizeof(x) == 4, twice, twice_long)(x)
#define F static inline __attribute__((always_inline)) int
F generic(int a) { return __builtin_constant_p(({ int v = a; ABS(v); })); }
F choose(int a) { return __builtin_constant_p(({ int v = a; TWICE(v); })); }
F extension(int a) { return __builtin_constant_p(({ (__extension__ twice)(a); })); }
F absolute(int a) { return __builtin_constant_p(({ ABS(a); })) ? ABS(a) : -1; }
F bare_generic(int a) { return __builtin_constant_p(ABS(a)); }
F bare_choose(int a) { return __builtin_constant_p(TWICE(a)); }
F argument(int a) { return __builtin_constant_p(({ TWICE(call(a)); })); }
F other(int a) {
  return __builtin_constant_p(({ _Generic(a, int: ordinary, long: twice_long)(a); }));
}
int main(void) {
  printf("%d %d %d %d ", generic(3), choose(3), extension(3), absolute(3));
  printf("%d%d %d%d %d\n", bare_generic(3), bare_choose(3), argument(3), other(3), calls);
}
