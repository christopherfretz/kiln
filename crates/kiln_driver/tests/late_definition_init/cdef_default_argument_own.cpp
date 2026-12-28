// The default argument calls its own function.
int run() { return 7; }
template <class T> struct W { static const int n; };
constexpr int g(int a, int b);
constexpr int g(int a, int b = W<int>::n + g(1, 2)) { return a + b; }
template <class T> struct X { static int m; };
template <class T> int X<T>::m = __builtin_constant_p(g(1)) ? 6 : run();
template int X<int>::m;
template <class T> const int W<T>::n = 4;
template int X<long>::m;
int a, b;
struct Early { Early() { a = X<int>::m; b = X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a * 10 + b; }
