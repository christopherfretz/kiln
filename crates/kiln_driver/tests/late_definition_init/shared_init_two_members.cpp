// The two members share the initializer `k + 1`; `k` is defined between them.
extern const int k;
template <class T> struct X { static const int m; };
template <class T> const int X<T>::m = k + 1;
X<int> x;
int a = X<int>::m;
const int k = 9;
X<long> y;
int b = X<long>::m;
int u() { return x.m; }
int w() { return y.m; }
int main() { return a + b * 2 + u() + w(); }
