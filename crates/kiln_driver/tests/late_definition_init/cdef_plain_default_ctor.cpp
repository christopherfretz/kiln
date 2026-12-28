// The implicit default constructor, defined at its first use, uses the default member initializer.
template <class T> struct V { static const int n; };
struct B { int x = V<int>::n; int u = x; };
struct A : B { constexpr A() = default; };
template <class T> const int V<T>::n = 5;
A y;
int &z = y.x;
int a;
struct Early { Early() { a = z; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
