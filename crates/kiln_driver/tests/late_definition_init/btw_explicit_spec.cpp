// Explicit and partial specializations have initializers of their own.
constexpr int f(int);
template <class T> int v = f(0);
template <> int v<char> = f(1);
template int v<int>;
constexpr int f(int) { return __builtin_is_constant_evaluated() ? 30 : 55; }
template <> int v<short> = f(2);
template int v<long>;
template <class T> int v<T *> = f(3);
template int v<int *>;
int main() { return v<char> + v<int> + v<short> + v<long> + v<int *> - 100; }
