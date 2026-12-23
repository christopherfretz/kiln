// A constant that `m` names is defined after `m`, and `q` reads `m`: never `constant`.
// It is started: the verdict at its declaration is final (WP-5804), as in clang after that read.
template <class T> extern const int v;
static const int m = v<int> + 1;
int q = m;
template <class T> const int v = 4;
template const int v<int>;
int main() { return m * 10 + q; }
