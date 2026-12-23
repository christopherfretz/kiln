// A constant that `m` names is defined after `m`, and `q` reads `m`: never `constant`.
// It is started: the verdict at its declaration is final (WP-5804), as in clang after that read.
extern const int v[];
static const int m = v[1] + 1;
int q = m;
extern const int v[2] = {3, 4};
int main() { return m * 10 + q; }
