// WP-5584 C17 6.5.2.5. A compound literal large enough to copy from
// static storage has a constant query that inlining can answer.
//@ expect: run
//@ std: c17
//@ args: -O2
//@ stdout: 1
int printf(const char *, ...);
int lt(int);
#define P __builtin_constant_p(__builtin_choose_expr(1, k, lt(k)))
int first(const int a[8]) { return a[0]; }
static inline __attribute__((always_inline)) void f(int k) {
  printf("%d\n", first((const int[8]){P, 2, 3, 4, 5, 6, 7, 8}));
}
int main(void) { f(3); }
