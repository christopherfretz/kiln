// The variable is a member of a partial specialization.
template <class T> struct V { static const int n; };
template <class T, class U> struct X2;
template <class T> struct X2<T, int> { static int m; };
template <class T> using X = X2<T, int>;
template <class T> int X2<T, int>::m = V<int>::n;
template int X2<int, int>::m;
template <class T> const int V<T>::n = 5;
template int X2<long, int>::m;
template const int V<int>::n;
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
