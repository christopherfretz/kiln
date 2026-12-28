// The constant has enumeration type.
template <class T> struct V { static const int n; };
enum E { e0 };
template <class T> struct W { static const E n; };
template <class T> struct X { static int m; };
template <class T> int X<T>::m = W<int>::n;
template int X<int>::m;
template <class T> const E W<T>::n = (E)1;
template int X<long>::m;
template const E W<int>::n;
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
