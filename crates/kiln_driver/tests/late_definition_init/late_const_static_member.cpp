// A constant that `m` names is defined after `m`, and `q` reads `m`: never `constant`.
// It is started: the verdict at its declaration is final (WP-5804), as in clang after that read.
struct Q { static const int v; };
static const int m = Q::v + 1;
int q = m;
const int Q::v = 4;
int main() { return m * 10 + q; }
