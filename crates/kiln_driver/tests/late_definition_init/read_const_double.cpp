// `d` is not constant-initialized: `f` is defined only after it. The bound of `b` asks about `d` once `f` is defined.
// Before WP-5584 that read evaluated the initializer of `d` again, `b` had one element and the assertion failed.
constexpr int f();
const double d = f();
constexpr int f() { return 7; }
int b[__builtin_constant_p(d) ? 1 : 2];
static_assert(sizeof(b) == 2 * sizeof(int), "");
int main() { return (int)d + sizeof(b) / sizeof(int); }
