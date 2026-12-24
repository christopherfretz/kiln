// The constant is a partial specialization of a variable template.
template <class T, class U> extern const int tv;
template <class U> extern const int tv<int, U>;
template <class T> struct X { static int m; };
template <class T> int X<T>::m = tv<int, char>;
template int X<int>::m;
template <class U> const int tv<int, U> = 5;
template int X<long>::m;
template const int tv<int, char>;
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
