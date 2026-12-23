// A constant that `m` names is defined after `m`, and `q` reads `m`: never `constant`.
// It is started: the verdict at its declaration is final (WP-5804), as in clang after that read.
struct O { int k; };
extern const O v;
static const int m = v.k + 1;
int q = m;
constexpr O v{4};
int main() { return m * 10 + q; }
