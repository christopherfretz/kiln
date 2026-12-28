// A default argument that uses another one.
template <class T> struct V { static const int n; };
constexpr int f(int x = V<int>::n) { return x; }
constexpr int g(int x = f() + 1) { return x; }
template <class T> const int V<T>::n = 5;
int z = g();
int a;
struct Early { Early() { a = z; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
