// Emitted at the end of the unit, where `f` is defined.
constexpr int f();
struct K { double d; int k; constexpr K(double z) : d(1.0 / z), k(__builtin_constant_p(f()) ? 1 : 2) {} };
static K a(0.0);
inline K b(0.0);
constexpr int f() { return 1; }
int main() { return a.k * 10 + b.k; }
