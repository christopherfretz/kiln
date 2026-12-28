constexpr int g();
template <class T> struct X { static int m; int f() { static int s = g(); return s; } };
template <class T> int X<T>::m = g();
template struct X<int>;
constexpr int g() { return 5; }
int main() { return X<int>::m + 10 * X<int>().f(); }
