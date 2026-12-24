// A constructor defined before the constant reads it once an explicit instantiation has defined it.
template <class T> struct V { static const int n; };
struct A { int x; constexpr A() : x(V<int>::n) {} };
template <class T> const int V<T>::n = 5;
template const int V<int>::n;
A y;
int &z = y.x;
int a;
struct Early { Early() { a = z; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
