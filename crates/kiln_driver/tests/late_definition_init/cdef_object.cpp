// The same constant named through an object.
template <class T> struct V { static const int n; };
extern V<int> obj;
template <class T> struct X { static int m; };
template <class T> int X<T>::m = obj.n;
template int X<int>::m;
template <class T> const int V<T>::n = 5;
V<int> obj;
template int X<long>::m;
template const int V<int>::n;
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
