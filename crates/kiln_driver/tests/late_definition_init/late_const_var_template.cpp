// A constant that `m` names is defined after `m`, and `q` reads `m`: never `constant`.
// clang keeps the failure at the read and runs an initializer for `m` (WP-5804).
template <class T> extern const int v;
static const int m = v<int> + 1;
int q = m;
template <class T> const int v = 4;
template const int v<int>;
int main() { return m * 10 + q; }
