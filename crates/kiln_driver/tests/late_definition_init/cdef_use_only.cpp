// A constant defined after the variable was instantiated by a use only: clang decides at the end of the unit (g++ initializes X<int>::m at start-up).
extern const int k;
template <class T> struct X { static int m; };
template <class T> int X<T>::m = k;
int *early() { return &X<int>::m; }
extern const int k = 7;
int *late() { return &X<long>::m; }
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
