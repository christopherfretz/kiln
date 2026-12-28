// `__builtin_constant_p` takes a division by zero and a NaN for constants, in a constant expression too, and
// does not note them.
constexpr double divide(double a, double b) { return a / b; }
constexpr int c = __builtin_constant_p(1.0 / 0.0) + 2 * __builtin_constant_p(divide(0, 0));
int x = __builtin_constant_p(1.0 / 0.0);
int nan = __builtin_constant_p(0.0 / 0.0) ? 3 : 4;
struct L {
  int v;
  constexpr L(int v) : v(v) {}
} l(__builtin_constant_p(divide(1, 0)));
int folded = (1.0 / 0.0 > 0) + (__builtin_constant_p(0.0 / 0.0) ? 1 : 2);
char size[__builtin_constant_p(1.0 / 0.0) ? 5 : 6];
int main() { return c + x + nan + l.v + folded + sizeof size + __builtin_constant_p(1.0 / 0.0); }
