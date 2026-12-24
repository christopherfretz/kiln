// clang keeps the value 4 that the check of the destructor computed at the declaration, and reads `waits.n` as it, but
// folds the list again where it emits the variable: the object holds 5. In kiln and g++ it holds 4 (WP-5804).
constexpr int f();
struct Reads { int n; constexpr ~Reads() { if (n == 77) throw 1; } };
static const Reads waits = {(1.0 / 0.0 > 0 ? 4 : 0) + __builtin_constant_p(f())};
int read(const Reads &r) { return r.n; }
constexpr int f() { return 10; }
int main() { return read(waits) * 10 + waits.n; }
