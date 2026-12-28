// A const double is not usable in constant expressions: both are initialized at start-up.
template <class T> struct V { static const double n; };
template <class T> struct X { static int m; };
template <class T> int X<T>::m = V<int>::n;
template int X<int>::m;
template <class T> const double V<T>::n = 5;
template int X<long>::m;
template const double V<int>::n;
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
