// A call with such addresses: clang folds it at once (g++ initializes X<int>::m at start-up).
extern const int arr[];
constexpr int minus(const int *p, const int *q) { return (int)(p - q) + 4; }
template <class T> struct X { static int m; };
template <class T> int X<T>::m = minus(&arr[1], arr);
template int X<int>::m;
const int arr[2] = {4, 5};
template int X<long>::m;
int a, b;
struct Early { Early() { a = (int)X<int>::m; b = (int)X<long>::m; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return 10 * a + b; }
