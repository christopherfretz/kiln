// `f<int>` asks for X<int>::m while `v` is being initialized: the member of a class template.
// The verdict on X<int>::m is taken at its instantiation there: no constant. Its storage is folded again: data, which clang starts (WP-5804).
extern const int v;
template <class T> struct X { static const int m; };
template <class T> const int X<T>::m = v + 1;
template <class T> constexpr int f() { return __builtin_constant_p(X<T>::m) ? 1 : 4; }
constexpr int v = f<int>();
template const int X<long>::m;
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
