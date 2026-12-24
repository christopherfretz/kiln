// A variable template reads the constant.
template <class T> struct V { static const int n; };
template <class T> int xm = V<int>::n;
template int xm<int>;
template <class T> const int V<T>::n = 5;
template int xm<long>;
template const int V<int>::n;
int a, b;
struct Early { Early() { a = (int)xm<int>; b = (int)xm<long>; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
