// Only the type of `deduced<int>()` is asked for before `f` is defined, which defines it and needs `v<int>`.
constexpr int f(int);
template <class T> int v = f(T());
template <class T> auto deduced() { return v<T>; }
int size = sizeof(deduced<int>());
constexpr int f(int) { return 5; }
int main() { return deduced<int>() + size; }
