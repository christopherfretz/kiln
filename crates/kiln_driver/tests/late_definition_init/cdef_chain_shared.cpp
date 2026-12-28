// A chain whose inner name does not depend on the template parameter either.
template <class T> struct V { static const int n; };
template <class T> struct W { static const int k; };
template <class T> struct X { static int m; };
template <class T> int X<T>::m = V<int>::n;
template int X<int>::m;
template <class T> const int V<T>::n = W<int>::k;
template struct V<char>;
template <class T> const int W<T>::k = 5;
template int X<long>::m;
template const int W<int>::k;
template const int V<int>::n;
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
