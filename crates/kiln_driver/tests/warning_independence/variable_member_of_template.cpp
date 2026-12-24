// args: -std=c++20
// expect: fact k dynamic
int run() { return 7; }
extern const int v;
template <class T> struct S { static const T m; };
template <class T> const T S<T>::m = T(v + 1);
int h() { return S<int>::m + 1; }
extern const int v = 4;
int k = __builtin_constant_p(S<int>::m) ? 6 : run();
int main() { return k; }
