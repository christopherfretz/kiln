// A constant defined after the variable was instantiated explicitly.
extern const int k;
template <class T> struct X { static int m; };
template <class T> int X<T>::m = k;
template struct X<int>;
extern const int k = 7;
int *late() { return &X<long>::m; }
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
