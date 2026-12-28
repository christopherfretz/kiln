// Floating values that divide by zero are values in the arms of a conditional on `__builtin_constant_p`,
// in a constant expression too.
constexpr int a = __builtin_constant_p(1) ? 1.0 / 0.0 > 0 : 2;
constexpr double b = __builtin_constant_p(0) ? 0.0 / 0.0 : 2;
static_assert(a == 1);
template <int> struct T {}; T<(__builtin_constant_p(1) ? 1.0 / 0.0 > 0 : 2)> t;
constexpr int f(double z) { return __builtin_constant_p(1) ? 1.0 / z > 0 : 2; }
constexpr int g(double z) { return 1.0 / z > 0; }
int v[f(0)];
constexpr int c = __builtin_constant_p(1) ? g(0) : 2;
constexpr int d = __builtin_constant_p(1) ? g(1) + g(0) : 2;
int main() { return a + c + d; }
