// A variable template, instantiated before and after the function its initializer calls is defined.
constexpr int f(int);
template <class T> int v = f(0);
template int v<long>;
constexpr int f(int) { return __builtin_is_constant_evaluated() ? 30 : 55; }
template int v<int>;
int main() { return v<int> + 2 * v<long>; }
