// A default argument of more than 11000 expressions, with the name first.
int run() { return 7; }
template <class T> struct W { static const int n; };
#define T10 1, 1, 1, 1, 1, 1, 1, 1, 1, 1
#define T100 T10, T10, T10, T10, T10, T10, T10, T10, T10, T10
#define T1000 T100, T100, T100, T100, T100, T100, T100, T100, T100, T100
#define T10000 T1000, T1000, T1000, T1000, T1000, T1000, T1000, T1000, T1000, T1000
struct Wide { int v[11001]; };
constexpr int g(Wide a = {W<int>::n, T10000, T1000}) { return a.v[0]; }
template <class T> struct X { static int m; };
template <class T> int X<T>::m = __builtin_constant_p(g()) ? 6 : run();
template int X<int>::m;
template <class T> const int W<T>::n = 4;
template int X<long>::m;
int a, b;
struct Early { Early() { a = X<int>::m; b = X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a * 10 + b; }
