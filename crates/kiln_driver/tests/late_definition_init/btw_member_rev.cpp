// A static data member, instantiated before and after the function its initializer calls is defined.
constexpr int f(int);
template <class T> struct X { static int m; };
template <class T> int X<T>::m = f(0);
template int X<long>::m;
constexpr int f(int) { return __builtin_is_constant_evaluated() ? 30 : 55; }
template int X<int>::m;
int main() { return X<int>::m + 2 * X<long>::m; }
