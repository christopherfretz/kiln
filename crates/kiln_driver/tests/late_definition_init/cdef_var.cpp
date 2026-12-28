// A static data member reads a variable template specialization defined between the two instantiations.
template <class T> extern const int tv;
template <class T> struct X { static int m; };
template <class T> int X<T>::m = tv<int>;
template int X<int>::m;
template <class T> const int tv = 5;
template int X<long>::m;
template const int tv<int>;
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
