// The operand of `__builtin_constant_p` is folded without looking at what was noted before.
struct F { int v; constexpr F() : v(1) {} };
struct H { F f[2]; constexpr H() {} };
int x = (1.0 / 0.0 > 0) + (__builtin_constant_p((1.0 / 0.0 > 0) + H().f[1].v) ? 1 : 2);
int main() { return x; }
