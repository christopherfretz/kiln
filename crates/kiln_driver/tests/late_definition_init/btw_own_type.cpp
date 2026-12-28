// The initializer is not dependent, but the type of the variable decides whether it is constant.
struct R { int v; R(int x) : v(x + (__builtin_is_constant_evaluated() ? 30 : 55)) {} };
struct K { int v; constexpr K(int x) : v(x + (__builtin_is_constant_evaluated() ? 30 : 55)) {} };
template <class T> struct X { static T m; };
template <class T> T X<T>::m = 1;
template R X<R>::m;
template K X<K>::m;
template int X<int>::m;
template signed char X<signed char>::m;
int main() { return X<R>::m.v + X<K>::m.v + X<int>::m + X<signed char>::m; }
