// WP-5584 [basic.start.static], GNU builtins. The static initializer's
// fallback fold sees a call with no definition yet. In ask the call is
// in the discarded operand and the optimizer can answer after inlining.
//@ expect: run
//@ std: c++20
//@ args: -O2
//@ stdout: 21 1
extern "C" int printf(const char *, ...);
constexpr int late(int);
int s = (1.0 / 0.0 > 0) + (__builtin_constant_p(late(1)) ? 10 : 20);
constexpr int late(int i) { return i; }
static inline __attribute__((always_inline)) int ask(int i) {
  return __builtin_constant_p(__builtin_choose_expr(1, i, late(i)));
}
int main() { printf("%d %d\n", s, ask(3)); }
