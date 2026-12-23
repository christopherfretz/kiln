// The constant is read in the body of a function: the call does not name it again (clang; g++ initializes b statically).
template <class T> struct V { static const int n; };
constexpr int f() { return V<int>::n; }
template <class T> struct X { static int m; };
template <class T> int X<T>::m = f();
template int X<int>::m;
template <class T> const int V<T>::n = 5;
template int X<long>::m;
template const int V<int>::n;
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
