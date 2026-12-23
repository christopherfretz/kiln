// A default member initializer names the constant again where an aggregate initialization uses it.
template <class T> struct V { static const int n; };
struct A { int x = V<int>::n; };
template <class T> const int V<T>::n = 5;
A y{};
int &z = y.x;
int a;
struct Early { Early() { a = z; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
