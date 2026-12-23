// __builtin_constant_p of a difference of addresses in an array completed between the two instantiations.
extern const int arr[];
template <class T> struct X { static int m; };
template <class T> int X<T>::m = __builtin_constant_p(&arr[1] - arr) ? 5 : 6;
template int X<int>::m;
const int arr[2] = {4, 5};
template int X<long>::m;
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
