// The same in an inline static data member, instantiated with its class.
template <class T> struct V { static const int n; };
template <class T> struct X { static inline int m = V<int>::n; };
// V<int>::n
template struct X<int>;
template <class T> const int V<T>::n = 5;
template struct X<long>;
template const int V<int>::n;
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
