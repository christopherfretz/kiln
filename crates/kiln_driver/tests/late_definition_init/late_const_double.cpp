// A constant that `m` names is defined after `m`, and `q` reads `m`: never `constant`.
// clang keeps the failure at the read and runs an initializer for `m` (WP-5804).
extern const double v;
static const int m = (int)v + 1;
int q = m;
extern const double v = 4;
int main() { return m * 10 + q; }
