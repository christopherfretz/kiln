// A constant that `m` names is defined after `m`, and `q` reads `m`: never `constant`.
// clang keeps the failure at the read and runs an initializer for `m` (WP-5804).
struct Q { static const int v; };
static const int m = Q::v + 1;
int q = m;
const int Q::v = 4;
int main() { return m * 10 + q; }
