// The same as the argument of a constexpr constructor.
template <class T> struct V { static const int n; };
struct A { int a; constexpr A(int x) : a(x) {} operator int() const { return a; } };
template <class T> struct X { static A m; };
template <class T> A X<T>::m = V<int>::n;
template A X<int>::m;
template <class T> const int V<T>::n = 5;
template A X<long>::m;
template const int V<int>::n;
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
