// A constant that `m` names is defined after `m`, and `q` reads `m`: never `constant`.
// clang keeps the failure at the read and runs an initializer for `m` (WP-5804).
extern const int &r;
extern const int v;
static const int m = r + 1;
int q = m;
extern const int v = 4;
extern const int &r = v;
int main() { return m * 10 + q; }
