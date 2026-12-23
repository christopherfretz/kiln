// A constant that `m` names is defined after `m`, and `q` reads `m`: never `constant`.
// It is started: the verdict at its declaration is final (WP-5804), as in clang after that read.
template <class T> struct Q { static const int v; };
static const int m = Q<int>::v + 1;
int q = m;
template <class T> const int Q<T>::v = 4;
template const int Q<int>::v;
int main() { return m * 10 + q; }
