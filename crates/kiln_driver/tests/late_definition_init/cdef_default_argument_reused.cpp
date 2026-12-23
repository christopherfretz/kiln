// The same default argument is used before and after `W<int>::n` is defined.
int run() { return 7; }
template <class T> struct W { static const int n; };
constexpr int g(int a = W<int>::n) { return a; }
extern int p, q;
int p = __builtin_constant_p(g()) ? 6 : run();
template <class T> const int W<T>::n = 4;
int q = __builtin_constant_p(g()) ? 6 : run();
int a, b;
struct Early { Early() { a = p; b = q; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a * 10 + b; }
