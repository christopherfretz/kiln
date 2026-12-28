// A default argument names the constant again where a call outside a template uses it.
template <class T> struct V { static const int n; };
constexpr int f(int x = V<int>::n) { return x; }
template <class T> const int V<T>::n = 5;
int z = f();
int a;
struct Early { Early() { a = z; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
