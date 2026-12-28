// The constant is a member of a partial specialization.
template <class T, class U> struct V; template <class U> struct V<int, U> { static const int n; };
template <class T> struct X { static int m; };
template <class T> int X<T>::m = V<int, char>::n;
template int X<int>::m;
template <class U> const int V<int, U>::n = 5;
template int X<long>::m;
template const int V<int, char>::n;
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
