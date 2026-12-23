// A constant that `m` names is defined after `m`, and `q` reads `m`: never `constant`.
// clang keeps the failure at the read and runs an initializer for `m` (WP-5804).
struct O { int k; };
extern const O v;
static const int m = v.k + 1;
int q = m;
constexpr O v{4};
int main() { return m * 10 + q; }
