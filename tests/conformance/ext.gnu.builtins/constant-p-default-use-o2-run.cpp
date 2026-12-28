// WP-5584 [dcl.fct.default], [class.mem.general]. The line builtin
// makes each default fold again where it is used.
//@ expect: run
//@ std: c++20
//@ args: -O2
//@ stdout: defarg 1
//@ stdout: nsdmi 1
extern "C" int printf(const char *, ...);
static inline __attribute__((const, always_inline)) int cf(int i) { return i; }
static inline __attribute__((always_inline)) int lt(int i) { return i; }
#define Q __builtin_constant_p(__builtin_choose_expr(1, cf(__builtin_LINE()), lt(3)))
static inline __attribute__((always_inline)) void f(int v = Q) { printf("defarg %d\n", v); }
struct D { int a = Q; };
int main() {
  f();
  D d;
  printf("nsdmi %d\n", d.a);
}
