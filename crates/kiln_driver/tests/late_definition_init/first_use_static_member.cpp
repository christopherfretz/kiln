// `X<int>::m` is decided where `p` uses it first, before `k` is defined; g++ does the same.
extern int a;
extern const int k;
int seen() { int volatile *p = &a; return *p; }
template <class T> struct X { static const int m; };
template <class T> const int X<T>::m = k + 1;
const int *p = &X<int>::m;
int s = seen();
const int k = 9;
int a = X<int>::m;
int c = __builtin_constant_p(X<int>::m) ? 1 : 2;
int main() { return s * 100 + a * 10 + c; }
